//! Connection orchestrator implementing the full connection state machine,
//! generation-scoped sessions, profile limits, and reverse-order cleanup.

use ds_cloud::CloudRegistry;
use ds_db_drivers::DriverRegistry;
use ds_domain::{
    AppError, AppResult, AuthMethod, CloudAccount, ConnectProgress, ConnectStageKind,
    ConnectionProfile, ConnectionState, DatabaseSession, ErrorCategory, ReadOnlyEnforcement,
    ResolvedEndpoint, SecretStore, SecretString, TransportProvider,
};
use ds_local_storage::LocalRepository;
use ds_transport::DefaultTransportProvider;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::RwLock;
use uuid::Uuid;

#[derive(Clone)]
pub struct ActiveConnection {
    pub profile: ConnectionProfile,
    pub generation: u64,
    pub state: ConnectionState,
    pub endpoint: ResolvedEndpoint,
    pub session: Arc<dyn DatabaseSession>,
    pub readonly_enforcement: ReadOnlyEnforcement,
}

pub struct ConnectionOrchestrator {
    repo: Arc<LocalRepository>,
    secrets: Arc<dyn SecretStore>,
    transport: Arc<DefaultTransportProvider>,
    clouds: Arc<CloudRegistry>,
    drivers: Arc<DriverRegistry>,
    active: RwLock<HashMap<Uuid, ActiveConnection>>,
    generation_counter: AtomicU64,
    max_active_profiles: usize,
}

impl ConnectionOrchestrator {
    pub fn new(
        repo: Arc<LocalRepository>,
        secrets: Arc<dyn SecretStore>,
        transport: Arc<DefaultTransportProvider>,
        clouds: Arc<CloudRegistry>,
        drivers: Arc<DriverRegistry>,
    ) -> Self {
        Self {
            repo,
            secrets,
            transport,
            clouds,
            drivers,
            active: RwLock::new(HashMap::new()),
            generation_counter: AtomicU64::new(1),
            max_active_profiles: 20,
        }
    }

    pub async fn connect_profile(
        &self,
        profile: &ConnectionProfile,
        ephemeral_secret: Option<&SecretString>,
    ) -> AppResult<ActiveConnection> {
        self.connect_profile_with_progress(profile, ephemeral_secret, &|_| {})
            .await
    }

    /// Connects like [`Self::connect_profile`] and calls `progress` as each real stage starts
    /// (see [`ds_domain::connect_stages`]). An already-connected profile reports nothing.
    pub async fn connect_profile_with_progress(
        &self,
        profile: &ConnectionProfile,
        ephemeral_secret: Option<&SecretString>,
        progress: &(dyn Fn(ConnectProgress) + Send + Sync),
    ) -> AppResult<ActiveConnection> {
        profile.validate()?;

        {
            let guard = self.active.read().await;
            if let Some(existing) = guard.get(&profile.id)
                && existing.state == ConnectionState::Connected
            {
                return Ok(existing.clone());
            }
            if guard.len() >= self.max_active_profiles {
                return Err(AppError::new(
                    ErrorCategory::Unsupported,
                    format!(
                        "Active profile limit reached ({}). Disconnect an unused profile first.",
                        self.max_active_profiles
                    ),
                ));
            }
        }

        let generation = self.generation_counter.fetch_add(1, Ordering::SeqCst);

        // Resolve optional bound cloud account
        let cloud_account: Option<CloudAccount> = if let Some(cid) = profile.cloud_account_id {
            self.repo
                .list_cloud_accounts()?
                .into_iter()
                .find(|a| a.id == cid)
        } else {
            None
        };

        let stages = ds_domain::connect_stages(profile, cloud_account.is_some());
        let report = |kind: ConnectStageKind| {
            if let Some(i) = stages.iter().position(|s| s.kind == kind) {
                progress(ConnectProgress {
                    index: i + 1,
                    total: stages.len(),
                    label: stages[i].label.clone(),
                });
            }
        };

        let mut principal = "local".to_string();
        if let Some(ref acc) = cloud_account {
            report(ConnectStageKind::CloudSignIn);
            let info = self.clouds.resolve_identity(acc).await?;
            principal = info.principal;
        }

        // Acquire transport lease (or direct local SQLite)
        let endpoint = if profile.engine.is_file_based() {
            ResolvedEndpoint {
                dial_host: "localhost".to_string(),
                dial_port: 0,
                original_host: "localhost".to_string(),
                original_port: 0,
                tls_boundary_note: None,
                lease_id: None,
            }
        } else {
            report(ConnectStageKind::Route);
            let lease = self
                .transport
                .acquire(&profile.transport, &principal, generation)
                .await?;
            ResolvedEndpoint {
                dial_host: lease.bound_host,
                dial_port: lease.bound_port,
                original_host: lease.original_host,
                original_port: lease.original_port,
                tls_boundary_note: lease.tls_boundary_note,
                lease_id: Some(lease.id),
            }
        };

        // Resolve DB credential (never from SQLite; Keychain, ephemeral memory, or fresh cloud token)
        report(ConnectStageKind::Credential);
        let secret: Option<SecretString> = match profile.auth_method {
            AuthMethod::None => None,
            AuthMethod::Password => {
                if let Some(s) = ephemeral_secret {
                    Some(s.clone())
                } else {
                    self.secrets.get(&profile.secret_handle())?
                }
            }
            AuthMethod::AwsRdsIam | AuthMethod::GcpCloudSqlIam | AuthMethod::AzureEntra => {
                let acc = cloud_account.as_ref().ok_or_else(|| {
                    AppError::new(
                        ErrorCategory::AuthExpired,
                        "Cloud DB IAM/Entra auth requires selecting a linked Cloud Account",
                    )
                })?;
                Some(self.clouds.obtain_db_token(acc, profile).await?)
            }
        };

        let driver = self.drivers.get(profile.engine)?;
        report(ConnectStageKind::Database);
        let session = match driver.connect(profile, &endpoint, secret.as_ref()).await {
            Ok(s) => s,
            Err(e) => {
                // Reverse-order cleanup on DB connect failure
                if let Some(lid) = endpoint.lease_id {
                    let _ = self.transport.release(lid).await;
                }
                return Err(e);
            }
        };

        let active_conn = ActiveConnection {
            profile: profile.clone(),
            generation,
            state: ConnectionState::Connected,
            endpoint,
            readonly_enforcement: session.readonly_enforcement(),
            session,
        };

        self.active
            .write()
            .await
            .insert(profile.id, active_conn.clone());
        Ok(active_conn)
    }

    pub async fn get_active(&self, profile_id: Uuid) -> Option<ActiveConnection> {
        self.active.read().await.get(&profile_id).cloned()
    }

    pub async fn list_active(&self) -> Vec<ActiveConnection> {
        self.active.read().await.values().cloned().collect()
    }

    pub async fn disconnect(&self, profile_id: Uuid) -> AppResult<()> {
        let removed = self.active.write().await.remove(&profile_id);
        if let Some(conn) = removed {
            let _ = conn.session.close().await;
            if let Some(lid) = conn.endpoint.lease_id {
                let _ = self.transport.release(lid).await;
            }
        }
        Ok(())
    }

    pub async fn disconnect_all(&self) {
        let all: Vec<ActiveConnection> = {
            let mut guard = self.active.write().await;
            guard.drain().map(|(_, v)| v).collect()
        };
        for conn in all {
            let _ = conn.session.close().await;
            if let Some(lid) = conn.endpoint.lease_id {
                let _ = self.transport.release(lid).await;
            }
        }
    }
}

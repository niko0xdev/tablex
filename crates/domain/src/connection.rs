use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

use crate::error::{AppError, AppResult, ErrorCategory};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineKind {
    Postgres,
    Sqlite,
    Mysql,
    MariaDb,
}

impl EngineKind {
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Postgres => "PostgreSQL",
            Self::Sqlite => "SQLite",
            Self::Mysql => "MySQL",
            Self::MariaDb => "MariaDB",
        }
    }

    pub fn default_port(&self) -> Option<u16> {
        match self {
            Self::Postgres => Some(5432),
            Self::Sqlite => None,
            Self::Mysql | Self::MariaDb => Some(3306),
        }
    }

    pub fn is_file_based(&self) -> bool {
        matches!(self, Self::Sqlite)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Environment {
    Local,
    Dev,
    Staging,
    Production,
}

impl Environment {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Local => "LOCAL",
            Self::Dev => "DEV",
            Self::Staging => "STAGING",
            Self::Production => "PROD",
        }
    }

    pub fn is_production(&self) -> bool {
        matches!(self, Self::Production)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadOnlyEnforcement {
    /// Enforced by both engine/server session read-only mode (or SQLite RO flag + authorizer) and UI.
    EnforcedServerAndClient,
    /// UI and client-side write guards block mutations, but server role may allow side effects.
    AdvisoryClientOnly,
    /// Read/write permitted.
    ReadWrite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TlsMode {
    /// Verify certificate chain and original destination hostname (default).
    VerifyFull,
    /// Verify certificate chain against trusted roots / custom CA.
    VerifyCa,
    /// Require encrypted transport without hostname check (explicit user choice only).
    Require,
    /// Plaintext (explicit user choice only, e.g., local development).
    Disable,
    /// Local loopback leg to an official encrypting cloud proxy (e.g., Cloud SQL Auth Proxy).
    LoopbackProxy,
}

impl TlsMode {
    pub fn status_label(&self) -> &'static str {
        match self {
            Self::VerifyFull => "TLS Verified (Full)",
            Self::VerifyCa => "TLS Verified (CA)",
            Self::Require => "TLS Required (Unverified Host)",
            Self::Disable => "No TLS",
            Self::LoopbackProxy => "Loopback -> Encrypted Cloud Proxy",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TlsPolicy {
    pub mode: TlsMode,
    pub custom_ca_path: Option<PathBuf>,
    pub server_name_override: Option<String>,
}

impl Default for TlsPolicy {
    fn default() -> Self {
        Self {
            mode: TlsMode::VerifyFull,
            custom_ca_path: None,
            server_name_override: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMethod {
    None,
    Password,
    AwsRdsIam,
    GcpCloudSqlIam,
    AzureEntra,
}

impl AuthMethod {
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Password => "Username & Password",
            Self::AwsRdsIam => "AWS RDS IAM Auth",
            Self::GcpCloudSqlIam => "GCP Cloud SQL IAM Auth",
            Self::AzureEntra => "Azure Entra ID Token",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TransportHop {
    Direct,
    Ssh {
        host: String,
        port: u16,
        username: String,
        identity_file: Option<PathBuf>,
        use_agent: bool,
        passphrase_secret_ref: Option<String>,
        password_secret_ref: Option<String>,
    },
    Socks5 {
        proxy_host: String,
        proxy_port: u16,
        username: Option<String>,
        password_secret_ref: Option<String>,
        remote_dns: bool,
    },
    KubernetesPortForward {
        kubeconfig_path: Option<PathBuf>,
        context: Option<String>,
        namespace: String,
        /// e.g. `pod/my-pg-0` or `svc/postgres`
        target: String,
        remote_port: u16,
    },
    AwsSsm {
        cloud_account_id: Option<Uuid>,
        aws_profile: Option<String>,
        region: String,
        target_instance_id: String,
    },
    GcpCloudSqlProxy {
        cloud_account_id: Option<Uuid>,
        instance_connection_name: String,
        private_ip: bool,
        auto_iam_authn: bool,
    },
    GcpIapTunnel {
        cloud_account_id: Option<Uuid>,
        project: String,
        zone: String,
        instance_name: String,
        remote_port: u16,
    },
    AzureBastion {
        cloud_account_id: Option<Uuid>,
        subscription_id: Option<String>,
        resource_group: String,
        bastion_name: String,
        target_resource_id: String,
        remote_port: u16,
    },
}

impl TransportHop {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Direct => "Direct",
            Self::Ssh { .. } => "SSH Tunnel",
            Self::Socks5 { .. } => "SOCKS5 Proxy",
            Self::KubernetesPortForward { .. } => "Kubernetes Port-Forward",
            Self::AwsSsm { .. } => "AWS SSM Port Forward",
            Self::GcpCloudSqlProxy { .. } => "GCP Cloud SQL Auth Proxy",
            Self::GcpIapTunnel { .. } => "GCP IAP Tunnel",
            Self::AzureBastion { .. } => "Azure Bastion Tunnel",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransportPlan {
    pub id: Uuid,
    pub hops: Vec<TransportHop>,
    /// Original database hostname preserved for TLS SNI and IAM signing.
    pub original_host: String,
    pub original_port: u16,
    pub timeout_secs: u64,
}

impl TransportPlan {
    pub fn direct(host: impl Into<String>, port: u16) -> Self {
        Self {
            id: Uuid::new_v4(),
            hops: vec![TransportHop::Direct],
            original_host: host.into(),
            original_port: port,
            timeout_secs: 15,
        }
    }

    pub fn summary(&self) -> String {
        if self.hops.is_empty() {
            return "Direct".to_string();
        }
        self.hops
            .iter()
            .map(TransportHop::label)
            .collect::<Vec<_>>()
            .join(" → ")
    }

    pub fn validate(&self) -> AppResult<()> {
        if self.hops.is_empty() {
            return Err(AppError::new(
                ErrorCategory::Unsupported,
                "Transport plan must contain at least one hop",
            ));
        }
        if self.hops.len() > 2 {
            return Err(AppError::unsupported(
                "Chaining more than 2 transport hops is not supported in V1",
            ));
        }
        if self.hops.len() == 2 {
            let valid_chain = matches!(
                (&self.hops[0], &self.hops[1]),
                (TransportHop::GcpIapTunnel { .. }, TransportHop::Ssh { .. })
                    | (TransportHop::AzureBastion { .. }, TransportHop::Ssh { .. })
            );
            if !valid_chain {
                return Err(AppError::unsupported(
                    "Only GCP IAP → SSH and Azure Bastion → SSH chains are supported in V1",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionProfile {
    pub id: Uuid,
    pub name: String,
    pub engine: EngineKind,
    pub host: String,
    pub port: u16,
    pub sqlite_path: Option<PathBuf>,
    pub database: String,
    pub username: String,
    pub environment: Environment,
    pub folder: Option<String>,
    pub favourite: bool,
    pub transport: TransportPlan,
    pub auth_method: AuthMethod,
    /// Opaque handle stored in Keychain; never plaintext secret.
    pub auth_secret_ref: Option<String>,
    pub remember_secret: bool,
    pub cloud_account_id: Option<Uuid>,
    pub aws_region: Option<String>,
    pub tls_policy: TlsPolicy,
    pub readonly: bool,
    /// Whether SQL text is persisted to local query history (false by default for Production).
    pub history_save_sql: bool,
    pub connect_timeout_secs: u64,
    pub query_timeout_secs: u64,
    pub row_limit: usize,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub last_connected_at: Option<DateTime<Utc>>,
}

impl ConnectionProfile {
    pub fn new_sqlite(name: impl Into<String>, path: PathBuf) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            engine: EngineKind::Sqlite,
            host: "localhost".to_string(),
            port: 0,
            sqlite_path: Some(path),
            database: "main".to_string(),
            username: String::new(),
            environment: Environment::Local,
            folder: Some("Local".to_string()),
            favourite: false,
            transport: TransportPlan::direct("localhost", 0),
            auth_method: AuthMethod::None,
            auth_secret_ref: None,
            remember_secret: false,
            cloud_account_id: None,
            aws_region: None,
            tls_policy: TlsPolicy {
                mode: TlsMode::Disable,
                custom_ca_path: None,
                server_name_override: None,
            },
            readonly: false,
            history_save_sql: true,
            connect_timeout_secs: 10,
            query_timeout_secs: 60,
            row_limit: 100,
            created_at: now,
            updated_at: now,
            last_connected_at: None,
        }
    }

    pub fn new_network(
        name: impl Into<String>,
        engine: EngineKind,
        host: impl Into<String>,
        port: u16,
        database: impl Into<String>,
        username: impl Into<String>,
        environment: Environment,
    ) -> Self {
        let now = Utc::now();
        let host_str = host.into();
        let is_prod = environment.is_production();
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            engine,
            host: host_str.clone(),
            port,
            sqlite_path: None,
            database: database.into(),
            username: username.into(),
            environment,
            folder: None,
            favourite: false,
            transport: TransportPlan::direct(host_str, port),
            auth_method: AuthMethod::Password,
            auth_secret_ref: None,
            remember_secret: false,
            cloud_account_id: None,
            aws_region: None,
            tls_policy: TlsPolicy::default(),
            readonly: is_prod,
            history_save_sql: !is_prod,
            connect_timeout_secs: 15,
            query_timeout_secs: 60,
            row_limit: 100,
            created_at: now,
            updated_at: now,
            last_connected_at: None,
        }
    }

    pub fn validate(&self) -> AppResult<()> {
        if self.name.trim().is_empty() {
            return Err(AppError::new(
                ErrorCategory::Unsupported,
                "Connection profile name cannot be empty",
            ));
        }
        if self.engine.is_file_based() {
            if self
                .sqlite_path
                .as_ref()
                .is_none_or(|p| p.as_os_str().is_empty())
            {
                return Err(AppError::new(
                    ErrorCategory::Unsupported,
                    "SQLite connection requires a database file path",
                ));
            }
        } else {
            if self.host.trim().is_empty() {
                return Err(AppError::new(
                    ErrorCategory::Unsupported,
                    "Network database connection requires a host",
                ));
            }
            if self.port == 0 {
                return Err(AppError::new(
                    ErrorCategory::Unsupported,
                    "Network database connection requires a non-zero port",
                ));
            }
            self.transport.validate()?;
        }
        Ok(())
    }

    pub fn secret_handle(&self) -> String {
        self.auth_secret_ref
            .clone()
            .unwrap_or_else(|| format!("profile:{}:db_auth", self.id))
    }

    pub fn cloned_with_name(&self, new_name: impl Into<String>) -> Self {
        let mut copy = self.clone();
        let now = Utc::now();
        copy.id = Uuid::new_v4();
        copy.name = new_name.into();
        copy.auth_secret_ref = None;
        copy.remember_secret = false;
        copy.created_at = now;
        copy.updated_at = now;
        copy.last_connected_at = None;
        copy
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionState {
    Disconnected,
    Validating,
    Authenticating,
    StartingTransport,
    ConnectingDb,
    Connected,
    Degraded,
    Reconnecting,
    Closing,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransactionState {
    Idle,
    Active,
    Failed,
    Committing,
    Committed,
    RolledBack,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TunnelLease {
    pub id: Uuid,
    pub plan_fingerprint: String,
    pub principal: String,
    pub bound_host: String,
    pub bound_port: u16,
    /// Preserved original destination hostname for strict TLS SNI and IAM signing.
    pub original_host: String,
    pub original_port: u16,
    pub generation: u64,
    pub refcount: usize,
    pub tls_boundary_note: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedEndpoint {
    pub dial_host: String,
    pub dial_port: u16,
    pub original_host: String,
    pub original_port: u16,
    pub tls_boundary_note: Option<String>,
    pub lease_id: Option<Uuid>,
}

/// One step the connection orchestrator actually performs while connecting a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConnectStageKind {
    /// Asking the linked cloud account's CLI who is signed in.
    CloudSignIn,
    /// Starting the tunnels or proxies on the route (skipped for a direct route).
    Route,
    /// Reading the saved password or requesting a cloud database token.
    Credential,
    /// Opening the database session (TCP, TLS, and authentication, or the SQLite file).
    Database,
}

/// A stage with a short, present-tense label such as `Opening SSH tunnel`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectStage {
    pub kind: ConnectStageKind,
    pub label: String,
}

/// Progress reported while connecting: stage `index` (1-based) of `total`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectProgress {
    pub index: usize,
    pub total: usize,
    pub label: String,
}

fn hop_phrase(hop: &TransportHop) -> Option<&'static str> {
    match hop {
        TransportHop::Direct => None,
        TransportHop::Ssh { .. } => Some("SSH tunnel"),
        TransportHop::Socks5 { .. } => Some("SOCKS5 proxy route"),
        TransportHop::KubernetesPortForward { .. } => Some("Kubernetes port-forward"),
        TransportHop::AwsSsm { .. } => Some("AWS SSM port forward"),
        TransportHop::GcpCloudSqlProxy { .. } => Some("Cloud SQL Auth Proxy"),
        TransportHop::GcpIapTunnel { .. } => Some("GCP IAP tunnel"),
        TransportHop::AzureBastion { .. } => Some("Azure Bastion tunnel"),
    }
}

/// The stages connecting `profile` goes through, in order. Derived from the profile only, so
/// the count shown while connecting is the real number of steps, never an estimate.
/// `uses_cloud_identity` is true when a linked cloud account will be resolved first.
pub fn connect_stages(profile: &ConnectionProfile, uses_cloud_identity: bool) -> Vec<ConnectStage> {
    let mut stages = Vec::new();
    if uses_cloud_identity {
        stages.push(ConnectStage {
            kind: ConnectStageKind::CloudSignIn,
            label: "Checking cloud sign-in".to_string(),
        });
    }
    if !profile.engine.is_file_based() {
        let hops: Vec<&str> = profile
            .transport
            .hops
            .iter()
            .filter_map(hop_phrase)
            .collect();
        if !hops.is_empty() {
            stages.push(ConnectStage {
                kind: ConnectStageKind::Route,
                label: format!("Opening {}", hops.join(" and ")),
            });
        }
    }
    let credential = match profile.auth_method {
        AuthMethod::None => None,
        AuthMethod::Password => Some("Reading the saved password"),
        AuthMethod::AwsRdsIam | AuthMethod::GcpCloudSqlIam | AuthMethod::AzureEntra => {
            Some("Requesting a database sign-in token")
        }
    };
    if let Some(label) = credential {
        stages.push(ConnectStage {
            kind: ConnectStageKind::Credential,
            label: label.to_string(),
        });
    }
    let database = if profile.engine.is_file_based() {
        "Opening the SQLite file".to_string()
    } else if matches!(
        profile.tls_policy.mode,
        TlsMode::VerifyFull | TlsMode::VerifyCa | TlsMode::Require
    ) {
        format!(
            "Connecting to {} and checking TLS",
            profile.engine.display_name()
        )
    } else {
        format!("Connecting to {}", profile.engine.display_name())
    };
    stages.push(ConnectStage {
        kind: ConnectStageKind::Database,
        label: database,
    });
    stages
}

#[cfg(test)]
mod connect_stage_tests {
    use super::*;

    fn network(env: Environment) -> ConnectionProfile {
        ConnectionProfile::new_network(
            "orders-db",
            EngineKind::Postgres,
            "db.example.com",
            5432,
            "orders",
            "app",
            env,
        )
    }

    #[test]
    fn ssh_password_profile_has_three_real_stages() {
        let mut p = network(Environment::Staging);
        p.transport.hops = vec![TransportHop::Ssh {
            host: "bastion".into(),
            port: 22,
            username: "ubuntu".into(),
            identity_file: None,
            use_agent: true,
            passphrase_secret_ref: None,
            password_secret_ref: None,
        }];
        let stages = connect_stages(&p, false);
        let labels: Vec<&str> = stages.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Opening SSH tunnel",
                "Reading the saved password",
                "Connecting to PostgreSQL and checking TLS"
            ]
        );
        assert_eq!(connect_stages(&p, true).len(), 4);
        assert_eq!(
            connect_stages(&p, true)[0].kind,
            ConnectStageKind::CloudSignIn
        );
    }

    #[test]
    fn direct_and_file_profiles_skip_the_route_stage() {
        let p = network(Environment::Dev);
        assert!(
            connect_stages(&p, false)
                .iter()
                .all(|s| s.kind != ConnectStageKind::Route)
        );
        let mut sqlite = ConnectionProfile::new_sqlite("local", "/tmp/a.sqlite3".into());
        sqlite.auth_method = AuthMethod::None;
        let stages = connect_stages(&sqlite, false);
        assert_eq!(stages.len(), 1);
        assert_eq!(stages[0].label, "Opening the SQLite file");
    }

    #[test]
    fn two_hop_routes_name_both_hops() {
        let mut p = network(Environment::Production);
        p.auth_method = AuthMethod::GcpCloudSqlIam;
        p.transport.hops = vec![
            TransportHop::GcpIapTunnel {
                cloud_account_id: None,
                project: "acme".into(),
                zone: "europe-west2-a".into(),
                instance_name: "vm".into(),
                remote_port: 22,
            },
            TransportHop::Ssh {
                host: "127.0.0.1".into(),
                port: 22,
                username: "ubuntu".into(),
                identity_file: None,
                use_agent: true,
                passphrase_secret_ref: None,
                password_secret_ref: None,
            },
        ];
        let stages = connect_stages(&p, false);
        assert_eq!(stages[0].label, "Opening GCP IAP tunnel and SSH tunnel");
        assert_eq!(stages[1].label, "Requesting a database sign-in token");
    }
}

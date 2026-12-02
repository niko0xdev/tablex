//! Google Cloud provider: gcloud/ADC identity (explicitly distinguished), Cloud SQL & IAP VM discovery.

use async_trait::async_trait;
use ds_domain::{
    AppError, AppResult, CloudAccount, CloudDiscoveryProvider, CloudIdentityInfo, CloudProvider,
    ConnectionProfile, DiscoveredResource, DiscoveredResourceKind, DiscoveryPage, ErrorCategory,
    IdentityProvider, SecretString,
};
use ds_transport::DefaultToolchainSupervisor;
use serde_json::Value;
use std::sync::Arc;

use crate::run_cli_json;

pub struct GcpProvider {
    toolchain: Arc<DefaultToolchainSupervisor>,
}

impl GcpProvider {
    pub fn new(toolchain: Arc<DefaultToolchainSupervisor>) -> Self {
        Self { toolchain }
    }

    fn gcloud_bin(&self) -> AppResult<std::path::PathBuf> {
        self.toolchain.resolve_binary("gcloud").ok_or_else(|| {
            AppError::new(
                ErrorCategory::HelperMissing,
                "Google Cloud CLI (`gcloud`) not found",
            )
            .with_remediation("Install official Google Cloud CLI from cloud.google.com/sdk.")
        })
    }

    fn has_adc() -> bool {
        if let Ok(path) = std::env::var("GOOGLE_APPLICATION_CREDENTIALS")
            && std::path::Path::new(&path).is_file()
        {
            return true;
        }
        if let Ok(home) = std::env::var("HOME") {
            let adc = std::path::PathBuf::from(home)
                .join(".config/gcloud/application_default_credentials.json");
            return adc.is_file();
        }
        false
    }
}

#[async_trait]
impl IdentityProvider for GcpProvider {
    async fn resolve_existing(&self, account: &CloudAccount) -> AppResult<CloudIdentityInfo> {
        let bin = self.gcloud_bin()?;
        let args = vec![
            "auth".to_string(),
            "list".to_string(),
            "--filter=status:ACTIVE".to_string(),
            "--format=json".to_string(),
        ];
        let stdout = run_cli_json(&bin, &args, 15).await?;
        let arr: Value = serde_json::from_str(&stdout).map_err(|e| {
            AppError::new(
                ErrorCategory::HelperFailed,
                format!("Invalid gcloud auth output: {e}"),
            )
        })?;
        let active_email = arr
            .as_array()
            .and_then(|list| list.first())
            .and_then(|item| item["account"].as_str())
            .map(ToString::to_string)
            .ok_or_else(|| {
                AppError::new(
                    ErrorCategory::AuthExpired,
                    "No active Google Cloud account found in gcloud CLI",
                )
                .with_remediation("Sign in via Cloud Accounts → Sign in with Google Cloud.")
            })?;

        let auth_source = if Self::has_adc() {
            "gcloud CLI + Application Default Credentials (ADC)".to_string()
        } else {
            "gcloud CLI only (ADC not configured — Cloud SQL Auth Proxy may require `gcloud auth application-default login`)".to_string()
        };

        Ok(CloudIdentityInfo {
            provider: CloudProvider::Gcp,
            principal: active_email,
            account_or_project: account.scope_id.clone(),
            expires_at: None,
            auth_source,
        })
    }

    async fn interactive_login(&self, account: &CloudAccount) -> AppResult<CloudIdentityInfo> {
        let bin = self.gcloud_bin()?;
        let _ = run_cli_json(&bin, &["auth".to_string(), "login".to_string()], 180).await?;
        self.resolve_existing(account).await
    }

    async fn db_auth_token(
        &self,
        account: &CloudAccount,
        _profile: &ConnectionProfile,
    ) -> AppResult<SecretString> {
        let bin = self.gcloud_bin()?;
        let mut args = vec!["auth".to_string(), "print-access-token".to_string()];
        if !account.profile_selector.trim().is_empty() {
            args.push(format!("--account={}", account.profile_selector));
        }
        let token = run_cli_json(&bin, &args, 15).await?;
        if token.is_empty() {
            return Err(AppError::new(
                ErrorCategory::AuthExpired,
                "Google Cloud access token generation returned empty output",
            ));
        }
        Ok(SecretString::new(token))
    }
}

#[async_trait]
impl CloudDiscoveryProvider for GcpProvider {
    async fn discover_databases(
        &self,
        account: &CloudAccount,
        _cursor: Option<&str>,
    ) -> AppResult<DiscoveryPage> {
        let bin = self.gcloud_bin()?;
        let project = account
            .scope_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                AppError::new(
                    ErrorCategory::Unsupported,
                    "GCP project ID is required to discover Cloud SQL instances",
                )
            })?;
        let args = vec![
            "sql".to_string(),
            "instances".to_string(),
            "list".to_string(),
            format!("--project={project}"),
            "--format=json".to_string(),
        ];
        match run_cli_json(&bin, &args, 25).await {
            Ok(stdout) => {
                let val: Value = serde_json::from_str(&stdout).map_err(|e| {
                    AppError::new(
                        ErrorCategory::HelperFailed,
                        format!("Invalid Cloud SQL discovery response: {e}"),
                    )
                })?;
                let mut items = Vec::new();
                if let Some(arr) = val.as_array() {
                    for inst in arr {
                        let version = inst["databaseVersion"].as_str().unwrap_or("");
                        if !version.starts_with("POSTGRES") && !version.starts_with("MYSQL") {
                            continue;
                        }
                        let conn_name = inst["connectionName"].as_str().unwrap_or("").to_string();
                        let name = inst["name"].as_str().unwrap_or(&conn_name).to_string();
                        let mut has_public = false;
                        let mut first_ip = None;
                        if let Some(ips) = inst["ipAddresses"].as_array() {
                            for ip in ips {
                                if ip["type"].as_str() == Some("PRIMARY") {
                                    has_public = true;
                                }
                                if first_ip.is_none() {
                                    first_ip = ip["ipAddress"].as_str().map(ToString::to_string);
                                }
                            }
                        }
                        let port = if version.starts_with("POSTGRES") {
                            Some(5432)
                        } else {
                            Some(3306)
                        };
                        items.push(DiscoveredResource {
                            provider: CloudProvider::Gcp,
                            resource_id: conn_name,
                            display_name: name,
                            resource_kind: DiscoveredResourceKind::DatabaseInstance,
                            engine_hint: Some(version.to_string()),
                            host: first_ip,
                            port,
                            region_or_zone: inst["region"].as_str().map(ToString::to_string),
                            private_only: !has_public,
                            notes: if !has_public {
                                Some("Private-only Cloud SQL instance: requires existing VPC/VPN route or VM relay + IAP.".to_string())
                            } else {
                                Some("Connect via Cloud SQL Auth Proxy v2.".to_string())
                            },
                        });
                    }
                }
                Ok(DiscoveryPage {
                    items,
                    next_cursor: None,
                    permission_warning: None,
                })
            }
            Err(e) if e.category == ErrorCategory::PermissionDenied => Ok(DiscoveryPage {
                items: Vec::new(),
                next_cursor: None,
                permission_warning: Some(
                    "Missing cloudsql.instances.list permission. Enter the instance connection name (project:region:instance) manually.".to_string(),
                ),
            }),
            Err(e) => Err(e),
        }
    }

    async fn discover_jump_targets(
        &self,
        account: &CloudAccount,
        _cursor: Option<&str>,
    ) -> AppResult<DiscoveryPage> {
        let bin = self.gcloud_bin()?;
        let project = account
            .scope_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                AppError::new(
                    ErrorCategory::Unsupported,
                    "GCP project ID is required to discover Compute Engine VMs for IAP",
                )
            })?;
        let args = vec![
            "compute".to_string(),
            "instances".to_string(),
            "list".to_string(),
            format!("--project={project}"),
            "--format=json".to_string(),
        ];
        match run_cli_json(&bin, &args, 25).await {
            Ok(stdout) => {
                let val: Value = serde_json::from_str(&stdout).map_err(|e| {
                    AppError::new(
                        ErrorCategory::HelperFailed,
                        format!("Invalid GCE VM discovery response: {e}"),
                    )
                })?;
                let mut items = Vec::new();
                if let Some(arr) = val.as_array() {
                    for vm in arr {
                        let name = vm["name"].as_str().unwrap_or("").to_string();
                        let zone_url = vm["zone"].as_str().unwrap_or("");
                        let zone = zone_url.rsplit('/').next().unwrap_or(zone_url).to_string();
                        items.push(DiscoveredResource {
                            provider: CloudProvider::Gcp,
                            resource_id: name.clone(),
                            display_name: format!("{name} ({zone})"),
                            resource_kind: DiscoveredResourceKind::BastionOrJumpHost,
                            engine_hint: None,
                            host: None,
                            port: Some(22),
                            region_or_zone: Some(zone),
                            private_only: true,
                            notes: Some("Use with GCP IAP Tunnel + SSH forwarding.".to_string()),
                        });
                    }
                }
                Ok(DiscoveryPage {
                    items,
                    next_cursor: None,
                    permission_warning: None,
                })
            }
            Err(e) if e.category == ErrorCategory::PermissionDenied => Ok(DiscoveryPage {
                items: Vec::new(),
                next_cursor: None,
                permission_warning: Some(
                    "Missing compute.instances.list permission. Enter VM name and zone manually."
                        .to_string(),
                ),
            }),
            Err(e) => Err(e),
        }
    }
}

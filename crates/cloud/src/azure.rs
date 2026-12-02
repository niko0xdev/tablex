//! Microsoft Azure provider: Entra ID login, PostgreSQL/MySQL Flexible Server discovery,
//! Bastion/VM discovery, and DB-audience Entra token acquisition (`ossrdbms-aad`).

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

/// Official Azure Entra resource audience for Azure Database for PostgreSQL & MySQL.
/// Never substitute generic ARM management tokens for database authentication.
pub const AZURE_OSSRDBMS_RESOURCE: &str = "https://ossrdbms-aad.database.windows.net";

pub struct AzureProvider {
    toolchain: Arc<DefaultToolchainSupervisor>,
}

impl AzureProvider {
    pub fn new(toolchain: Arc<DefaultToolchainSupervisor>) -> Self {
        Self { toolchain }
    }

    fn az_bin(&self) -> AppResult<std::path::PathBuf> {
        self.toolchain.resolve_binary("az").ok_or_else(|| {
            AppError::new(ErrorCategory::HelperMissing, "Azure CLI (`az`) not found")
                .with_remediation("Install official Azure CLI via `brew install azure-cli`.")
        })
    }
}

#[async_trait]
impl IdentityProvider for AzureProvider {
    async fn resolve_existing(&self, account: &CloudAccount) -> AppResult<CloudIdentityInfo> {
        let bin = self.az_bin()?;
        let mut args = vec![
            "account".to_string(),
            "show".to_string(),
            "--output".to_string(),
            "json".to_string(),
        ];
        if let Some(sub) = account.secondary_scope.as_deref().filter(|s| !s.is_empty()) {
            args.push("--subscription".to_string());
            args.push(sub.to_string());
        }
        let stdout = run_cli_json(&bin, &args, 15).await?;
        let val: Value = serde_json::from_str(&stdout).map_err(|e| {
            AppError::new(
                ErrorCategory::HelperFailed,
                format!("Invalid Azure account output: {e}"),
            )
        })?;
        Ok(CloudIdentityInfo {
            provider: CloudProvider::Azure,
            principal: val["user"]["name"]
                .as_str()
                .unwrap_or("unknown")
                .to_string(),
            account_or_project: val["tenantId"].as_str().map(ToString::to_string),
            expires_at: None,
            auth_source: format!(
                "Azure CLI subscription '{}'",
                val["name"].as_str().unwrap_or("default")
            ),
        })
    }

    async fn interactive_login(&self, account: &CloudAccount) -> AppResult<CloudIdentityInfo> {
        let bin = self.az_bin()?;
        let mut args = vec!["login".to_string()];
        if let Some(tenant) = account.scope_id.as_deref().filter(|s| !s.is_empty()) {
            args.push("--tenant".to_string());
            args.push(tenant.to_string());
        }
        let _ = run_cli_json(&bin, &args, 180).await?;
        self.resolve_existing(account).await
    }

    async fn db_auth_token(
        &self,
        account: &CloudAccount,
        _profile: &ConnectionProfile,
    ) -> AppResult<SecretString> {
        let bin = self.az_bin()?;
        let mut args = vec![
            "account".to_string(),
            "get-access-token".to_string(),
            "--resource".to_string(),
            AZURE_OSSRDBMS_RESOURCE.to_string(),
            "--query".to_string(),
            "accessToken".to_string(),
            "-o".to_string(),
            "tsv".to_string(),
        ];
        if let Some(sub) = account.secondary_scope.as_deref().filter(|s| !s.is_empty()) {
            args.push("--subscription".to_string());
            args.push(sub.to_string());
        }
        let token = run_cli_json(&bin, &args, 15).await?;
        if token.is_empty() {
            return Err(AppError::new(
                ErrorCategory::AuthExpired,
                "Azure Entra DB token acquisition returned empty token",
            ));
        }
        Ok(SecretString::new(token))
    }
}

#[async_trait]
impl CloudDiscoveryProvider for AzureProvider {
    async fn discover_databases(
        &self,
        account: &CloudAccount,
        _cursor: Option<&str>,
    ) -> AppResult<DiscoveryPage> {
        let bin = self.az_bin()?;
        let mut items = Vec::new();
        let mut warnings = Vec::new();
        let mut last_err = None;

        for (service, engine_label, default_port) in [
            ("postgres", "Azure PostgreSQL Flexible Server", 5432u16),
            ("mysql", "Azure MySQL Flexible Server", 3306u16),
        ] {
            let mut args = vec![
                service.to_string(),
                "flexible-server".to_string(),
                "list".to_string(),
                "--output".to_string(),
                "json".to_string(),
            ];
            if let Some(sub) = account.secondary_scope.as_deref().filter(|s| !s.is_empty()) {
                args.push("--subscription".to_string());
                args.push(sub.to_string());
            }
            match run_cli_json(&bin, &args, 25).await {
                Ok(stdout) => {
                    let val: Value = serde_json::from_str(&stdout).map_err(|e| {
                        AppError::new(
                            ErrorCategory::HelperFailed,
                            format!("Invalid {engine_label} discovery response: {e}"),
                        )
                    })?;
                    if let Some(arr) = val.as_array() {
                        for srv in arr {
                            let fqdn = srv["fullyQualifiedDomainName"]
                                .as_str()
                                .map(ToString::to_string);
                            let name = srv["name"].as_str().unwrap_or("").to_string();
                            let pub_access = srv["network"]["publicNetworkAccess"]
                                .as_str()
                                .unwrap_or("Disabled");
                            let private_only = !pub_access.eq_ignore_ascii_case("Enabled");
                            items.push(DiscoveredResource {
                                provider: CloudProvider::Azure,
                                resource_id: srv["id"].as_str().unwrap_or(&name).to_string(),
                                display_name: name,
                                resource_kind: DiscoveredResourceKind::DatabaseInstance,
                                engine_hint: Some(engine_label.to_string()),
                                host: fqdn,
                                port: Some(default_port),
                                region_or_zone: srv["location"].as_str().map(ToString::to_string),
                                private_only,
                                notes: if private_only {
                                    Some("Private VNet/endpoint: connect via Azure Bastion + VM SSH relay or routed VPN.".to_string())
                                } else {
                                    None
                                },
                            });
                        }
                    }
                }
                Err(e) if e.category == ErrorCategory::AuthExpired => return Err(e),
                Err(e) if e.category == ErrorCategory::PermissionDenied => {
                    warnings.push(format!("Missing list permission for {engine_label}."));
                }
                Err(e) => {
                    last_err = Some(e);
                }
            }
        }

        if items.is_empty()
            && warnings.is_empty()
            && let Some(err) = last_err
        {
            return Err(err);
        }

        Ok(DiscoveryPage {
            items,
            next_cursor: None,
            permission_warning: if warnings.is_empty() {
                None
            } else {
                Some(warnings.join(" "))
            },
        })
    }

    async fn discover_jump_targets(
        &self,
        account: &CloudAccount,
        _cursor: Option<&str>,
    ) -> AppResult<DiscoveryPage> {
        let bin = self.az_bin()?;
        let mut args = vec![
            "network".to_string(),
            "bastion".to_string(),
            "list".to_string(),
            "--output".to_string(),
            "json".to_string(),
        ];
        if let Some(sub) = account.secondary_scope.as_deref().filter(|s| !s.is_empty()) {
            args.push("--subscription".to_string());
            args.push(sub.to_string());
        }
        match run_cli_json(&bin, &args, 25).await {
            Ok(stdout) => {
                let val: Value = serde_json::from_str(&stdout).map_err(|e| {
                    AppError::new(
                        ErrorCategory::HelperFailed,
                        format!("Invalid Azure Bastion discovery response: {e}"),
                    )
                })?;
                let mut items = Vec::new();
                if let Some(arr) = val.as_array() {
                    for b in arr {
                        let name = b["name"].as_str().unwrap_or("").to_string();
                        let native = b["enableTunneling"].as_bool().unwrap_or(false);
                        items.push(DiscoveredResource {
                            provider: CloudProvider::Azure,
                            resource_id: b["id"].as_str().unwrap_or(&name).to_string(),
                            display_name: format!("{name} (SKU: {})", b["sku"]["name"].as_str().unwrap_or("?")),
                            resource_kind: DiscoveredResourceKind::BastionOrJumpHost,
                            engine_hint: None,
                            host: None,
                            port: None,
                            region_or_zone: b["location"].as_str().map(ToString::to_string),
                            private_only: true,
                            notes: Some(if native {
                                "Native client tunneling enabled.".to_string()
                            } else {
                                "Warning: native client tunneling appears disabled on this Bastion host.".to_string()
                            }),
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
                    "Missing permission to list Azure Bastion hosts. Enter Bastion name and VM resource ID manually.".to_string(),
                ),
            }),
            Err(e) => Err(e),
        }
    }
}

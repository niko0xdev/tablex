//! AWS provider: SSO/profile STS identity, regional RDS/Aurora/SSM discovery, and RDS IAM DB token signing.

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

pub struct AwsProvider {
    toolchain: Arc<DefaultToolchainSupervisor>,
}

impl AwsProvider {
    pub fn new(toolchain: Arc<DefaultToolchainSupervisor>) -> Self {
        Self { toolchain }
    }

    fn aws_bin(&self) -> AppResult<std::path::PathBuf> {
        self.toolchain.resolve_binary("aws").ok_or_else(|| {
            AppError::new(ErrorCategory::HelperMissing, "AWS CLI v2 (`aws`) not found")
                .with_remediation(
                    "Install official AWS CLI v2 from aws.amazon.com/cli or `brew install awscli`.",
                )
        })
    }

    fn base_args(account: &CloudAccount) -> Vec<String> {
        let mut args = Vec::new();
        if !account.profile_selector.trim().is_empty() && account.profile_selector != "default" {
            args.push("--profile".to_string());
            args.push(account.profile_selector.clone());
        }
        if let Some(region) = account.secondary_scope.as_deref().filter(|s| !s.is_empty()) {
            args.push("--region".to_string());
            args.push(region.to_string());
        }
        args
    }
}

#[async_trait]
impl IdentityProvider for AwsProvider {
    async fn resolve_existing(&self, account: &CloudAccount) -> AppResult<CloudIdentityInfo> {
        let bin = self.aws_bin()?;
        let mut args = vec![
            "sts".to_string(),
            "get-caller-identity".to_string(),
            "--output".to_string(),
            "json".to_string(),
        ];
        args.extend(Self::base_args(account));
        let stdout = run_cli_json(&bin, &args, 15).await.map_err(|err| {
            if err.category == ErrorCategory::AuthExpired && err.remediation.is_none() {
                let hints_aws_login = err
                    .detail
                    .as_deref()
                    .is_some_and(|d| d.to_ascii_lowercase().contains("aws login"));
                let rem = if hints_aws_login {
                    "Run `aws login` in Terminal for this profile, or sign in via Cloud Accounts."
                } else {
                    "Sign in via `aws sso login` or refresh your AWS profile credentials."
                };
                err.with_remediation(rem)
            } else {
                err
            }
        })?;
        let val: Value = serde_json::from_str(&stdout).map_err(|e| {
            AppError::new(
                ErrorCategory::HelperFailed,
                format!("Invalid STS response: {e}"),
            )
        })?;
        Ok(CloudIdentityInfo {
            provider: CloudProvider::Aws,
            principal: val["Arn"].as_str().unwrap_or("unknown").to_string(),
            account_or_project: val["Account"].as_str().map(ToString::to_string),
            expires_at: None,
            auth_source: format!("AWS profile '{}'", account.profile_selector),
        })
    }

    async fn interactive_login(&self, account: &CloudAccount) -> AppResult<CloudIdentityInfo> {
        let bin = self.aws_bin()?;
        let mut args = vec!["sso".to_string(), "login".to_string()];
        if !account.profile_selector.trim().is_empty() {
            args.push("--profile".to_string());
            args.push(account.profile_selector.clone());
        }
        let _ = run_cli_json(&bin, &args, 180).await?;
        self.resolve_existing(account).await
    }

    async fn db_auth_token(
        &self,
        account: &CloudAccount,
        profile: &ConnectionProfile,
    ) -> AppResult<SecretString> {
        let bin = self.aws_bin()?;
        let region = profile
            .aws_region
            .as_deref()
            .or(account.secondary_scope.as_deref())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                AppError::new(
                    ErrorCategory::Unsupported,
                    "AWS region is required to generate an RDS IAM auth token",
                )
            })?;

        // Always sign against the original RDS hostname and port, NEVER local loopback!
        let mut args = vec![
            "rds".to_string(),
            "generate-db-auth-token".to_string(),
            "--hostname".to_string(),
            profile.transport.original_host.clone(),
            "--port".to_string(),
            profile.transport.original_port.to_string(),
            "--region".to_string(),
            region.to_string(),
            "--username".to_string(),
            profile.username.clone(),
        ];
        if !account.profile_selector.trim().is_empty() && account.profile_selector != "default" {
            args.push("--profile".to_string());
            args.push(account.profile_selector.clone());
        }
        let token = run_cli_json(&bin, &args, 15).await?;
        if token.is_empty() {
            return Err(AppError::new(
                ErrorCategory::AuthExpired,
                "AWS RDS IAM auth token generation returned empty output",
            ));
        }
        Ok(SecretString::new(token))
    }
}

#[async_trait]
impl CloudDiscoveryProvider for AwsProvider {
    async fn discover_databases(
        &self,
        account: &CloudAccount,
        _cursor: Option<&str>,
    ) -> AppResult<DiscoveryPage> {
        let bin = self.aws_bin()?;
        let region = account
            .secondary_scope
            .clone()
            .unwrap_or_else(|| "us-east-1".to_string());
        let mut args = vec![
            "rds".to_string(),
            "describe-db-instances".to_string(),
            "--output".to_string(),
            "json".to_string(),
        ];
        args.extend(Self::base_args(account));

        match run_cli_json(&bin, &args, 20).await {
            Ok(stdout) => {
                let val: Value = serde_json::from_str(&stdout).map_err(|e| {
                    AppError::new(
                        ErrorCategory::HelperFailed,
                        format!("Invalid AWS RDS discovery response: {e}"),
                    )
                })?;
                let mut items = Vec::new();
                if let Some(arr) = val["DBInstances"].as_array() {
                    for db in arr {
                        let engine = db["Engine"].as_str().unwrap_or("");
                        if !engine.contains("postgres") && !engine.contains("mysql") && !engine.contains("mariadb") && !engine.contains("aurora") {
                            continue;
                        }
                        let id = db["DBInstanceIdentifier"].as_str().unwrap_or("").to_string();
                        let host = db["Endpoint"]["Address"].as_str().map(ToString::to_string);
                        let port = db["Endpoint"]["Port"].as_u64().map(|p| p as u16);
                        let public = db["PubliclyAccessible"].as_bool().unwrap_or(false);
                        items.push(DiscoveredResource {
                            provider: CloudProvider::Aws,
                            resource_id: id.clone(),
                            display_name: id,
                            resource_kind: DiscoveredResourceKind::DatabaseInstance,
                            engine_hint: Some(engine.to_string()),
                            host,
                            port,
                            region_or_zone: Some(region.clone()),
                            private_only: !public,
                            notes: if !public {
                                Some("Private RDS endpoint — connect via SSM managed node or routed VPN.".to_string())
                            } else {
                                None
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
                    "Missing rds:DescribeDBInstances permission. You can still enter the RDS endpoint manually.".to_string(),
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
        let bin = self.aws_bin()?;
        let region = account
            .secondary_scope
            .clone()
            .unwrap_or_else(|| "us-east-1".to_string());
        let mut args = vec![
            "ssm".to_string(),
            "describe-instance-information".to_string(),
            "--output".to_string(),
            "json".to_string(),
        ];
        args.extend(Self::base_args(account));

        match run_cli_json(&bin, &args, 20).await {
            Ok(stdout) => {
                let val: Value = serde_json::from_str(&stdout).map_err(|e| {
                    AppError::new(
                        ErrorCategory::HelperFailed,
                        format!("Invalid AWS SSM discovery response: {e}"),
                    )
                })?;
                let mut items = Vec::new();
                if let Some(arr) = val["InstanceInformationList"].as_array() {
                    for inst in arr {
                        let id = inst["InstanceId"].as_str().unwrap_or("").to_string();
                        let status = inst["PingStatus"].as_str().unwrap_or("Unknown");
                        items.push(DiscoveredResource {
                            provider: CloudProvider::Aws,
                            resource_id: id.clone(),
                            display_name: format!("{id} ({status})"),
                            resource_kind: DiscoveredResourceKind::SsmManagedNode,
                            engine_hint: None,
                            host: inst["IPAddress"].as_str().map(ToString::to_string),
                            port: None,
                            region_or_zone: Some(region.clone()),
                            private_only: true,
                            notes: Some(format!("SSM Agent {}", inst["AgentVersion"].as_str().unwrap_or("unknown"))),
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
                    "Missing ssm:DescribeInstanceInformation permission. Enter the EC2/SSM instance ID manually.".to_string(),
                ),
            }),
            Err(e) => Err(e),
        }
    }
}

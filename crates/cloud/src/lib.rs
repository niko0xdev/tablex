//! Multi-cloud identity, discovery, short-lived DB token providers, and staged diagnostics
//! for AWS, Google Cloud, and Microsoft Azure.

pub mod aws;
pub mod azure;
pub mod diagnostics;
pub mod gcp;

use ds_domain::{
    AppResult, CloudAccount, CloudDiscoveryProvider, CloudIdentityInfo, CloudProvider,
    ConnectionProfile, IdentityProvider, SecretString,
};
use ds_transport::DefaultToolchainSupervisor;
use std::sync::Arc;

pub use aws::AwsProvider;
pub use azure::AzureProvider;
pub use diagnostics::run_staged_diagnostics;
pub use gcp::GcpProvider;

pub struct CloudRegistry {
    aws: Arc<AwsProvider>,
    gcp: Arc<GcpProvider>,
    azure: Arc<AzureProvider>,
}

impl CloudRegistry {
    pub fn new(toolchain: Arc<DefaultToolchainSupervisor>) -> Self {
        Self {
            aws: Arc::new(AwsProvider::new(toolchain.clone())),
            gcp: Arc::new(GcpProvider::new(toolchain.clone())),
            azure: Arc::new(AzureProvider::new(toolchain)),
        }
    }

    pub fn identity_provider(&self, provider: CloudProvider) -> Arc<dyn IdentityProvider> {
        match provider {
            CloudProvider::Aws => self.aws.clone(),
            CloudProvider::Gcp => self.gcp.clone(),
            CloudProvider::Azure => self.azure.clone(),
        }
    }

    pub fn discovery_provider(&self, provider: CloudProvider) -> Arc<dyn CloudDiscoveryProvider> {
        match provider {
            CloudProvider::Aws => self.aws.clone(),
            CloudProvider::Gcp => self.gcp.clone(),
            CloudProvider::Azure => self.azure.clone(),
        }
    }

    pub async fn resolve_identity(&self, account: &CloudAccount) -> AppResult<CloudIdentityInfo> {
        self.identity_provider(account.provider)
            .resolve_existing(account)
            .await
    }

    pub async fn obtain_db_token(
        &self,
        account: &CloudAccount,
        profile: &ConnectionProfile,
    ) -> AppResult<SecretString> {
        self.identity_provider(account.provider)
            .db_auth_token(account, profile)
            .await
    }
}

pub(crate) async fn run_cli_json(
    binary: &std::path::Path,
    args: &[String],
    timeout_secs: u64,
) -> AppResult<String> {
    let mut cmd = tokio::process::Command::new(binary);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let output = tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), cmd.output())
        .await
        .map_err(|_| {
            ds_domain::AppError::new(
                ds_domain::ErrorCategory::Timeout,
                format!(
                    "Cloud helper '{}' timed out after {timeout_secs}s",
                    binary.display()
                ),
            )
        })?
        .map_err(|e| {
            ds_domain::AppError::new(
                ds_domain::ErrorCategory::HelperFailed,
                format!("Failed to execute '{}': {e}", binary.display()),
            )
        })?;

    if !output.status.success() {
        let stderr = ds_diagnostics::redact(&String::from_utf8_lossy(&output.stderr));
        let lower = stderr.to_ascii_lowercase();
        let cat = if lower.contains("expired")
            || lower.contains("sso")
            || lower.contains("not logged in")
            || lower.contains("reauthenticate")
            || lower.contains("az login")
            || lower.contains("gcloud auth")
        {
            ds_domain::ErrorCategory::AuthExpired
        } else if lower.contains("accessdenied")
            || lower.contains("permission")
            || lower.contains("authorizationfailed")
            || lower.contains("forbidden")
        {
            ds_domain::ErrorCategory::PermissionDenied
        } else {
            ds_domain::ErrorCategory::HelperFailed
        };
        return Err(ds_domain::AppError::new(
            cat,
            format!("Cloud CLI command failed (exit {})", output.status),
        )
        .with_detail(stderr.chars().take(1200).collect::<String>()));
    }

    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

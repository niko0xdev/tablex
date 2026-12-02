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

const ALLOWED_CLOUD_CLI_ENV: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "SSL_CERT_FILE",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
    "AWS_PROFILE",
    "AWS_DEFAULT_PROFILE",
    "AWS_REGION",
    "AWS_DEFAULT_REGION",
    "AWS_CONFIG_FILE",
    "AWS_SHARED_CREDENTIALS_FILE",
    "AWS_CA_BUNDLE",
    "AWS_WEB_IDENTITY_TOKEN_FILE",
    "AWS_ROLE_ARN",
    "AWS_ROLE_SESSION_NAME",
    "AWS_ACCESS_KEY_ID",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_SESSION_TOKEN",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "CLOUDSDK_CONFIG",
    "CLOUDSDK_CORE_PROJECT",
    "CLOUDSDK_CORE_ACCOUNT",
    "AZURE_CONFIG_DIR",
];

pub(crate) async fn run_cli_json(
    binary: &std::path::Path,
    args: &[String],
    timeout_secs: u64,
) -> AppResult<String> {
    let mut cmd = tokio::process::Command::new(binary);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .env_clear();
    for key in ALLOWED_CLOUD_CLI_ENV {
        if let Ok(val) = std::env::var(key) {
            cmd.env(key, val);
        }
    }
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
            || lower.contains("aws login")
            || lower.contains("unable to locate credentials")
            || lower.contains("invalidclienttokenid")
            || lower.contains("security token included in the request is invalid")
            || lower.contains("token has expired")
            || lower.contains("no active account")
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

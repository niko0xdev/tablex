use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudProvider {
    Aws,
    Gcp,
    Azure,
}

impl CloudProvider {
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Aws => "AWS",
            Self::Gcp => "Google Cloud",
            Self::Azure => "Microsoft Azure",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudAccount {
    pub id: Uuid,
    pub provider: CloudProvider,
    pub display_name: String,
    /// AWS profile name, gcloud account email, or Azure tenant/account selector.
    pub profile_selector: String,
    /// AWS account ID, GCP project ID, or Azure tenant ID.
    pub scope_id: Option<String>,
    /// AWS region or Azure subscription ID.
    pub secondary_scope: Option<String>,
    pub credential_ref: Option<String>,
    pub principal_summary: Option<String>,
    pub last_verified_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudIdentityInfo {
    pub provider: CloudProvider,
    pub principal: String,
    pub account_or_project: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub auth_source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredResource {
    pub provider: CloudProvider,
    pub resource_id: String,
    pub display_name: String,
    pub resource_kind: DiscoveredResourceKind,
    pub engine_hint: Option<String>,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub region_or_zone: Option<String>,
    pub private_only: bool,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscoveredResourceKind {
    DatabaseInstance,
    DatabaseCluster,
    BastionOrJumpHost,
    SsmManagedNode,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveryPage {
    pub items: Vec<DiscoveredResource>,
    pub next_cursor: Option<String>,
    pub permission_warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolchainManifest {
    pub helper_id: String,
    pub display_name: String,
    pub version_requirement: String,
    pub architecture: String,
    pub trusted_origin: String,
    pub expected_sha256: Option<String>,
    pub license: String,
    pub install_guidance: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HelperStatus {
    pub helper_id: String,
    pub display_name: String,
    pub installed: bool,
    pub path: Option<PathBuf>,
    pub detected_version: Option<String>,
    pub verified: bool,
    pub notes: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticStageKind {
    HelperAvailability,
    CloudIdentity,
    DiscoveryOrTarget,
    NetworkOrTunnel,
    TlsVerification,
    DatabaseAuth,
    SafeQuery,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageOutcome {
    Pending,
    Running,
    Passed,
    Warning,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticStageResult {
    pub stage: DiagnosticStageKind,
    pub title: String,
    pub outcome: StageOutcome,
    pub duration_ms: u64,
    pub summary: String,
    pub remediation: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticReport {
    pub generated_at: DateTime<Utc>,
    pub profile_name: String,
    pub engine: String,
    pub transport_summary: String,
    pub stages: Vec<DiagnosticStageResult>,
    pub redacted_notes: Vec<String>,
}

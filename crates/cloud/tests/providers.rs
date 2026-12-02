//! Offline stub-CLI tests for `ds-cloud` (`AwsProvider`, `GcpProvider`, `AzureProvider`,
//! environment allowlisting, secret redaction, and `run_staged_diagnostics`).

use chrono::Utc;
use ds_cloud::{AwsProvider, AzureProvider, CloudRegistry, GcpProvider, run_staged_diagnostics};
use ds_db_drivers::DriverRegistry;
use ds_domain::{
    CloudAccount, CloudDiscoveryProvider, CloudProvider, ConnectionProfile, DiscoveredResourceKind,
    ErrorCategory, IdentityProvider, StageOutcome,
};
use ds_transport::{DefaultToolchainSupervisor, DefaultTransportProvider};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;
use uuid::Uuid;

fn write_stub(dir: &Path, name: &str, script: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, script).unwrap();
    let mut perms = std::fs::metadata(&path).unwrap().permissions();
    perms.set_mode(0o700);
    std::fs::set_permissions(&path, perms).unwrap();
    path
}

fn account(
    provider: CloudProvider,
    selector: &str,
    scope: Option<&str>,
    sec: Option<&str>,
) -> CloudAccount {
    CloudAccount {
        id: Uuid::new_v4(),
        provider,
        display_name: "Test Account".to_string(),
        profile_selector: selector.to_string(),
        scope_id: scope.map(ToString::to_string),
        secondary_scope: sec.map(ToString::to_string),
        credential_ref: None,
        principal_summary: None,
        last_verified_at: None,
        created_at: Utc::now(),
    }
}

#[tokio::test]
async fn cloud_cli_allowlists_env_redacts_stderr_and_classifies_auth_errors() {
    let dir = TempDir::new().unwrap();
    let stub = write_stub(
        dir.path(),
        "aws",
        r#"#!/bin/sh
if [ -n "${CARGO_MANIFEST_DIR:-}" ] || [ -n "${CARGO:-}" ]; then
  echo "leaked cargo env" >&2
  exit 2
fi
echo "Error: Run aws login to refresh password=Sup3rSecretValue" >&2
exit 255
"#,
    );
    let toolchain = Arc::new(DefaultToolchainSupervisor::new().with_override("aws", stub));
    let aws = AwsProvider::new(toolchain);
    let acc = account(CloudProvider::Aws, "default", None, Some("eu-central-1"));

    let err = aws.resolve_existing(&acc).await.unwrap_err();
    assert_eq!(err.category, ErrorCategory::AuthExpired);
    let detail = err.detail.unwrap_or_default();
    assert!(
        !detail.contains("leaked cargo env"),
        "unlisted env leaked into child"
    );
    assert!(
        !detail.contains("Sup3rSecretValue"),
        "secret leaked in error detail"
    );
    assert!(detail.contains("[REDACTED]"));
    assert!(err.remediation.unwrap_or_default().contains("aws login"));
}

#[tokio::test]
async fn aws_provider_resolves_identity_signs_original_host_and_discovers_rds_ssm() {
    let dir = TempDir::new().unwrap();
    let stub = write_stub(
        dir.path(),
        "aws",
        r#"#!/bin/sh
case "$1 $2" in
  "sts get-caller-identity")
    echo '{"Account":"123456789012","Arn":"arn:aws:iam::123456789012:user/dev"}'
    ;;
  "rds generate-db-auth-token")
    echo "$*" | grep -q -- "--hostname prod-db.internal.rds.amazonaws.com" || { echo "wrong host: $*" >&2; exit 3; }
    echo "$*" | grep -q -- "--port 5432" || { echo "wrong port: $*" >&2; exit 3; }
    echo "rds-auth-token-ok"
    ;;
  "rds describe-db-instances")
    echo '{"DBInstances":[
      {"DBInstanceIdentifier":"orders-pg","Engine":"aurora-postgresql","Endpoint":{"Address":"orders.c1.us-east-1.rds.amazonaws.com","Port":5432},"PubliclyAccessible":false},
      {"DBInstanceIdentifier":"legacy-oracle","Engine":"oracle-ee","Endpoint":{"Address":"ora.internal","Port":1521},"PubliclyAccessible":false}
    ]}'
    ;;
  "ssm describe-instance-information")
    echo '{"InstanceInformationList":[{"InstanceId":"i-0abc123","PingStatus":"Online","IPAddress":"10.0.1.9","AgentVersion":"3.2.0"}]}'
    ;;
  *)
    echo "unexpected args: $*" >&2
    exit 9
    ;;
esac
"#,
    );
    let toolchain = Arc::new(DefaultToolchainSupervisor::new().with_override("aws", stub));
    let aws = AwsProvider::new(toolchain);
    let acc = account(CloudProvider::Aws, "prod-sso", None, Some("us-east-1"));

    let id = aws.resolve_existing(&acc).await.unwrap();
    assert_eq!(id.account_or_project.as_deref(), Some("123456789012"));

    let mut profile = ConnectionProfile::new_network(
        "RDS Prod",
        ds_domain::EngineKind::Postgres,
        "prod-db.internal.rds.amazonaws.com",
        5432,
        "app",
        "iam_user",
        ds_domain::Environment::Production,
    );
    profile.aws_region = Some("us-east-1".to_string());
    let token = aws.db_auth_token(&acc, &profile).await.unwrap();
    assert_eq!(token.expose(), "rds-auth-token-ok");

    let dbs = aws.discover_databases(&acc, None).await.unwrap();
    assert_eq!(dbs.items.len(), 1);
    assert_eq!(dbs.items[0].resource_id, "orders-pg");
    assert!(dbs.items[0].private_only);

    let jumps = aws.discover_jump_targets(&acc, None).await.unwrap();
    assert_eq!(jumps.items.len(), 1);
    assert_eq!(
        jumps.items[0].resource_kind,
        DiscoveredResourceKind::SsmManagedNode
    );
}

#[tokio::test]
async fn aws_malformed_json_fails_with_helper_failed() {
    let dir = TempDir::new().unwrap();
    let stub = write_stub(dir.path(), "aws", "#!/bin/sh\necho 'not-json'\n");
    let toolchain = Arc::new(DefaultToolchainSupervisor::new().with_override("aws", stub));
    let aws = AwsProvider::new(toolchain);
    let acc = account(CloudProvider::Aws, "default", None, Some("us-east-1"));

    let err = aws.discover_databases(&acc, None).await.unwrap_err();
    assert_eq!(err.category, ErrorCategory::HelperFailed);
}

#[tokio::test]
async fn gcp_provider_rejects_empty_token_and_parses_sql_and_vms() {
    let dir = TempDir::new().unwrap();
    let stub = write_stub(
        dir.path(),
        "gcloud",
        r#"#!/bin/sh
case "$1 $2" in
  "auth list")
    echo '[{"account":"dev@example.com"}]'
    ;;
  "auth print-access-token")
    echo ""
    ;;
  "sql instances")
    echo '[{"name":"main-pg","connectionName":"proj:us-central1:main-pg","databaseVersion":"POSTGRES_16","region":"us-central1","ipAddresses":[{"type":"PRIVATE","ipAddress":"10.2.0.5"}]}]'
    ;;
  "compute instances")
    echo '[{"name":"bastion-1","zone":"https://www.googleapis.com/compute/v1/projects/proj/zones/us-central1-a"}]'
    ;;
  *)
    exit 9
    ;;
esac
"#,
    );
    let toolchain = Arc::new(DefaultToolchainSupervisor::new().with_override("gcloud", stub));
    let gcp = GcpProvider::new(toolchain);
    let acc = account(CloudProvider::Gcp, "dev@example.com", Some("proj"), None);

    let id = gcp.resolve_existing(&acc).await.unwrap();
    assert_eq!(id.principal, "dev@example.com");

    let profile = ConnectionProfile::new_sqlite("tmp", dir.path().join("x.db"));
    let tok_err = gcp.db_auth_token(&acc, &profile).await.unwrap_err();
    assert_eq!(tok_err.category, ErrorCategory::AuthExpired);

    let dbs = gcp.discover_databases(&acc, None).await.unwrap();
    assert_eq!(dbs.items.len(), 1);
    assert!(dbs.items[0].private_only);
    assert_eq!(dbs.items[0].port, Some(5432));

    let vms = gcp.discover_jump_targets(&acc, None).await.unwrap();
    assert_eq!(vms.items.len(), 1);
    assert_eq!(
        vms.items[0].region_or_zone.as_deref(),
        Some("us-central1-a")
    );
}

#[tokio::test]
async fn azure_provider_enforces_ossrdbms_scope_and_propagates_auth_expired() {
    let dir = TempDir::new().unwrap();
    let stub = write_stub(
        dir.path(),
        "az",
        r#"#!/bin/sh
case "$1 $2" in
  "account show")
    echo '{"name":"corp-sub","tenantId":"tenant-1","user":{"name":"eng@corp.example"}}'
    ;;
  "account get-access-token")
    echo "$*" | grep -q -- "https://ossrdbms-aad.database.windows.net" || { echo "wrong resource: $*" >&2; exit 4; }
    echo "entra-db-token"
    ;;
  "postgres flexible-server")
    echo "Please run 'az login' to setup account." >&2
    exit 1
    ;;
  "network bastion")
    echo '[{"name":"hub-bastion","location":"eastus","enableTunneling":true,"sku":{"name":"Standard"}}]'
    ;;
  *)
    exit 9
    ;;
esac
"#,
    );
    let toolchain = Arc::new(DefaultToolchainSupervisor::new().with_override("az", stub));
    let az = AzureProvider::new(toolchain);
    let acc = account(CloudProvider::Azure, "corp", None, Some("sub-1"));

    let id = az.resolve_existing(&acc).await.unwrap();
    assert_eq!(id.principal, "eng@corp.example");

    let profile = ConnectionProfile::new_sqlite("tmp", dir.path().join("x.db"));
    let tok = az.db_auth_token(&acc, &profile).await.unwrap();
    assert_eq!(tok.expose(), "entra-db-token");

    let err = az.discover_databases(&acc, None).await.unwrap_err();
    assert_eq!(err.category, ErrorCategory::AuthExpired);

    let bastions = az.discover_jump_targets(&acc, None).await.unwrap();
    assert_eq!(bastions.items.len(), 1);
    assert!(
        bastions.items[0]
            .notes
            .as_deref()
            .unwrap()
            .contains("Native client tunneling enabled")
    );
}

#[tokio::test]
async fn staged_diagnostics_runs_sqlite_end_to_end_and_fails_on_invalid_target() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("diag.sqlite3");
    let sqlite_profile = ConnectionProfile::new_sqlite("Local SQLite", db_path);

    let toolchain = Arc::new(DefaultToolchainSupervisor::new());
    let transport = Arc::new(DefaultTransportProvider::new(toolchain.clone()));
    let clouds = Arc::new(CloudRegistry::new(toolchain.clone()));
    let drivers = Arc::new(DriverRegistry::with_p0_drivers());

    let report = run_staged_diagnostics(
        &sqlite_profile,
        None,
        None,
        &toolchain,
        &transport,
        &clouds,
        &drivers,
    )
    .await;
    assert_eq!(report.stages.last().unwrap().outcome, StageOutcome::Passed);

    let invalid_profile = ConnectionProfile::new_network(
        "Invalid PG",
        ds_domain::EngineKind::Postgres,
        "",
        5432,
        "app",
        "postgres",
        ds_domain::Environment::Dev,
    );
    let fail_report = run_staged_diagnostics(
        &invalid_profile,
        None,
        None,
        &toolchain,
        &transport,
        &clouds,
        &drivers,
    )
    .await;
    assert_eq!(
        fail_report.stages.last().unwrap().outcome,
        StageOutcome::Failed
    );
}

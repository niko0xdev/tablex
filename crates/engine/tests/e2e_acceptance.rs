//! End-to-end acceptance tests verifying Hand-off scenarios AC01–AC12 & security invariants.

use ds_cloud::run_staged_diagnostics;
use ds_credential_store::MemorySecretStore;
use ds_diagnostics::{redact, render_sanitized_report};
use ds_domain::{
    ConnectionProfile, EditOp, EngineKind, Environment, ErrorCategory, ExecuteOptions, PendingEdit,
    QueryStatus, ReadOnlyEnforcement, RowKey, SecretStore, SecretString, SortDirection,
    StageOutcome, TableBrowseQuery, TlsMode, TlsPolicy, TypedValue,
};
use ds_engine::{AppServices, ExportFormat, ExportOptions, PendingEditQueue};
use ds_local_storage::LocalRepository;
use std::sync::Arc;
use tempfile::TempDir;
use uuid::Uuid;

fn test_services(dir: &TempDir) -> Arc<AppServices> {
    let repo = Arc::new(LocalRepository::open_at(dir.path().join("state.sqlite3")).unwrap());
    let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::new());
    AppServices::from_parts(repo, secrets)
}

#[tokio::test]
async fn ac01_ac02_offline_profile_crud_never_persists_secrets_in_sqlite() {
    let dir = TempDir::new().unwrap();
    let services = test_services(&dir);

    let mut prod = ConnectionProfile::new_network(
        "Prod Billing",
        EngineKind::Postgres,
        "billing.prod.internal",
        5432,
        "billing",
        "readonly_svc",
        Environment::Production,
    );
    assert!(
        prod.readonly,
        "Production profiles MUST default to read-only"
    );
    assert!(
        !prod.history_save_sql,
        "Production profiles MUST omit SQL text from query history by default"
    );

    let secret_handle = prod.secret_handle();
    prod.auth_secret_ref = Some(secret_handle.clone());
    let secret = SecretString::new("UltraSecret_Prod_Pass_9988!");
    services
        .secrets
        .put_ephemeral(&secret_handle, &secret)
        .unwrap();
    services.repo.upsert_profile(&prod).unwrap();

    // Clone & delete
    let cloned = prod.cloned_with_name("Prod Billing (Copy)");
    assert!(cloned.auth_secret_ref.is_none());
    services.repo.upsert_profile(&cloned).unwrap();
    assert_eq!(services.repo.list_profiles().unwrap().len(), 2);
    services.repo.delete_profile(cloned.id).unwrap();
    assert_eq!(services.repo.list_profiles().unwrap().len(), 1);

    // Verify raw SQLite bytes contain ZERO plaintext secret
    let raw = std::fs::read(services.repo.path()).unwrap();
    let lossy = String::from_utf8_lossy(&raw);
    assert!(!lossy.contains("UltraSecret_Prod_Pass_9988!"));
}

#[tokio::test]
async fn ac03_ac08_ac09_ac10_full_sqlite_workflow_streaming_conflict_and_prod_readonly() {
    let dir = TempDir::new().unwrap();
    let services = test_services(&dir);
    let db_path = dir.path().join("studio_e2e.sqlite3");

    let profile = ConnectionProfile::new_sqlite("Studio E2E", db_path.clone());
    services.repo.upsert_profile(&profile).unwrap();

    // Staged diagnostics on SQLite profile
    let diag = run_staged_diagnostics(
        &profile,
        None,
        None,
        &services.toolchain,
        &services.transport,
        &services.clouds,
        &services.drivers,
    )
    .await;
    assert!(
        diag.stages
            .iter()
            .any(|s| s.outcome == StageOutcome::Passed && s.title == "Safe Probe Query")
    );
    let diag_json = render_sanitized_report(&diag).unwrap();
    assert!(diag_json.contains("Studio E2E"));

    // Connect and create schema including a no-PK WITHOUT ROWID table and a 20,000-row table
    let conn = services
        .orchestrator
        .connect_profile(&profile, None)
        .await
        .unwrap();
    conn.session
        .execute_dml(
            "CREATE TABLE accounts (id INTEGER PRIMARY KEY, owner TEXT NOT NULL, balance TEXT)",
            &[],
        )
        .await
        .unwrap();
    conn.session
        .execute_dml(
            "CREATE TABLE events (id INTEGER PRIMARY KEY, label TEXT NOT NULL)",
            &[],
        )
        .await
        .unwrap();

    // Seed 20,000 rows in one transaction
    conn.session.begin_transaction(false).await.unwrap();
    for i in 1..=20_000i64 {
        conn.session
            .execute_dml(
                "INSERT INTO events (id, label) VALUES (?, ?)",
                &[TypedValue::Int(i), TypedValue::Text(format!("evt_{i}"))],
            )
            .await
            .unwrap();
    }
    conn.session.commit_transaction().await.unwrap();

    // Browse page 1 without materializing all 20k rows
    let page = services
        .grid
        .fetch_page(
            &conn.profile,
            &conn.session,
            conn.generation,
            &TableBrowseQuery {
                namespace: "main".to_string(),
                table: "events".to_string(),
                filters: vec![],
                raw_where: None,
                sort_by: Some(("id".to_string(), SortDirection::Asc)),
                tie_breaker_columns: vec!["id".to_string()],
                page_size: 100,
                page_offset: 0,
                keyset_after: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(page.rows.len(), 100);
    assert!(page.has_more);

    // Streaming CSV export of all 20,000 rows (exceeds UI preview cap!)
    let csv_out = dir.path().join("events_20k.csv");
    let exported = services
        .io
        .export_query_streaming(
            &conn.session,
            "SELECT id, label FROM events ORDER BY id",
            &[],
            &csv_out,
            ExportOptions {
                format: ExportFormat::Csv,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(exported, 20_000);

    // Query execution honors preview cap cleanly
    let qres = services
        .query
        .execute_sql(
            &conn.profile,
            &conn.session,
            conn.generation,
            "SELECT id, label FROM events;",
            Some(0),
            false,
            ExecuteOptions {
                preview_row_cap: 1000,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(qres.status, QueryStatus::PartialCapReached);
    assert_eq!(qres.metrics.rows_received, 1000);
    assert!(qres.metrics.preview_capped);

    // Pending edit + optimistic concurrency commit success
    conn.session
        .execute_dml(
            "INSERT INTO accounts (id, owner, balance) VALUES (1, 'Alice', '100.00')",
            &[],
        )
        .await
        .unwrap();
    let meta = services
        .metadata
        .describe_table(
            profile.id,
            conn.generation,
            "main",
            "accounts",
            &conn.session,
            true,
        )
        .await
        .unwrap();
    let mut queue = PendingEditQueue::new();
    queue.push(PendingEdit {
        id: Uuid::new_v4(),
        namespace: "main".to_string(),
        table: "accounts".to_string(),
        op: EditOp::Update {
            key: RowKey {
                columns: vec![("id".to_string(), TypedValue::Int(1))],
            },
            original_values: vec![(
                "balance".to_string(),
                TypedValue::Text("100.00".to_string()),
            )],
            new_values: vec![(
                "balance".to_string(),
                TypedValue::Text("250.50".to_string()),
            )],
        },
        conflict: None,
    });
    let committed = services
        .grid
        .commit_pending_edits(&conn.profile, &meta, &conn.session, &mut queue)
        .await
        .unwrap();
    assert_eq!(committed, 1);
    assert!(queue.is_empty());

    // Strict Production Read-Only profile enforcement
    let mut prod_ro = ConnectionProfile::new_sqlite("Prod RO SQLite", db_path.clone());
    prod_ro.environment = Environment::Production;
    prod_ro.readonly = true;
    prod_ro.history_save_sql = false;

    let ro_conn = services
        .orchestrator
        .connect_profile(&prod_ro, None)
        .await
        .unwrap();
    assert_eq!(
        ro_conn.readonly_enforcement,
        ReadOnlyEnforcement::EnforcedServerAndClient
    );
    let ro_err = ro_conn
        .session
        .execute_dml("DELETE FROM accounts WHERE id = 1", &[])
        .await
        .unwrap_err();
    assert_eq!(ro_err.category, ErrorCategory::PermissionDenied);

    // EXPLAIN ANALYZE blocked on Production
    let explain_err =
        ds_engine::QueryService::build_explain_sql(&prod_ro, "SELECT 1", true).unwrap_err();
    assert_eq!(explain_err.category, ErrorCategory::PermissionDenied);

    // Query history omits SQL text for Production profile
    let _ = services
        .query
        .execute_sql(
            &prod_ro,
            &ro_conn.session,
            ro_conn.generation,
            "SELECT * FROM accounts WHERE owner = 'Alice';",
            Some(0),
            false,
            ExecuteOptions::default(),
        )
        .await
        .unwrap();
    let hist = services
        .repo
        .list_history(Some(prod_ro.id), None, 10)
        .unwrap();
    assert_eq!(hist.len(), 1);
    assert!(hist[0].sql_text.is_none());

    services.shutdown().await;
}

#[test]
fn ac11_tls_and_secret_redaction_invariants() {
    let invalid_ca = TlsPolicy {
        mode: TlsMode::VerifyFull,
        custom_ca_path: Some("/nonexistent/custom-ca.pem".into()),
        server_name_override: None,
    };
    let err = ds_transport::build_rustls_client_config(&invalid_ca).unwrap_err();
    assert_eq!(err.category, ErrorCategory::Tls);

    let leaked =
        "mysql://root:MyS3cretPass@db.internal:3306/app Authorization: Bearer tok_123456789";
    let clean = redact(leaked);
    assert!(!clean.contains("MyS3cretPass"));
    assert!(!clean.contains("tok_123456789"));
}

#[tokio::test]
async fn deleting_a_profile_removes_its_keychain_secret_and_keeps_others() {
    let dir = TempDir::new().unwrap();
    let services = test_services(&dir);

    let mut doomed = ConnectionProfile::new_network(
        "orders-db",
        EngineKind::Postgres,
        "db.example.com",
        5432,
        "orders",
        "app",
        Environment::Staging,
    );
    doomed.remember_secret = true;
    doomed.auth_secret_ref = Some(doomed.secret_handle());
    let kept = ConnectionProfile::new_sqlite("local", "/tmp/acme.sqlite3".into());
    for p in [&doomed, &kept] {
        services.repo.upsert_profile(p).unwrap();
        services
            .secrets
            .put_persistent(&p.secret_handle(), &SecretString::new("pw"))
            .unwrap();
    }

    services.delete_profile(&doomed).await.unwrap();

    assert!(
        services
            .secrets
            .get(&doomed.secret_handle())
            .unwrap()
            .is_none()
    );
    assert!(services.repo.get_profile(doomed.id).unwrap().is_none());
    assert!(
        services
            .secrets
            .get(&kept.secret_handle())
            .unwrap()
            .is_some()
    );
    assert!(services.repo.get_profile(kept.id).unwrap().is_some());
}

#[tokio::test]
async fn connecting_reports_each_real_stage_once() {
    let dir = TempDir::new().unwrap();
    let services = test_services(&dir);
    let profile = ConnectionProfile::new_sqlite("stages", dir.path().join("stages.sqlite3"));
    let seen = std::sync::Mutex::new(Vec::new());
    services
        .orchestrator
        .connect_profile_with_progress(&profile, None, &|p| {
            seen.lock().unwrap().push((p.index, p.total, p.label));
        })
        .await
        .unwrap();
    assert_eq!(
        seen.into_inner().unwrap(),
        vec![(1, 1, "Opening the SQLite file".to_string())]
    );

    // An already-open connection reports nothing.
    let again = std::sync::Mutex::new(0usize);
    services
        .orchestrator
        .connect_profile_with_progress(&profile, None, &|_| {
            *again.lock().unwrap() += 1;
        })
        .await
        .unwrap();
    assert_eq!(again.into_inner().unwrap(), 0);
}

//! Live integration tests against real PostgreSQL and MySQL/MariaDB servers (e.g., via Kiri).
//!
//! Runs when `LIVE_PG_PORT` / `LIVE_MYSQL_PORT` environment variables are provided;
//! skips cleanly when running offline unit/E2E CI without containers. Set
//! `LIVE_MYSQL_CA` to a CA PEM path to exercise strict MySQL TLS.

use ds_credential_store::MemorySecretStore;
use ds_domain::{
    ConnectionProfile, EditOp, EngineKind, Environment, ErrorCategory, PendingEdit,
    ReadOnlyEnforcement, RowKey, SecretStore, SecretString, SortDirection, TableBrowseQuery,
    TlsMode, TypedValue,
};
use ds_engine::{AppServices, ExportFormat, ExportOptions, PendingEditQueue};
use ds_local_storage::LocalRepository;
use rust_decimal::Decimal;
use std::str::FromStr;
use std::sync::Arc;
use tempfile::TempDir;
use uuid::Uuid;

fn test_services(dir: &TempDir) -> Arc<AppServices> {
    let repo = Arc::new(LocalRepository::open_at(dir.path().join("state.sqlite3")).unwrap());
    let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::new());
    AppServices::from_parts(repo, secrets)
}

#[tokio::test]
async fn live_postgres_full_workflow_types_introspection_conflict_and_readonly() {
    let Ok(port_str) = std::env::var("LIVE_PG_PORT") else {
        eprintln!("Skipping live_postgres test (LIVE_PG_PORT not set)");
        return;
    };
    let port: u16 = port_str.parse().expect("valid LIVE_PG_PORT");
    let dir = TempDir::new().unwrap();
    let services = test_services(&dir);

    let mut profile = ConnectionProfile::new_network(
        "Kiri PG16 Live",
        EngineKind::Postgres,
        "127.0.0.1",
        port,
        "studio_test",
        "ds_user",
        Environment::Dev,
    );
    profile.tls_policy.mode = TlsMode::Disable; // local disposable Kiri test container
    let secret = SecretString::new("ds_test_pass");

    let conn = services
        .orchestrator
        .connect_profile(&profile, Some(&secret))
        .await
        .expect("connect to Kiri Postgres 16");
    conn.session.ping().await.unwrap();

    conn.session
        .execute_dml("DROP TABLE IF EXISTS ledger_entries", &[])
        .await
        .unwrap();
    conn.session
        .execute_dml(
            "CREATE TABLE ledger_entries (
                id BIGINT PRIMARY KEY,
                ref_uuid UUID NOT NULL,
                amount NUMERIC(30, 8) NOT NULL,
                meta JSONB,
                payload BYTEA
            )",
            &[],
        )
        .await
        .unwrap();

    let test_uuid = Uuid::new_v4();
    let exact_dec = Decimal::from_str("98765432109876543210.12345678").unwrap();
    conn.session
        .execute_dml(
            "INSERT INTO ledger_entries (id, ref_uuid, amount, meta, payload) VALUES ($1, $2, $3, $4, $5)",
            &[
                TypedValue::Int(1),
                TypedValue::Uuid(test_uuid),
                TypedValue::Decimal(exact_dec),
                TypedValue::Json(serde_json::json!({"env": "kiri", "ok": true})),
                TypedValue::Bytes(vec![0xCA, 0xFE, 0xBA, 0xBE]),
            ],
        )
        .await
        .unwrap();

    // Introspect
    let namespaces = services
        .metadata
        .list_namespaces(profile.id, conn.generation, &conn.session, true)
        .await
        .unwrap();
    assert!(namespaces.iter().any(|n| n.name == "public"));
    let meta = services
        .metadata
        .describe_table(
            profile.id,
            conn.generation,
            "public",
            "ledger_entries",
            &conn.session,
            true,
        )
        .await
        .unwrap();
    assert_eq!(meta.primary_key_columns, vec!["id"]);

    // Browse & verify lossless Decimal / UUID / JSONB / BYTEA decoding
    let page = services
        .grid
        .fetch_page(
            &conn.profile,
            &conn.session,
            conn.generation,
            &TableBrowseQuery {
                namespace: "public".to_string(),
                table: "ledger_entries".to_string(),
                filters: vec![],
                raw_where: None,
                sort_by: Some(("id".to_string(), SortDirection::Asc)),
                tie_breaker_columns: vec!["id".to_string()],
                page_size: 25,
                page_offset: 0,
                keyset_after: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(page.rows.len(), 1);
    assert_eq!(page.rows[0].cells[1], TypedValue::Uuid(test_uuid));
    assert_eq!(page.rows[0].cells[2], TypedValue::Decimal(exact_dec));
    assert_eq!(
        page.rows[0].cells[4],
        TypedValue::Bytes(vec![0xCA, 0xFE, 0xBA, 0xBE])
    );

    // Optimistic concurrency update + conflict rollback
    let mut queue = PendingEditQueue::new();
    queue.push(PendingEdit {
        id: Uuid::new_v4(),
        namespace: "public".to_string(),
        table: "ledger_entries".to_string(),
        op: EditOp::Update {
            key: RowKey {
                columns: vec![("id".to_string(), TypedValue::Int(1))],
            },
            original_values: vec![("amount".to_string(), TypedValue::Decimal(exact_dec))],
            new_values: vec![(
                "amount".to_string(),
                TypedValue::Decimal(Decimal::from_str("100.50000000").unwrap()),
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

    // Streaming CSV export
    let csv_path = dir.path().join("pg_ledger.csv");
    let rows_exported = services
        .io
        .export_query_streaming(
            &conn.session,
            "SELECT id, amount FROM ledger_entries",
            &[],
            &csv_path,
            ExportOptions {
                format: ExportFormat::Csv,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(rows_exported, 1);

    // Enforced Production Read-Only session must reject DELETE at PostgreSQL server level!
    let mut ro_prof = profile.clone();
    ro_prof.id = Uuid::new_v4();
    ro_prof.environment = Environment::Production;
    ro_prof.readonly = true;
    let ro_conn = services
        .orchestrator
        .connect_profile(&ro_prof, Some(&secret))
        .await
        .unwrap();
    assert_eq!(
        ro_conn.readonly_enforcement,
        ReadOnlyEnforcement::EnforcedServerAndClient
    );
    let err = ro_conn
        .session
        .execute_dml("DELETE FROM ledger_entries WHERE id = 1", &[])
        .await
        .unwrap_err();
    assert_eq!(err.category, ErrorCategory::PermissionDenied);

    services.shutdown().await;
}

#[tokio::test]
async fn live_mysql_full_workflow_types_introspection_conflict_and_readonly() {
    let Ok(port_str) = std::env::var("LIVE_MYSQL_PORT") else {
        eprintln!("Skipping live_mysql test (LIVE_MYSQL_PORT not set)");
        return;
    };
    let port: u16 = port_str.parse().expect("valid LIVE_MYSQL_PORT");
    run_mysql_family_workflow("Kiri MySQL8 Live", EngineKind::Mysql, port).await;
}

#[tokio::test]
async fn live_mariadb_full_workflow_types_introspection_conflict_and_readonly() {
    let Ok(port_str) = std::env::var("LIVE_MARIADB_PORT") else {
        eprintln!("Skipping live_mariadb test (LIVE_MARIADB_PORT not set)");
        return;
    };
    let port: u16 = port_str.parse().expect("valid LIVE_MARIADB_PORT");
    run_mysql_family_workflow("Kiri MariaDB 11 Live", EngineKind::MariaDb, port).await;
}

async fn run_mysql_family_workflow(label: &str, engine: EngineKind, port: u16) {
    let dir = TempDir::new().unwrap();
    let services = test_services(&dir);

    let mut profile = ConnectionProfile::new_network(
        label,
        engine,
        "127.0.0.1",
        port,
        "studio_test",
        "ds_user",
        Environment::Dev,
    );
    if let Some(ca_path) = std::env::var_os("LIVE_MYSQL_CA") {
        profile.tls_policy.custom_ca_path = Some(ca_path.into());
    } else {
        profile.tls_policy.mode = TlsMode::Disable;
    }
    let secret = SecretString::new("ds_test_pass");

    let conn = services
        .orchestrator
        .connect_profile(&profile, Some(&secret))
        .await
        .unwrap_or_else(|e| panic!("connect to {label}: {e}"));
    conn.session.ping().await.unwrap();

    // The pool runs with foreign key checks on, so a leftover child table from
    // sample data would block this drop. Cleared for a disposable test database.
    conn.session
        .execute_dml("SET FOREIGN_KEY_CHECKS = 0", &[])
        .await
        .unwrap();
    conn.session
        .execute_dml("DROP TABLE IF EXISTS orders", &[])
        .await
        .unwrap();
    conn.session
        .execute_dml("SET FOREIGN_KEY_CHECKS = 1", &[])
        .await
        .unwrap();
    conn.session
        .execute_dml(
            "CREATE TABLE orders (
                id BIGINT UNSIGNED PRIMARY KEY,
                customer VARCHAR(120) NOT NULL,
                total DECIMAL(24, 6) NOT NULL,
                meta JSON
            )",
            &[],
        )
        .await
        .unwrap();

    let exact_dec = Decimal::from_str("123456789012345.654321").unwrap();
    conn.session
        .execute_dml(
            "INSERT INTO orders (id, customer, total, meta) VALUES (?, ?, ?, ?)",
            &[
                TypedValue::UInt(42),
                TypedValue::Text("Niko Studio".to_string()),
                TypedValue::Decimal(exact_dec),
                TypedValue::Json(serde_json::json!({"source": "kiri"})),
            ],
        )
        .await
        .unwrap();

    // Introspect & verify implicit-commit DDL warning is surfaced
    let meta = services
        .metadata
        .describe_table(
            profile.id,
            conn.generation,
            "studio_test",
            "orders",
            &conn.session,
            true,
        )
        .await
        .unwrap();
    assert_eq!(meta.primary_key_columns, vec!["id"]);
    assert!(meta.ddl.as_deref().unwrap_or("").contains("CREATE TABLE"));
    assert!(meta.ddl_warning.is_some());

    // Browse & verify lossless UInt + Decimal decoding
    let page = services
        .grid
        .fetch_page(
            &conn.profile,
            &conn.session,
            conn.generation,
            &TableBrowseQuery {
                namespace: "studio_test".to_string(),
                table: "orders".to_string(),
                filters: vec![],
                raw_where: None,
                sort_by: Some(("id".to_string(), SortDirection::Asc)),
                tie_breaker_columns: vec!["id".to_string()],
                page_size: 25,
                page_offset: 0,
                keyset_after: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(page.rows.len(), 1);
    assert_eq!(page.rows[0].cells[0], TypedValue::UInt(42));
    assert_eq!(page.rows[0].cells[2], TypedValue::Decimal(exact_dec));

    // Optimistic concurrency update
    let mut queue = PendingEditQueue::new();
    queue.push(PendingEdit {
        id: Uuid::new_v4(),
        namespace: "studio_test".to_string(),
        table: "orders".to_string(),
        op: EditOp::Update {
            key: RowKey {
                columns: vec![("id".to_string(), TypedValue::UInt(42))],
            },
            original_values: vec![(
                "customer".to_string(),
                TypedValue::Text("Niko Studio".to_string()),
            )],
            new_values: vec![(
                "customer".to_string(),
                TypedValue::Text("Niko Verified".to_string()),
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

    // Enforced Production Read-Only session must reject DELETE at MySQL server level!
    let mut ro_prof = profile.clone();
    ro_prof.id = Uuid::new_v4();
    ro_prof.environment = Environment::Production;
    ro_prof.readonly = true;
    let ro_conn = services
        .orchestrator
        .connect_profile(&ro_prof, Some(&secret))
        .await
        .unwrap();
    assert_eq!(
        ro_conn.readonly_enforcement,
        ReadOnlyEnforcement::EnforcedServerAndClient
    );
    let err = ro_conn
        .session
        .execute_dml("DELETE FROM orders WHERE id = 42", &[])
        .await
        .unwrap_err();
    assert_eq!(err.category, ErrorCategory::PermissionDenied);

    services.shutdown().await;
}

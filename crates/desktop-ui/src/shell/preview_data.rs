//! Offscreen preview scenarios for the data and connections parity work (feature `preview`).
//!
//! Same rules as `preview.rs`: clearly fictitious sample data ("Acme" databases) injected
//! into the view model, never reachable from the shipped app. Page-local globals are reset at
//! the start of every scenario here, because globals outlive the preview windows.

use super::StudioShell;
use super::activity::ActivityUi;
use super::cloud::{ConnectionsUi, PickedResource};
use super::diagnostics::{DiagnosticsOrigin, DiagnosticsTarget};
use super::settings::preview_settings_helpers_first;
use crate::state::{
    AppRoute, ConnectionWizardDraft, ModalKind, OpenWorkspaceTab, TransportKindChoice, WizardTab,
};
use chrono::{Duration, Utc};
use ds_domain::{
    AgentKind, CloudAccount, CloudIdentityInfo, CloudProvider, ColumnMeta, ColumnSchema,
    ConnectProgress, ConnectionProfile, DiagnosticReport, DiagnosticStageKind,
    DiagnosticStageResult, DiscoveredResource, DiscoveredResourceKind, EditOp, EngineKind,
    Environment, ForeignKeyMeta, IndexMeta, NamespaceMeta, PendingEdit, QueryAccess,
    QueryHistoryEntry, QuerySource, QueryStatus, Row, RowKey, SchemaObject, SchemaObjectKind,
    SortDirection, StageOutcome, TabKind, TableMeta, TransportHop, TypedValue,
};
use ds_engine::BrowsePage;
use gpui_kit::Window;
use std::path::PathBuf;
use uuid::Uuid;

/// Same shape as `preview::Setup`.
pub(super) type DataSetup = fn(&mut StudioShell, &mut Window, &mut gpui_kit::Context<StudioShell>);

/// `(name, dark, width, height, setup)` for each scenario, appended after the shared ones.
/// Names match the design shots they are compared with; a name the shared list also uses
/// is rendered again here with page-specific data and replaces that file.
pub(super) fn scenarios() -> Vec<(&'static str, bool, f32, f32, DataSetup)> {
    let list: Vec<(&'static str, bool, DataSetup)> = vec![
        // Data & SQL
        ("09-data-and-sql", false, |s, w, cx| s.pd_grid(w, cx)),
        ("50-data-pending-drawer", false, |s, w, cx| {
            s.pd_pending(w, cx)
        }),
        ("51-data-read-only", false, |s, w, cx| s.pd_read_only(w, cx)),
        ("52-data-loading", false, |s, w, cx| s.pd_loading(w, cx)),
        ("72-dark-data-and-sql", true, |s, w, cx| s.pd_grid(w, cx)),
        ("73-dark-data-pending-drawer", true, |s, w, cx| {
            s.pd_pending(w, cx)
        }),
        // Structure
        ("49-structure", false, |s, w, cx| {
            s.pd_structure_pg(w, cx, true)
        }),
        ("53-structure-no-indexes", false, |s, w, cx| {
            s.pd_structure_pg(w, cx, false)
        }),
        ("54-structure-dialect-warning", false, |s, w, cx| {
            s.pd_structure(w, cx)
        }),
        ("74-dark-structure", true, |s, w, cx| {
            s.pd_structure_pg(w, cx, true)
        }),
        // Activity
        ("11-activity", false, |s, w, cx| s.pd_activity(w, cx)),
        ("58-activity-empty", false, |s, w, cx| {
            s.pd_activity(w, cx);
            s.vm.history.clear();
        }),
        ("42-activity-production-filter", false, |s, w, cx| {
            s.pd_activity(w, cx);
            let prod = s.vm.profiles[1].id;
            cx.default_global::<ActivityUi>().connection = Some(prod);
        }),
        ("61-dark-activity", true, |s, w, cx| s.pd_activity(w, cx)),
        // Connections
        ("10-connections", false, |s, w, cx| s.pd_connections(w, cx)),
        ("55-connections-empty", false, |s, w, cx| {
            s.pd_connections(w, cx);
            s.vm.profiles.clear();
            s.vm.active_profile_ids.clear();
            s.vm.selected_profile_id = None;
            s.vm.cloud.accounts.clear();
        }),
        ("56-connections-connecting", false, |s, w, cx| {
            s.pd_connections(w, cx);
            let id = s.vm.profiles[0].id;
            s.vm.active_profile_ids.retain(|p| *p != id);
            s.vm.connecting.insert(
                id,
                Some(ConnectProgress {
                    index: 1,
                    total: 4,
                    label: "Opening SSH tunnel".to_string(),
                }),
            );
        }),
        ("57-connections-sso-expired", false, |s, w, cx| {
            s.pd_connections(w, cx);
            let id = s.vm.cloud.accounts[0].id;
            cx.default_global::<ConnectionsUi>().expired.insert(
                id,
                (
                    "The sign-in for this account has expired.".to_string(),
                    None,
                ),
            );
        }),
        ("44-connections-delete-confirm", false, |s, w, cx| {
            s.pd_connections(w, cx);
            let id = s.vm.profiles[3].id;
            cx.default_global::<ConnectionsUi>().confirm_delete = Some(id);
        }),
        ("26-dark-connections", true, |s, w, cx| {
            s.pd_connections(w, cx)
        }),
        // Settings
        ("12-settings", false, |s, w, cx| s.pd_settings(w, cx, false)),
        ("59-settings-no-agents", false, |s, w, cx| {
            s.pd_settings(w, cx, false);
            s.vm.ask.agents.clear();
        }),
        ("65-settings-helpers", false, |s, w, cx| {
            s.pd_settings(w, cx, true)
        }),
        ("25-dark-settings", true, |s, w, cx| {
            s.pd_settings(w, cx, false)
        }),
        ("78-about-tablex", false, |s, _, cx| {
            s.pd_base(cx);
            s.open_about(cx);
        }),
        ("79-dark-about-tablex", true, |s, _, cx| {
            s.pd_base(cx);
            s.open_about(cx);
        }),
        // Connection dialog
        ("13-new-connection", false, |s, w, cx| {
            s.pd_wizard(w, cx, |_| {})
        }),
        ("66-connect-connectivity", false, |s, w, cx| {
            s.pd_wizard(w, cx, |d| d.tab = WizardTab::Connectivity)
        }),
        ("67-connect-validation-error", false, |s, w, cx| {
            s.pd_wizard(w, cx, |d| d.port = "70000".to_string())
        }),
        ("68-connect-production-notice", false, |s, w, cx| {
            s.pd_wizard(w, cx, |d| {
                d.environment = Environment::Production;
                d.readonly = true;
                d.history_save_sql = false;
            })
        }),
        ("75-dark-new-connection", true, |s, w, cx| {
            s.pd_wizard(w, cx, |_| {})
        }),
        // Connection check
        ("15-connection-check", false, |s, w, cx| {
            s.pd_check(w, cx, CheckState::Passed)
        }),
        ("69-check-running", false, |s, w, cx| {
            s.pd_check(w, cx, CheckState::Running)
        }),
        ("70-check-failed-tls", false, |s, w, cx| {
            s.pd_check(w, cx, CheckState::FailedTls)
        }),
        ("71-check-exported", false, |s, w, cx| {
            s.pd_check(w, cx, CheckState::Passed);
            s.vm.diagnostics.exported_path = Some("/tmp/check-orders-db.json".to_string());
            s.vm.banner_info =
                Some("Saved check-orders-db-28-11-2026.json \u{2013} secrets removed".to_string());
        }),
        ("76-dark-connection-check", true, |s, w, cx| {
            s.pd_check(w, cx, CheckState::Passed)
        }),
        // Cloud dialog
        ("45-cloud-picker", false, |s, w, cx| {
            s.pd_cloud_picker(w, cx);
            cx.default_global::<ConnectionsUi>().picked = Some(PickedResource::Database(0));
        }),
        ("46-cloud-picker-loading", false, |s, w, cx| {
            s.pd_cloud_picker(w, cx);
            s.vm.cloud.loading = true;
            s.vm.cloud.discovered_dbs.clear();
            s.vm.cloud.discovered_jumps.clear();
        }),
        ("47-cloud-picker-permission-denied", false, |s, w, cx| {
            s.pd_cloud_picker(w, cx);
            s.vm.cloud.discovered_dbs.clear();
            s.vm.cloud.permission_warning = Some(
                "AccessDenied: rds:DescribeDBInstances is not allowed for this role.".to_string(),
            );
        }),
        ("48-cloud-picker-sso-expired", false, |s, w, cx| {
            s.pd_cloud_picker(w, cx);
            let id = s.vm.cloud.accounts[0].id;
            s.vm.cloud.verified_identities.remove(&id);
            cx.default_global::<ConnectionsUi>().expired.insert(
                id,
                (
                    "The sign-in for this account has expired.".to_string(),
                    None,
                ),
            );
        }),
        ("63-dark-cloud-picker", true, |s, w, cx| {
            s.pd_cloud_picker(w, cx);
            cx.default_global::<ConnectionsUi>().picked = Some(PickedResource::Database(0));
        }),
    ];
    list.into_iter()
        .map(|(name, dark, setup)| (name, dark, 1320.0, 840.0, setup))
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CheckState {
    Passed,
    Running,
    FailedTls,
}

/// The seven check stages for `orders-db`, passing, or failing at TLS with the rest skipped.
fn check_report(failed_tls: bool) -> DiagnosticReport {
    let rows: [(DiagnosticStageKind, &str, &str, u64); 7] = [
        (
            DiagnosticStageKind::HelperAvailability,
            "Helper availability",
            "ssh found at /usr/bin/ssh (OpenSSH 9.9)",
            12,
        ),
        (
            DiagnosticStageKind::CloudIdentity,
            "Cloud identity",
            "Not needed for this route",
            1,
        ),
        (
            DiagnosticStageKind::DiscoveryOrTarget,
            "Target resolution",
            "Host db.internal, port 5432, database orders",
            3,
        ),
        (
            DiagnosticStageKind::NetworkOrTunnel,
            "Network or tunnel",
            "Tunnel open: 127.0.0.1:54321 \u{2192} bastion.eu-west-2 \u{2192} db.internal:5432",
            512,
        ),
        (
            DiagnosticStageKind::TlsVerification,
            "TLS verification",
            "TLS 1.3, certificate chain and host name verified (strict)",
            48,
        ),
        (
            DiagnosticStageKind::DatabaseAuth,
            "Database authentication",
            "Signed in as app_user, password from Keychain",
            61,
        ),
        (
            DiagnosticStageKind::SafeQuery,
            "Safe query (SELECT 1)",
            "SELECT 1 returned 1 row in a read-only transaction",
            9,
        ),
    ];
    let stages = rows
        .iter()
        .enumerate()
        .map(|(i, (kind, title, summary, ms))| {
            let (outcome, summary, ms, remediation) = match (failed_tls, i) {
                (true, 4) => (
                    StageOutcome::Failed,
                    "Server certificate is self-signed. Strict TLS is on.".to_string(),
                    41,
                    Some(
                        "Add the CA certificate, or ask the server owner for a trusted certificate. Strict TLS cannot be turned off for staging or production."
                            .to_string(),
                    ),
                ),
                (true, i) if i > 4 => (
                    StageOutcome::Skipped,
                    "Skipped after an earlier failure".to_string(),
                    0,
                    None,
                ),
                _ => (StageOutcome::Passed, (*summary).to_string(), *ms, None),
            };
            DiagnosticStageResult {
                stage: *kind,
                title: (*title).to_string(),
                outcome,
                duration_ms: ms,
                summary,
                remediation,
            }
        })
        .collect();
    DiagnosticReport {
        generated_at: Utc::now(),
        profile_name: "orders-db".to_string(),
        engine: "PostgreSQL".to_string(),
        transport_summary: "SSH tunnel via bastion.eu-west-2".to_string(),
        stages,
        redacted_notes: Vec::new(),
    }
}

fn sample_profiles() -> Vec<ConnectionProfile> {
    let mut orders = ConnectionProfile::new_network(
        "orders-db",
        EngineKind::Postgres,
        "db.staging.example.com",
        5432,
        "orders",
        "analyst",
        Environment::Staging,
    );
    orders.remember_secret = true;
    orders.auth_secret_ref = Some(orders.secret_handle());
    orders.transport.hops = vec![TransportHop::Ssh {
        host: "bastion.example.com".to_string(),
        port: 22,
        username: "ubuntu".to_string(),
        identity_file: None,
        use_agent: true,
        passphrase_secret_ref: None,
        password_secret_ref: None,
    }];
    let mut prod = ConnectionProfile::new_network(
        "billing-prod",
        EngineKind::Postgres,
        "billing.example.com",
        5432,
        "billing",
        "readonly",
        Environment::Production,
    );
    prod.readonly = true;
    let local =
        ConnectionProfile::new_sqlite("analytics-local", PathBuf::from("/tmp/acme.sqlite3"));
    let crm = ConnectionProfile::new_network(
        "crm-dev",
        EngineKind::Mysql,
        "crm-dev.example.com",
        3306,
        "crm",
        "app",
        Environment::Dev,
    );
    vec![orders, prod, local, crm]
}

fn shop_profile() -> ConnectionProfile {
    ConnectionProfile::new_network(
        "shop-mysql",
        EngineKind::Mysql,
        "shop.dev.example.com",
        3306,
        "shop",
        "app",
        Environment::Dev,
    )
}

fn object(name: &str, kind: SchemaObjectKind, rows: Option<i64>, ns: &str) -> SchemaObject {
    SchemaObject {
        namespace: ns.to_string(),
        name: name.to_string(),
        kind,
        approx_row_count: rows,
    }
}

/// The sample `public` schema: seven tables and two views.
fn public_objects(ns: &str) -> Vec<SchemaObject> {
    let t = SchemaObjectKind::Table;
    vec![
        object("customers", t, Some(3_210), ns),
        object("orders", t, Some(12_480), ns),
        object("order_items", t, Some(41_870), ns),
        object("regions", t, Some(12), ns),
        object("invoices", t, Some(11_902), ns),
        object("payments", t, Some(12_040), ns),
        object("products", t, Some(486), ns),
        object("revenue_by_region_v", SchemaObjectKind::View, None, ns),
        object("active_customers_v", SchemaObjectKind::View, None, ns),
    ]
}

fn col_meta(name: &str, ty: &str) -> ColumnMeta {
    ColumnMeta {
        name: name.to_string(),
        type_name: ty.to_string(),
        nullable: Some(true),
    }
}

fn dec(s: &str) -> TypedValue {
    TypedValue::Decimal(s.parse().expect("sample decimal"))
}

fn opt_text(s: Option<&str>) -> TypedValue {
    s.map_or(TypedValue::Null, |s| TypedValue::Text(s.to_string()))
}

/// `(id, customer_id, region, status, total, currency, created_at)`.
type OrderRow = (
    i64,
    i64,
    Option<&'static str>,
    &'static str,
    Option<&'static str>,
    &'static str,
    &'static str,
);
/// `(id, customer_id, number, status, amount_due, currency, issued_at)`.
type InvoiceRow = (
    i64,
    i64,
    Option<&'static str>,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

/// Fourteen sample orders, newest first.
fn order_rows() -> (Vec<ColumnMeta>, Vec<Row>) {
    let columns = vec![
        col_meta("id", "int8"),
        col_meta("customer_id", "int8"),
        col_meta("region", "text"),
        col_meta("status", "text"),
        col_meta("total", "numeric(12,2)"),
        col_meta("currency", "char(3)"),
        col_meta("created_at", "timestamptz"),
    ];
    let raw: [OrderRow; 14] = [
        (
            12480,
            3187,
            Some("UK-LON"),
            "paid",
            Some("184.50"),
            "GBP",
            "27/11/2026 21:42",
        ),
        (
            12479,
            2044,
            Some("EU-DE"),
            "pending",
            Some("92.00"),
            "EUR",
            "27/11/2026 21:37",
        ),
        (
            12478,
            918,
            Some("UK-MAN"),
            "paid",
            Some("1240.00"),
            "GBP",
            "27/11/2026 21:15",
        ),
        (
            12477,
            3102,
            Some("US-NY"),
            "refunded",
            Some("59.99"),
            "USD",
            "27/11/2026 20:58",
        ),
        (
            12476,
            1456,
            None,
            "paid",
            Some("312.75"),
            "GBP",
            "27/11/2026 20:41",
        ),
        (
            12475,
            2871,
            Some("EU-FR"),
            "cancelled",
            Some("47.20"),
            "EUR",
            "27/11/2026 20:03",
        ),
        (
            12474,
            604,
            Some("UK-LON"),
            "paid",
            Some("76.40"),
            "GBP",
            "27/11/2026 19:48",
        ),
        (
            12473,
            3190,
            Some("UK-BRS"),
            "pending",
            Some("128.00"),
            "GBP",
            "27/11/2026 19:30",
        ),
        (
            12472,
            2215,
            Some("EU-NL"),
            "paid",
            Some("455.10"),
            "EUR",
            "27/11/2026 19:12",
        ),
        (
            12471,
            1789,
            Some("US-SF"),
            "paid",
            Some("89.00"),
            "USD",
            "27/11/2026 18:57",
        ),
        (
            12470,
            3011,
            None,
            "pending",
            None,
            "GBP",
            "27/11/2026 18:44",
        ),
        (
            12469,
            442,
            Some("UK-LON"),
            "paid",
            Some("2018.35"),
            "GBP",
            "27/11/2026 18:20",
        ),
        (
            12468,
            2930,
            Some("EU-IE"),
            "paid",
            Some("64.90"),
            "EUR",
            "27/11/2026 18:02",
        ),
        (
            12467,
            1675,
            Some("UK-EDI"),
            "refunded",
            Some("210.00"),
            "GBP",
            "27/11/2026 17:46",
        ),
    ];
    let rows = raw
        .iter()
        .map(|(id, cust, region, status, total, cur, at)| Row {
            cells: vec![
                TypedValue::Int(*id),
                TypedValue::Int(*cust),
                opt_text(*region),
                TypedValue::Text((*status).to_string()),
                total.map_or(TypedValue::Null, dec),
                TypedValue::Text((*cur).to_string()),
                TypedValue::Timestamp((*at).to_string()),
            ],
        })
        .collect();
    (columns, rows)
}

/// Fourteen sample invoices for the read-only production grid.
fn invoice_rows() -> (Vec<ColumnMeta>, Vec<Row>) {
    let columns = vec![
        col_meta("id", "int8"),
        col_meta("customer_id", "int8"),
        col_meta("number", "text"),
        col_meta("status", "text"),
        col_meta("amount_due", "numeric(12,2)"),
        col_meta("currency", "char(3)"),
        col_meta("issued_at", "timestamptz"),
    ];
    let raw: [InvoiceRow; 14] = [
        (
            11902,
            3187,
            Some("INV-2026-11902"),
            "open",
            "184.50",
            "GBP",
            "27/11/2026 21:43",
        ),
        (
            11901,
            918,
            Some("INV-2026-11901"),
            "paid",
            "1240.00",
            "GBP",
            "27/11/2026 21:16",
        ),
        (
            11900,
            1456,
            Some("INV-2026-11900"),
            "paid",
            "312.75",
            "GBP",
            "27/11/2026 20:42",
        ),
        (
            11899,
            604,
            Some("INV-2026-11899"),
            "paid",
            "76.40",
            "GBP",
            "27/11/2026 19:49",
        ),
        (
            11898,
            2215,
            Some("INV-2026-11898"),
            "open",
            "455.10",
            "EUR",
            "27/11/2026 19:13",
        ),
        (
            11897,
            1789,
            Some("INV-2026-11897"),
            "paid",
            "89.00",
            "USD",
            "27/11/2026 18:58",
        ),
        (
            11896,
            442,
            Some("INV-2026-11896"),
            "paid",
            "2018.35",
            "GBP",
            "27/11/2026 18:21",
        ),
        (
            11895,
            2930,
            Some("INV-2026-11895"),
            "paid",
            "64.90",
            "EUR",
            "27/11/2026 18:03",
        ),
        (
            11894,
            1675,
            Some("INV-2026-11894"),
            "void",
            "0.00",
            "GBP",
            "27/11/2026 17:47",
        ),
        (
            11893,
            2871,
            Some("INV-2026-11893"),
            "overdue",
            "47.20",
            "EUR",
            "12/11/2026 10:05",
        ),
        (
            11892,
            3011,
            Some("INV-2026-11892"),
            "overdue",
            "1325.00",
            "GBP",
            "11/11/2026 16:30",
        ),
        (
            11891,
            2044,
            None,
            "open",
            "92.00",
            "EUR",
            "10/11/2026 09:12",
        ),
        (
            11890,
            3102,
            Some("INV-2026-11890"),
            "paid",
            "59.99",
            "USD",
            "09/11/2026 14:55",
        ),
        (
            11889,
            3190,
            Some("INV-2026-11889"),
            "overdue",
            "128.00",
            "GBP",
            "08/11/2026 11:20",
        ),
    ];
    let rows = raw
        .iter()
        .map(|(id, cust, number, status, due, cur, at)| Row {
            cells: vec![
                TypedValue::Int(*id),
                TypedValue::Int(*cust),
                opt_text(*number),
                TypedValue::Text((*status).to_string()),
                dec(due),
                TypedValue::Text((*cur).to_string()),
                TypedValue::Timestamp((*at).to_string()),
            ],
        })
        .collect();
    (columns, rows)
}

fn page(columns: Vec<ColumnMeta>, rows: Vec<Row>, ms: u64) -> BrowsePage {
    BrowsePage {
        columns,
        rows,
        page_size: 50,
        page_offset: 0,
        has_more: true,
        elapsed_ms: ms,
        performance_warning: None,
    }
}

fn key_meta(ns: &str, table: &str) -> TableMeta {
    TableMeta {
        namespace: ns.to_string(),
        name: table.to_string(),
        kind: SchemaObjectKind::Table,
        columns: Vec::new(),
        primary_key_columns: vec!["id".to_string()],
        indexes: Vec::new(),
        foreign_keys: Vec::new(),
        ddl: None,
        ddl_warning: None,
        supports_rowid_fallback: false,
    }
}

fn aws_account() -> CloudAccount {
    CloudAccount {
        id: Uuid::from_u128(0xacc0),
        provider: CloudProvider::Aws,
        display_name: "Acme AWS".to_string(),
        profile_selector: "acme-sso".to_string(),
        scope_id: Some("000000000000".to_string()),
        secondary_scope: Some("eu-west-2".to_string()),
        credential_ref: None,
        principal_summary: None,
        last_verified_at: None,
        created_at: Utc::now(),
    }
}

fn gcp_account() -> CloudAccount {
    CloudAccount {
        id: Uuid::from_u128(0xacc1),
        provider: CloudProvider::Gcp,
        display_name: "Acme analytics".to_string(),
        profile_selector: "analyst@example.com".to_string(),
        scope_id: Some("acme-analytics".to_string()),
        secondary_scope: None,
        credential_ref: None,
        principal_summary: None,
        last_verified_at: None,
        created_at: Utc::now(),
    }
}

fn resource(
    name: &str,
    kind: DiscoveredResourceKind,
    engine: Option<&str>,
    host: Option<&str>,
    port: Option<u16>,
    private_only: bool,
) -> DiscoveredResource {
    DiscoveredResource {
        provider: CloudProvider::Aws,
        resource_id: format!("acme-{name}"),
        display_name: name.to_string(),
        resource_kind: kind,
        engine_hint: engine.map(str::to_string),
        host: host.map(str::to_string),
        port,
        region_or_zone: Some("eu-west-2".to_string()),
        private_only,
        notes: None,
    }
}

impl StudioShell {
    fn pd_reset_globals(&mut self, cx: &mut gpui_kit::Context<Self>) {
        cx.set_global(ConnectionsUi::default());
        cx.set_global(ActivityUi::default());
        self.vm.connecting.clear();
        self.vm.cloud = Default::default();
        self.vm.tabs.clear();
        self.vm.active_tab_id = None;
        self.vm.modal = None;
        self.vm.explorer = Default::default();
        self.vm.show_inspector = true;
    }

    fn pd_base(&mut self, cx: &mut gpui_kit::Context<Self>) {
        self.pd_reset_globals(cx);
        let profiles = sample_profiles();
        self.vm.selected_profile_id = Some(profiles[0].id);
        self.vm.active_profile_ids = vec![profiles[0].id];
        self.vm.profiles = profiles;
    }

    /// Settings with the sample agents, and helpers matching the canvas (two missing).
    fn pd_settings(
        &mut self,
        _window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
        helpers_first: bool,
    ) {
        self.pd_base(cx);
        self.vm.route = Some(AppRoute::Settings);
        preview_settings_helpers_first(cx, helpers_first);
        for h in &mut self.vm.helpers {
            let missing = matches!(h.helper_id.as_str(), "session-manager-plugin" | "az");
            h.installed = !missing;
            h.verified = !missing;
            h.path = (!missing).then(|| {
                PathBuf::from(if h.helper_id == "ssh" {
                    "/usr/bin/ssh".to_string()
                } else {
                    format!("/opt/homebrew/bin/{}", h.helper_id)
                })
            });
        }
    }

    /// The connection check for `orders-db`, opened from Connections.
    fn pd_check(
        &mut self,
        _window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
        state: CheckState,
    ) {
        self.pd_base(cx);
        self.vm.route = Some(AppRoute::CloudAccounts);
        let mut target = self.vm.profiles[0].clone();
        if let Some(TransportHop::Ssh { host, .. }) = target.transport.hops.first_mut() {
            *host = "bastion.eu-west-2".to_string();
        }
        cx.set_global(DiagnosticsOrigin { from_wizard: false });
        cx.set_global(DiagnosticsTarget(Some(target)));
        self.vm.diagnostics.running = state == CheckState::Running;
        self.vm.diagnostics.exported_path = None;
        self.vm.diagnostics.report =
            (state != CheckState::Running).then(|| check_report(state == CheckState::FailedTls));
        self.vm.modal = Some(ModalKind::Diagnostics);
    }

    /// The connection dialog after pasting a PostgreSQL string, adjusted by `edit`.
    fn pd_wizard(
        &mut self,
        window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
        edit: fn(&mut ConnectionWizardDraft),
    ) {
        self.pd_reset_globals(cx);
        self.vm.route = Some(AppRoute::Ask);
        let mut d = ConnectionWizardDraft {
            name: "orders-db".to_string(),
            engine: EngineKind::Postgres,
            environment: Environment::Staging,
            host: "db.internal".to_string(),
            port: "5432".to_string(),
            database: "orders".to_string(),
            username: "app_user".to_string(),
            transport_kind: TransportKindChoice::Ssh,
            ssh_host: "bastion.eu-west-2".to_string(),
            ssh_port: "22".to_string(),
            ssh_user: "ec2-user".to_string(),
            ..ConnectionWizardDraft::default()
        };
        edit(&mut d);
        self.preview_wizard(
            d,
            Some((
                true,
                "Filled 6 fields from the string. The password is kept for this session only."
                    .to_string(),
            )),
            window,
            cx,
        );
    }

    /// Connects `pid` in the explorer with the sample `public` schema.
    fn pd_explorer(&mut self, pid: Uuid, ns: &str) {
        self.vm.selected_profile_id = Some(pid);
        self.vm.active_profile_ids = vec![pid];
        self.vm.explorer.namespaces.insert(
            pid,
            vec![NamespaceMeta {
                name: ns.to_string(),
                is_system: false,
            }],
        );
        self.vm
            .explorer
            .objects
            .insert((pid, ns.to_string()), public_objects(ns));
    }

    /// The orders grid with a second, unsaved SQL tab beside it.
    fn pd_grid(&mut self, _window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.pd_base(cx);
        let orders = self.vm.profiles[0].id;
        self.pd_explorer(orders, "public");
        let (columns, rows) = order_rows();
        let mut tab = OpenWorkspaceTab::new_table(orders, "public".into(), "orders".into(), 50);
        tab.browse_page = Some(page(columns, rows, 38));
        tab.table_meta = Some(key_meta("public", "orders"));
        tab.sort_by = Some(("created_at".to_string(), SortDirection::Desc));
        tab.selected_cell = Some((2, 4));
        let mut sql = OpenWorkspaceTab::new_sql(orders, 2);
        sql.title = "Revenue by region.sql".to_string();
        sql.dirty = true;
        self.vm.active_tab_id = Some(tab.id);
        self.vm.tabs = vec![tab, sql];
        self.vm.route = Some(AppRoute::Workspace);
    }

    /// Two staged edits on the orders grid, with the drawer open.
    fn pd_pending(&mut self, window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.pd_grid(window, cx);
        let text = |s: &str| TypedValue::Text(s.to_string());
        let update = |id: i64, col: &str, was: TypedValue, now: TypedValue| PendingEdit {
            id: Uuid::new_v4(),
            namespace: "public".to_string(),
            table: "orders".to_string(),
            op: EditOp::Update {
                key: RowKey {
                    columns: vec![("id".to_string(), TypedValue::Int(id))],
                },
                original_values: vec![(col.to_string(), was)],
                new_values: vec![(col.to_string(), now)],
            },
            conflict: None,
        };
        let tab = &mut self.vm.tabs[0];
        tab.pending_edits
            .push(update(12479, "status", text("pending"), text("paid")));
        tab.pending_edits
            .push(update(12476, "total", dec("312.75"), dec("321.75")));
        tab.show_pending_panel = true;
        tab.dirty = true;
    }

    /// Production invoices: browse-only with the lock banner.
    fn pd_read_only(&mut self, _window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.pd_base(cx);
        let prod = self.vm.profiles[1].id;
        self.pd_explorer(prod, "public");
        let (columns, rows) = invoice_rows();
        let mut tab = OpenWorkspaceTab::new_table(prod, "public".into(), "invoices".into(), 50);
        let mut p = page(columns, rows, 41);
        p.has_more = true;
        tab.browse_page = Some(p);
        tab.table_meta = Some(key_meta("public", "invoices"));
        tab.sort_by = Some(("issued_at".to_string(), SortDirection::Desc));
        tab.selected_cell = Some((2, 4));
        self.vm.active_tab_id = Some(tab.id);
        self.vm.tabs = vec![tab];
        self.vm.route = Some(AppRoute::Workspace);
    }

    /// The orders grid while the first page is still loading.
    fn pd_loading(&mut self, window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.pd_grid(window, cx);
        let tab = &mut self.vm.tabs[0];
        let (columns, _) = order_rows();
        tab.browse_page = None;
        tab.selected_cell = None;
        let mut meta = key_meta("public", "orders");
        meta.columns = columns
            .iter()
            .enumerate()
            .map(|(i, c)| ColumnSchema {
                name: c.name.clone(),
                data_type: c.type_name.clone(),
                nullable: true,
                default_expr: None,
                is_primary_key: i == 0,
                is_unique: false,
                comment: None,
                ordinal: i + 1,
            })
            .collect();
        tab.table_meta = Some(meta);
    }

    /// PostgreSQL `public.customers` structure, with or without keys and indexes.
    fn pd_structure_pg(
        &mut self,
        _window: &mut Window,
        cx: &mut gpui_kit::Context<Self>,
        keyed: bool,
    ) {
        self.pd_base(cx);
        let orders = self.vm.profiles[0].id;
        self.pd_explorer(orders, "public");
        let col = |name: &str, ty: &str, nullable: bool, default: Option<&str>, ord| ColumnSchema {
            name: name.to_string(),
            data_type: ty.to_string(),
            nullable,
            default_expr: default.map(str::to_string),
            is_primary_key: keyed && name == "id",
            is_unique: keyed && name == "email",
            comment: None,
            ordinal: ord,
        };
        let columns = vec![
            col(
                "id",
                "bigint",
                false,
                Some("generated always as identity"),
                1,
            ),
            col("email", "text", false, None, 2),
            col("full_name", "text", false, None, 3),
            col("company", "text", true, None, 4),
            col("region_code", "text", true, None, 5),
            col("marketing_opt_in", "boolean", false, Some("false"), 6),
            col("created_at", "timestamptz", false, Some("now()"), 7),
            col("updated_at", "timestamptz", true, None, 8),
        ];
        let index = |name: &str, cols: &str, unique: bool, primary: bool| IndexMeta {
            name: name.to_string(),
            columns: vec![cols.to_string()],
            is_unique: unique,
            is_primary: primary,
            definition: Some(format!(
                "CREATE {}INDEX {name} ON public.customers USING btree ({cols})",
                if unique { "UNIQUE " } else { "" }
            )),
        };
        let mut data = OpenWorkspaceTab::new_table(orders, "public".into(), "orders".into(), 50);
        let (c, r) = order_rows();
        data.browse_page = Some(page(c, r, 38));
        let mut tab = OpenWorkspaceTab::new_table(orders, "public".into(), "customers".into(), 50);
        tab.kind = TabKind::Structure;
        tab.table_meta = Some(TableMeta {
            namespace: "public".to_string(),
            name: "customers".to_string(),
            kind: SchemaObjectKind::Table,
            columns,
            primary_key_columns: if keyed {
                vec!["id".to_string()]
            } else {
                Vec::new()
            },
            indexes: if keyed {
                vec![
                    index("customers_pkey", "id", true, true),
                    index("customers_email_key", "email", true, false),
                    index("customers_region_code_idx", "region_code", false, false),
                ]
            } else {
                Vec::new()
            },
            foreign_keys: vec![ForeignKeyMeta {
                name: "customers_region_code_fkey".to_string(),
                columns: vec!["region_code".to_string()],
                referenced_namespace: Some("public".to_string()),
                referenced_table: "regions".to_string(),
                referenced_columns: vec!["code".to_string()],
                on_delete: Some("SET NULL".to_string()),
                on_update: None,
            }],
            ddl: None,
            ddl_warning: None,
            supports_rowid_fallback: false,
        });
        self.vm.active_tab_id = Some(tab.id);
        self.vm.tabs = vec![data, tab];
        self.vm.route = Some(AppRoute::Workspace);
    }

    fn pd_activity(&mut self, _window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.pd_base(cx);
        self.vm.route = Some(AppRoute::QueryHistory);
        let now = Utc::now();
        let p = |i: usize| (self.vm.profiles[i].id, self.vm.profiles[i].name.clone());
        let entry = |(profile_id, profile_name): (Uuid, String),
                     ago_min: i64,
                     ms: u64,
                     status: QueryStatus,
                     rows: Option<u64>,
                     sql: Option<&str>,
                     source: Option<QuerySource>,
                     access: Option<QueryAccess>| QueryHistoryEntry {
            id: Uuid::new_v4(),
            profile_id,
            profile_name,
            executed_at: now - Duration::minutes(ago_min),
            duration_ms: ms,
            status,
            rows_affected_or_returned: rows,
            statement_hash: "h".to_string(),
            sql_text: sql.map(str::to_string),
            favourite: false,
            source,
            access,
        };
        let claude = Some(QuerySource::Agent(AgentKind::ClaudeCode));
        let codex = Some(QuerySource::Agent(AgentKind::CodexCli));
        let you = Some(QuerySource::User);
        let read = Some(QueryAccess::Read);
        let write = Some(QueryAccess::Write);
        self.vm.history = vec![
            entry(
                p(0),
                2,
                42,
                QueryStatus::Completed,
                Some(7),
                Some(
                    "SELECT r.name, sum(o.total) AS revenue FROM orders o JOIN regions r ON r.id = o.region_id GROUP BY r.name ORDER BY revenue DESC",
                ),
                claude,
                read,
            ),
            entry(
                p(0),
                9,
                0,
                QueryStatus::Cancelled,
                None,
                Some("UPDATE customers SET email = lower(email) WHERE email <> lower(email)"),
                you,
                write,
            ),
            entry(
                p(1),
                20,
                118,
                QueryStatus::Completed,
                Some(24),
                None,
                you,
                read,
            ),
            entry(
                p(0),
                35,
                6,
                QueryStatus::Failed,
                None,
                Some("SELECT count(*) FROM order_item WHERE shipped_at IS NULL"),
                codex,
                read,
            ),
            entry(
                p(3),
                60 * 26,
                12,
                QueryStatus::Completed,
                Some(1),
                Some("UPDATE accounts SET owner_id = 42 WHERE id = 1031"),
                you,
                write,
            ),
            // Recorded before source and access were tracked: no chip, no guess.
            entry(
                p(2),
                60 * 24 * 3,
                3,
                QueryStatus::Completed,
                Some(14),
                Some("SELECT name, type FROM sqlite_master WHERE type = 'table' ORDER BY name"),
                None,
                None,
            ),
        ];
    }

    fn pd_connections(&mut self, _window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.pd_base(cx);
        self.vm.route = Some(AppRoute::CloudAccounts);
        let aws = aws_account();
        let gcp = gcp_account();
        self.vm.cloud.verified_identities.insert(
            aws.id,
            CloudIdentityInfo {
                provider: CloudProvider::Aws,
                principal: "arn:aws:sts::000000000000:assumed-role/ReadOnlyAnalyst/analyst"
                    .to_string(),
                account_or_project: Some("000000000000".to_string()),
                expires_at: None,
                auth_source: "AWS IAM Identity Center (SSO)".to_string(),
            },
        );
        self.vm.cloud.verified_identities.insert(
            gcp.id,
            CloudIdentityInfo {
                provider: CloudProvider::Gcp,
                principal: "analyst@example.com".to_string(),
                account_or_project: Some("acme-analytics".to_string()),
                expires_at: None,
                auth_source: "gcloud CLI + Application Default Credentials (ADC)".to_string(),
            },
        );
        self.vm.cloud.accounts = vec![aws, gcp];
        self.vm.cloud.selected_provider = Some(CloudProvider::Aws);
    }

    fn pd_cloud_picker(&mut self, _window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.pd_base(cx);
        self.vm.route = Some(AppRoute::CloudAccounts);
        let aws = aws_account();
        self.vm.cloud.verified_identities.insert(
            aws.id,
            CloudIdentityInfo {
                provider: CloudProvider::Aws,
                principal: "arn:aws:sts::000000000000:assumed-role/ReadOnly/analyst".to_string(),
                account_or_project: Some("000000000000".to_string()),
                expires_at: None,
                auth_source: "AWS SSO".to_string(),
            },
        );
        self.vm.cloud.discovered_dbs = vec![
            resource(
                "orders-staging",
                DiscoveredResourceKind::DatabaseInstance,
                Some("RDS PostgreSQL 16.4"),
                Some("orders-staging.abc123.eu-west-2.rds.example.com"),
                Some(5432),
                true,
            ),
            resource(
                "catalogue",
                DiscoveredResourceKind::DatabaseCluster,
                Some("Aurora MySQL 3.05"),
                Some("catalogue.cluster-abc123.eu-west-2.rds.example.com"),
                Some(3306),
                false,
            ),
        ];
        self.vm.cloud.discovered_jumps = vec![resource(
            "jump-euw2",
            DiscoveredResourceKind::SsmManagedNode,
            None,
            None,
            None,
            true,
        )];
        let ui = cx.default_global::<ConnectionsUi>();
        ui.discovery_account = Some(aws.id);
        ui.picker_account = Some(aws.id);
        self.vm.cloud.accounts = vec![aws, gcp_account()];
        self.vm.cloud.selected_provider = Some(CloudProvider::Aws);
        self.vm.modal = Some(ModalKind::CloudPicker);
    }

    fn pd_structure(&mut self, _window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.pd_base(cx);
        let shop_profile = shop_profile();
        let shop = shop_profile.id;
        self.vm.profiles.push(shop_profile);
        self.vm.active_profile_ids = vec![shop];
        self.vm.selected_profile_id = Some(shop);
        self.vm.explorer.namespaces.insert(
            shop,
            vec![NamespaceMeta {
                name: "shop".to_string(),
                is_system: false,
            }],
        );
        self.vm.explorer.objects.insert(
            (shop, "shop".to_string()),
            ["customers", "orders", "order_items", "products"]
                .iter()
                .map(|n| SchemaObject {
                    namespace: "shop".to_string(),
                    name: (*n).to_string(),
                    kind: SchemaObjectKind::Table,
                    approx_row_count: None,
                })
                .collect(),
        );
        let col = |name: &str, ty: &str, pk: bool, nullable: bool, ordinal| ColumnSchema {
            name: name.to_string(),
            data_type: ty.to_string(),
            nullable,
            default_expr: None,
            is_primary_key: pk,
            is_unique: false,
            comment: None,
            ordinal,
        };
        let mut tab = OpenWorkspaceTab::new_table(shop, "shop".into(), "customers".into(), 100);
        tab.kind = TabKind::Structure;
        tab.table_meta = Some(TableMeta {
            namespace: "shop".to_string(),
            name: "customers".to_string(),
            kind: SchemaObjectKind::Table,
            columns: vec![
                col("id", "bigint", true, false, 1),
                col("email", "varchar(255)", false, false, 2),
                col("region_code", "char(2)", false, true, 3),
            ],
            primary_key_columns: vec!["id".to_string()],
            indexes: vec![IndexMeta {
                name: "PRIMARY".to_string(),
                columns: vec!["id".to_string()],
                is_unique: true,
                is_primary: true,
                definition: None,
            }],
            foreign_keys: vec![ForeignKeyMeta {
                name: "fk_customers_region".to_string(),
                columns: vec!["region_code".to_string()],
                referenced_namespace: Some("shop".to_string()),
                referenced_table: "regions".to_string(),
                referenced_columns: vec!["code".to_string()],
                on_delete: Some("RESTRICT".to_string()),
                on_update: None,
            }],
            ddl: None,
            ddl_warning: Some(
                "MySQL/MariaDB DDL statements trigger an implicit commit and cannot be rolled back."
                    .to_string(),
            ),
            supports_rowid_fallback: false,
        });
        self.vm.active_tab_id = Some(tab.id);
        self.vm.tabs = vec![tab];
        self.vm.route = Some(AppRoute::Workspace);
    }
}

//! Offscreen preview scenarios for the data and connections parity work (feature `preview`).
//!
//! Same rules as `preview.rs`: clearly fictitious sample data ("Acme" databases) injected
//! into the view model, never reachable from the shipped app. Page-local globals are reset at
//! the start of every scenario here, because globals outlive the preview windows.

use super::StudioShell;
use super::activity::{ActivityFilter, ActivityUi};
use super::cloud::{ConnectionsUi, PickedResource};
use crate::state::{AppRoute, ModalKind, OpenWorkspaceTab};
use chrono::{Duration, Utc};
use ds_domain::{
    AgentKind, CloudAccount, CloudIdentityInfo, CloudProvider, ColumnMeta, ColumnSchema,
    ConnectProgress, ConnectionProfile, DiscoveredResource, DiscoveredResourceKind, EditOp,
    EngineKind, Environment, ForeignKeyMeta, IndexMeta, NamespaceMeta, PendingEdit, QueryAccess,
    QueryHistoryEntry, QuerySource, QueryStatus, Row, RowKey, SchemaObject, SchemaObjectKind,
    TabKind, TableMeta, TransportHop, TypedValue,
};
use ds_engine::BrowsePage;
use gpui_kit::Window;
use std::path::PathBuf;
use uuid::Uuid;

/// Same shape as `preview::Setup`.
pub(super) type DataSetup = fn(&mut StudioShell, &mut Window, &mut gpui_kit::Context<StudioShell>);

/// `(name, dark, width, height, setup)` for each scenario, appended after the shared ones.
pub(super) fn scenarios() -> Vec<(&'static str, bool, f32, f32, DataSetup)> {
    let list: [(&'static str, bool, DataSetup); 14] = [
        ("41-activity-sources", false, |s, w, cx| {
            s.pd_activity(w, cx)
        }),
        ("42-activity-production-filter", false, |s, w, cx| {
            s.pd_activity(w, cx);
            cx.default_global::<ActivityUi>().filter = ActivityFilter::Production;
        }),
        ("43-connections-connecting-expired", false, |s, w, cx| {
            s.pd_connections(w, cx)
        }),
        ("44-connections-delete-confirm", false, |s, w, cx| {
            s.pd_connections(w, cx);
            s.vm.connecting.clear();
            let id = s.vm.profiles[0].id;
            cx.default_global::<ConnectionsUi>().confirm_delete = Some(id);
        }),
        ("45-cloud-picker-populated", false, |s, w, cx| {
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
        ("49-structure-mysql", false, |s, w, cx| {
            s.pd_structure(w, cx)
        }),
        ("50-data-pending-drawer", false, |s, w, cx| {
            s.pd_pending(w, cx)
        }),
        ("61-dark-activity-sources", true, |s, w, cx| {
            s.pd_activity(w, cx)
        }),
        (
            "62-dark-connections-connecting-expired",
            true,
            |s, w, cx| s.pd_connections(w, cx),
        ),
        ("63-dark-cloud-picker-populated", true, |s, w, cx| {
            s.pd_cloud_picker(w, cx);
            cx.default_global::<ConnectionsUi>().picked = Some(PickedResource::Database(0));
        }),
        ("64-dark-structure-mysql", true, |s, w, cx| {
            s.pd_structure(w, cx)
        }),
    ];
    list.into_iter()
        .map(|(name, dark, setup)| (name, dark, 1320.0, 840.0, setup))
        .collect()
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
    let shop = ConnectionProfile::new_network(
        "shop-mysql",
        EngineKind::Mysql,
        "shop.dev.example.com",
        3306,
        "shop",
        "app",
        Environment::Dev,
    );
    let local =
        ConnectionProfile::new_sqlite("analytics-local", PathBuf::from("/tmp/acme.sqlite3"));
    vec![orders, prod, shop, local]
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
    }

    fn pd_base(&mut self, cx: &mut gpui_kit::Context<Self>) {
        self.pd_reset_globals(cx);
        let profiles = sample_profiles();
        self.vm.selected_profile_id = Some(profiles[0].id);
        self.vm.active_profile_ids = vec![profiles[1].id];
        self.vm.profiles = profiles;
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
                p(2),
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
                p(3),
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
        self.vm.active_profile_ids = vec![self.vm.profiles[3].id];
        self.vm.connecting.insert(
            self.vm.profiles[0].id,
            Some(ConnectProgress {
                index: 1,
                total: 3,
                label: "Opening SSH tunnel".to_string(),
            }),
        );
        let aws = aws_account();
        let gcp = gcp_account();
        cx.default_global::<ConnectionsUi>().expired.insert(
            aws.id,
            (
                "The sign-in for this account has expired.".to_string(),
                None,
            ),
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
        let shop = self.vm.profiles[2].id;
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

    fn pd_pending(&mut self, _window: &mut Window, cx: &mut gpui_kit::Context<Self>) {
        self.pd_base(cx);
        let orders = self.vm.profiles[0].id;
        self.vm.active_profile_ids = vec![orders];
        self.vm.selected_profile_id = Some(orders);
        let text = |s: &str| TypedValue::Text(s.to_string());
        let columns = ["id", "email", "region_code"]
            .iter()
            .map(|n| ColumnMeta {
                name: (*n).to_string(),
                type_name: "text".to_string(),
                nullable: Some(false),
            })
            .collect();
        let rows = (1..=6)
            .map(|i| Row {
                cells: vec![
                    TypedValue::Int(i),
                    text(&format!("customer{i}@example.com")),
                    text("GB"),
                ],
            })
            .collect();
        let mut tab = OpenWorkspaceTab::new_table(orders, "public".into(), "customers".into(), 100);
        tab.browse_page = Some(BrowsePage {
            columns,
            rows,
            page_size: 100,
            page_offset: 0,
            has_more: false,
            elapsed_ms: 12,
            performance_warning: None,
        });
        tab.table_meta = Some(TableMeta {
            namespace: "public".to_string(),
            name: "customers".to_string(),
            kind: SchemaObjectKind::Table,
            columns: Vec::new(),
            primary_key_columns: vec!["id".to_string()],
            indexes: Vec::new(),
            foreign_keys: Vec::new(),
            ddl: None,
            ddl_warning: None,
            supports_rowid_fallback: false,
        });
        tab.pending_edits.push(PendingEdit {
            id: Uuid::new_v4(),
            namespace: "public".to_string(),
            table: "customers".to_string(),
            op: EditOp::Update {
                key: RowKey {
                    columns: vec![("id".to_string(), TypedValue::Int(2))],
                },
                original_values: vec![("email".to_string(), text("customer2@example.com"))],
                new_values: vec![("email".to_string(), text("c2@example.com"))],
            },
            conflict: None,
        });
        tab.show_pending_panel = true;
        tab.dirty = true;
        self.vm.active_tab_id = Some(tab.id);
        self.vm.tabs = vec![tab];
        self.vm.route = Some(AppRoute::Workspace);
    }
}

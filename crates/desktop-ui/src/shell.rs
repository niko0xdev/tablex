//! Main Astryx Native GPUI shell for Database Studio.
//!
//! Wires all P0 screens (UI01–UI16) to real `AppServices` asynchronously on the Tokio runtime,
//! ensuring zero SQL execution inside GPUI render callbacks and clean shutdown of helpers.

use chrono::Utc;
use ds_cloud::run_staged_diagnostics;
use ds_db_core::{analyze_destructive_sql, synthesize_table_ddl};
use ds_design_system::{
    AstryxTokens, SemanticTone, cell_inspector_panel, diagnostic_stage_row, env_badge, keycap,
    layout, radii, section_header, state_banner, status_pill,
};
use ds_domain::{
    AuthMethod, CloudAccount, CloudProvider, ConnectionProfile, EditOp, EngineKind, Environment,
    ExecuteOptions, PendingEdit, RowKey, SecretString, SortDirection, TabKind, TableBrowseQuery,
    ThemeMode, TlsMode, ToolchainSupervisor, TypedValue, UiDensity, WorkspaceTab,
};
use ds_engine::{AppServices, ExportFormat, ExportOptions};
use gpui_kit::component::{
    Disableable as _,
    button::{Button, ButtonVariants as _},
    input::{Editor, EditorState, Input, InputEvent, InputState},
};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, KeyBinding, Menu,
    MenuItem, ParentElement as _, Render, SharedString, Styled as _, Subscription, Window,
    WindowBounds, WindowOptions, actions, div, prelude::FluentBuilder as _, px, size,
};
use std::sync::Arc;
use tokio::runtime::Handle as TokioHandle;
use uuid::Uuid;

use crate::state::{
    AppRoute, AppViewModel, ConnectionWizardDraft, OpenWorkspaceTab, TransportKindChoice, WizardTab,
};

actions!(
    database_studio,
    [
        OpenCommandPalette,
        NewConnection,
        NewSqlTab,
        CloseActiveTab,
        RunCurrentStatement,
        RunAllStatements,
        SaveSqlDraft,
        ToggleSidebar,
        ToggleInspector,
        SwitchToWorkspace,
        SwitchToCloud,
        SwitchToSettings,
        QuitApp,
    ]
);

pub struct StudioShell {
    services: Arc<AppServices>,
    tokio: TokioHandle,
    vm: AppViewModel,
    // Reusable controlled input entities
    sql_input: Entity<EditorState>,
    profile_search_input: Entity<InputState>,
    palette_input: Entity<InputState>,
    cell_edit_input: Entity<InputState>,
    filter_input: Entity<InputState>,
    // Wizard input entities
    wiz_name: Entity<InputState>,
    wiz_host: Entity<InputState>,
    wiz_port: Entity<InputState>,
    wiz_db: Entity<InputState>,
    wiz_user: Entity<InputState>,
    wiz_pass: Entity<InputState>,
    wiz_sqlite: Entity<InputState>,
    wiz_transport_target: Entity<InputState>,
    // Cloud account creation input entities
    cloud_name: Entity<InputState>,
    cloud_selector: Entity<InputState>,
    cloud_scope: Entity<InputState>,
    cloud_secondary: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl StudioShell {
    pub fn new(
        services: Arc<AppServices>,
        tokio: TokioHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = services.repo.load_settings().unwrap_or_default();
        let profiles = services.repo.list_profiles().unwrap_or_default();
        let cloud_accounts = services.repo.list_cloud_accounts().unwrap_or_default();
        let history = services
            .repo
            .list_history(None, None, 100)
            .unwrap_or_default();

        let sql_input = cx.new(|cx| {
            EditorState::new(window, cx).language("sql").placeholder(
                "-- Write SQL here. Cmd+Return runs current statement; Cmd+S saves draft only.",
            )
        });
        let profile_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filter connections..."));
        let palette_input = cx
            .new(|cx| InputState::new(window, cx).placeholder("Jump to connection or command..."));
        let cell_edit_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("New value (empty = empty text)"));
        let filter_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Quick filter (WHERE expression)...")
        });

        let wiz_name = cx.new(|cx| InputState::new(window, cx).placeholder("e.g. Local Analytics"));
        let wiz_host = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("db.internal.example.com");
            s.set_value("127.0.0.1", window, cx);
            s
        });
        let wiz_port = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("5432");
            s.set_value("5432", window, cx);
            s
        });
        let wiz_db = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("postgres");
            s.set_value("postgres", window, cx);
            s
        });
        let wiz_user = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("postgres");
            s.set_value("postgres", window, cx);
            s
        });
        let wiz_pass = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Password (session-only unless Remember checked)")
        });
        let wiz_sqlite =
            cx.new(|cx| InputState::new(window, cx).placeholder("/path/to/database.sqlite3"));
        let wiz_transport_target = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("SSH host / SSM instance ID / Cloud SQL conn name / Bastion")
        });

        let cloud_name =
            cx.new(|cx| InputState::new(window, cx).placeholder("Display name (e.g. AWS Prod)"));
        let cloud_selector = cx.new(|cx| {
            InputState::new(window, cx).placeholder("AWS profile / gcloud email / Azure account")
        });
        let cloud_scope = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("GCP Project ID / Azure Tenant ID / AWS Account")
        });
        let cloud_secondary = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("AWS Region (us-east-1) / Azure Subscription ID")
        });

        let mut subs = Vec::new();
        subs.push(
            cx.subscribe_in(&sql_input, window, |this, state, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = state.read(cx).value().to_string();
                    if let Some(tab) = this.active_tab_mut() {
                        tab.sql_text = text;
                        tab.dirty = true;
                    }
                    cx.notify();
                }
            }),
        );

        let mut vm = AppViewModel {
            route: Some(AppRoute::Workspace),
            settings,
            profiles,
            history,
            show_sidebar: true,
            show_inspector: true,
            ..Default::default()
        };
        vm.cloud.accounts = cloud_accounts;
        vm.cloud.selected_provider = Some(CloudProvider::Aws);

        let shell = Self {
            services: services.clone(),
            tokio: tokio.clone(),
            vm,
            sql_input,
            profile_search_input,
            palette_input,
            cell_edit_input,
            filter_input,
            wiz_name,
            wiz_host,
            wiz_port,
            wiz_db,
            wiz_user,
            wiz_pass,
            wiz_sqlite,
            wiz_transport_target,
            cloud_name,
            cloud_selector,
            cloud_scope,
            cloud_secondary,
            _subscriptions: subs,
        };

        // Detect installed official cloud/tunnel helpers asynchronously in background
        let toolchain = services.toolchain.clone();
        let handle = tokio.clone();
        cx.spawn(async move |this, cx| {
            let detected = handle
                .spawn(async move { toolchain.detect_all().await })
                .await
                .unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.vm.helpers = detected;
                cx.notify();
            });
        })
        .detach();

        shell
    }

    fn tokens(&self, window: &Window) -> AstryxTokens {
        let system_dark = matches!(
            window.appearance(),
            gpui_kit::WindowAppearance::Dark | gpui_kit::WindowAppearance::VibrantDark
        );
        AstryxTokens::resolve(self.vm.settings.theme, system_dark)
    }

    fn active_tab(&self) -> Option<&OpenWorkspaceTab> {
        let id = self.vm.active_tab_id?;
        self.vm.tabs.iter().find(|t| t.id == id)
    }

    fn active_tab_mut(&mut self) -> Option<&mut OpenWorkspaceTab> {
        let id = self.vm.active_tab_id?;
        self.vm.tabs.iter_mut().find(|t| t.id == id)
    }

    fn selected_profile(&self) -> Option<&ConnectionProfile> {
        let id = self.vm.selected_profile_id?;
        self.vm.profiles.iter().find(|p| p.id == id)
    }

    fn sync_wizard_from_inputs(&mut self, cx: &Context<Self>) {
        self.vm.wizard.name = self.wiz_name.read(cx).value().to_string();
        self.vm.wizard.host = self.wiz_host.read(cx).value().to_string();
        self.vm.wizard.port = self.wiz_port.read(cx).value().to_string();
        self.vm.wizard.database = self.wiz_db.read(cx).value().to_string();
        self.vm.wizard.username = self.wiz_user.read(cx).value().to_string();
        self.vm.wizard.password = self.wiz_pass.read(cx).value().to_string();
        self.vm.wizard.sqlite_path = self.wiz_sqlite.read(cx).value().to_string();
        let target = self.wiz_transport_target.read(cx).value().to_string();
        match self.vm.wizard.transport_kind {
            TransportKindChoice::Ssh => self.vm.wizard.ssh_host = target,
            TransportKindChoice::Socks5 => self.vm.wizard.socks_host = target,
            TransportKindChoice::Kubernetes => self.vm.wizard.kube_target = target,
            TransportKindChoice::AwsSsm => self.vm.wizard.aws_ssm_target = target,
            TransportKindChoice::GcpCloudSql => self.vm.wizard.gcp_connection_name = target,
            TransportKindChoice::GcpIapSsh => self.vm.wizard.gcp_vm_name = target,
            TransportKindChoice::AzureBastionSsh => self.vm.wizard.azure_bastion = target,
            TransportKindChoice::Direct => {}
        }
    }

    fn connect_profile(&mut self, profile: ConnectionProfile, cx: &mut Context<Self>) {
        let pid = profile.id;
        self.vm.selected_profile_id = Some(pid);
        self.vm.banner_error = None;
        self.vm.banner_info = Some(format!("Connecting to '{}'...", profile.name));
        cx.notify();

        let services = self.services.clone();
        let handle = self.tokio.clone();
        cx.spawn(async move |this, cx| {
            let res = handle
                .spawn(async move {
                    let conn = services
                        .orchestrator
                        .connect_profile(&profile, None)
                        .await?;
                    let namespaces = services
                        .metadata
                        .list_namespaces(pid, conn.generation, &conn.session, true)
                        .await?;
                    let mut first_objs = Vec::new();
                    let first_ns = namespaces.first().map(|n| n.name.clone());
                    if let Some(ref ns) = first_ns {
                        first_objs = services
                            .metadata
                            .list_objects(pid, conn.generation, ns, &conn.session, true)
                            .await
                            .unwrap_or_default();
                    }
                    Ok::<_, ds_domain::AppError>((conn, namespaces, first_ns, first_objs))
                })
                .await;

            let _ = this.update(cx, |this, cx| match res {
                Ok(Ok((conn, namespaces, first_ns, first_objs))) => {
                    if !this.vm.active_profile_ids.contains(&pid) {
                        this.vm.active_profile_ids.push(pid);
                    }
                    this.vm.explorer.namespaces.insert(pid, namespaces);
                    if let Some(ns) = first_ns {
                        this.vm.explorer.objects.insert((pid, ns), first_objs);
                    }
                    this.vm.banner_info = Some(format!(
                        "Connected to '{}' ({:?})",
                        conn.profile.name, conn.readonly_enforcement
                    ));
                    this.vm.route = Some(AppRoute::Workspace);
                    cx.notify();
                }
                Ok(Err(e)) => {
                    this.vm.banner_info = None;
                    this.vm.banner_error = Some((e.message, e.remediation.or(e.detail)));
                    cx.notify();
                }
                Err(e) => {
                    this.vm.banner_info = None;
                    this.vm.banner_error = Some((format!("Connection task failed: {e}"), None));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn disconnect_profile(&mut self, pid: Uuid, cx: &mut Context<Self>) {
        let services = self.services.clone();
        let handle = self.tokio.clone();
        cx.spawn(async move |this, cx| {
            let _ = handle
                .spawn(async move {
                    let _ = services.orchestrator.disconnect(pid).await;
                    services.metadata.invalidate_profile(pid).await;
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.vm.active_profile_ids.retain(|id| *id != pid);
                this.vm.explorer.namespaces.remove(&pid);
                this.vm.banner_info =
                    Some("Disconnected cleanly; tunnels & sessions released.".to_string());
                cx.notify();
            });
        })
        .detach();
    }

    fn open_table_tab(
        &mut self,
        profile_id: Uuid,
        namespace: String,
        table: String,
        cx: &mut Context<Self>,
    ) {
        let tab = OpenWorkspaceTab::new_table(
            profile_id,
            namespace.clone(),
            table.clone(),
            self.vm.settings.default_page_size,
        );
        let tab_id = tab.id;
        self.vm.tabs.push(tab);
        self.vm.active_tab_id = Some(tab_id);
        self.vm.route = Some(AppRoute::Workspace);
        self.reload_table_tab(tab_id, cx);
    }

    fn reload_table_tab(&mut self, tab_id: Uuid, cx: &mut Context<Self>) {
        let Some(tab) = self.vm.tabs.iter().find(|t| t.id == tab_id).cloned() else {
            return;
        };
        let (Some(ns), Some(table)) = (tab.namespace.clone(), tab.table.clone()) else {
            return;
        };
        let raw_filter = self.filter_input.read(cx).value().to_string();
        let pid = tab.profile_id;
        let services = self.services.clone();
        let handle = self.tokio.clone();

        cx.spawn(async move |this, cx| {
            let res = handle
                .spawn(async move {
                    let conn = services.orchestrator.get_active(pid).await.ok_or_else(|| {
                        ds_domain::AppError::new(
                            ds_domain::ErrorCategory::NetworkUnreachable,
                            "Connection is disconnected; reconnect to refresh table data.",
                        )
                    })?;
                    let meta = services
                        .metadata
                        .describe_table(pid, conn.generation, &ns, &table, &conn.session, false)
                        .await?;
                    let tie = meta.stable_key_columns().unwrap_or_default();
                    let query = TableBrowseQuery {
                        namespace: ns,
                        table,
                        filters: vec![],
                        raw_where: if raw_filter.trim().is_empty() {
                            None
                        } else {
                            Some(raw_filter)
                        },
                        sort_by: tab.sort_by,
                        tie_breaker_columns: tie,
                        page_size: tab.page_size,
                        page_offset: tab.page_offset,
                        keyset_after: None,
                    };
                    let page = services
                        .grid
                        .fetch_page(&conn.profile, &conn.session, conn.generation, &query)
                        .await?;
                    Ok::<_, ds_domain::AppError>((meta, page))
                })
                .await;

            let _ = this.update(cx, |this, cx| match res {
                Ok(Ok((meta, page))) => {
                    this.vm.last_query_ms = Some(page.elapsed_ms);
                    if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tab_id) {
                        t.table_meta = Some(meta);
                        t.browse_page = Some(page);
                        t.status_message = None;
                    }
                    cx.notify();
                }
                Ok(Err(e)) => {
                    this.vm.banner_error = Some((e.message, e.remediation));
                    cx.notify();
                }
                Err(e) => {
                    this.vm.banner_error = Some((format!("Table load failed: {e}"), None));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn execute_active_sql(&mut self, run_all: bool, bypass_confirm: bool, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab().cloned() else {
            return;
        };
        if tab.kind != TabKind::Sql {
            return;
        }
        let sql = self.sql_input.read(cx).value().to_string();
        if !bypass_confirm && let Some(warn) = analyze_destructive_sql(&sql) {
            self.vm.pending_destructive_confirm = Some(warn.reason);
            cx.notify();
            return;
        }
        self.vm.pending_destructive_confirm = None;

        let tab_id = tab.id;
        let pid = tab.profile_id;
        if let Some(t) = self.active_tab_mut() {
            t.running_query = true;
            t.sql_text = sql.clone();
        }
        cx.notify();

        let services = self.services.clone();
        let handle = self.tokio.clone();
        let row_cap = self.vm.settings.preview_row_cap;
        let byte_cap = self.vm.settings.preview_byte_cap_mb * 1024 * 1024;

        cx.spawn(async move |this, cx| {
            let res = handle
                .spawn(async move {
                    let conn = services.orchestrator.get_active(pid).await.ok_or_else(|| {
                        ds_domain::AppError::new(
                            ds_domain::ErrorCategory::NetworkUnreachable,
                            "Tab is disconnected; connect profile before executing SQL.",
                        )
                    })?;
                    let opts = ExecuteOptions {
                        preview_row_cap: row_cap,
                        preview_byte_cap: byte_cap,
                        timeout_secs: conn.profile.query_timeout_secs,
                        ..Default::default()
                    };
                    let result = services
                        .query
                        .execute_sql(
                            &conn.profile,
                            &conn.session,
                            conn.generation,
                            &sql,
                            Some(0),
                            run_all,
                            opts,
                        )
                        .await?;
                    let history = services
                        .repo
                        .list_history(None, None, 100)
                        .unwrap_or_default();
                    Ok::<_, ds_domain::AppError>((result, history))
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tab_id) {
                    t.running_query = false;
                    match res {
                        Ok(Ok((result, history))) => {
                            this.vm.last_query_ms = Some(result.metrics.elapsed_ms);
                            t.query_result = Some(result);
                            this.vm.history = history;
                        }
                        Ok(Err(e)) => {
                            this.vm.banner_error = Some((e.message, e.remediation));
                        }
                        Err(e) => {
                            this.vm.banner_error = Some((format!("Query failed: {e}"), None));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn cancel_active_sql(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else { return };
        let pid = tab.profile_id;
        let services = self.services.clone();
        let handle = self.tokio.clone();
        self.vm.banner_info = Some("Cancelling active query...".to_string());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let _ = handle
                .spawn(async move {
                    if let Some(conn) = services.orchestrator.get_active(pid).await {
                        let _ = conn.session.cancel_active().await;
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.vm.banner_info =
                    Some("Cancellation request sent to database server.".to_string());
                cx.notify();
            });
        })
        .detach();
    }

    fn stage_selected_cell_edit(&mut self, cx: &mut Context<Self>) {
        let new_text = self.cell_edit_input.read(cx).value().to_string();
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let (Some((row_idx, col_idx)), Some(page), Some(meta)) = (
            tab.selected_cell,
            tab.browse_page.as_ref(),
            tab.table_meta.as_ref(),
        ) else {
            return;
        };
        let Some(key_cols) = meta.stable_key_columns() else {
            self.vm.banner_error = Some((
                "Editing blocked: table has no primary key or non-null unique key.".to_string(),
                Some("Add a primary key or execute an explicit SQL UPDATE.".to_string()),
            ));
            cx.notify();
            return;
        };
        let Some(row) = page.rows.get(row_idx) else {
            return;
        };
        let Some(col) = page.columns.get(col_idx) else {
            return;
        };
        let Some(orig_val) = row.cells.get(col_idx).cloned() else {
            return;
        };
        if !orig_val.is_editable() {
            self.vm.banner_error = Some((
                format!("Column '{}' has opaque type and is read-only.", col.name),
                None,
            ));
            cx.notify();
            return;
        }

        let mut key_pairs = Vec::new();
        for kc in &key_cols {
            if let Some(idx) = page.columns.iter().position(|c| &c.name == kc)
                && let Some(v) = row.cells.get(idx)
            {
                key_pairs.push((kc.clone(), v.clone()));
            }
        }
        if key_pairs.is_empty() {
            self.vm.banner_error = Some((
                "Stable key columns are not present in current result projection.".to_string(),
                None,
            ));
            cx.notify();
            return;
        }

        let new_val = if new_text == "NULL" {
            TypedValue::Null
        } else {
            TypedValue::Text(new_text)
        };

        tab.pending_edits.push(PendingEdit {
            id: Uuid::new_v4(),
            namespace: meta.namespace.clone(),
            table: meta.name.clone(),
            op: EditOp::Update {
                key: RowKey { columns: key_pairs },
                original_values: vec![(col.name.clone(), orig_val)],
                new_values: vec![(col.name.clone(), new_val)],
            },
            conflict: None,
        });
        tab.show_pending_panel = true;
        tab.dirty = true;
        cx.notify();
    }

    fn commit_active_pending_edits(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab().cloned() else {
            return;
        };
        let Some(meta) = tab.table_meta.clone() else {
            return;
        };
        let mut queue = tab.pending_edits.clone();
        let tab_id = tab.id;
        let pid = tab.profile_id;
        let services = self.services.clone();
        let handle = self.tokio.clone();

        cx.spawn(async move |this, cx| {
            let res = handle
                .spawn(async move {
                    let conn = match services.orchestrator.get_active(pid).await {
                        Some(c) => c,
                        None => {
                            return (
                                Err(ds_domain::AppError::new(
                                    ds_domain::ErrorCategory::NetworkUnreachable,
                                    "Cannot commit: connection is offline.",
                                )),
                                queue,
                            );
                        }
                    };
                    let committed = services
                        .grid
                        .commit_pending_edits(&conn.profile, &meta, &conn.session, &mut queue)
                        .await;
                    (committed, queue)
                })
                .await;

            let _ = this.update(cx, |this, cx| match res {
                Ok((Ok(count), updated_q)) => {
                    if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tab_id) {
                        t.pending_edits = updated_q;
                        t.dirty = false;
                        t.show_pending_panel = false;
                    }
                    this.vm.banner_info = Some(format!("Committed {count} change(s) atomically."));
                    this.reload_table_tab(tab_id, cx);
                }
                Ok((Err(e), updated_q)) => {
                    if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tab_id) {
                        t.pending_edits = updated_q;
                        t.show_pending_panel = true;
                    }
                    this.vm.banner_error = Some((e.message, e.remediation));
                    cx.notify();
                }
                Err(e) => {
                    this.vm.banner_error = Some((format!("Commit task failed: {e}"), None));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn export_active_table(&mut self, format: ExportFormat, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab().cloned() else {
            return;
        };
        let (Some(ns), Some(table)) = (tab.namespace.clone(), tab.table.clone()) else {
            return;
        };
        let ext = match format {
            ExportFormat::Csv => "csv",
            ExportFormat::JsonArray => "json",
            ExportFormat::Ndjson => "ndjson",
        };
        let Some(dest) = rfd::FileDialog::new()
            .set_file_name(format!("{table}.{ext}"))
            .save_file()
        else {
            return;
        };
        let pid = tab.profile_id;
        let guard = self.vm.settings.safe_csv_formula_guard;
        let services = self.services.clone();
        let handle = self.tokio.clone();

        self.vm.banner_info = Some(format!("Streaming export to {}...", dest.display()));
        cx.notify();

        cx.spawn(async move |this, cx| {
            let dest_clone = dest.clone();
            let res = handle
                .spawn(async move {
                    let conn = services.orchestrator.get_active(pid).await.ok_or_else(|| {
                        ds_domain::AppError::new(
                            ds_domain::ErrorCategory::NetworkUnreachable,
                            "Connection is offline.",
                        )
                    })?;
                    let qtable = ds_db_core::qualify_table(conn.profile.engine, &ns, &table)?;
                    let sql = format!("SELECT * FROM {qtable}");
                    services
                        .io
                        .export_query_streaming(
                            &conn.session,
                            &sql,
                            &[],
                            &dest_clone,
                            ExportOptions {
                                format,
                                safe_csv_formula_guard: guard,
                                ..Default::default()
                            },
                        )
                        .await
                })
                .await;

            let _ = this.update(cx, |this, cx| match res {
                Ok(Ok(rows)) => {
                    this.vm.banner_info = Some(format!(
                        "Exported {rows} rows cleanly to {}",
                        dest.display()
                    ));
                    cx.notify();
                }
                Ok(Err(e)) => {
                    this.vm.banner_error = Some((e.message, e.remediation));
                    cx.notify();
                }
                Err(e) => {
                    this.vm.banner_error = Some((format!("Export failed: {e}"), None));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn run_diagnostics_for_profile(
        &mut self,
        profile: ConnectionProfile,
        secret: Option<SecretString>,
        cx: &mut Context<Self>,
    ) {
        self.vm.route = Some(AppRoute::Diagnostics);
        self.vm.diagnostics.running = true;
        self.vm.diagnostics.report = None;
        self.vm.diagnostics.exported_path = None;
        cx.notify();

        let services = self.services.clone();
        let handle = self.tokio.clone();
        let cloud_acc = profile
            .cloud_account_id
            .and_then(|cid| self.vm.cloud.accounts.iter().find(|a| a.id == cid).cloned());

        cx.spawn(async move |this, cx| {
            let report = handle
                .spawn(async move {
                    run_staged_diagnostics(
                        &profile,
                        cloud_acc.as_ref(),
                        secret.as_ref(),
                        &services.toolchain,
                        &services.transport,
                        &services.clouds,
                        &services.drivers,
                    )
                    .await
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.vm.diagnostics.running = false;
                if let Ok(rep) = report {
                    this.vm.diagnostics.report = Some(rep);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_wizard_profile(&mut self, connect_after: bool, cx: &mut Context<Self>) {
        self.sync_wizard_from_inputs(cx);
        let mut profile = self.vm.wizard.to_profile();
        if let Err(e) = profile.validate() {
            self.vm.banner_error = Some((e.message, e.remediation));
            cx.notify();
            return;
        }
        if !self.vm.wizard.password.is_empty() {
            let handle_key = profile.secret_handle();
            profile.auth_secret_ref = Some(handle_key.clone());
            let secret = SecretString::new(self.vm.wizard.password.clone());
            let store_res = if profile.remember_secret {
                self.services.secrets.put_persistent(&handle_key, &secret)
            } else {
                self.services.secrets.put_ephemeral(&handle_key, &secret)
            };
            if let Err(e) = store_res {
                self.vm.banner_error = Some((e.message, e.remediation));
                cx.notify();
                return;
            }
        }

        if let Err(e) = self.services.repo.upsert_profile(&profile) {
            self.vm.banner_error = Some((e.message, e.remediation));
            cx.notify();
            return;
        }
        self.vm.profiles = self.services.repo.list_profiles().unwrap_or_default();
        self.vm.selected_profile_id = Some(profile.id);
        self.vm.banner_info = Some(format!("Saved connection profile '{}'.", profile.name));
        self.vm.route = Some(AppRoute::Workspace);
        if connect_after {
            self.connect_profile(profile, cx);
        } else {
            cx.notify();
        }
    }

    fn render_top_bar(&self, tokens: &AstryxTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let route = self.vm.route.unwrap_or(AppRoute::Workspace);
        let selected_prod = self
            .selected_profile()
            .is_some_and(|p| p.environment.is_production());

        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(40.0))
            .px(px(12.0))
            .bg(if selected_prod {
                tokens.prod_bg
            } else {
                tokens.surface
            })
            .border_b_1()
            .border_color(if selected_prod {
                tokens.prod_border
            } else {
                tokens.border
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_sm()
                            .text_color(if selected_prod {
                                tokens.prod_fg
                            } else {
                                tokens.text_primary
                            })
                            .child("Database Studio"),
                    )
                    .child(
                        Button::new("nav-workspace")
                            .label("Workspace")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.route = Some(AppRoute::Workspace);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("nav-new-conn")
                            .label("+ Connection")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.wizard = ConnectionWizardDraft::default();
                                this.vm.route = Some(AppRoute::NewConnection);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("nav-cloud")
                            .label("Cloud Accounts")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.route = Some(AppRoute::CloudAccounts);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("nav-history")
                            .label("History")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.history = this
                                    .services
                                    .repo
                                    .list_history(None, None, 100)
                                    .unwrap_or_default();
                                this.vm.route = Some(AppRoute::QueryHistory);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("nav-diag")
                            .label("Diagnostics")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.route = Some(AppRoute::Diagnostics);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("nav-settings")
                            .label("Settings")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.route = Some(AppRoute::Settings);
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .when(selected_prod, |el| {
                        el.child(status_pill(
                            tokens,
                            "PRODUCTION — READ-ONLY GUARD ACTIVE",
                            SemanticTone::Danger,
                        ))
                    })
                    .child(
                        Button::new("cmd-palette-trigger")
                            .label("Search (⌘K)")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.show_command_palette = !this.vm.show_command_palette;
                                cx.notify();
                            })),
                    )
                    .child(status_pill(
                        tokens,
                        format!("{:?}", route),
                        SemanticTone::Neutral,
                    )),
            )
    }

    fn render_sidebar(&self, tokens: &AstryxTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let search_filter = self
            .profile_search_input
            .read(cx)
            .value()
            .to_ascii_lowercase();
        let filtered_profiles: Vec<ConnectionProfile> = self
            .vm
            .profiles
            .iter()
            .filter(|p| {
                search_filter.is_empty()
                    || p.name.to_ascii_lowercase().contains(&search_filter)
                    || p.host.to_ascii_lowercase().contains(&search_filter)
            })
            .cloned()
            .collect();

        let mut list_box = div().flex().flex_col().gap(px(4.0));
        if filtered_profiles.is_empty() {
            list_box = list_box.child(
                div()
                    .p(px(8.0))
                    .text_xs()
                    .text_color(tokens.text_secondary)
                    .child("No saved connections yet. Click '+ Connection' or open a local SQLite file."),
            );
        } else {
            for prof in filtered_profiles {
                let pid = prof.id;
                let is_connected = self.vm.active_profile_ids.contains(&pid);
                let is_selected = self.vm.selected_profile_id == Some(pid);
                let prof_connect = prof.clone();
                let prof_clone = prof.clone();

                let mut item = div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .p(px(8.0))
                    .rounded(px(radii::SM))
                    .bg(if is_selected {
                        tokens.selection
                    } else {
                        tokens.canvas
                    })
                    .border_1()
                    .border_color(if is_selected {
                        tokens.accent
                    } else {
                        tokens.border
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(tokens.text_primary)
                                    .child(format!(
                                        "{} {}",
                                        if is_connected { "●" } else { "○" },
                                        prof.name
                                    )),
                            )
                            .child(env_badge(tokens, prof.environment)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.text_secondary)
                            .child(format!(
                                "{} · {}",
                                prof.engine.display_name(),
                                prof.transport.summary()
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                Button::new(SharedString::from(format!("conn-{pid}")))
                                    .label(if is_connected {
                                        "Disconnect"
                                    } else {
                                        "Connect"
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if is_connected {
                                            this.disconnect_profile(pid, cx);
                                        } else {
                                            this.connect_profile(prof_connect.clone(), cx);
                                        }
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("sql-{pid}")))
                                    .label("SQL")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let tab =
                                            OpenWorkspaceTab::new_sql(pid, this.vm.tabs.len() + 1);
                                        let tid = tab.id;
                                        let draft = tab.sql_text.clone();
                                        this.vm.tabs.push(tab);
                                        this.vm.active_tab_id = Some(tid);
                                        this.vm.selected_profile_id = Some(pid);
                                        this.vm.route = Some(AppRoute::Workspace);
                                        this.sql_input.update(cx, |inp, cx| {
                                            inp.set_value(draft, window, cx);
                                        });
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("clone-{pid}")))
                                    .label("Clone")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let copy = prof_clone.cloned_with_name(format!(
                                            "{} (Copy)",
                                            prof_clone.name
                                        ));
                                        let _ = this.services.repo.upsert_profile(&copy);
                                        this.vm.profiles =
                                            this.services.repo.list_profiles().unwrap_or_default();
                                        cx.notify();
                                    })),
                            ),
                    );

                // Explorer tree for connected profile
                if is_connected && let Some(namespaces) = self.vm.explorer.namespaces.get(&pid) {
                    let mut tree = div().flex().flex_col().gap(px(2.0)).pl(px(8.0)).pt(px(4.0));
                    for ns in namespaces.iter().filter(|n| !n.is_system).take(8) {
                        let ns_name = ns.name.clone();
                        tree = tree.child(
                            div()
                                .text_xs()
                                .text_color(tokens.text_secondary)
                                .child(format!("▾ {ns_name}")),
                        );
                        if let Some(objs) = self.vm.explorer.objects.get(&(pid, ns_name.clone())) {
                            for obj in objs.iter().take(40) {
                                let tname = obj.name.clone();
                                let ns_for_open = ns_name.clone();
                                let tname_for_open = tname.clone();
                                tree = tree.child(
                                    Button::new(SharedString::from(format!(
                                        "tbl-{pid}-{ns_name}-{tname}"
                                    )))
                                    .label(format!("  {}", tname))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_table_tab(
                                            pid,
                                            ns_for_open.clone(),
                                            tname_for_open.clone(),
                                            cx,
                                        );
                                    })),
                                );
                            }
                        }
                    }
                    item = item.child(tree);
                }
                list_box = list_box.child(item);
            }
        }

        div()
            .flex()
            .flex_col()
            .w(px(layout::SIDEBAR_DEFAULT_PT))
            .h_full()
            .p(px(8.0))
            .gap(px(8.0))
            .bg(tokens.surface)
            .border_r_1()
            .border_color(tokens.border)
            .child(section_header(tokens, "Connections"))
            .child(Input::new(&self.profile_search_input))
            .child(list_box)
            .child(section_header(tokens, "Cloud Accounts"))
            .child(
                div()
                    .text_xs()
                    .text_color(tokens.text_secondary)
                    .child(format!(
                        "{} configured (AWS / GCP / Azure)",
                        self.vm.cloud.accounts.len()
                    )),
            )
            .child(
                Button::new("sidebar-open-cloud")
                    .label("Manage Cloud Accounts")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.vm.route = Some(AppRoute::CloudAccounts);
                        cx.notify();
                    })),
            )
    }

    fn render_welcome(&self, tokens: &AstryxTokens, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .p(px(24.0))
            .gap(px(16.0))
            .bg(tokens.canvas)
            .child(
                div()
                    .text_xl()
                    .text_color(tokens.text_primary)
                    .child("Welcome to Database Studio"),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(tokens.text_secondary)
                    .child("Local-first, cloud-native macOS database client built in Rust. No product login, zero telemetry, strict TLS and macOS Keychain by default."),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("welcome-new-conn")
                            .primary()
                            .label("New Connection (⌘N)")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.wizard = ConnectionWizardDraft::default();
                                this.vm.route = Some(AppRoute::NewConnection);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("welcome-open-sqlite")
                            .label("Open / Create SQLite File")
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("SQLite", &["sqlite", "sqlite3", "db"])
                                    .save_file()
                                {
                                    let name = path
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("Local SQLite")
                                        .to_string();
                                    let profile = ConnectionProfile::new_sqlite(name, path);
                                    let _ = this.services.repo.upsert_profile(&profile);
                                    this.vm.profiles =
                                        this.services.repo.list_profiles().unwrap_or_default();
                                    this.connect_profile(profile, cx);
                                    let _ = window;
                                }
                            })),
                    )
                    .child(
                        Button::new("welcome-cloud")
                            .label("Configure Cloud Accounts")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.route = Some(AppRoute::CloudAccounts);
                                cx.notify();
                            })),
                    ),
            )
            .child(state_banner(
                tokens,
                SemanticTone::Neutral,
                "Offline Ready · Safe Defaults",
                "Production connections never auto-connect at startup, default to enforced read-only mode, and omit SQL text from local query history.",
                None,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(keycap(tokens, "⌘K Palette"))
                    .child(keycap(tokens, "⌘N New Connection"))
                    .child(keycap(tokens, "⌘T SQL Tab"))
                    .child(keycap(tokens, "⌘↩ Run Statement"))
                    .child(keycap(tokens, "⌘S Save Draft Only")),
            )
    }

    fn render_workspace_center(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if self.vm.tabs.is_empty() {
            return div().size_full().child(self.render_welcome(tokens, cx));
        }

        // Tab strip
        let mut tab_bar = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .h(px(34.0))
            .px(px(8.0))
            .bg(tokens.surface)
            .border_b_1()
            .border_color(tokens.border);

        for tab in &self.vm.tabs {
            let tid = tab.id;
            let active = self.vm.active_tab_id == Some(tid);
            let label = if tab.dirty {
                format!("● {}", tab.title)
            } else {
                tab.title.clone()
            };
            tab_bar = tab_bar.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(radii::SM))
                    .bg(if active {
                        tokens.canvas
                    } else {
                        tokens.surface_raised
                    })
                    .border_1()
                    .border_color(if active { tokens.accent } else { tokens.border })
                    .child(
                        Button::new(SharedString::from(format!("tab-sel-{tid}")))
                            .label(label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.vm.active_tab_id = Some(tid);
                                if let Some(t) = this.vm.tabs.iter().find(|t| t.id == tid)
                                    && t.kind == TabKind::Sql
                                {
                                    let draft = t.sql_text.clone();
                                    this.sql_input.update(cx, |inp, cx| {
                                        inp.set_value(draft, window, cx);
                                    });
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("tab-close-{tid}")))
                            .label("×")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.vm.tabs.retain(|t| t.id != tid);
                                if this.vm.active_tab_id == Some(tid) {
                                    this.vm.active_tab_id = this.vm.tabs.last().map(|t| t.id);
                                }
                                cx.notify();
                            })),
                    ),
            );
        }

        let body = match self.active_tab() {
            Some(tab) if tab.kind == TabKind::Sql => {
                self.render_sql_tab(tokens, tab, cx).into_any_element()
            }
            Some(tab) if tab.kind == TabKind::Structure => self
                .render_structure_tab(tokens, tab, cx)
                .into_any_element(),
            Some(tab) => self.render_data_tab(tokens, tab, cx).into_any_element(),
            None => self.render_welcome(tokens, cx).into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(tab_bar)
            .child(div().flex_1().size_full().child(body))
    }

    fn render_data_tab(
        &self,
        tokens: &AstryxTokens,
        tab: &OpenWorkspaceTab,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tid = tab.id;
        let row_h = self.vm.settings.density.row_height_pt();
        let pending_count = tab.pending_edits.len();

        let toolbar = div()
            .flex()
            .items_center()
            .justify_between()
            .p(px(8.0))
            .gap(px(8.0))
            .bg(tokens.surface)
            .border_b_1()
            .border_color(tokens.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_sm()
                            .text_color(tokens.text_primary)
                            .child(format!(
                                "{} / {}",
                                tab.namespace.as_deref().unwrap_or("main"),
                                tab.table.as_deref().unwrap_or("")
                            )),
                    )
                    .child(
                        Button::new("mode-data")
                            .primary()
                            .label("Data")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                                    t.kind = TabKind::Data;
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("mode-structure")
                            .label("Structure & DDL")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                                    t.kind = TabKind::Structure;
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(div().w(px(200.0)).child(Input::new(&self.filter_input)))
                    .child(
                        Button::new("grid-refresh")
                            .label("Refresh")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.reload_table_tab(tid, cx);
                            })),
                    )
                    .child(Button::new("grid-export-csv").label("Export CSV").on_click(
                        cx.listener(|this, _, _, cx| {
                            this.export_active_table(ExportFormat::Csv, cx);
                        }),
                    ))
                    .child(
                        Button::new("grid-export-json")
                            .label("Export JSON")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.export_active_table(ExportFormat::JsonArray, cx);
                            })),
                    )
                    .when(pending_count > 0, |el| {
                        el.child(
                            Button::new("grid-review-pending")
                                .primary()
                                .label(format!("Pending ({pending_count})"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                                        t.show_pending_panel = !t.show_pending_panel;
                                    }
                                    cx.notify();
                                })),
                        )
                    }),
            );

        // Grid table area
        let mut grid_el = div()
            .flex()
            .flex_col()
            .flex_1()
            .bg(tokens.canvas)
            .p(px(8.0))
            .gap(px(2.0));
        if let Some(ref page) = tab.browse_page {
            if let Some(ref warn) = page.performance_warning {
                grid_el = grid_el.child(state_banner(
                    tokens,
                    SemanticTone::Warning,
                    "Pagination Performance Notice",
                    warn.clone(),
                    None,
                ));
            }

            // Header row
            let mut hdr = div()
                .flex()
                .items_center()
                .h(px(row_h))
                .bg(tokens.surface_raised)
                .border_b_1()
                .border_color(tokens.border);
            for (c_idx, col) in page.columns.iter().enumerate() {
                let col_name = col.name.clone();
                let next_dir = match &tab.sort_by {
                    Some((c, SortDirection::Asc)) if c == &col_name => SortDirection::Desc,
                    _ => SortDirection::Asc,
                };
                hdr = hdr.child(
                    div().w(px(150.0)).px(px(6.0)).child(
                        Button::new(SharedString::from(format!("sort-{tid}-{c_idx}")))
                            .label(format!("{} ({})", col.name, col.type_name))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                                    t.sort_by = Some((col_name.clone(), next_dir));
                                    t.page_offset = 0;
                                }
                                this.reload_table_tab(tid, cx);
                            })),
                    ),
                );
            }
            grid_el = grid_el.child(hdr);

            if page.rows.is_empty() {
                grid_el = grid_el.child(state_banner(
                    tokens,
                    SemanticTone::Neutral,
                    "No Rows Returned",
                    "This table or filter returned 0 rows.",
                    None,
                ));
            } else {
                // Virtualized visible window slice (bounded render per frame)
                for (r_idx, row) in page.rows.iter().take(60).enumerate() {
                    let mut r_el = div()
                        .flex()
                        .items_center()
                        .h(px(row_h))
                        .border_b_1()
                        .border_color(tokens.border)
                        .bg(if r_idx % 2 == 0 {
                            tokens.canvas
                        } else {
                            tokens.surface
                        });
                    for (c_idx, cell) in row.cells.iter().enumerate() {
                        let selected = tab.selected_cell == Some((r_idx, c_idx));
                        let display = cell.display_truncated(36);
                        let full = cell.display_full();
                        r_el = r_el.child(
                            div()
                                .w(px(150.0))
                                .px(px(6.0))
                                .bg(if selected {
                                    tokens.selection
                                } else {
                                    gpui_kit::transparent_black()
                                })
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "cell-{tid}-{r_idx}-{c_idx}"
                                    )))
                                    .label(display)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if let Some(t) =
                                            this.vm.tabs.iter_mut().find(|t| t.id == tid)
                                        {
                                            t.selected_cell = Some((r_idx, c_idx));
                                        }
                                        this.cell_edit_input.update(cx, |inp, cx| {
                                            inp.set_value(full.clone(), window, cx);
                                        });
                                        cx.notify();
                                    })),
                                ),
                        );
                    }
                    grid_el = grid_el.child(r_el);
                }
            }

            // Pagination footer
            let can_prev = tab.page_offset > 0;
            let can_next = page.has_more;
            let footer = div()
                .flex()
                .items_center()
                .justify_between()
                .pt(px(8.0))
                .child(
                    div()
                        .text_xs()
                        .text_color(tokens.text_secondary)
                        .child(format!(
                            "Showing {} rows (offset {}, total unknown unless counted) · {} ms",
                            page.rows.len(),
                            page.page_offset,
                            page.elapsed_ms
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            Button::new("page-prev")
                                .label("← Prev")
                                .disabled(!can_prev)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                                        t.page_offset = t.page_offset.saturating_sub(t.page_size);
                                    }
                                    this.reload_table_tab(tid, cx);
                                })),
                        )
                        .child(
                            Button::new("page-next")
                                .label("Next →")
                                .disabled(!can_next)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                                        t.page_offset += t.page_size;
                                    }
                                    this.reload_table_tab(tid, cx);
                                })),
                        ),
                );
            grid_el = grid_el.child(footer);
        } else {
            grid_el = grid_el.child(state_banner(
                tokens,
                SemanticTone::Accent,
                "Loading Table Data...",
                "Fetching first page from database server.",
                None,
            ));
        }

        // Optional Pending Changes drawer (UI13)
        if tab.show_pending_panel && !tab.pending_edits.is_empty() {
            let engine = self
                .vm
                .profiles
                .iter()
                .find(|p| p.id == tab.profile_id)
                .map(|p| p.engine)
                .unwrap_or(EngineKind::Postgres);
            let previews = tab
                .pending_edits
                .preview_statements(engine)
                .unwrap_or_default();
            let mut panel = div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .p(px(12.0))
                .bg(tokens.surface)
                .border_t_1()
                .border_color(tokens.warning)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(section_header(
                            tokens,
                            format!(
                                "Pending Changes ({}) — Parameterized SQL Preview",
                                previews.len()
                            ),
                        ))
                        .child(
                            div()
                                .flex()
                                .gap(px(6.0))
                                .child(Button::new("pending-undo").label("Undo Last").on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        if let Some(t) =
                                            this.vm.tabs.iter_mut().find(|t| t.id == tid)
                                        {
                                            t.pending_edits.undo_last();
                                        }
                                        cx.notify();
                                    }),
                                ))
                                .child(
                                    Button::new("pending-discard")
                                        .label("Discard All")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(t) =
                                                this.vm.tabs.iter_mut().find(|t| t.id == tid)
                                            {
                                                t.pending_edits.discard_all();
                                                t.show_pending_panel = false;
                                                t.dirty = false;
                                            }
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("pending-commit")
                                        .primary()
                                        .label("Commit Changes")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.commit_active_pending_edits(cx);
                                        })),
                                ),
                        ),
                );
            for (idx, (_, stmt)) in previews.iter().enumerate() {
                let conflict = tab
                    .pending_edits
                    .items()
                    .get(idx)
                    .and_then(|e| e.conflict.clone());
                panel = panel.child(
                    div()
                        .p(px(6.0))
                        .rounded(px(radii::SM))
                        .bg(tokens.canvas)
                        .border_1()
                        .border_color(if conflict.is_some() {
                            tokens.danger
                        } else {
                            tokens.border
                        })
                        .text_xs()
                        .text_color(tokens.text_primary)
                        .child(format!(
                            "{}  [params: {}]{}",
                            stmt.sql,
                            stmt.params.len(),
                            conflict
                                .map(|c| format!(" — CONFLICT: {c}"))
                                .unwrap_or_default()
                        )),
                );
            }
            grid_el = grid_el.child(panel);
        }

        // Right-hand Cell Inspector (280pt)
        let inspector = if self.vm.show_inspector {
            let mut insp = div()
                .w(px(layout::INSPECTOR_DEFAULT_PT))
                .h_full()
                .flex()
                .flex_col();
            if let Some((col_name, val)) = tab.selected_cell_value() {
                insp = insp
                    .child(cell_inspector_panel(tokens, &col_name, &val))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .p(px(12.0))
                            .bg(tokens.surface)
                            .border_l_1()
                            .border_color(tokens.border)
                            .child(section_header(tokens, "Stage Cell Edit"))
                            .child(Input::new(&self.cell_edit_input))
                            .child(
                                Button::new("stage-cell-edit")
                                    .primary()
                                    .label("Stage Update (Not Committed)")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.stage_selected_cell_edit(cx);
                                    })),
                            ),
                    );
            } else {
                insp = insp.child(
                    div()
                        .p(px(12.0))
                        .bg(tokens.surface)
                        .border_l_1()
                        .border_color(tokens.border)
                        .h_full()
                        .child(section_header(tokens, "Cell Inspector"))
                        .child(
                            div()
                                .text_xs()
                                .text_color(tokens.text_secondary)
                                .child("Select a cell to inspect full JSON/text/blob values or stage safe edits."),
                        ),
                );
            }
            Some(insp)
        } else {
            None
        };

        div().flex().flex_col().size_full().child(toolbar).child(
            div()
                .flex()
                .flex_1()
                .size_full()
                .child(grid_el)
                .children(inspector),
        )
    }

    fn render_structure_tab(
        &self,
        tokens: &AstryxTokens,
        tab: &OpenWorkspaceTab,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tid = tab.id;
        let engine = self
            .vm
            .profiles
            .iter()
            .find(|p| p.id == tab.profile_id)
            .map(|p| p.engine)
            .unwrap_or(EngineKind::Postgres);

        let mut content = div()
            .flex()
            .flex_col()
            .size_full()
            .p(px(16.0))
            .gap(px(12.0))
            .bg(tokens.canvas)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("struct-back-data")
                            .label("← Back to Data")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                                    t.kind = TabKind::Data;
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(tokens.text_primary)
                            .child(format!(
                                "Structure & Constraints: {}.{}",
                                tab.namespace.as_deref().unwrap_or("main"),
                                tab.table.as_deref().unwrap_or("")
                            )),
                    ),
            );

        if let Some(ref meta) = tab.table_meta {
            if let Some(ref warn) = meta.ddl_warning {
                content = content.child(state_banner(
                    tokens,
                    SemanticTone::Warning,
                    "Engine DDL Notice",
                    warn.clone(),
                    None,
                ));
            }
            content = content.child(section_header(tokens, "Columns"));
            for col in &meta.columns {
                content = content.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .p(px(6.0))
                        .rounded(px(radii::SM))
                        .bg(tokens.surface)
                        .border_1()
                        .border_color(tokens.border)
                        .text_xs()
                        .child(div().text_color(tokens.text_primary).child(format!(
                            "{}{}",
                            col.name,
                            if col.is_primary_key { " [PK]" } else { "" }
                        )))
                        .child(div().text_color(tokens.text_secondary).child(format!(
                            "{} · {} · default={}",
                            col.data_type,
                            if col.nullable { "NULL" } else { "NOT NULL" },
                            col.default_expr.as_deref().unwrap_or("—")
                        ))),
                );
            }

            content = content.child(section_header(tokens, "Indexes & Foreign Keys"));
            for idx in &meta.indexes {
                content = content.child(div().text_xs().text_color(tokens.text_secondary).child(
                    format!(
                        "INDEX {} ({}) {}",
                        idx.name,
                        idx.columns.join(", "),
                        if idx.is_unique { "[UNIQUE]" } else { "" }
                    ),
                ));
            }
            for fk in &meta.foreign_keys {
                content = content.child(div().text_xs().text_color(tokens.text_secondary).child(
                    format!(
                        "FK {} ({}) → {} ({})",
                        fk.name,
                        fk.columns.join(", "),
                        fk.referenced_table,
                        fk.referenced_columns.join(", ")
                    ),
                ));
            }

            content = content.child(section_header(tokens, "DDL Preview")).child(
                div()
                    .p(px(10.0))
                    .rounded(px(radii::MD))
                    .bg(tokens.surface)
                    .border_1()
                    .border_color(tokens.border)
                    .text_xs()
                    .text_color(tokens.text_primary)
                    .child(synthesize_table_ddl(engine, meta)),
            );
        }

        content
    }

    fn render_sql_tab(
        &self,
        tokens: &AstryxTokens,
        tab: &OpenWorkspaceTab,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut container = div().flex().flex_col().size_full().bg(tokens.canvas).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .p(px(8.0))
                .bg(tokens.surface)
                .border_b_1()
                .border_color(tokens.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            Button::new("sql-run-stmt")
                                .primary()
                                .label("Run Statement (⌘↩)")
                                .disabled(tab.running_query)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.execute_active_sql(false, false, cx);
                                })),
                        )
                        .child(
                            Button::new("sql-run-all")
                                .label("Run All (⌘⇧↩)")
                                .disabled(tab.running_query)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.execute_active_sql(true, false, cx);
                                })),
                        )
                        .child(
                            Button::new("sql-cancel")
                                .label("Cancel")
                                .disabled(!tab.running_query)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.cancel_active_sql(cx);
                                })),
                        )
                        .child(
                            Button::new("sql-save-draft")
                                .label("Save Draft (⌘S)")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let persist = this.vm.settings.persist_sql_drafts;
                                    let draft_tab = this.active_tab_mut().map(|t| {
                                        t.dirty = false;
                                        WorkspaceTab {
                                            id: t.id,
                                            profile_id: t.profile_id,
                                            title: t.title.clone(),
                                            kind: t.kind,
                                            namespace: t.namespace.clone(),
                                            object_name: t.table.clone(),
                                            sql_draft: t.sql_text.clone(),
                                            dirty: false,
                                        }
                                    });
                                    if let Some(wt) = draft_tab {
                                        if persist {
                                            let _ = this.services.repo.save_draft(&wt);
                                        }
                                        this.vm.banner_info = Some(
                                            "Draft saved locally (database was NOT modified)."
                                                .to_string(),
                                        );
                                        cx.notify();
                                    }
                                })),
                        ),
                )
                .child(status_pill(
                    tokens,
                    if tab.running_query {
                        "RUNNING"
                    } else {
                        "READY"
                    },
                    if tab.running_query {
                        SemanticTone::Accent
                    } else {
                        SemanticTone::Neutral
                    },
                )),
        );

        if let Some(ref reason) = self.vm.pending_destructive_confirm {
            container = container.child(
                div()
                    .p(px(8.0))
                    .child(state_banner(
                        tokens,
                        SemanticTone::Danger,
                        "Confirm Potentially Destructive SQL",
                        reason.clone(),
                        Some(
                            "Click 'Confirm & Execute' only if you intend to run this statement."
                                .to_string(),
                        ),
                    ))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .pt(px(6.0))
                            .child(
                                Button::new("confirm-destructive-run")
                                    .primary()
                                    .label("Confirm & Execute")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.execute_active_sql(false, true, cx);
                                    })),
                            )
                            .child(
                                Button::new("cancel-destructive-run")
                                    .label("Cancel")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.vm.pending_destructive_confirm = None;
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        }

        // SQL Code Editor pane
        container = container.child(
            div()
                .h(px(220.0))
                .p(px(8.0))
                .border_b_1()
                .border_color(tokens.border)
                .child(Editor::new(&self.sql_input).h_full()),
        );

        // Results pane
        let mut results_box = div().flex().flex_col().flex_1().p(px(8.0)).gap(px(6.0));
        if let Some(ref res) = tab.query_result {
            results_box = results_box.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(status_pill(
                        tokens,
                        format!("{:?}", res.status),
                        if res.error.is_some() {
                            SemanticTone::Danger
                        } else {
                            SemanticTone::Success
                        },
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.text_secondary)
                            .child(format!(
                                "{} ms · {} rows received · affected: {:?}",
                                res.metrics.elapsed_ms,
                                res.metrics.rows_received,
                                res.metrics.affected_rows
                            )),
                    ),
            );

            if let Some(ref err) = res.error {
                results_box = results_box.child(state_banner(
                    tokens,
                    SemanticTone::Danger,
                    format!("Query Error ({:?})", err.category),
                    err.message.clone(),
                    err.remediation.clone(),
                ));
            }

            if let Some(first_set) = res.result_sets.first()
                && !first_set.columns.is_empty()
            {
                let mut hdr = div()
                    .flex()
                    .bg(tokens.surface_raised)
                    .border_b_1()
                    .border_color(tokens.border)
                    .py(px(4.0));
                for c in &first_set.columns {
                    hdr = hdr.child(
                        div()
                            .w(px(140.0))
                            .px(px(6.0))
                            .text_xs()
                            .text_color(tokens.text_primary)
                            .child(c.name.clone()),
                    );
                }
                results_box = results_box.child(hdr);

                for row in first_set.rows.iter().take(40) {
                    let mut r_el = div()
                        .flex()
                        .border_b_1()
                        .border_color(tokens.border)
                        .py(px(3.0));
                    for cell in &row.cells {
                        r_el = r_el.child(
                            div()
                                .w(px(140.0))
                                .px(px(6.0))
                                .text_xs()
                                .text_color(tokens.text_primary)
                                .child(cell.display_truncated(30)),
                        );
                    }
                    results_box = results_box.child(r_el);
                }
            }
        } else {
            results_box = results_box.child(
                div()
                    .text_xs()
                    .text_color(tokens.text_secondary)
                    .child("Execute a query with Cmd+Return to stream typed results here."),
            );
        }

        container.child(results_box)
    }

    fn render_connection_wizard(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let w = &self.vm.wizard;

        let tabs = div()
            .flex()
            .gap(px(6.0))
            .child(
                Button::new("wiz-tab-gen")
                    .label("1. General")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.vm.wizard.tab = WizardTab::General;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("wiz-tab-conn")
                    .label("2. Connectivity")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.vm.wizard.tab = WizardTab::Connectivity;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("wiz-tab-auth")
                    .label("3. Authentication")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.vm.wizard.tab = WizardTab::Authentication;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("wiz-tab-adv")
                    .label("4. Advanced & Safety")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.vm.wizard.tab = WizardTab::Advanced;
                        cx.notify();
                    })),
            );

        let mut body = div().flex().flex_col().gap(px(10.0)).max_w(px(680.0));
        match w.tab {
            WizardTab::General => {
                body = body
                    .child(section_header(tokens, "Database Engine"))
                    .child(
                        div().flex().gap(px(6.0)).children(
                            [
                                EngineKind::Postgres,
                                EngineKind::Sqlite,
                                EngineKind::Mysql,
                                EngineKind::MariaDb,
                            ]
                            .into_iter()
                            .map(|eng| {
                                let active = w.engine == eng;
                                Button::new(SharedString::from(format!("eng-{eng:?}")))
                                    .label(format!(
                                        "{}{}",
                                        if active { "● " } else { "" },
                                        eng.display_name()
                                    ))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.vm.wizard.engine = eng;
                                        if let Some(p) = eng.default_port() {
                                            this.wiz_port.update(cx, |i, cx| {
                                                i.set_value(p.to_string(), window, cx);
                                            });
                                        }
                                        cx.notify();
                                    }))
                            }),
                        ),
                    )
                    .child(section_header(tokens, "Environment & Safety Defaults"))
                    .child(
                        div().flex().gap(px(6.0)).children(
                            [
                                Environment::Local,
                                Environment::Dev,
                                Environment::Staging,
                                Environment::Production,
                            ]
                            .into_iter()
                            .map(|env| {
                                let active = w.environment == env;
                                Button::new(SharedString::from(format!("env-{env:?}")))
                                    .label(format!(
                                        "{}{}",
                                        if active { "● " } else { "" },
                                        env.label()
                                    ))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.vm.wizard.environment = env;
                                        if env.is_production() {
                                            this.vm.wizard.readonly = true;
                                            this.vm.wizard.history_save_sql = false;
                                        }
                                        cx.notify();
                                    }))
                            }),
                        ),
                    )
                    .child(section_header(tokens, "Profile Name"))
                    .child(Input::new(&self.wiz_name));

                if w.engine.is_file_based() {
                    body = body
                        .child(section_header(tokens, "SQLite File Path"))
                        .child(Input::new(&self.wiz_sqlite));
                } else {
                    body = body
                        .child(section_header(tokens, "Host / Port / Database"))
                        .child(
                            div()
                                .flex()
                                .gap(px(8.0))
                                .child(div().flex_1().child(Input::new(&self.wiz_host)))
                                .child(div().w(px(100.0)).child(Input::new(&self.wiz_port)))
                                .child(div().w(px(160.0)).child(Input::new(&self.wiz_db))),
                        );
                }
            }
            WizardTab::Connectivity => {
                body = body
                    .child(section_header(tokens, "Network Transport & Cloud Tunnel"))
                    .child(div().flex().flex_wrap().gap(px(6.0)).children(
                        TransportKindChoice::ALL.iter().copied().map(|tk| {
                            let active = w.transport_kind == tk;
                            Button::new(SharedString::from(format!("tk-{tk:?}")))
                                .label(format!("{}{}", if active { "● " } else { "" }, tk.label()))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.vm.wizard.transport_kind = tk;
                                    cx.notify();
                                }))
                        }),
                    ))
                    .child(section_header(
                        tokens,
                        "Tunnel Target / Bastion / Connection Name",
                    ))
                    .child(Input::new(&self.wiz_transport_target));
            }
            WizardTab::Authentication => {
                body = body
                    .child(section_header(tokens, "Authentication Method"))
                    .child(
                        div().flex().flex_wrap().gap(px(6.0)).children(
                            [
                                AuthMethod::None,
                                AuthMethod::Password,
                                AuthMethod::AwsRdsIam,
                                AuthMethod::GcpCloudSqlIam,
                                AuthMethod::AzureEntra,
                            ]
                            .into_iter()
                            .map(|am| {
                                let active = w.auth_method == am;
                                Button::new(SharedString::from(format!("am-{am:?}")))
                                    .label(format!(
                                        "{}{}",
                                        if active { "● " } else { "" },
                                        am.display_name()
                                    ))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.vm.wizard.auth_method = am;
                                        cx.notify();
                                    }))
                            }),
                        ),
                    )
                    .child(section_header(tokens, "Username & Password"))
                    .child(Input::new(&self.wiz_user))
                    .child(Input::new(&self.wiz_pass))
                    .child(
                        Button::new("wiz-remember-toggle")
                            .label(if w.remember_secret {
                                "[✓] Remember password in macOS Keychain"
                            } else {
                                "[ ] Remember password in macOS Keychain (default: session-only memory)"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.wizard.remember_secret = !this.vm.wizard.remember_secret;
                                cx.notify();
                            })),
                    );
            }
            WizardTab::Advanced => {
                body = body
                    .child(section_header(tokens, "TLS Verification Policy"))
                    .child(
                        div().flex().gap(px(6.0)).children(
                            [
                                TlsMode::VerifyFull,
                                TlsMode::VerifyCa,
                                TlsMode::Require,
                                TlsMode::Disable,
                            ]
                            .into_iter()
                            .map(|tm| {
                                let active = w.tls_mode == tm;
                                Button::new(SharedString::from(format!("tls-{tm:?}")))
                                    .label(format!(
                                        "{}{}",
                                        if active { "● " } else { "" },
                                        tm.status_label()
                                    ))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.vm.wizard.tls_mode = tm;
                                        cx.notify();
                                    }))
                            }),
                        ),
                    )
                    .child(
                        Button::new("wiz-ro-toggle")
                            .label(if w.readonly {
                                "[✓] Enforce Read-Only Mode (Recommended for Production)"
                            } else {
                                "[ ] Enforce Read-Only Mode"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.wizard.readonly = !this.vm.wizard.readonly;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("wiz-hist-toggle")
                            .label(if w.history_save_sql {
                                "[✓] Save SQL text in local query history"
                            } else {
                                "[ ] Save SQL text in local query history (Off by default for Production)"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.wizard.history_save_sql = !this.vm.wizard.history_save_sql;
                                cx.notify();
                            })),
                    );
            }
        }

        // Separate Test / Save / Save & Connect footer (Test never saves profile!)
        let actions_bar = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .pt(px(12.0))
            .child(
                Button::new("wiz-test")
                    .label("Test Connection (Staged Diagnostics)")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sync_wizard_from_inputs(cx);
                        let prof = this.vm.wizard.to_profile();
                        let sec = if this.vm.wizard.password.is_empty() {
                            None
                        } else {
                            Some(SecretString::new(this.vm.wizard.password.clone()))
                        };
                        this.run_diagnostics_for_profile(prof, sec, cx);
                    })),
            )
            .child(
                Button::new("wiz-save")
                    .label("Save Profile")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.save_wizard_profile(false, cx);
                    })),
            )
            .child(
                Button::new("wiz-save-connect")
                    .primary()
                    .label("Save & Connect")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.save_wizard_profile(true, cx);
                    })),
            );

        div()
            .flex()
            .flex_col()
            .size_full()
            .p(px(20.0))
            .gap(px(12.0))
            .bg(tokens.canvas)
            .child(
                div()
                    .text_lg()
                    .text_color(tokens.text_primary)
                    .child("New / Edit Database Connection"),
            )
            .child(tabs)
            .child(body)
            .child(actions_bar)
    }

    fn render_cloud_accounts(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let sel = self
            .vm
            .cloud
            .selected_provider
            .unwrap_or(CloudProvider::Aws);
        let mut root = div()
            .flex()
            .flex_col()
            .size_full()
            .p(px(20.0))
            .gap(px(12.0))
            .bg(tokens.canvas)
            .child(
                div()
                    .text_lg()
                    .text_color(tokens.text_primary)
                    .child("Cloud Accounts & Resource Discovery (AWS · GCP · Azure)"),
            )
            .child(
                div().flex().gap(px(6.0)).children(
                    [CloudProvider::Aws, CloudProvider::Gcp, CloudProvider::Azure]
                        .into_iter()
                        .map(|prov| {
                            Button::new(SharedString::from(format!("cprov-{prov:?}")))
                                .label(format!(
                                    "{}{}",
                                    if sel == prov { "● " } else { "" },
                                    prov.display_name()
                                ))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.vm.cloud.selected_provider = Some(prov);
                                    cx.notify();
                                }))
                        }),
                ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .max_w(px(760.0))
                    .child(div().flex_1().child(Input::new(&self.cloud_name)))
                    .child(div().flex_1().child(Input::new(&self.cloud_selector)))
                    .child(div().flex_1().child(Input::new(&self.cloud_scope)))
                    .child(div().flex_1().child(Input::new(&self.cloud_secondary)))
                    .child(
                        Button::new("cloud-add-account")
                            .primary()
                            .label("Add Account")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let name = this.cloud_name.read(cx).value().to_string();
                                let selector = this.cloud_selector.read(cx).value().to_string();
                                let scope = this.cloud_scope.read(cx).value().to_string();
                                let sec = this.cloud_secondary.read(cx).value().to_string();
                                let acc = CloudAccount {
                                    id: Uuid::new_v4(),
                                    provider: sel,
                                    display_name: if name.trim().is_empty() {
                                        format!("{} Account", sel.display_name())
                                    } else {
                                        name.trim().to_string()
                                    },
                                    profile_selector: selector.trim().to_string(),
                                    scope_id: if scope.trim().is_empty() {
                                        None
                                    } else {
                                        Some(scope.trim().to_string())
                                    },
                                    secondary_scope: if sec.trim().is_empty() {
                                        None
                                    } else {
                                        Some(sec.trim().to_string())
                                    },
                                    credential_ref: None,
                                    principal_summary: None,
                                    last_verified_at: None,
                                    created_at: Utc::now(),
                                };
                                let _ = this.services.repo.upsert_cloud_account(&acc);
                                this.vm.cloud.accounts =
                                    this.services.repo.list_cloud_accounts().unwrap_or_default();
                                cx.notify();
                            })),
                    ),
            );

        if let Some(ref warn) = self.vm.cloud.permission_warning {
            root = root.child(state_banner(
                tokens,
                SemanticTone::Warning,
                "Discovery Permission Notice",
                warn.clone(),
                Some(
                    "Manual resource entry remains available in the Connection Wizard.".to_string(),
                ),
            ));
        }

        for acc in &self.vm.cloud.accounts {
            let acc_verify = acc.clone();
            let acc_discover = acc.clone();
            let acc_id = acc.id;
            let verified = self.vm.cloud.verified_identities.get(&acc_id);
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .p(px(10.0))
                    .rounded(px(radii::MD))
                    .bg(tokens.surface)
                    .border_1()
                    .border_color(tokens.border)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(tokens.text_primary)
                                    .child(format!(
                                        "{} ({})",
                                        acc.display_name,
                                        acc.provider.display_name()
                                    )),
                            )
                            .child(div().text_xs().text_color(tokens.text_secondary).child(
                                verified.map_or_else(
                                    || {
                                        format!(
                                            "Selector: '{}' · Not verified yet",
                                            acc.profile_selector
                                        )
                                    },
                                    |v| format!("Verified: {} via {}", v.principal, v.auth_source),
                                ),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                Button::new(SharedString::from(format!("cverify-{acc_id}")))
                                    .label("Verify Identity")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let clouds = this.services.clouds.clone();
                                        let handle = this.tokio.clone();
                                        let a = acc_verify.clone();
                                        cx.spawn(async move |this, cx| {
                                            let res =
                                                handle
                                                    .spawn(async move {
                                                        clouds.resolve_identity(&a).await
                                                    })
                                                    .await;
                                            let _ = this.update(cx, |this, cx| match res {
                                                Ok(Ok(info)) => {
                                                    this.vm
                                                        .cloud
                                                        .verified_identities
                                                        .insert(acc_id, info);
                                                    cx.notify();
                                                }
                                                Ok(Err(e)) => {
                                                    this.vm.banner_error =
                                                        Some((e.message, e.remediation));
                                                    cx.notify();
                                                }
                                                Err(e) => {
                                                    this.vm.banner_error =
                                                        Some((e.to_string(), None));
                                                    cx.notify();
                                                }
                                            });
                                        })
                                        .detach();
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("cdisc-{acc_id}")))
                                    .label("Discover DBs & Bastions")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let clouds = this.services.clouds.clone();
                                        let handle = this.tokio.clone();
                                        let a = acc_discover.clone();
                                        this.vm.cloud.loading = true;
                                        cx.notify();
                                        cx.spawn(async move |this, cx| {
                                            let res = handle
                                                .spawn(async move {
                                                    let dp = clouds.discovery_provider(a.provider);
                                                    let dbs =
                                                        dp.discover_databases(&a, None).await?;
                                                    let jumps =
                                                        dp.discover_jump_targets(&a, None).await?;
                                                    Ok::<_, ds_domain::AppError>((dbs, jumps))
                                                })
                                                .await;
                                            let _ = this.update(cx, |this, cx| {
                                                this.vm.cloud.loading = false;
                                                match res {
                                                    Ok(Ok((dbs, jumps))) => {
                                                        this.vm.cloud.discovered_dbs = dbs.items;
                                                        this.vm.cloud.discovered_jumps =
                                                            jumps.items;
                                                        this.vm.cloud.permission_warning = dbs
                                                            .permission_warning
                                                            .or(jumps.permission_warning);
                                                    }
                                                    Ok(Err(e)) => {
                                                        this.vm.banner_error =
                                                            Some((e.message, e.remediation));
                                                    }
                                                    Err(e) => {
                                                        this.vm.banner_error =
                                                            Some((e.to_string(), None));
                                                    }
                                                }
                                                cx.notify();
                                            });
                                        })
                                        .detach();
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("cunlink-{acc_id}")))
                                    .label("Unlink")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let _ = this.services.repo.delete_cloud_account(acc_id);
                                        this.vm.cloud.accounts = this
                                            .services
                                            .repo
                                            .list_cloud_accounts()
                                            .unwrap_or_default();
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        }

        if !self.vm.cloud.discovered_dbs.is_empty() {
            root = root.child(section_header(tokens, "Discovered Cloud Databases"));
            for db in &self.vm.cloud.discovered_dbs {
                root = root.child(
                    div()
                        .p(px(8.0))
                        .rounded(px(radii::SM))
                        .bg(tokens.surface)
                        .border_1()
                        .border_color(tokens.border)
                        .text_xs()
                        .text_color(tokens.text_primary)
                        .child(format!(
                            "{} · {} · host={} · {}",
                            db.display_name,
                            db.engine_hint.as_deref().unwrap_or("DB"),
                            db.host.as_deref().unwrap_or("—"),
                            if db.private_only { "PRIVATE" } else { "PUBLIC" }
                        )),
                );
            }
        }

        root
    }

    fn render_diagnostics(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut root = div()
            .flex()
            .flex_col()
            .size_full()
            .p(px(20.0))
            .gap(px(12.0))
            .bg(tokens.canvas)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_lg()
                            .text_color(tokens.text_primary)
                            .child("Staged Connectivity Diagnostics"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .when_some(self.selected_profile().cloned(), |el, prof| {
                                el.child(
                                    Button::new("diag-run-selected")
                                        .primary()
                                        .label(format!("Run Diagnostics for '{}'", prof.name))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.run_diagnostics_for_profile(
                                                prof.clone(),
                                                None,
                                                cx,
                                            );
                                        })),
                                )
                            })
                            .when_some(self.vm.diagnostics.report.clone(), |el, rep| {
                                el.child(
                                    Button::new("diag-export")
                                        .label("Export Sanitized Report")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(dest) = rfd::FileDialog::new()
                                                .set_file_name("database-studio-diagnostics.json")
                                                .save_file()
                                                && let Ok(json) =
                                                    ds_diagnostics::render_sanitized_report(&rep)
                                            {
                                                let _ = std::fs::write(&dest, json);
                                                this.vm.diagnostics.exported_path =
                                                    Some(dest.display().to_string());
                                                cx.notify();
                                            }
                                        })),
                                )
                            }),
                    ),
            );

        if self.vm.diagnostics.running {
            root = root.child(state_banner(
                tokens,
                SemanticTone::Accent,
                "Running Staged Connectivity Probes...",
                "Checking helpers → cloud identity → target → tunnel → TLS → DB auth → SELECT 1.",
                None,
            ));
        } else if let Some(ref rep) = self.vm.diagnostics.report {
            for stage in &rep.stages {
                root = root.child(diagnostic_stage_row(tokens, stage));
            }
            if let Some(ref p) = self.vm.diagnostics.exported_path {
                root = root.child(state_banner(
                    tokens,
                    SemanticTone::Success,
                    "Sanitized Report Exported",
                    format!("Saved redacted diagnostic JSON to {p}"),
                    None,
                ));
            }
        } else {
            root = root.child(state_banner(
                tokens,
                SemanticTone::Neutral,
                "No Diagnostic Run Yet",
                "Select a profile or click 'Test Connection' in the Connection Wizard to inspect every layer.",
                None,
            ));
        }

        root
    }

    fn render_history(&self, tokens: &AstryxTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div()
            .flex()
            .flex_col()
            .size_full()
            .p(px(20.0))
            .gap(px(10.0))
            .bg(tokens.canvas)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_lg()
                            .text_color(tokens.text_primary)
                            .child("Query History"),
                    )
                    .child(
                        Button::new("hist-purge")
                            .label("Purge All History")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let _ = this.services.repo.purge_all_history();
                                this.vm.history.clear();
                                this.vm.banner_info =
                                    Some("Local query history purged.".to_string());
                                cx.notify();
                            })),
                    ),
            );

        if self.vm.history.is_empty() {
            root = root.child(state_banner(
                tokens,
                SemanticTone::Neutral,
                "No Recorded History",
                "Executed SQL statements appear here. Production profiles omit SQL text by default.",
                None,
            ));
        } else {
            for entry in self.vm.history.iter().take(50) {
                let sql_opt = entry.sql_text.clone();
                let pid = entry.profile_id;
                let eid = entry.id;
                root = root.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .p(px(8.0))
                        .rounded(px(radii::SM))
                        .bg(tokens.surface)
                        .border_1()
                        .border_color(tokens.border)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(div().text_xs().text_color(tokens.text_primary).child(
                                    sql_opt.clone().unwrap_or_else(|| {
                                        "[SQL text omitted by Production privacy policy]"
                                            .to_string()
                                    }),
                                ))
                                .child(div().text_xs().text_color(tokens.text_secondary).child(
                                    format!(
                                        "{} · {:?} · {} ms · {}",
                                        entry.profile_name,
                                        entry.status,
                                        entry.duration_ms,
                                        entry.executed_at.format("%Y-%m-%d %H:%M:%S UTC")
                                    ),
                                )),
                        )
                        .when_some(sql_opt, |el, sql_text| {
                            el.child(
                                Button::new(SharedString::from(format!("reopen-{eid}")))
                                    .label("Reopen")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let mut tab =
                                            OpenWorkspaceTab::new_sql(pid, this.vm.tabs.len() + 1);
                                        tab.sql_text = sql_text.clone();
                                        let tid = tab.id;
                                        this.vm.tabs.push(tab);
                                        this.vm.active_tab_id = Some(tid);
                                        this.vm.route = Some(AppRoute::Workspace);
                                        this.sql_input.update(cx, |i, cx| {
                                            i.set_value(sql_text.clone(), window, cx);
                                        });
                                        cx.notify();
                                    })),
                            )
                        }),
                );
            }
        }
        root
    }

    fn render_settings(&self, tokens: &AstryxTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let s = &self.vm.settings;
        let mut root = div()
            .flex()
            .flex_col()
            .size_full()
            .p(px(20.0))
            .gap(px(12.0))
            .bg(tokens.canvas)
            .child(
                div()
                    .text_lg()
                    .text_color(tokens.text_primary)
                    .child("Settings & Official Helper Toolchain"),
            )
            .child(section_header(tokens, "Appearance (Astryx Native)"))
            .child(
                div().flex().gap(px(6.0)).children(
                    [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark]
                        .into_iter()
                        .map(|mode| {
                            Button::new(SharedString::from(format!("theme-{mode:?}")))
                                .label(format!(
                                    "{}{mode:?}",
                                    if s.theme == mode { "● " } else { "" }
                                ))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.vm.settings.theme = mode;
                                    let _ = this.services.repo.save_settings(&this.vm.settings);
                                    cx.notify();
                                }))
                        }),
                ),
            )
            .child(section_header(tokens, "Grid Density"))
            .child(
                div().flex().gap(px(6.0)).children(
                    [
                        UiDensity::Compact,
                        UiDensity::Comfortable,
                        UiDensity::Spacious,
                    ]
                    .into_iter()
                    .map(|d| {
                        Button::new(SharedString::from(format!("dens-{d:?}")))
                            .label(format!("{}{d:?}", if s.density == d { "● " } else { "" }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.vm.settings.density = d;
                                let _ = this.services.repo.save_settings(&this.vm.settings);
                                cx.notify();
                            }))
                    }),
                ),
            )
            .child(section_header(tokens, "Privacy & Local Storage"))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        Button::new("set-csv-guard")
                            .label(if s.safe_csv_formula_guard {
                                "[✓] Safe CSV formula-injection guard"
                            } else {
                                "[ ] Safe CSV formula-injection guard"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.settings.safe_csv_formula_guard =
                                    !this.vm.settings.safe_csv_formula_guard;
                                let _ = this.services.repo.save_settings(&this.vm.settings);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("set-purge-drafts")
                            .label("Purge Saved SQL Drafts")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let _ = this.services.repo.purge_all_drafts();
                                this.vm.banner_info =
                                    Some("Purged all locally persisted SQL drafts.".to_string());
                                cx.notify();
                            })),
                    ),
            )
            .child(section_header(tokens, "Official Cloud & Tunnel Helpers"));

        for h in &self.vm.helpers {
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .p(px(8.0))
                    .rounded(px(radii::SM))
                    .bg(tokens.surface)
                    .border_1()
                    .border_color(tokens.border)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(tokens.text_primary)
                                    .child(format!("{} ({})", h.display_name, h.helper_id)),
                            )
                            .child(
                                div().text_xs().text_color(tokens.text_secondary).child(
                                    h.detected_version
                                        .clone()
                                        .unwrap_or_else(|| h.notes.clone()),
                                ),
                            ),
                    )
                    .child(status_pill(
                        tokens,
                        if h.installed && h.verified {
                            "INSTALLED"
                        } else {
                            "MISSING"
                        },
                        if h.installed && h.verified {
                            SemanticTone::Success
                        } else {
                            SemanticTone::Warning
                        },
                    )),
            );
        }

        root
    }

    fn render_status_bar(&self, tokens: &AstryxTokens) -> impl IntoElement {
        let prof = self.selected_profile();
        let connected = prof.is_some_and(|p| self.vm.active_profile_ids.contains(&p.id));
        let tls_label = prof
            .map(|p| p.tls_policy.mode.status_label())
            .unwrap_or("No Active Connection");
        let transport_label = prof
            .map(|p| p.transport.summary())
            .unwrap_or_else(|| "—".to_string());

        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(26.0))
            .px(px(12.0))
            .bg(tokens.surface)
            .border_t_1()
            .border_color(tokens.border)
            .text_xs()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(status_pill(
                        tokens,
                        if connected {
                            "Connected"
                        } else {
                            "Disconnected"
                        },
                        if connected {
                            SemanticTone::Success
                        } else {
                            SemanticTone::Neutral
                        },
                    ))
                    .when_some(prof, |el, p| {
                        el.child(env_badge(tokens, p.environment)).child(
                            div().text_color(tokens.text_secondary).child(format!(
                                "{} · {} · {}",
                                p.engine.display_name(),
                                transport_label,
                                tls_label
                            )),
                        )
                    }),
            )
            .child(div().text_color(tokens.text_secondary).child(
                self.vm.last_query_ms.map_or_else(
                    || "Idle · Local-First".to_string(),
                    |ms| format!("Last query: {ms} ms"),
                ),
            ))
    }
}

impl Render for StudioShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens(window);
        let route = self.vm.route.unwrap_or(AppRoute::Workspace);

        let main_view = match route {
            AppRoute::Workspace => self.render_workspace_center(&tokens, cx).into_any_element(),
            AppRoute::NewConnection => self
                .render_connection_wizard(&tokens, cx)
                .into_any_element(),
            AppRoute::CloudAccounts => self.render_cloud_accounts(&tokens, cx).into_any_element(),
            AppRoute::Diagnostics => self.render_diagnostics(&tokens, cx).into_any_element(),
            AppRoute::QueryHistory => self.render_history(&tokens, cx).into_any_element(),
            AppRoute::Settings => self.render_settings(&tokens, cx).into_any_element(),
        };

        let mut root = div()
            .flex()
            .flex_col()
            .size_full()
            .bg(tokens.canvas)
            .text_color(tokens.text_primary)
            .on_action(cx.listener(|this, _: &OpenCommandPalette, _, cx| {
                this.vm.show_command_palette = !this.vm.show_command_palette;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NewConnection, _, cx| {
                this.vm.wizard = ConnectionWizardDraft::default();
                this.vm.route = Some(AppRoute::NewConnection);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NewSqlTab, window, cx| {
                if let Some(pid) = this.vm.selected_profile_id {
                    let tab = OpenWorkspaceTab::new_sql(pid, this.vm.tabs.len() + 1);
                    let tid = tab.id;
                    let draft = tab.sql_text.clone();
                    this.vm.tabs.push(tab);
                    this.vm.active_tab_id = Some(tid);
                    this.vm.route = Some(AppRoute::Workspace);
                    this.sql_input.update(cx, |i, cx| {
                        i.set_value(draft, window, cx);
                    });
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &CloseActiveTab, _, cx| {
                if let Some(tid) = this.vm.active_tab_id {
                    this.vm.tabs.retain(|t| t.id != tid);
                    this.vm.active_tab_id = this.vm.tabs.last().map(|t| t.id);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &RunCurrentStatement, _, cx| {
                this.execute_active_sql(false, false, cx);
            }))
            .on_action(cx.listener(|this, _: &RunAllStatements, _, cx| {
                this.execute_active_sql(true, false, cx);
            }))
            .on_action(cx.listener(|this, _: &SaveSqlDraft, _, cx| {
                // Cmd+S ALWAYS saves draft only, NEVER commits database changes!
                if let Some(t) = this.active_tab_mut()
                    && t.kind == TabKind::Sql
                {
                    t.dirty = false;
                    this.vm.banner_info =
                        Some("Draft saved locally (database not modified).".to_string());
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                this.vm.show_sidebar = !this.vm.show_sidebar;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleInspector, _, cx| {
                this.vm.show_inspector = !this.vm.show_inspector;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SwitchToWorkspace, _, cx| {
                this.vm.route = Some(AppRoute::Workspace);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SwitchToCloud, _, cx| {
                this.vm.route = Some(AppRoute::CloudAccounts);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SwitchToSettings, _, cx| {
                this.vm.route = Some(AppRoute::Settings);
                cx.notify();
            }))
            .child(self.render_top_bar(&tokens, cx));

        if let Some((ref err_msg, ref rem)) = self.vm.banner_error {
            root = root.child(div().px(px(12.0)).py(px(6.0)).child(state_banner(
                &tokens,
                SemanticTone::Danger,
                "Actionable Error",
                err_msg.clone(),
                rem.clone(),
            )));
        } else if let Some(ref info) = self.vm.banner_info {
            root = root.child(
                div()
                    .px(px(12.0))
                    .py(px(4.0))
                    .bg(tokens.selection)
                    .border_b_1()
                    .border_color(tokens.border)
                    .text_xs()
                    .text_color(tokens.accent)
                    .child(info.clone()),
            );
        }

        if self.vm.show_command_palette {
            let query = self.palette_input.read(cx).value().to_ascii_lowercase();
            let matches: Vec<ConnectionProfile> = self
                .vm
                .profiles
                .iter()
                .filter(|p| query.is_empty() || p.name.to_ascii_lowercase().contains(&query))
                .take(8)
                .cloned()
                .collect();
            let mut pal = div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .p(px(12.0))
                .bg(tokens.surface)
                .border_b_1()
                .border_color(tokens.accent)
                .child(section_header(
                    &tokens,
                    "Command Palette (Highlight never executes destructive actions)",
                ))
                .child(Input::new(&self.palette_input));
            for p in matches {
                let p_id = p.id;
                let p_name = p.name.clone();
                pal = pal.child(
                    Button::new(SharedString::from(format!("pal-{p_id}")))
                        .label(format!(
                            "Select Profile: {p_name} ({})",
                            p.environment.label()
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.vm.selected_profile_id = Some(p_id);
                            this.vm.show_command_palette = false;
                            this.vm.route = Some(AppRoute::Workspace);
                            cx.notify();
                        })),
                );
            }
            root = root.child(pal);
        }

        root.child(
            div()
                .flex()
                .flex_1()
                .size_full()
                .when(self.vm.show_sidebar, |el| {
                    el.child(self.render_sidebar(&tokens, cx))
                })
                .child(div().flex_1().size_full().child(main_view)),
        )
        .child(self.render_status_bar(&tokens))
    }
}

/// Launches the native macOS GPUI window with full menus, shortcuts, and helper cleanup.
pub fn launch_desktop_app(services: Arc<AppServices>, tokio: TokioHandle) {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);

            cx.bind_keys([
                KeyBinding::new("cmd-k", OpenCommandPalette, None),
                KeyBinding::new("cmd-n", NewConnection, None),
                KeyBinding::new("cmd-t", NewSqlTab, None),
                KeyBinding::new("cmd-w", CloseActiveTab, None),
                KeyBinding::new("cmd-enter", RunCurrentStatement, None),
                KeyBinding::new("cmd-shift-enter", RunAllStatements, None),
                KeyBinding::new("cmd-s", SaveSqlDraft, None),
                KeyBinding::new("cmd-b", ToggleSidebar, None),
                KeyBinding::new("cmd-i", ToggleInspector, None),
                KeyBinding::new("cmd-1", SwitchToWorkspace, None),
                KeyBinding::new("cmd-2", SwitchToCloud, None),
                KeyBinding::new("cmd-3", SwitchToSettings, None),
            ]);

            cx.set_menus(vec![
                Menu {
                    name: "Database Studio".into(),
                    disabled: false,
                    items: vec![
                        MenuItem::action("Settings...", SwitchToSettings),
                        MenuItem::separator(),
                        MenuItem::action("Quit Database Studio", QuitApp),
                    ],
                },
                Menu {
                    name: "File".into(),
                    disabled: false,
                    items: vec![
                        MenuItem::action("New Connection", NewConnection),
                        MenuItem::action("New SQL Tab", NewSqlTab),
                        MenuItem::action("Save SQL Draft", SaveSqlDraft),
                        MenuItem::action("Close Tab", CloseActiveTab),
                    ],
                },
                Menu {
                    name: "Query".into(),
                    disabled: false,
                    items: vec![
                        MenuItem::action("Run Current Statement", RunCurrentStatement),
                        MenuItem::action("Run All Statements", RunAllStatements),
                    ],
                },
                Menu {
                    name: "View".into(),
                    disabled: false,
                    items: vec![
                        MenuItem::action("Command Palette", OpenCommandPalette),
                        MenuItem::action("Toggle Sidebar", ToggleSidebar),
                        MenuItem::action("Toggle Cell Inspector", ToggleInspector),
                    ],
                },
            ]);

            let services_quit = services.clone();
            let tokio_quit = tokio.clone();
            cx.on_action(move |_: &QuitApp, cx| {
                let s = services_quit.clone();
                tokio_quit.block_on(async move {
                    s.shutdown().await;
                });
                cx.quit();
            });

            let bounds = gpui_kit::Bounds::centered(None, size(px(1280.0), px(820.0)), cx);
            let services_win = services.clone();
            let tokio_win = tokio.clone();
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(
                        px(layout::MIN_WINDOW_WIDTH_PT),
                        px(layout::MIN_WINDOW_HEIGHT_PT),
                    )),
                    ..Default::default()
                },
                cx,
                move |window, cx| {
                    cx.new(|cx| StudioShell::new(services_win, tokio_win, window, cx))
                },
            )
            .expect("Failed to open Database Studio main window");
        });
}

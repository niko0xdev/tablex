//! Native macOS Astryx Native GPUI shell for Database Studio.
//!
//! Features:
//! - Unified macOS TitleBar with native traffic lights, segmented nav, and Spotlight-style `⌘K` search.
//! - Full `gpui-component` Light/Dark/System theme synchronization (zero clashing controls).
//! - Real Lucide SVG icons (`AllAssets`), crisp sidebar explorer tree, native IDE tabs,
//!   spreadsheet-grade virtualized data grid (no buttons in cells!), Tree-sitter SQL editor,
//!   and scrollable forms/inspector panels.

use chrono::Utc;
use ds_cloud::run_staged_diagnostics;
use ds_db_core::{analyze_destructive_sql, synthesize_table_ddl};
use ds_design_system::{
    AstryxTokens, SemanticTone, card_surface, cell_inspector_panel, diagnostic_stage_row,
    env_badge, keycap, layout, radii, section_header, state_banner, status_pill,
    sync_gpui_component_theme,
};
use ds_domain::{
    AuthMethod, CloudAccount, CloudProvider, ConnectionProfile, EditOp, EngineKind, Environment,
    ExecuteOptions, PendingEdit, RowKey, SecretString, SortDirection, TabKind, TableBrowseQuery,
    ThemeMode, TlsMode, ToolchainSupervisor, TypedValue, UiDensity, WorkspaceTab,
};
use ds_engine::{AppServices, ExportFormat, ExportOptions};
use gpui_kit::assets::{AllAssets, IconName};
use gpui_kit::component::{
    Disableable as _, Sizable as _, TitleBar,
    button::{Button, ButtonVariants as _},
    input::{Editor, EditorState, Input, InputEvent, InputState},
};
use gpui_kit::{
    AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement, KeyBinding,
    Menu, MenuItem, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, WindowBounds, WindowOptions, actions, div,
    prelude::FluentBuilder as _, px, size, svg,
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

fn lucide(icon: IconName, sz: f32, color: gpui_kit::Hsla) -> impl IntoElement {
    svg()
        .path(icon.path())
        .size(px(sz))
        .flex_shrink_0()
        .text_color(color)
}

pub struct StudioShell {
    services: Arc<AppServices>,
    tokio: TokioHandle,
    vm: AppViewModel,
    theme_synced: bool,
    // Controlled input entities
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
        sync_gpui_component_theme(settings.theme, window, cx);

        let profiles = services.repo.list_profiles().unwrap_or_default();
        let cloud_accounts = services.repo.list_cloud_accounts().unwrap_or_default();
        let history = services
            .repo
            .list_history(None, None, 100)
            .unwrap_or_default();

        let sql_input = cx.new(|cx| {
            EditorState::new(window, cx).language("sql").placeholder(
                "-- Write SQL here. ⌘↩ runs current statement · ⌘S saves local draft only.",
            )
        });
        let profile_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filter connections..."));
        let palette_input = cx
            .new(|cx| InputState::new(window, cx).placeholder("Jump to connection or command..."));
        let cell_edit_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("New value (NULL for SQL NULL)"));
        let filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filter WHERE clause..."));

        let wiz_name = cx.new(|cx| InputState::new(window, cx).placeholder("e.g. Local Postgres"));
        let wiz_host = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("127.0.0.1");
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
                .placeholder("Password (session-only by default)")
        });
        let wiz_sqlite =
            cx.new(|cx| InputState::new(window, cx).placeholder("/path/to/database.sqlite3"));
        let wiz_transport_target = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("SSH host / SSM instance ID / Cloud SQL conn name")
        });

        let cloud_name =
            cx.new(|cx| InputState::new(window, cx).placeholder("Account label (e.g. AWS Prod)"));
        let cloud_selector = cx.new(|cx| {
            InputState::new(window, cx).placeholder("AWS profile / gcloud email / Azure account")
        });
        let cloud_scope = cx.new(|cx| {
            InputState::new(window, cx).placeholder("GCP Project / Azure Tenant / AWS Account")
        });
        let cloud_secondary = cx.new(|cx| {
            InputState::new(window, cx).placeholder("AWS Region (us-east-1) / Azure Sub ID")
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
            theme_synced: true,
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

    fn apply_theme(&mut self, mode: ThemeMode, window: &mut Window, cx: &mut Context<Self>) {
        self.vm.settings.theme = mode;
        sync_gpui_component_theme(mode, window, cx);
        let _ = self.services.repo.save_settings(&self.vm.settings);
        cx.notify();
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
                    let first_ns = namespaces
                        .iter()
                        .find(|n| !n.is_system)
                        .or_else(|| namespaces.first())
                        .map(|n| n.name.clone());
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
        if let Some(existing) = self.vm.tabs.iter().find(|t| {
            t.profile_id == profile_id
                && t.namespace.as_deref() == Some(namespace.as_str())
                && t.table.as_deref() == Some(table.as_str())
        }) {
            self.vm.active_tab_id = Some(existing.id);
            self.vm.route = Some(AppRoute::Workspace);
            cx.notify();
            return;
        }
        let tab = OpenWorkspaceTab::new_table(
            profile_id,
            namespace,
            table,
            self.vm.settings.default_page_size,
        );
        let tab_id = tab.id;
        self.vm.tabs.push(tab);
        self.vm.active_tab_id = Some(tab_id);
        self.vm.route = Some(AppRoute::Workspace);
        self.reload_table_tab(tab_id, cx);
    }

    fn open_new_sql_tab(&mut self, pid: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let tab = OpenWorkspaceTab::new_sql(pid, self.vm.tabs.len() + 1);
        let tid = tab.id;
        let draft = tab.sql_text.clone();
        self.vm.tabs.push(tab);
        self.vm.active_tab_id = Some(tid);
        self.vm.selected_profile_id = Some(pid);
        self.vm.route = Some(AppRoute::Workspace);
        self.sql_input.update(cx, |inp, cx| {
            inp.set_value(draft, window, cx);
        });
        cx.notify();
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
                this.vm.banner_info = Some("Cancellation request sent to server.".to_string());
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
                "Stable key columns are not present in current projection.".to_string(),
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
        self.vm.banner_info = Some(format!("Saved profile '{}'.", profile.name));
        self.vm.route = Some(AppRoute::Workspace);
        if connect_after {
            self.connect_profile(profile, cx);
        } else {
            cx.notify();
        }
    }

    // -------------------------------------------------------------------------
    // Grok-style Ultra-Minimal Top TitleBar with Centered Pill Command Bar
    // -------------------------------------------------------------------------
    fn render_top_bar(&self, tokens: &AstryxTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let selected_prod = self
            .selected_profile()
            .is_some_and(|p| p.environment.is_production());

        TitleBar::new().child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .w_full()
                .pr(px(12.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().size(px(8.0)).rounded_full().bg(tokens.accent))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_primary)
                                .child("Database Studio"),
                        )
                        .child(
                            div()
                                .px(px(6.0))
                                .py(px(1.0))
                                .rounded_full()
                                .bg(tokens.accent_secondary_bg)
                                .border_1()
                                .border_color(tokens.accent_secondary)
                                .font_family("SF Mono")
                                .text_size(px(9.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.accent_secondary)
                                .child("NEON"),
                        ),
                )
                .child(
                    div()
                        .id("spotlight-search-trigger")
                        .flex()
                        .items_center()
                        .justify_between()
                        .w(px(340.0))
                        .px(px(12.0))
                        .py(px(4.0))
                        .rounded_full()
                        .bg(tokens.surface)
                        .border_1()
                        .border_color(tokens.border)
                        .cursor_pointer()
                        .hover(|s| s.border_color(tokens.accent).bg(tokens.surface_raised))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.vm.show_command_palette = !this.vm.show_command_palette;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(lucide(IconName::DatabaseSearch, 13.0, tokens.accent))
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(tokens.text_muted)
                                        .child("Jump to connection, table, or SQL..."),
                                ),
                        )
                        .child(keycap(tokens, "⌘K")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .when(selected_prod, |el| {
                            el.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .px(px(9.0))
                                    .py(px(3.0))
                                    .rounded_full()
                                    .bg(tokens.prod_bg)
                                    .border_1()
                                    .border_color(tokens.prod_border)
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.prod_fg)
                                    .child(lucide(IconName::ShieldAlert, 12.0, tokens.prod_fg))
                                    .child("PROD · READ-ONLY"),
                            )
                        })
                        .child(
                            div()
                                .id("new-conn-cta")
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .px(px(11.0))
                                .py(px(4.0))
                                .rounded_full()
                                .bg(tokens.accent)
                                .hover(|s| s.bg(tokens.accent_hover))
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.on_accent)
                                .child(lucide(IconName::ServerPlus, 12.5, tokens.on_accent))
                                .child("Connect")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.vm.wizard = ConnectionWizardDraft::default();
                                    this.vm.route = Some(AppRoute::NewConnection);
                                    cx.notify();
                                })),
                        ),
                ),
        )
    }

    // -------------------------------------------------------------------------
    // Muse-style Floating Vertical Activity Icon Rail (52pt)
    // -------------------------------------------------------------------------
    fn render_activity_rail(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let route = self.vm.route.unwrap_or(AppRoute::Workspace);
        let next_theme = if tokens.is_dark {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        };

        let rail_btn = |id: &'static str,
                        icon: IconName,
                        target: AppRoute,
                        accent_color: gpui_kit::Hsla,
                        cx: &mut Context<Self>| {
            let active = route == target;
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_center()
                .size(px(36.0))
                .rounded(px(radii::MD))
                .cursor_pointer()
                .bg(if active {
                    tokens.selection
                } else {
                    gpui_kit::transparent_black()
                })
                .border_1()
                .border_color(if active {
                    accent_color
                } else {
                    gpui_kit::transparent_black()
                })
                .hover(|s| {
                    if active {
                        s
                    } else {
                        s.bg(tokens.surface_hover)
                    }
                })
                .child(lucide(
                    icon,
                    16.0,
                    if active {
                        accent_color
                    } else {
                        tokens.text_muted
                    },
                ))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.vm.route = Some(target);
                    if target == AppRoute::QueryHistory {
                        this.vm.history = this
                            .services
                            .repo
                            .list_history(None, None, 100)
                            .unwrap_or_default();
                    }
                    cx.notify();
                }))
        };

        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_between()
            .w(px(layout::RAIL_WIDTH_PT))
            .flex_shrink_0()
            .h_full()
            .py(px(10.0))
            .rounded(px(radii::LG))
            .bg(tokens.rail)
            .border_1()
            .border_color(tokens.border_subtle)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.0))
                    .child(rail_btn(
                        "rail-ws",
                        IconName::Table2,
                        AppRoute::Workspace,
                        tokens.accent,
                        cx,
                    ))
                    .child(rail_btn(
                        "rail-new",
                        IconName::ServerPlus,
                        AppRoute::NewConnection,
                        tokens.success,
                        cx,
                    ))
                    .child(rail_btn(
                        "rail-cloud",
                        IconName::Cloud,
                        AppRoute::CloudAccounts,
                        tokens.accent_secondary,
                        cx,
                    ))
                    .child(rail_btn(
                        "rail-hist",
                        IconName::FileCode,
                        AppRoute::QueryHistory,
                        tokens.accent,
                        cx,
                    ))
                    .child(rail_btn(
                        "rail-diag",
                        IconName::Activity,
                        AppRoute::Diagnostics,
                        tokens.warning,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("rail-toggle-sidebar")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(36.0))
                            .rounded(px(radii::MD))
                            .cursor_pointer()
                            .bg(if self.vm.show_sidebar {
                                tokens.surface_raised
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .hover(|s| s.bg(tokens.surface_hover))
                            .child(lucide(
                                IconName::LayoutPanelLeft,
                                15.5,
                                if self.vm.show_sidebar {
                                    tokens.accent
                                } else {
                                    tokens.text_muted
                                },
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.show_sidebar = !this.vm.show_sidebar;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("rail-theme-toggle")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(36.0))
                            .rounded(px(radii::MD))
                            .cursor_pointer()
                            .hover(|s| s.bg(tokens.surface_hover))
                            .child(lucide(
                                if tokens.is_dark {
                                    IconName::Sun
                                } else {
                                    IconName::Moon
                                },
                                15.5,
                                tokens.accent_secondary,
                            ))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_theme(next_theme, window, cx);
                            })),
                    )
                    .child(rail_btn(
                        "rail-settings",
                        IconName::Settings2,
                        AppRoute::Settings,
                        tokens.accent,
                        cx,
                    )),
            )
    }

    // -------------------------------------------------------------------------
    // Sleek Native macOS Sidebar & Explorer Tree
    // -------------------------------------------------------------------------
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

        let mut list_box = div()
            .id("sidebar-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .gap(px(4.0))
            .overflow_y_scroll();

        if filtered_profiles.is_empty() {
            list_box = list_box.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.0))
                    .p(px(16.0))
                    .rounded(px(radii::MD))
                    .border_1()
                    .border_color(tokens.border_subtle)
                    .child(lucide(IconName::Server, 20.0, tokens.text_muted))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tokens.text_secondary)
                            .child("No connections"),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(tokens.text_muted)
                            .child("Press ⌘N to add PostgreSQL, MySQL, or SQLite."),
                    ),
            );
        } else {
            for prof in filtered_profiles {
                let pid = prof.id;
                let is_connected = self.vm.active_profile_ids.contains(&pid);
                let is_selected = self.vm.selected_profile_id == Some(pid);
                let prof_connect = prof.clone();
                let prof_clone = prof.clone();

                let subtitle = if prof.engine.is_file_based() {
                    prof.sqlite_path
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .and_then(|n| n.to_str())
                        .unwrap_or("SQLite")
                        .to_string()
                } else {
                    format!("{}:{}", prof.host, prof.port)
                };

                let mut item = div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .p(px(8.0))
                    .rounded(px(radii::MD))
                    .bg(if is_selected {
                        tokens.selection
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .border_1()
                    .border_color(if is_selected {
                        tokens.accent
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .hover(|s| {
                        if is_selected {
                            s
                        } else {
                            s.bg(tokens.surface_raised)
                        }
                    })
                    .child(
                        div()
                            .id(SharedString::from(format!("prof-row-{pid}")))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.vm.selected_profile_id = Some(pid);
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .min_w_0()
                                    .child(div().size(px(7.0)).rounded_full().flex_shrink_0().bg(
                                        if is_connected {
                                            tokens.success
                                        } else {
                                            tokens.border
                                        },
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(tokens.text_primary)
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .child(prof.name.clone()),
                                    ),
                            )
                            .child(env_badge(tokens, prof.environment)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .pl(px(13.0))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(tokens.text_muted)
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .child(format!(
                                        "{} · {}",
                                        prof.engine.display_name(),
                                        subtitle
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .pl(px(13.0))
                            .pt(px(2.0))
                            .child(
                                div()
                                    .id(SharedString::from(format!("conn-{pid}")))
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .px(px(7.0))
                                    .py(px(2.5))
                                    .rounded(px(radii::SM))
                                    .cursor_pointer()
                                    .bg(if is_connected {
                                        tokens.surface_raised
                                    } else {
                                        tokens.canvas
                                    })
                                    .border_1()
                                    .border_color(tokens.border)
                                    .hover(|s| s.border_color(tokens.accent))
                                    .text_size(px(11.0))
                                    .text_color(tokens.text_primary)
                                    .child(lucide(
                                        if is_connected {
                                            IconName::Unplug
                                        } else {
                                            IconName::Plug
                                        },
                                        11.0,
                                        if is_connected {
                                            tokens.warning
                                        } else {
                                            tokens.success
                                        },
                                    ))
                                    .child(if is_connected {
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
                                div()
                                    .id(SharedString::from(format!("sql-{pid}")))
                                    .flex()
                                    .items_center()
                                    .gap(px(3.0))
                                    .px(px(6.0))
                                    .py(px(2.5))
                                    .rounded(px(radii::SM))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(tokens.surface_hover))
                                    .text_size(px(11.0))
                                    .text_color(tokens.text_secondary)
                                    .child(lucide(IconName::SquareTerminal, 11.0, tokens.accent))
                                    .child("SQL")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_new_sql_tab(pid, window, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("clone-{pid}")))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(22.0))
                                    .rounded(px(radii::SM))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(tokens.surface_hover))
                                    .child(lucide(IconName::Copy, 11.5, tokens.text_muted))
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
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("del-{pid}")))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(22.0))
                                    .rounded(px(radii::SM))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(tokens.danger_bg))
                                    .child(lucide(IconName::Trash, 11.5, tokens.text_muted))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.disconnect_profile(pid, cx);
                                        let _ = this.services.repo.delete_profile(pid);
                                        this.vm.profiles =
                                            this.services.repo.list_profiles().unwrap_or_default();
                                        if this.vm.selected_profile_id == Some(pid) {
                                            this.vm.selected_profile_id = None;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    );

                // Clean explorer tree for connected profile
                if is_connected && let Some(namespaces) = self.vm.explorer.namespaces.get(&pid) {
                    let mut tree = div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .pl(px(10.0))
                        .pt(px(6.0))
                        .border_t_1()
                        .border_color(tokens.border_subtle);
                    for ns in namespaces.iter().filter(|n| !n.is_system).take(8) {
                        let ns_name = ns.name.clone();
                        tree = tree.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .py(px(3.0))
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tokens.text_secondary)
                                .child(lucide(IconName::ChevronDown, 11.0, tokens.text_muted))
                                .child(lucide(IconName::Folder, 12.0, tokens.accent))
                                .child(ns_name.clone()),
                        );
                        if let Some(objs) = self.vm.explorer.objects.get(&(pid, ns_name.clone())) {
                            for obj in objs.iter().take(60) {
                                let tname = obj.name.clone();
                                let ns_for_open = ns_name.clone();
                                let tname_for_open = tname.clone();
                                let is_active_tbl = self.active_tab().is_some_and(|t| {
                                    t.profile_id == pid
                                        && t.namespace.as_deref() == Some(ns_name.as_str())
                                        && t.table.as_deref() == Some(tname.as_str())
                                });
                                tree = tree.child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "tbl-{pid}-{ns_name}-{tname}"
                                        )))
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .pl(px(18.0))
                                        .pr(px(6.0))
                                        .py(px(3.5))
                                        .rounded(px(radii::SM))
                                        .cursor_pointer()
                                        .bg(if is_active_tbl {
                                            tokens.canvas
                                        } else {
                                            gpui_kit::transparent_black()
                                        })
                                        .hover(|s| s.bg(tokens.surface_hover))
                                        .text_size(px(12.0))
                                        .text_color(if is_active_tbl {
                                            tokens.accent
                                        } else {
                                            tokens.text_primary
                                        })
                                        .child(lucide(
                                            IconName::Table2,
                                            12.0,
                                            if is_active_tbl {
                                                tokens.accent
                                            } else {
                                                tokens.text_muted
                                            },
                                        ))
                                        .child(tname)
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
            .flex_shrink_0()
            .h_full()
            .rounded(px(radii::LG))
            .overflow_hidden()
            .bg(tokens.surface)
            .border_1()
            .border_color(tokens.border)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .p(px(10.0))
                    .border_b_1()
                    .border_color(tokens.border_subtle)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(section_header(tokens, "Connections"))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(tokens.text_muted)
                                    .child(format!("{}", self.vm.profiles.len())),
                            ),
                    )
                    .child(Input::new(&self.profile_search_input).small()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .p(px(8.0))
                    .overflow_hidden()
                    .child(list_box),
            )
            .child(
                div()
                    .id("sidebar-cloud-footer")
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.0))
                    .py(px(10.0))
                    .border_t_1()
                    .border_color(tokens.border)
                    .cursor_pointer()
                    .hover(|s| s.bg(tokens.surface_hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.vm.route = Some(AppRoute::CloudAccounts);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(lucide(IconName::Cloud, 14.0, tokens.accent))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(tokens.text_primary)
                                            .child("Cloud Accounts"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(tokens.text_muted)
                                            .child(format!(
                                                "{} linked · AWS · GCP · Azure",
                                                self.vm.cloud.accounts.len()
                                            )),
                                    ),
                            ),
                    )
                    .child(lucide(IconName::ChevronRight, 13.0, tokens.text_muted)),
            )
    }

    // -------------------------------------------------------------------------
    // Grok-Inspired Centered Neon Welcome Stage (UI01)
    // -------------------------------------------------------------------------
    fn render_welcome(&self, tokens: &AstryxTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let action_tile = |id: &'static str,
                           icon: IconName,
                           title: &'static str,
                           desc: &'static str,
                           glow: gpui_kit::Hsla,
                           badge_bg: gpui_kit::Hsla| {
            div()
                .id(id)
                .flex()
                .flex_col()
                .flex_1()
                .gap(px(10.0))
                .p(px(18.0))
                .rounded(px(radii::LG))
                .bg(tokens.surface_raised)
                .border_1()
                .border_color(tokens.border)
                .border_t_2()
                .cursor_pointer()
                .hover(move |s| s.bg(tokens.surface_hover).border_color(glow))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(34.0))
                        .rounded(px(radii::MD))
                        .bg(badge_bg)
                        .border_1()
                        .border_color(glow)
                        .child(lucide(icon, 16.5, glow)),
                )
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_primary)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(tokens.text_secondary)
                        .child(desc),
                )
        };

        div()
            .id("welcome-scroll")
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .size_full()
            .p(px(36.0))
            .bg(tokens.surface)
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .w_full()
                    .max_w(px(740.0))
                    .gap(px(26.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(54.0))
                                    .rounded(px(16.0))
                                    .bg(tokens.selection)
                                    .border_2()
                                    .border_color(tokens.accent)
                                    .child(lucide(IconName::Zap, 24.0, tokens.accent)),
                            )
                            .child(
                                div()
                                    .text_size(px(26.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(tokens.text_primary)
                                    .child("Where are we querying today?"),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(tokens.text_secondary)
                                    .child("Local-first Rust & GPUI workspace · PostgreSQL, MySQL, SQLite · AWS, GCP & Azure tunnels"),
                            ),
                    )
                    .child(
                        div()
                            .id("grok-hero-bar")
                            .flex()
                            .items_center()
                            .justify_between()
                            .w_full()
                            .h(px(50.0))
                            .pl(px(18.0))
                            .pr(px(8.0))
                            .rounded_full()
                            .bg(tokens.canvas)
                            .border_1()
                            .border_color(tokens.border)
                            .cursor_pointer()
                            .hover(|s| s.border_color(tokens.accent))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.show_command_palette = true;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(lucide(IconName::DatabaseSearch, 16.0, tokens.accent))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .text_color(tokens.text_muted)
                                            .child("Search saved profiles, jump to a table, or start a new connection..."),
                                    ),
                            )
                            .child(
                                div()
                                    .id("grok-hero-cta")
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .px(px(14.0))
                                    .py(px(7.0))
                                    .rounded_full()
                                    .bg(tokens.accent)
                                    .hover(|s| s.bg(tokens.accent_hover))
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.on_accent)
                                    .child(lucide(IconName::ServerPlus, 13.0, tokens.on_accent))
                                    .child("New Connection")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.vm.wizard = ConnectionWizardDraft::default();
                                        this.vm.route = Some(AppRoute::NewConnection);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .w_full()
                            .gap(px(12.0))
                            .child(
                                action_tile(
                                    "tile-new-conn",
                                    IconName::ServerPlus,
                                    "PostgreSQL & MySQL",
                                    "Strict TLS VerifyFull, SSH, SOCKS5, Kubernetes, or Cloud tunnels.",
                                    tokens.accent,
                                    tokens.selection,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.vm.wizard = ConnectionWizardDraft::default();
                                    this.vm.route = Some(AppRoute::NewConnection);
                                    cx.notify();
                                })),
                            )
                            .child(
                                action_tile(
                                    "tile-open-sqlite",
                                    IconName::Folder,
                                    "Local SQLite",
                                    "Open or create .sqlite3 files locally with zero configuration.",
                                    tokens.accent_secondary,
                                    tokens.accent_secondary_bg,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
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
                                    }
                                })),
                            )
                            .child(
                                action_tile(
                                    "tile-cloud",
                                    IconName::Cloud,
                                    "Cloud Identity & Tunnels",
                                    "AWS SSM / RDS IAM, GCP Cloud SQL / IAP, Azure Bastion / Entra.",
                                    tokens.success,
                                    tokens.success_bg,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.vm.route = Some(AppRoute::CloudAccounts);
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_center()
                            .gap(px(16.0))
                            .pt(px(4.0))
                            .child(div().flex().items_center().gap(px(6.0)).child(keycap(tokens, "⌘K")).child(div().text_size(px(11.5)).text_color(tokens.text_muted).child("Palette")))
                            .child(div().flex().items_center().gap(px(6.0)).child(keycap(tokens, "⌘N")).child(div().text_size(px(11.5)).text_color(tokens.text_muted).child("Connect")))
                            .child(div().flex().items_center().gap(px(6.0)).child(keycap(tokens, "⌘T")).child(div().text_size(px(11.5)).text_color(tokens.text_muted).child("SQL")))
                            .child(div().flex().items_center().gap(px(6.0)).child(keycap(tokens, "⌘↩")).child(div().text_size(px(11.5)).text_color(tokens.text_muted).child("Run")))
                            .child(div().flex().items_center().gap(px(6.0)).child(keycap(tokens, "⌘S")).child(div().text_size(px(11.5)).text_color(tokens.text_muted).child("Save Draft"))),
                    ),
            )
    }

    // -------------------------------------------------------------------------
    // Native IDE Tab Bar & Central Workspace (UI08)
    // -------------------------------------------------------------------------
    fn render_workspace_center(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if self.vm.tabs.is_empty() {
            return div().size_full().child(self.render_welcome(tokens, cx));
        }

        let mut tab_bar = div()
            .flex()
            .items_end()
            .gap(px(1.0))
            .h(px(34.0))
            .px(px(6.0))
            .bg(tokens.surface)
            .border_b_1()
            .border_color(tokens.border);

        for tab in &self.vm.tabs {
            let tid = tab.id;
            let active = self.vm.active_tab_id == Some(tid);
            let icon = match tab.kind {
                TabKind::Sql => IconName::SquareTerminal,
                TabKind::Structure => IconName::Layers,
                _ => IconName::Table2,
            };

            tab_bar = tab_bar.child(
                div()
                    .id(SharedString::from(format!("tab-sel-{tid}")))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .h(px(30.0))
                    .px(px(10.0))
                    .rounded_t(px(radii::MD))
                    .cursor_pointer()
                    .bg(if active {
                        tokens.canvas
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .border_t_2()
                    .border_l_1()
                    .border_r_1()
                    .border_color(if active {
                        tokens.accent
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .hover(|s| {
                        if active {
                            s
                        } else {
                            s.bg(tokens.surface_hover)
                        }
                    })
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
                    }))
                    .child(lucide(
                        icon,
                        12.0,
                        if active {
                            tokens.accent
                        } else {
                            tokens.text_muted
                        },
                    ))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(if active {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if active {
                                tokens.text_primary
                            } else {
                                tokens.text_secondary
                            })
                            .child(if tab.dirty {
                                format!("● {}", tab.title)
                            } else {
                                tab.title.clone()
                            }),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("tab-close-{tid}")))
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(16.0))
                            .rounded(px(radii::SM))
                            .hover(|s| s.bg(tokens.surface_hover))
                            .child(lucide(IconName::Close, 10.0, tokens.text_muted))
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

        if let Some(pid) = self.vm.selected_profile_id {
            tab_bar = tab_bar.child(
                div()
                    .id("tab-add-sql")
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(26.0))
                    .px(px(7.0))
                    .mb(px(2.0))
                    .ml(px(4.0))
                    .rounded(px(radii::SM))
                    .cursor_pointer()
                    .hover(|s| s.bg(tokens.surface_hover))
                    .text_size(px(12.0))
                    .text_color(tokens.text_secondary)
                    .child("+")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_new_sql_tab(pid, window, cx);
                    })),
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
            .overflow_hidden()
            .child(tab_bar)
            .child(div().flex_1().size_full().overflow_hidden().child(body))
    }

    // -------------------------------------------------------------------------
    // Spreadsheet-Grade Data Grid (UI09) + Pending Changes (UI13) + Inspector
    // -------------------------------------------------------------------------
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
            .h(px(40.0))
            .px(px(12.0))
            .gap(px(10.0))
            .bg(tokens.canvas)
            .border_b_1()
            .border_color(tokens.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.text_primary)
                            .child(lucide(IconName::Table2, 13.0, tokens.accent))
                            .child(format!(
                                "{} / {}",
                                tab.namespace.as_deref().unwrap_or("main"),
                                tab.table.as_deref().unwrap_or("")
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .p(px(2.0))
                            .rounded(px(radii::MD))
                            .bg(tokens.surface_raised)
                            .child(
                                div()
                                    .id("seg-data")
                                    .px(px(8.0))
                                    .py(px(2.5))
                                    .rounded(px(radii::SM))
                                    .bg(tokens.canvas)
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tokens.text_primary)
                                    .child("Data"),
                            )
                            .child(
                                div()
                                    .id("seg-struct")
                                    .px(px(8.0))
                                    .py(px(2.5))
                                    .rounded(px(radii::SM))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(tokens.surface_hover))
                                    .text_size(px(11.5))
                                    .text_color(tokens.text_secondary)
                                    .child("Structure")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(t) =
                                            this.vm.tabs.iter_mut().find(|t| t.id == tid)
                                        {
                                            t.kind = TabKind::Structure;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w(px(210.0))
                            .child(Input::new(&self.filter_input).small()),
                    )
                    .child(
                        Button::new("grid-refresh")
                            .small()
                            .outline()
                            .label("Refresh")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.reload_table_tab(tid, cx);
                            })),
                    )
                    .child(
                        Button::new("grid-export-csv")
                            .small()
                            .ghost()
                            .label("CSV")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.export_active_table(ExportFormat::Csv, cx);
                            })),
                    )
                    .child(
                        Button::new("grid-export-json")
                            .small()
                            .ghost()
                            .label("JSON")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.export_active_table(ExportFormat::JsonArray, cx);
                            })),
                    )
                    .when(pending_count > 0, |el| {
                        el.child(
                            Button::new("grid-review-pending")
                                .small()
                                .primary()
                                .label(format!("Review Pending ({pending_count})"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                                        t.show_pending_panel = !t.show_pending_panel;
                                    }
                                    cx.notify();
                                })),
                        )
                    }),
            );

        // Clean spreadsheet grid
        let mut grid_wrap = div()
            .flex()
            .flex_col()
            .flex_1()
            .size_full()
            .overflow_hidden()
            .bg(tokens.canvas);

        if let Some(ref page) = tab.browse_page {
            if let Some(ref warn) = page.performance_warning {
                grid_wrap = grid_wrap.child(div().p(px(8.0)).child(state_banner(
                    tokens,
                    SemanticTone::Warning,
                    "Pagination Notice",
                    warn.clone(),
                    None,
                )));
            }

            let mut table_scroll = div()
                .id(SharedString::from(format!("grid-scroll-{tid}")))
                .flex()
                .flex_col()
                .flex_1()
                .overflow_scroll();

            // Sticky-feel crisp column header row
            let mut hdr = div()
                .flex()
                .items_center()
                .h(px(30.0))
                .bg(tokens.surface)
                .border_b_1()
                .border_color(tokens.border)
                .child(
                    div()
                        .w(px(44.0))
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_end()
                        .pr(px(8.0))
                        .border_r_1()
                        .border_color(tokens.border_subtle)
                        .font_family("SF Mono")
                        .text_size(px(10.5))
                        .text_color(tokens.text_muted)
                        .child("#"),
                );

            for (c_idx, col) in page.columns.iter().enumerate() {
                let col_name = col.name.clone();
                let sort_arrow = match &tab.sort_by {
                    Some((c, SortDirection::Asc)) if c == &col_name => " ↑",
                    Some((c, SortDirection::Desc)) if c == &col_name => " ↓",
                    _ => "",
                };
                let next_dir = match &tab.sort_by {
                    Some((c, SortDirection::Asc)) if c == &col_name => SortDirection::Desc,
                    _ => SortDirection::Asc,
                };
                hdr = hdr.child(
                    div()
                        .id(SharedString::from(format!("sort-{tid}-{c_idx}")))
                        .w(px(164.0))
                        .flex_shrink_0()
                        .h_full()
                        .px(px(10.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .border_r_1()
                        .border_color(tokens.border_subtle)
                        .cursor_pointer()
                        .hover(|s| s.bg(tokens.surface_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                                t.sort_by = Some((col_name.clone(), next_dir));
                                t.page_offset = 0;
                            }
                            this.reload_table_tab(tid, cx);
                        }))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_primary)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(format!("{}{sort_arrow}", col.name)),
                        )
                        .child(
                            div()
                                .font_family("SF Mono")
                                .text_size(px(10.0))
                                .text_color(tokens.text_muted)
                                .child(col.type_name.to_ascii_lowercase()),
                        ),
                );
            }
            table_scroll = table_scroll.child(hdr);

            if page.rows.is_empty() {
                table_scroll = table_scroll.child(div().p(px(24.0)).child(state_banner(
                    tokens,
                    SemanticTone::Neutral,
                    "No Rows Returned",
                    "This table or filter returned 0 rows.",
                    None,
                )));
            } else {
                for (r_idx, row) in page.rows.iter().take(100).enumerate() {
                    let row_num = page.page_offset + r_idx + 1;
                    let row_bg = if r_idx % 2 == 0 {
                        tokens.canvas
                    } else {
                        tokens.surface
                    };
                    let mut r_el = div()
                        .flex()
                        .items_center()
                        .h(px(row_h))
                        .bg(row_bg)
                        .border_b_1()
                        .border_color(tokens.border_subtle)
                        .hover(|s| s.bg(tokens.surface_raised))
                        .child(
                            div()
                                .w(px(44.0))
                                .h_full()
                                .flex()
                                .items_center()
                                .justify_end()
                                .pr(px(8.0))
                                .border_r_1()
                                .border_color(tokens.border_subtle)
                                .font_family("SF Mono")
                                .text_size(px(10.5))
                                .text_color(tokens.text_muted)
                                .child(row_num.to_string()),
                        );

                    for (c_idx, cell) in row.cells.iter().enumerate() {
                        let selected = tab.selected_cell == Some((r_idx, c_idx));
                        let is_numeric = matches!(
                            cell,
                            TypedValue::Int(_)
                                | TypedValue::UInt(_)
                                | TypedValue::Decimal(_)
                                | TypedValue::Float(_)
                        );
                        let is_null = cell.is_null();
                        let display = cell.display_truncated(34);
                        let full = cell.display_full();

                        r_el = r_el.child(
                            div()
                                .id(SharedString::from(format!("cell-{tid}-{r_idx}-{c_idx}")))
                                .w(px(164.0))
                                .flex_shrink_0()
                                .h_full()
                                .px(px(10.0))
                                .flex()
                                .items_center()
                                .when(is_numeric, |s| s.justify_end())
                                .border_r_1()
                                .border_color(if selected {
                                    tokens.accent
                                } else {
                                    tokens.border_subtle
                                })
                                .when(selected, |s| {
                                    s.bg(tokens.selection)
                                        .border_1()
                                        .border_color(tokens.accent)
                                })
                                .cursor_pointer()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                                        t.selected_cell = Some((r_idx, c_idx));
                                    }
                                    this.cell_edit_input.update(cx, |inp, cx| {
                                        inp.set_value(full.clone(), window, cx);
                                    });
                                    cx.notify();
                                }))
                                .child(if is_null {
                                    div()
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded(px(3.0))
                                        .bg(tokens.surface_raised)
                                        .font_family("SF Mono")
                                        .text_size(px(10.0))
                                        .text_color(tokens.text_muted)
                                        .child("NULL")
                                } else {
                                    div()
                                        .when(is_numeric, |s| s.font_family("SF Mono"))
                                        .text_size(px(12.0))
                                        .text_color(tokens.text_primary)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(display)
                                }),
                        );
                    }
                    table_scroll = table_scroll.child(r_el);
                }
            }

            grid_wrap = grid_wrap.child(table_scroll);

            // Clean pagination bar
            let can_prev = tab.page_offset > 0;
            let can_next = page.has_more;
            grid_wrap = grid_wrap.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(34.0))
                    .px(px(12.0))
                    .bg(tokens.surface)
                    .border_t_1()
                    .border_color(tokens.border)
                    .child(
                        div()
                            .font_family("SF Mono")
                            .text_size(px(11.0))
                            .text_color(tokens.text_secondary)
                            .child(format!(
                                "{} rows · offset {} · {} ms",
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
                                    .xsmall()
                                    .outline()
                                    .label("← Prev")
                                    .disabled(!can_prev)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(t) =
                                            this.vm.tabs.iter_mut().find(|t| t.id == tid)
                                        {
                                            t.page_offset =
                                                t.page_offset.saturating_sub(t.page_size);
                                        }
                                        this.reload_table_tab(tid, cx);
                                    })),
                            )
                            .child(
                                Button::new("page-next")
                                    .xsmall()
                                    .outline()
                                    .label("Next →")
                                    .disabled(!can_next)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(t) =
                                            this.vm.tabs.iter_mut().find(|t| t.id == tid)
                                        {
                                            t.page_offset += t.page_size;
                                        }
                                        this.reload_table_tab(tid, cx);
                                    })),
                            ),
                    ),
            );
        } else {
            grid_wrap = grid_wrap.child(div().p(px(24.0)).child(state_banner(
                tokens,
                SemanticTone::Accent,
                "Loading Table Data...",
                "Streaming first page from server.",
                None,
            )));
        }

        // Pending changes review drawer (UI13)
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
                .border_t_2()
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
                                .child(
                                    Button::new("pending-undo")
                                        .xsmall()
                                        .outline()
                                        .label("Undo Last")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(t) =
                                                this.vm.tabs.iter_mut().find(|t| t.id == tid)
                                            {
                                                t.pending_edits.undo_last();
                                            }
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("pending-discard")
                                        .xsmall()
                                        .ghost()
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
                                        .xsmall()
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
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(radii::SM))
                        .bg(tokens.canvas)
                        .border_1()
                        .border_color(if conflict.is_some() {
                            tokens.danger
                        } else {
                            tokens.border
                        })
                        .font_family("SF Mono")
                        .text_size(px(11.0))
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
            grid_wrap = grid_wrap.child(panel);
        }

        // Right-hand Cell Inspector (284pt)
        let inspector = if self.vm.show_inspector {
            let mut insp = div()
                .w(px(layout::INSPECTOR_DEFAULT_PT))
                .flex_shrink_0()
                .h_full()
                .flex()
                .flex_col()
                .bg(tokens.surface)
                .border_l_1()
                .border_color(tokens.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(12.0))
                        .py(px(8.0))
                        .border_b_1()
                        .border_color(tokens.border_subtle)
                        .child(section_header(tokens, "Cell Inspector")),
                );
            if let Some((col_name, val)) = tab.selected_cell_value() {
                insp = insp
                    .child(cell_inspector_panel(tokens, &col_name, &val))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .p(px(12.0))
                            .border_t_1()
                            .border_color(tokens.border_subtle)
                            .child(section_header(tokens, "Stage Safe Edit"))
                            .child(Input::new(&self.cell_edit_input).small())
                            .child(
                                Button::new("stage-cell-edit")
                                    .small()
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
                        .p(px(16.0))
                        .text_size(px(12.0))
                        .text_color(tokens.text_muted)
                        .child("Click any cell in the grid to inspect full values or stage safe optimistic edits."),
                );
            }
            Some(insp)
        } else {
            None
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .child(toolbar)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .size_full()
                    .overflow_hidden()
                    .child(grid_wrap)
                    .children(inspector),
            )
    }

    // -------------------------------------------------------------------------
    // Structure & Constraints (UI11 + UI12)
    // -------------------------------------------------------------------------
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
            .id(SharedString::from(format!("struct-scroll-{tid}")))
            .flex()
            .flex_col()
            .size_full()
            .p(px(20.0))
            .gap(px(14.0))
            .bg(tokens.canvas)
            .overflow_y_scroll()
            .child(
                div().flex().items_center().justify_between().child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            Button::new("struct-back-data")
                                .small()
                                .outline()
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
                                .text_size(px(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_primary)
                                .child(format!(
                                    "{}.{}",
                                    tab.namespace.as_deref().unwrap_or("main"),
                                    tab.table.as_deref().unwrap_or("")
                                )),
                        ),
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
            let mut cols_card = card_surface(tokens).child(section_header(tokens, "Columns"));
            for col in &meta.columns {
                cols_card = cols_card.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(radii::SM))
                        .bg(tokens.canvas)
                        .border_1()
                        .border_color(tokens.border_subtle)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .font_family("SF Mono")
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(tokens.text_primary)
                                        .child(col.name.clone()),
                                )
                                .when(col.is_primary_key, |el| {
                                    el.child(status_pill(tokens, "PK", SemanticTone::Accent))
                                }),
                        )
                        .child(
                            div()
                                .font_family("SF Mono")
                                .text_size(px(11.5))
                                .text_color(tokens.text_secondary)
                                .child(format!(
                                    "{} · {} · default={}",
                                    col.data_type,
                                    if col.nullable { "NULL" } else { "NOT NULL" },
                                    col.default_expr.as_deref().unwrap_or("—")
                                )),
                        ),
                );
            }
            content = content.child(cols_card);

            let mut idx_card =
                card_surface(tokens).child(section_header(tokens, "Indexes & Foreign Keys"));
            if meta.indexes.is_empty() && meta.foreign_keys.is_empty() {
                idx_card = idx_card.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.text_muted)
                        .child("No secondary indexes or foreign keys."),
                );
            }
            for idx in &meta.indexes {
                idx_card = idx_card.child(
                    div()
                        .font_family("SF Mono")
                        .text_size(px(11.5))
                        .text_color(tokens.text_secondary)
                        .child(format!(
                            "INDEX {} ({}) {}",
                            idx.name,
                            idx.columns.join(", "),
                            if idx.is_unique { "[UNIQUE]" } else { "" }
                        )),
                );
            }
            for fk in &meta.foreign_keys {
                idx_card = idx_card.child(
                    div()
                        .font_family("SF Mono")
                        .text_size(px(11.5))
                        .text_color(tokens.text_secondary)
                        .child(format!(
                            "FK {} ({}) → {} ({})",
                            fk.name,
                            fk.columns.join(", "),
                            fk.referenced_table,
                            fk.referenced_columns.join(", ")
                        )),
                );
            }
            content = content.child(idx_card).child(
                card_surface(tokens)
                    .child(section_header(tokens, "DDL Preview"))
                    .child(
                        div()
                            .p(px(12.0))
                            .rounded(px(radii::MD))
                            .bg(tokens.canvas)
                            .border_1()
                            .border_color(tokens.border)
                            .font_family("SF Mono")
                            .text_size(px(12.0))
                            .text_color(tokens.text_primary)
                            .child(synthesize_table_ddl(engine, meta)),
                    ),
            );
        }

        content
    }

    // -------------------------------------------------------------------------
    // SQL Editor & Streaming Results (UI10)
    // -------------------------------------------------------------------------
    fn render_sql_tab(
        &self,
        tokens: &AstryxTokens,
        tab: &OpenWorkspaceTab,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut container = div()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .bg(tokens.canvas)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(40.0))
                    .px(px(12.0))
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
                                    .small()
                                    .primary()
                                    .label("Run (⌘↩)")
                                    .disabled(tab.running_query)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.execute_active_sql(false, false, cx);
                                    })),
                            )
                            .child(
                                Button::new("sql-run-all")
                                    .small()
                                    .outline()
                                    .label("Run All (⌘⇧↩)")
                                    .disabled(tab.running_query)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.execute_active_sql(true, false, cx);
                                    })),
                            )
                            .child(
                                Button::new("sql-cancel")
                                    .small()
                                    .ghost()
                                    .label("Cancel")
                                    .disabled(!tab.running_query)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.cancel_active_sql(cx);
                                    })),
                            )
                            .child(
                                Button::new("sql-save-draft")
                                    .small()
                                    .ghost()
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
                                                "Draft saved locally (database not modified)."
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
                    .p(px(10.0))
                    .bg(tokens.surface)
                    .border_b_1()
                    .border_color(tokens.danger)
                    .child(state_banner(
                        tokens,
                        SemanticTone::Danger,
                        "Confirm Potentially Destructive SQL",
                        reason.clone(),
                        Some(
                            "Click 'Confirm & Execute' only if you intend to modify/drop data."
                                .to_string(),
                        ),
                    ))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .pt(px(8.0))
                            .child(
                                Button::new("confirm-destructive-run")
                                    .small()
                                    .primary()
                                    .label("Confirm & Execute")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.execute_active_sql(false, true, cx);
                                    })),
                            )
                            .child(
                                Button::new("cancel-destructive-run")
                                    .small()
                                    .outline()
                                    .label("Cancel")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.vm.pending_destructive_confirm = None;
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        }

        // Full-bleed Tree-sitter SQL Editor
        container = container.child(
            div()
                .h(px(240.0))
                .p(px(10.0))
                .border_b_1()
                .border_color(tokens.border)
                .child(Editor::new(&self.sql_input).h_full()),
        );

        // Results pane
        let mut results_box = div()
            .id("sql-results-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .overflow_scroll();

        if let Some(ref res) = tab.query_result {
            results_box = results_box.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(tokens.surface)
                    .border_b_1()
                    .border_color(tokens.border)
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
                            .font_family("SF Mono")
                            .text_size(px(11.0))
                            .text_color(tokens.text_secondary)
                            .child(format!(
                                "{} ms · {} rows · affected: {:?}",
                                res.metrics.elapsed_ms,
                                res.metrics.rows_received,
                                res.metrics.affected_rows
                            )),
                    ),
            );

            if let Some(ref err) = res.error {
                results_box = results_box.child(div().p(px(12.0)).child(state_banner(
                    tokens,
                    SemanticTone::Danger,
                    format!("Query Error ({:?})", err.category),
                    err.message.clone(),
                    err.remediation.clone(),
                )));
            }

            if let Some(first_set) = res.result_sets.first()
                && !first_set.columns.is_empty()
            {
                let mut hdr = div()
                    .flex()
                    .h(px(28.0))
                    .items_center()
                    .bg(tokens.surface_raised)
                    .border_b_1()
                    .border_color(tokens.border);
                for c in &first_set.columns {
                    hdr = hdr.child(
                        div()
                            .w(px(160.0))
                            .flex_shrink_0()
                            .px(px(10.0))
                            .border_r_1()
                            .border_color(tokens.border_subtle)
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.text_primary)
                            .child(c.name.clone()),
                    );
                }
                results_box = results_box.child(hdr);

                for (r_idx, row) in first_set.rows.iter().take(100).enumerate() {
                    let mut r_el = div()
                        .flex()
                        .h(px(26.0))
                        .items_center()
                        .bg(if r_idx % 2 == 0 {
                            tokens.canvas
                        } else {
                            tokens.surface
                        })
                        .border_b_1()
                        .border_color(tokens.border_subtle);
                    for cell in &row.cells {
                        r_el = r_el.child(
                            div()
                                .w(px(160.0))
                                .flex_shrink_0()
                                .px(px(10.0))
                                .border_r_1()
                                .border_color(tokens.border_subtle)
                                .font_family("SF Mono")
                                .text_size(px(11.5))
                                .text_color(if cell.is_null() {
                                    tokens.text_muted
                                } else {
                                    tokens.text_primary
                                })
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(cell.display_truncated(30)),
                        );
                    }
                    results_box = results_box.child(r_el);
                }
            }
        } else {
            results_box = results_box.child(
                div()
                    .p(px(24.0))
                    .text_size(px(12.0))
                    .text_color(tokens.text_muted)
                    .child("Press ⌘↩ to execute the statement under cursor and stream typed results here."),
            );
        }

        container.child(results_box)
    }

    // -------------------------------------------------------------------------
    // Polished 4-Step Connection Wizard (UI03 + UI06)
    // -------------------------------------------------------------------------
    fn render_connection_wizard(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let w = &self.vm.wizard;

        let pill = |id: SharedString, label: String, active: bool| {
            div()
                .id(id)
                .px(px(11.0))
                .py(px(5.0))
                .rounded(px(radii::MD))
                .cursor_pointer()
                .bg(if active {
                    tokens.selection
                } else {
                    tokens.canvas
                })
                .border_1()
                .border_color(if active { tokens.accent } else { tokens.border })
                .hover(|s| {
                    if active {
                        s
                    } else {
                        s.bg(tokens.surface_hover)
                    }
                })
                .text_size(px(12.0))
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if active {
                    tokens.accent
                } else {
                    tokens.text_primary
                })
                .child(label)
        };

        let tabs = div()
            .flex()
            .gap(px(4.0))
            .p(px(3.0))
            .rounded(px(radii::LG))
            .bg(tokens.surface_raised)
            .children(
                [
                    (WizardTab::General, "1. General"),
                    (WizardTab::Connectivity, "2. Connectivity"),
                    (WizardTab::Authentication, "3. Authentication"),
                    (WizardTab::Advanced, "4. Advanced & Safety"),
                ]
                .into_iter()
                .map(|(tab_enum, label)| {
                    let active = w.tab == tab_enum;
                    div()
                        .id(SharedString::from(format!("wtab-{tab_enum:?}")))
                        .flex_1()
                        .flex()
                        .justify_center()
                        .py(px(6.0))
                        .rounded(px(radii::MD))
                        .cursor_pointer()
                        .bg(if active {
                            tokens.canvas
                        } else {
                            gpui_kit::transparent_black()
                        })
                        .text_size(px(12.0))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active {
                            tokens.text_primary
                        } else {
                            tokens.text_secondary
                        })
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.vm.wizard.tab = tab_enum;
                            cx.notify();
                        }))
                }),
            );

        let mut card = card_surface(tokens);
        match w.tab {
            WizardTab::General => {
                card = card
                    .child(section_header(tokens, "Database Engine"))
                    .child(
                        div().flex().gap(px(8.0)).children(
                            [
                                EngineKind::Postgres,
                                EngineKind::Sqlite,
                                EngineKind::Mysql,
                                EngineKind::MariaDb,
                            ]
                            .into_iter()
                            .map(|eng| {
                                pill(
                                    SharedString::from(format!("eng-{eng:?}")),
                                    eng.display_name().to_string(),
                                    w.engine == eng,
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.vm.wizard.engine = eng;
                                        if let Some(p) = eng.default_port() {
                                            this.wiz_port.update(cx, |i, cx| {
                                                i.set_value(p.to_string(), window, cx);
                                            });
                                        }
                                        cx.notify();
                                    },
                                ))
                            }),
                        ),
                    )
                    .child(section_header(tokens, "Environment"))
                    .child(
                        div().flex().gap(px(8.0)).children(
                            [
                                Environment::Local,
                                Environment::Dev,
                                Environment::Staging,
                                Environment::Production,
                            ]
                            .into_iter()
                            .map(|env| {
                                pill(
                                    SharedString::from(format!("env-{env:?}")),
                                    env.label().to_string(),
                                    w.environment == env,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.vm.wizard.environment = env;
                                        if env.is_production() {
                                            this.vm.wizard.readonly = true;
                                            this.vm.wizard.history_save_sql = false;
                                        }
                                        cx.notify();
                                    },
                                ))
                            }),
                        ),
                    )
                    .child(section_header(tokens, "Connection Name"))
                    .child(Input::new(&self.wiz_name).small());

                if w.engine.is_file_based() {
                    card = card
                        .child(section_header(tokens, "SQLite File Path"))
                        .child(Input::new(&self.wiz_sqlite).small());
                } else {
                    card = card
                        .child(section_header(tokens, "Host, Port & Database"))
                        .child(
                            div()
                                .flex()
                                .gap(px(8.0))
                                .child(div().flex_1().child(Input::new(&self.wiz_host).small()))
                                .child(div().w(px(100.0)).child(Input::new(&self.wiz_port).small()))
                                .child(div().w(px(180.0)).child(Input::new(&self.wiz_db).small())),
                        );
                }
            }
            WizardTab::Connectivity => {
                card = card
                    .child(section_header(tokens, "Network Transport / Cloud Tunnel"))
                    .child(div().flex().flex_wrap().gap(px(8.0)).children(
                        TransportKindChoice::ALL.iter().copied().map(|tk| {
                            pill(
                                SharedString::from(format!("tk-{tk:?}")),
                                tk.label().to_string(),
                                w.transport_kind == tk,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.vm.wizard.transport_kind = tk;
                                    cx.notify();
                                },
                            ))
                        }),
                    ))
                    .child(section_header(
                        tokens,
                        "Tunnel Target / Bastion / Instance Connection Name",
                    ))
                    .child(Input::new(&self.wiz_transport_target).small());
            }
            WizardTab::Authentication => {
                card = card
                    .child(section_header(tokens, "Authentication Method"))
                    .child(
                        div().flex().flex_wrap().gap(px(8.0)).children(
                            [
                                AuthMethod::None,
                                AuthMethod::Password,
                                AuthMethod::AwsRdsIam,
                                AuthMethod::GcpCloudSqlIam,
                                AuthMethod::AzureEntra,
                            ]
                            .into_iter()
                            .map(|am| {
                                pill(
                                    SharedString::from(format!("am-{am:?}")),
                                    am.display_name().to_string(),
                                    w.auth_method == am,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.vm.wizard.auth_method = am;
                                        cx.notify();
                                    },
                                ))
                            }),
                        ),
                    )
                    .child(section_header(tokens, "Credentials"))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(div().flex_1().child(Input::new(&self.wiz_user).small()))
                            .child(div().flex_1().child(Input::new(&self.wiz_pass).small())),
                    )
                    .child(
                        pill(
                            "wiz-remember-toggle".into(),
                            if w.remember_secret {
                                "✓ Remember password in macOS Keychain".to_string()
                            } else {
                                "Remember password in macOS Keychain (off: session-only memory)"
                                    .to_string()
                            },
                            w.remember_secret,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.vm.wizard.remember_secret = !this.vm.wizard.remember_secret;
                            cx.notify();
                        })),
                    );
            }
            WizardTab::Advanced => {
                card = card
                    .child(section_header(tokens, "TLS Verification Policy"))
                    .child(
                        div().flex().flex_wrap().gap(px(8.0)).children(
                            [
                                TlsMode::VerifyFull,
                                TlsMode::VerifyCa,
                                TlsMode::Require,
                                TlsMode::Disable,
                            ]
                            .into_iter()
                            .map(|tm| {
                                pill(
                                    SharedString::from(format!("tls-{tm:?}")),
                                    tm.status_label().to_string(),
                                    w.tls_mode == tm,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.vm.wizard.tls_mode = tm;
                                        cx.notify();
                                    },
                                ))
                            }),
                        ),
                    )
                    .child(section_header(tokens, "Safety & Privacy"))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.0))
                            .child(
                                pill(
                                    "wiz-ro-toggle".into(),
                                    if w.readonly {
                                        "✓ Enforced Read-Only Mode".to_string()
                                    } else {
                                        "Enforced Read-Only Mode (Off)".to_string()
                                    },
                                    w.readonly,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.vm.wizard.readonly = !this.vm.wizard.readonly;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                pill(
                                    "wiz-hist-toggle".into(),
                                    if w.history_save_sql {
                                        "✓ Save SQL in Local History".to_string()
                                    } else {
                                        "Omit SQL from Local History (Prod Default)".to_string()
                                    },
                                    w.history_save_sql,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.vm.wizard.history_save_sql =
                                            !this.vm.wizard.history_save_sql;
                                        cx.notify();
                                    },
                                )),
                            ),
                    );
            }
        }

        div()
            .id("wizard-scroll")
            .flex()
            .flex_col()
            .items_center()
            .size_full()
            .p(px(28.0))
            .bg(tokens.canvas)
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .max_w(px(740.0))
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(18.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(tokens.text_primary)
                                            .child("New Connection Profile"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(tokens.text_secondary)
                                            .child("Test connection runs 7-stage diagnostics without saving credentials."),
                                    ),
                            )
                            .child(
                                Button::new("wiz-cancel")
                                    .small()
                                    .ghost()
                                    .label("Cancel")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.vm.route = Some(AppRoute::Workspace);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(tabs)
                    .child(card)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .pt(px(4.0))
                            .child(
                                Button::new("wiz-test")
                                    .small()
                                    .outline()
                                    .label("Test Connection")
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
                                div()
                                    .flex()
                                    .gap(px(8.0))
                                    .child(
                                        Button::new("wiz-save")
                                            .small()
                                            .outline()
                                            .label("Save Profile")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.save_wizard_profile(false, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("wiz-save-connect")
                                            .small()
                                            .primary()
                                            .label("Save & Connect")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.save_wizard_profile(true, cx);
                                            })),
                                    ),
                            ),
                    ),
            )
    }

    // -------------------------------------------------------------------------
    // Cloud Accounts (UI04) & Discovery (UI05)
    // -------------------------------------------------------------------------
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
        let mut inner = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(820.0))
            .gap(px(16.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(18.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.text_primary)
                            .child("Cloud Accounts & Resource Discovery"),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tokens.text_secondary)
                            .child("Reuses official AWS, Google Cloud, and Azure identity stores without capturing passwords."),
                    ),
            )
            .child(
                card_surface(tokens)
                    .child(section_header(tokens, "Link Cloud Profile"))
                    .child(div().flex().gap(px(8.0)).children(
                        [CloudProvider::Aws, CloudProvider::Gcp, CloudProvider::Azure]
                            .into_iter()
                            .map(|prov| {
                                let active = sel == prov;
                                div()
                                    .id(SharedString::from(format!("cprov-{prov:?}")))
                                    .px(px(12.0))
                                    .py(px(5.0))
                                    .rounded(px(radii::MD))
                                    .cursor_pointer()
                                    .bg(if active { tokens.selection } else { tokens.canvas })
                                    .border_1()
                                    .border_color(if active { tokens.accent } else { tokens.border })
                                    .text_size(px(12.0))
                                    .font_weight(if active {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if active {
                                        tokens.accent
                                    } else {
                                        tokens.text_primary
                                    })
                                    .child(prov.display_name())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.vm.cloud.selected_provider = Some(prov);
                                        cx.notify();
                                    }))
                            }),
                    ))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(div().flex_1().child(Input::new(&self.cloud_name).small()))
                            .child(div().flex_1().child(Input::new(&self.cloud_selector).small())),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .child(div().flex_1().child(Input::new(&self.cloud_scope).small()))
                            .child(div().flex_1().child(Input::new(&self.cloud_secondary).small()))
                            .child(
                                Button::new("cloud-add-account")
                                    .small()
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

        if let Some(ref warn) = self.vm.cloud.permission_warning {
            inner = inner.child(state_banner(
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
            inner = inner.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .p(px(12.0))
                    .rounded(px(radii::LG))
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
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(status_pill(
                                        tokens,
                                        acc.provider.display_name(),
                                        SemanticTone::Accent,
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(tokens.text_primary)
                                            .child(acc.display_name.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(tokens.text_secondary)
                                    .child(verified.map_or_else(
                                        || {
                                            format!(
                                                "Selector: '{}' · Not verified yet",
                                                acc.profile_selector
                                            )
                                        },
                                        |v| {
                                            format!(
                                                "Verified: {} via {}",
                                                v.principal, v.auth_source
                                            )
                                        },
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                Button::new(SharedString::from(format!("cverify-{acc_id}")))
                                    .xsmall()
                                    .outline()
                                    .label("Verify")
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
                                    .xsmall()
                                    .primary()
                                    .label("Discover")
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
                                    .xsmall()
                                    .ghost()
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
            let mut disc =
                card_surface(tokens).child(section_header(tokens, "Discovered Databases"));
            for db in &self.vm.cloud.discovered_dbs {
                disc = disc.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(radii::SM))
                        .bg(tokens.canvas)
                        .border_1()
                        .border_color(tokens.border_subtle)
                        .font_family("SF Mono")
                        .text_size(px(11.5))
                        .text_color(tokens.text_primary)
                        .child(format!(
                            "{} · {} · {} · {}",
                            db.display_name,
                            db.engine_hint.as_deref().unwrap_or("DB"),
                            db.host.as_deref().unwrap_or("—"),
                            if db.private_only { "PRIVATE" } else { "PUBLIC" }
                        )),
                );
            }
            inner = inner.child(disc);
        }

        div()
            .id("cloud-scroll")
            .flex()
            .flex_col()
            .items_center()
            .size_full()
            .p(px(28.0))
            .bg(tokens.canvas)
            .overflow_y_scroll()
            .child(inner)
    }

    // -------------------------------------------------------------------------
    // Staged Diagnostics (UI07)
    // -------------------------------------------------------------------------
    fn render_diagnostics(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut inner = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(780.0))
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(18.0))
                            .font_weight(FontWeight::SEMIBOLD)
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
                                        .small()
                                        .primary()
                                        .label(format!("Run for '{}'", prof.name))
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
                                        .small()
                                        .outline()
                                        .label("Export Sanitized JSON")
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
            inner = inner.child(state_banner(
                tokens,
                SemanticTone::Accent,
                "Running 7-Stage Connectivity Probes...",
                "Helpers → Cloud Identity → Target → Tunnel → TLS → DB Auth → SELECT 1.",
                None,
            ));
        } else if let Some(ref rep) = self.vm.diagnostics.report {
            for stage in &rep.stages {
                inner = inner.child(diagnostic_stage_row(tokens, stage));
            }
            if let Some(ref p) = self.vm.diagnostics.exported_path {
                inner = inner.child(state_banner(
                    tokens,
                    SemanticTone::Success,
                    "Sanitized Report Exported",
                    format!("Saved redacted JSON to {p}"),
                    None,
                ));
            }
        } else {
            inner = inner.child(state_banner(
                tokens,
                SemanticTone::Neutral,
                "No Diagnostic Run Yet",
                "Select a profile or click 'Test Connection' in the Connection Wizard to inspect every transport & auth stage.",
                None,
            ));
        }

        div()
            .id("diag-scroll")
            .flex()
            .flex_col()
            .items_center()
            .size_full()
            .p(px(28.0))
            .bg(tokens.canvas)
            .overflow_y_scroll()
            .child(inner)
    }

    // -------------------------------------------------------------------------
    // Query History (UI14)
    // -------------------------------------------------------------------------
    fn render_history(&self, tokens: &AstryxTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let mut inner = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(820.0))
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(18.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.text_primary)
                            .child("Query History"),
                    )
                    .child(
                        Button::new("hist-purge")
                            .small()
                            .outline()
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
            inner = inner.child(state_banner(
                tokens,
                SemanticTone::Neutral,
                "No Recorded History",
                "Executed SQL statements appear here. Production profiles omit SQL text by default.",
                None,
            ));
        } else {
            for entry in self.vm.history.iter().take(60) {
                let sql_opt = entry.sql_text.clone();
                let pid = entry.profile_id;
                let eid = entry.id;
                inner = inner.child(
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
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .font_family("SF Mono")
                                        .text_size(px(12.0))
                                        .text_color(tokens.text_primary)
                                        .child(sql_opt.clone().unwrap_or_else(|| {
                                            "[SQL text omitted by Production privacy policy]"
                                                .to_string()
                                        })),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(tokens.text_muted)
                                        .child(format!(
                                            "{} · {:?} · {} ms · {}",
                                            entry.profile_name,
                                            entry.status,
                                            entry.duration_ms,
                                            entry.executed_at.format("%Y-%m-%d %H:%M:%S UTC")
                                        )),
                                ),
                        )
                        .when_some(sql_opt, |el, sql_text| {
                            el.child(
                                Button::new(SharedString::from(format!("reopen-{eid}")))
                                    .xsmall()
                                    .outline()
                                    .label("Open in Tab")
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

        div()
            .id("history-scroll")
            .flex()
            .flex_col()
            .items_center()
            .size_full()
            .p(px(28.0))
            .bg(tokens.canvas)
            .overflow_y_scroll()
            .child(inner)
    }

    // -------------------------------------------------------------------------
    // Settings & Official Helper Toolchain (UI16)
    // -------------------------------------------------------------------------
    fn render_settings(&self, tokens: &AstryxTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let s = &self.vm.settings;
        let mut helpers_card =
            card_surface(tokens).child(section_header(tokens, "Official Cloud & Tunnel Helpers"));
        for h in &self.vm.helpers {
            helpers_card = helpers_card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded(px(radii::SM))
                    .bg(tokens.canvas)
                    .border_1()
                    .border_color(tokens.border_subtle)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tokens.text_primary)
                                    .child(format!("{} ({})", h.display_name, h.helper_id)),
                            )
                            .child(
                                div()
                                    .font_family("SF Mono")
                                    .text_size(px(11.0))
                                    .text_color(tokens.text_muted)
                                    .child(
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

        div()
            .id("settings-scroll")
            .flex()
            .flex_col()
            .items_center()
            .size_full()
            .p(px(28.0))
            .bg(tokens.canvas)
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .max_w(px(760.0))
                    .gap(px(16.0))
                    .child(
                        div()
                            .text_size(px(18.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.text_primary)
                            .child("Settings"),
                    )
                    .child(
                        card_surface(tokens)
                            .child(section_header(tokens, "Appearance & Density"))
                            .child(
                                div().flex().gap(px(8.0)).children(
                                    [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark]
                                        .into_iter()
                                        .map(|mode| {
                                            let active = s.theme == mode;
                                            div()
                                                .id(SharedString::from(format!("theme-{mode:?}")))
                                                .px(px(12.0))
                                                .py(px(5.0))
                                                .rounded(px(radii::MD))
                                                .cursor_pointer()
                                                .bg(if active {
                                                    tokens.selection
                                                } else {
                                                    tokens.canvas
                                                })
                                                .border_1()
                                                .border_color(if active {
                                                    tokens.accent
                                                } else {
                                                    tokens.border
                                                })
                                                .text_size(px(12.0))
                                                .text_color(if active {
                                                    tokens.accent
                                                } else {
                                                    tokens.text_primary
                                                })
                                                .child(format!("{mode:?}"))
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.apply_theme(mode, window, cx);
                                                    },
                                                ))
                                        }),
                                ),
                            )
                            .child(
                                div().flex().gap(px(8.0)).children(
                                    [
                                        UiDensity::Compact,
                                        UiDensity::Comfortable,
                                        UiDensity::Spacious,
                                    ]
                                    .into_iter()
                                    .map(|d| {
                                        let active = s.density == d;
                                        div()
                                            .id(SharedString::from(format!("dens-{d:?}")))
                                            .px(px(12.0))
                                            .py(px(5.0))
                                            .rounded(px(radii::MD))
                                            .cursor_pointer()
                                            .bg(if active {
                                                tokens.selection
                                            } else {
                                                tokens.canvas
                                            })
                                            .border_1()
                                            .border_color(if active {
                                                tokens.accent
                                            } else {
                                                tokens.border
                                            })
                                            .text_size(px(12.0))
                                            .text_color(if active {
                                                tokens.accent
                                            } else {
                                                tokens.text_primary
                                            })
                                            .child(format!("{d:?}"))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.vm.settings.density = d;
                                                let _ = this
                                                    .services
                                                    .repo
                                                    .save_settings(&this.vm.settings);
                                                cx.notify();
                                            }))
                                    }),
                                ),
                            ),
                    )
                    .child(
                        card_surface(tokens)
                            .child(section_header(tokens, "Privacy & Local Storage"))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(8.0))
                                    .child(
                                        Button::new("set-csv-guard")
                                            .small()
                                            .outline()
                                            .label(if s.safe_csv_formula_guard {
                                                "✓ Safe CSV formula guard"
                                            } else {
                                                "Safe CSV formula guard (Off)"
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.vm.settings.safe_csv_formula_guard =
                                                    !this.vm.settings.safe_csv_formula_guard;
                                                let _ = this
                                                    .services
                                                    .repo
                                                    .save_settings(&this.vm.settings);
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("set-purge-drafts")
                                            .small()
                                            .ghost()
                                            .label("Purge Saved SQL Drafts")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let _ = this.services.repo.purge_all_drafts();
                                                this.vm.banner_info =
                                                    Some("Purged saved SQL drafts.".to_string());
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                    .child(helpers_card),
            )
    }

    // -------------------------------------------------------------------------
    // Persistent Bottom Status Bar
    // -------------------------------------------------------------------------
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
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(div().size(px(7.0)).rounded_full().bg(if connected {
                                tokens.success
                            } else {
                                tokens.text_muted
                            }))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if connected {
                                        tokens.text_primary
                                    } else {
                                        tokens.text_secondary
                                    })
                                    .child(if connected {
                                        "Connected"
                                    } else {
                                        "Disconnected"
                                    }),
                            ),
                    )
                    .when_some(prof, |el, p| {
                        el.child(env_badge(tokens, p.environment)).child(
                            div()
                                .text_size(px(11.0))
                                .text_color(tokens.text_secondary)
                                .child(format!(
                                    "{} · {} · {}",
                                    p.engine.display_name(),
                                    transport_label,
                                    tls_label
                                )),
                        )
                    }),
            )
            .child(
                div()
                    .font_family("SF Mono")
                    .text_size(px(10.5))
                    .text_color(tokens.text_muted)
                    .child(self.vm.last_query_ms.map_or_else(
                        || "Idle · Local-First · macOS ARM64".to_string(),
                        |ms| format!("Last query: {ms} ms"),
                    )),
            )
    }
}

impl Render for StudioShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.theme_synced {
            sync_gpui_component_theme(self.vm.settings.theme, window, cx);
            self.theme_synced = true;
        }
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
            .overflow_hidden()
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
                    this.open_new_sql_tab(pid, window, cx);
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
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.0))
                    .py(px(6.0))
                    .bg(tokens.danger_bg)
                    .border_b_1()
                    .border_color(tokens.danger)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(lucide(IconName::CircleAlert, 14.0, tokens.danger))
                            .child(div().text_size(px(12.0)).text_color(tokens.danger).child(
                                format!(
                                        "{}{}",
                                        err_msg,
                                        rem.as_deref()
                                            .map(|r| format!(" — {r}"))
                                            .unwrap_or_default()
                                    ),
                            )),
                    )
                    .child(
                        div()
                            .id("dismiss-err")
                            .cursor_pointer()
                            .child(lucide(IconName::Close, 12.0, tokens.danger))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.banner_error = None;
                                cx.notify();
                            })),
                    ),
            );
        } else if let Some(ref info) = self.vm.banner_info {
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(12.0))
                    .py(px(5.0))
                    .bg(tokens.selection)
                    .border_b_1()
                    .border_color(tokens.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(lucide(IconName::Info, 13.0, tokens.accent))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(tokens.accent)
                                    .child(info.clone()),
                            ),
                    )
                    .child(
                        div()
                            .id("dismiss-info")
                            .cursor_pointer()
                            .child(lucide(IconName::Close, 11.0, tokens.accent))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.banner_info = None;
                                cx.notify();
                            })),
                    ),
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
                .px(px(16.0))
                .py(px(12.0))
                .bg(tokens.surface)
                .border_b_2()
                .border_color(tokens.accent)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(section_header(
                            &tokens,
                            "Command Palette (Highlight never executes destructive actions)",
                        ))
                        .child(
                            div()
                                .id("close-palette")
                                .cursor_pointer()
                                .child(lucide(IconName::Close, 13.0, tokens.text_muted))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.vm.show_command_palette = false;
                                    cx.notify();
                                })),
                        ),
                )
                .child(Input::new(&self.palette_input).small());
            for p in matches {
                let p_id = p.id;
                let p_name = p.name.clone();
                pal = pal.child(
                    div()
                        .id(SharedString::from(format!("pal-{p_id}")))
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(radii::SM))
                        .cursor_pointer()
                        .hover(|s| s.bg(tokens.surface_hover))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(tokens.text_primary)
                                .child(p_name),
                        )
                        .child(env_badge(&tokens, p.environment))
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
                .p(px(6.0))
                .gap(px(6.0))
                .overflow_hidden()
                .bg(tokens.canvas)
                .child(self.render_activity_rail(&tokens, cx))
                .when(self.vm.show_sidebar, |el| {
                    el.child(self.render_sidebar(&tokens, cx))
                })
                .child(
                    div()
                        .flex_1()
                        .size_full()
                        .rounded(px(radii::LG))
                        .overflow_hidden()
                        .bg(tokens.surface)
                        .border_1()
                        .border_color(tokens.border)
                        .child(main_view),
                ),
        )
        .child(self.render_status_bar(&tokens))
    }
}

/// Launches the native macOS GPUI window with integrated TitleBar, full Lucide assets, menus, and clean shutdown.
pub fn launch_desktop_app(services: Arc<AppServices>, tokio: TokioHandle) {
    gpui_kit::application()
        .with_assets(AllAssets)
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

            let bounds = gpui_kit::Bounds::centered(None, size(px(1320.0), px(840.0)), cx);
            let services_win = services.clone();
            let tokio_win = tokio.clone();
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(
                        px(layout::MIN_WINDOW_WIDTH_PT),
                        px(layout::MIN_WINDOW_HEIGHT_PT),
                    )),
                    ..TitleBar::window_options()
                },
                cx,
                move |window, cx| {
                    cx.new(|cx| StudioShell::new(services_win, tokio_win, window, cx))
                },
            )
            .expect("Failed to open Database Studio main window");
        });
}

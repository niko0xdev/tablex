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

mod ops;
mod chrome;
mod ask;
mod data;
mod schema;
mod editor;
mod connect;
mod cloud;
mod diagnostics;
mod activity;
mod settings;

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

    pub(super) fn tokens(&self, window: &Window) -> AstryxTokens {
        let system_dark = matches!(
            window.appearance(),
            gpui_kit::WindowAppearance::Dark | gpui_kit::WindowAppearance::VibrantDark
        );
        AstryxTokens::resolve(self.vm.settings.theme, system_dark)
    }

    pub(super) fn apply_theme(&mut self, mode: ThemeMode, window: &mut Window, cx: &mut Context<Self>) {
        self.vm.settings.theme = mode;
        sync_gpui_component_theme(mode, window, cx);
        let _ = self.services.repo.save_settings(&self.vm.settings);
        cx.notify();
    }

    pub(super) fn active_tab(&self) -> Option<&OpenWorkspaceTab> {
        let id = self.vm.active_tab_id?;
        self.vm.tabs.iter().find(|t| t.id == id)
    }

    pub(super) fn active_tab_mut(&mut self) -> Option<&mut OpenWorkspaceTab> {
        let id = self.vm.active_tab_id?;
        self.vm.tabs.iter_mut().find(|t| t.id == id)
    }

    pub(super) fn selected_profile(&self) -> Option<&ConnectionProfile> {
        let id = self.vm.selected_profile_id?;
        self.vm.profiles.iter().find(|p| p.id == id)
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

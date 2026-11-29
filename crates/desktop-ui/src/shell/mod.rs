//! Native macOS GPUI shell for TableX, AI-first on the Astryx design system.
//!
//! Structure:
//! - A unified title bar (new chat, `⌘K` search-or-ask, theme switch).
//! - A connection rail (Slack / Lens style): one engine tile per saved connection, Add
//!   connection, then the app menus (Chats, Data & SQL, Connections, Activity, Settings).
//! - A chat sidebar for the connection selected in the rail: its header, New chat, and that
//!   connection's chat sessions.
//! - One floating main panel per page; connection setup, diagnostics, write review, and the
//!   command palette open as dialogs above it.

use chrono::Utc;
use ds_cloud::run_staged_diagnostics;
use ds_db_core::{analyze_destructive_sql, synthesize_table_ddl};
use ds_design_system::{
    AstryxTokens, SemanticTone, card_surface, cell_inspector_panel, diagnostic_stage_row,
    env_badge, env_icon, env_symbol, layout, radii, section_header, state_banner,
    sync_gpui_component_theme,
};
use ds_domain::{
    AuthMethod, CloudAccount, CloudProvider, ConnectionProfile, EditOp, EngineKind, Environment,
    ExecuteOptions, PendingEdit, RowKey, SecretString, SortDirection, TabKind, TableBrowseQuery,
    ThemeMode, TlsMode, ToolchainSupervisor, TypedValue, UiDensity, WorkspaceTab,
};
use ds_engine::{AppServices, ExportFormat, ExportOptions};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    TitleBar,
    input::{Editor, EditorState, Input, InputEvent, InputState},
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, KeyBinding, Menu, MenuItem, ParentElement as _, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, WindowBounds,
    WindowOptions, actions, div, prelude::FluentBuilder as _, px, size, svg,
};
use std::sync::Arc;
use tokio::runtime::Handle as TokioHandle;
use uuid::Uuid;

mod activity;
mod agent_ops;
mod ask;
mod chrome;
mod cloud;
mod cloud_picker;
mod connect;
mod data;
mod diagnostics;
mod editor;
mod explorer;
mod ops;
mod palette;
#[cfg(feature = "preview")]
pub mod preview;
#[cfg(feature = "preview")]
mod preview_data;
mod schema;
mod settings;
mod trace;

use crate::state::{
    AppRoute, AppViewModel, ConnectionWizardDraft, ModalKind, OpenWorkspaceTab,
    TransportKindChoice, WizardTab,
};

actions!(
    tablex,
    [
        OpenCommandPalette,
        NewThread,
        SwitchToAsk,
        DismissOverlay,
        NewConnection,
        NewSqlTab,
        CloseActiveTab,
        RunCurrentStatement,
        RunAllStatements,
        SaveSqlDraft,
        ToggleInspector,
        SwitchToWorkspace,
        SwitchToCloud,
        SwitchToSettings,
        ShowAbout,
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
    focus: FocusHandle,
    // Controlled input entities
    sql_input: Entity<EditorState>,
    profile_search_input: Entity<InputState>,
    palette_input: Entity<InputState>,
    ask_input: Entity<InputState>,
    /// Placeholder last applied to `ask_input` (it changes between home and thread).
    ask_placeholder: String,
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
    /// Scroll position of the open chat, so new messages can be followed.
    thread_scroll: ScrollHandle,
    /// What the chat looked like at the last render: (chat id, question count, content
    /// fingerprint). A change scrolls to the newest message (see `follow_thread`).
    thread_scroll_seen: (Option<Uuid>, usize, u64),
    /// The window is wide enough for the chat's Context panel beside the messages.
    context_fits: bool,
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
        let palette_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search, jump, or ask the agent"));
        let ask_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Ask about your data, or describe a change…")
        });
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

        let focus = cx.focus_handle();
        focus.focus(window, cx);
        // Keep shell actions reachable when a focused input disappears.
        let mut subs = vec![cx.on_focus_lost(window, |this, window, cx| {
            this.focus.focus(window, cx);
        })];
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

        subs.push(
            cx.subscribe_in(&ask_input, window, |this, _state, event, window, cx| {
                if let InputEvent::PressEnter { shift: false, .. } = event {
                    this.submit_question(None, window, cx);
                }
            }),
        );
        subs.push(
            cx.subscribe_in(&palette_input, window, |this, state, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    let q = state.read(cx).value().trim().to_string();
                    if !q.is_empty() {
                        this.vm.show_command_palette = false;
                        this.submit_question(Some(q), window, cx);
                    }
                } else if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        );

        let mut vm = AppViewModel {
            route: Some(AppRoute::Ask),
            settings,
            profiles,
            history,
            show_inspector: true,
            ..Default::default()
        };
        vm.cloud.accounts = cloud_accounts;
        vm.ask.mode = vm.settings.ai.default_mode;
        vm.ask.selected_agent = vm.settings.ai.default_agent;
        vm.selected_profile_id = vm.profiles.first().map(|p| p.id);
        vm.cloud.selected_provider = Some(CloudProvider::Aws);

        let shell = Self {
            services: services.clone(),
            tokio: tokio.clone(),
            vm,
            theme_synced: true,
            focus,
            sql_input,
            profile_search_input,
            palette_input,
            ask_input,
            ask_placeholder: String::new(),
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
            thread_scroll: ScrollHandle::new(),
            thread_scroll_seen: (None, 0, 0),
            context_fits: true,
            _subscriptions: subs,
        };

        let agents_handle = tokio.clone();
        cx.spawn(async move |this, cx| {
            let agents = agents_handle
                .spawn(async move { ds_agent::detect_agents().await })
                .await
                .unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.vm.ask.agents = agents;
                this.vm.ask.detecting = false;
                let preferred = this
                    .vm
                    .ask
                    .selected_agent
                    .filter(|k| this.vm.ask.agent(*k).is_some_and(|a| a.is_available()));
                this.vm.ask.selected_agent =
                    preferred.or_else(|| this.vm.ask.resolved_agent().map(|a| a.kind));
                cx.notify();
            });
        })
        .detach();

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

    pub(super) fn apply_theme(
        &mut self,
        mode: ThemeMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

impl StudioShell {
    /// Opens the connection dialog with a fresh draft (optionally preset to `engine`).
    pub(super) fn open_connection_wizard(
        &mut self,
        engine: Option<EngineKind>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut draft = ConnectionWizardDraft::default();
        if let Some(e) = engine {
            draft.engine = e;
            if let Some(port) = e.default_port() {
                draft.port = port.to_string();
            }
        }
        self.vm.show_command_palette = false;
        self.open_wizard_with_draft(draft, window, cx);
    }
}

impl Render for StudioShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.theme_synced {
            sync_gpui_component_theme(self.vm.settings.theme, window, cx);
            self.theme_synced = true;
        }
        let tokens = self.tokens(window);
        let t = &tokens;
        let route = self.vm.route.unwrap_or(AppRoute::Ask);
        if route == AppRoute::Ask {
            self.follow_thread();
        }
        if route != AppRoute::Trace {
            // Leaving Record trace stops its reads on the shared session.
            self.stop_trace_reads();
        }
        self.context_fits = window.viewport_size().width >= px(layout::CONTEXT_PANEL_MIN_WINDOW_PT);
        // The composer input is shared by the home composer and the follow-up pill.
        let placeholder = self.composer_placeholder();
        if self.ask_placeholder != placeholder {
            self.ask_placeholder = placeholder.clone();
            self.ask_input
                .update(cx, |i, cx| i.set_placeholder(placeholder, window, cx));
        }

        let main_view: AnyElement = match route {
            AppRoute::Ask => self.render_ask(t, cx),
            AppRoute::Workspace => div()
                .size_full()
                .flex()
                .child(self.render_explorer(t, cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(self.render_workspace_center(t, cx)),
                )
                .into_any_element(),
            AppRoute::Trace => self.render_trace(t, cx).into_any_element(),
            AppRoute::CloudAccounts => self.render_cloud_accounts(t, cx).into_any_element(),
            AppRoute::QueryHistory => self.render_history(t, cx).into_any_element(),
            AppRoute::Settings => self.render_settings(t, cx).into_any_element(),
        };

        let modal: Option<AnyElement> = match self.vm.modal {
            Some(ModalKind::ConnectionWizard) => Some(self.render_connection_dialog(t, cx)),
            Some(ModalKind::Diagnostics) => Some(self.render_diagnostics_dialog(t, cx)),
            Some(ModalKind::ReviewStep {
                thread_id,
                turn_id,
                step,
            }) => Some(self.render_review_dialog(t, thread_id, turn_id, step, cx)),
            Some(ModalKind::CloudPicker) => Some(self.render_cloud_picker(t, cx)),
            None => None,
        };
        // The chat list belongs to Chats only; every other page uses the full width.
        let show_sidebar = route == AppRoute::Ask;

        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .bg(t.canvas)
            .text_color(t.text_primary)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &OpenCommandPalette, window, cx| {
                this.toggle_command_palette(window, cx);
            }))
            .on_action(cx.listener(|this, _: &DismissOverlay, _, cx| {
                if this.vm.show_command_palette {
                    this.vm.show_command_palette = false;
                } else if this.vm.ask.show_agent_picker || this.vm.ask.show_profile_picker {
                    this.vm.ask.show_agent_picker = false;
                    this.vm.ask.show_profile_picker = false;
                } else {
                    this.vm.modal = None;
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NewThread, window, cx| {
                this.start_new_thread(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchToAsk, _, cx| {
                this.vm.route = Some(AppRoute::Ask);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NewConnection, window, cx| {
                this.open_connection_wizard(None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewSqlTab, window, cx| {
                if let Some(pid) = this.vm.selected_profile_id {
                    this.open_new_sql_tab(pid, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CloseActiveTab, window, cx| {
                if this.vm.route == Some(AppRoute::Workspace)
                    && let Some(tab_id) = this.vm.active_tab_id
                {
                    this.close_workspace_tab(tab_id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &RunCurrentStatement, _, cx| {
                this.execute_active_sql(false, false, cx);
            }))
            .on_action(cx.listener(|this, _: &RunAllStatements, _, cx| {
                this.execute_active_sql(true, false, cx);
            }))
            .on_action(cx.listener(|this, _: &SaveSqlDraft, _, cx| {
                this.save_sql_draft(cx);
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
            .child(self.render_title_bar(t, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.render_connection_rail(t, cx))
                    .when(show_sidebar, |el| el.child(self.render_app_sidebar(t, cx)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .pr(px(8.0))
                            .pb(px(8.0))
                            .child(
                                div()
                                    .relative()
                                    .size_full()
                                    .rounded(px(radii::PANEL))
                                    .overflow_hidden()
                                    .bg(t.surface)
                                    .shadow(t.shadow_low())
                                    .child(main_view),
                            ),
                    ),
            )
            .child(self.render_toasts(t, cx))
            .when_some(modal, |el, m| el.child(m))
            .when(self.vm.show_command_palette, |el| {
                el.child(self.render_command_palette(t, cx))
            })
    }
}

fn bind_shortcuts(cx: &mut gpui_kit::App) {
    cx.bind_keys([
        KeyBinding::new("cmd-k", OpenCommandPalette, None),
        KeyBinding::new("cmd-n", NewThread, None),
        KeyBinding::new("escape", DismissOverlay, None),
        KeyBinding::new("cmd-shift-n", NewConnection, None),
        KeyBinding::new("cmd-0", SwitchToAsk, None),
        KeyBinding::new("cmd-t", NewSqlTab, None),
        KeyBinding::new("cmd-w", CloseActiveTab, None),
        KeyBinding::new("cmd-enter", RunCurrentStatement, None),
        // The editor input has its own Command-Return binding.
        KeyBinding::new("cmd-enter", RunCurrentStatement, Some("SqlEditor > Input")),
        KeyBinding::new("cmd-shift-enter", RunAllStatements, None),
        KeyBinding::new("cmd-s", SaveSqlDraft, None),
        KeyBinding::new("cmd-i", ToggleInspector, None),
        KeyBinding::new("cmd-1", SwitchToWorkspace, None),
        KeyBinding::new("cmd-2", SwitchToCloud, None),
        KeyBinding::new("cmd-3", SwitchToSettings, None),
        // Palette keys win over the input's own bindings and the global ⌘↵.
        KeyBinding::new(
            "up",
            palette::PaletteSelectPrevious,
            Some("CommandPalette > Input"),
        ),
        KeyBinding::new(
            "down",
            palette::PaletteSelectNext,
            Some("CommandPalette > Input"),
        ),
        KeyBinding::new(
            "enter",
            palette::PaletteConfirm,
            Some("CommandPalette > Input"),
        ),
        KeyBinding::new(
            "cmd-enter",
            palette::PaletteAskInActMode,
            Some("CommandPalette > Input"),
        ),
    ]);
}

/// Launches the native macOS GPUI window with integrated TitleBar, full Lucide assets, menus, and clean shutdown.
pub fn launch_desktop_app(services: Arc<AppServices>, tokio: TokioHandle) {
    gpui_kit::application()
        .with_assets(ds_design_system::StudioAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            ds_design_system::fonts::register_fonts(cx);

            bind_shortcuts(cx);

            cx.set_menus(vec![
                Menu {
                    name: "TableX".into(),
                    disabled: false,
                    items: vec![
                        MenuItem::action("About TableX", ShowAbout),
                        MenuItem::separator(),
                        MenuItem::action("Settings...", SwitchToSettings),
                        MenuItem::separator(),
                        MenuItem::action("Quit TableX", QuitApp),
                    ],
                },
                Menu {
                    name: "File".into(),
                    disabled: false,
                    items: vec![
                        MenuItem::action("New Chat", NewThread),
                        MenuItem::action("New Connection…", NewConnection),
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
                        MenuItem::action("Search or Ask…", OpenCommandPalette),
                        MenuItem::action("Ask", SwitchToAsk),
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
            let (_, shell) = gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(
                        px(layout::MIN_WINDOW_WIDTH_PT),
                        px(layout::MIN_WINDOW_HEIGHT_PT),
                    )),
                    titlebar: Some(gpui_kit::TitlebarOptions {
                        // Centre the traffic lights in the 44 pt title bar, 16 pt from the edge.
                        traffic_light_position: Some(gpui_kit::point(px(16.0), px(14.0))),
                        ..TitleBar::title_bar_options()
                    }),
                    ..TitleBar::window_options()
                },
                cx,
                move |window, cx| {
                    cx.new(|cx| StudioShell::new(services_win, tokio_win, window, cx))
                },
            )
            .expect("Failed to open TableX main window");

            let shell = shell.downgrade();
            cx.on_action(move |_: &ShowAbout, cx| {
                let _ = shell.update(cx, StudioShell::open_about);
            });
        });
}

#[cfg(all(test, feature = "preview"))]
mod shortcut_tests {
    use super::*;
    use gpui_kit::Focusable as _;
    use gpui_kit::test::TestWindowExt as _;

    #[test]
    fn shortcuts_work_at_startup_and_after_closing_a_focused_overlay() {
        let state = tempfile::tempdir().unwrap();
        let repo =
            ds_local_storage::LocalRepository::open_at(state.path().join("state.sqlite3")).unwrap();
        let services = AppServices::from_parts(
            Arc::new(repo),
            Arc::new(ds_credential_store::MemorySecretStore::new()),
        );
        let tokio = tokio::runtime::Runtime::new().unwrap();
        let app = gpui_kit::TestAppContext::single();
        let (handle, shell) = app.update(|cx| {
            gpui_kit::init(cx);
            ds_design_system::fonts::register_fonts(cx);
            bind_shortcuts(cx);
            gpui_kit::open_window(
                WindowOptions {
                    show: false,
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    cx.new(|cx| StudioShell::new(services, tokio.handle().clone(), window, cx))
                },
            )
            .unwrap()
        });

        app.update(|cx| {
            handle
                .update(cx, |_, window, cx| {
                    window.render_frame(cx);
                    window.press("cmd-k", cx);
                    assert!(shell.read(cx).vm.show_command_palette);

                    window.render_frame(cx);
                    let palette_focus = shell.read(cx).palette_input.read(cx).focus_handle(cx);
                    assert!(palette_focus.is_focused(window));
                    window.press("down", cx);
                    assert_eq!(shell.read(cx).vm.palette_selected, 1);
                    window.press("up", cx);
                    assert_eq!(shell.read(cx).vm.palette_selected, 0);
                    window.press("escape", cx);
                    assert!(!shell.read(cx).vm.show_command_palette);

                    window.render_frame(cx);
                    window.press("cmd-3", cx);
                    assert_eq!(shell.read(cx).vm.route, Some(AppRoute::Settings));

                    let profile_id = Uuid::new_v4();
                    shell.update(cx, |this, _| this.vm.selected_profile_id = Some(profile_id));
                    window.press("cmd-t", cx);
                    let first_tab_id = shell.read(cx).vm.active_tab_id.unwrap();
                    shell.update(cx, |this, cx| {
                        this.sql_input.update(cx, |input, cx| {
                            input.set_value("SELECT 42;", window, cx);
                            input.focus(window, cx);
                        });
                        this.active_tab_mut().unwrap().dirty = true;
                    });
                    window.press("cmd-s", cx);
                    let drafts = shell.read(cx).services.repo.list_drafts().unwrap();
                    assert_eq!(drafts.len(), 1);
                    assert_eq!(drafts[0].id, first_tab_id);
                    assert_eq!(drafts[0].sql_draft, "SELECT 42;");
                    let tab = shell.read(cx).active_tab().unwrap();
                    assert!(!tab.dirty);
                    assert!(!tab.running_query);

                    window.press("cmd-t", cx);
                    assert_ne!(shell.read(cx).vm.active_tab_id, Some(first_tab_id));
                    window.press("cmd-w", cx);
                    assert_eq!(shell.read(cx).vm.active_tab_id, Some(first_tab_id));
                    assert_eq!(shell.read(cx).sql_input.read(cx).value(), "SELECT 42;");

                    window.press("cmd-enter", cx);
                    assert!(shell.read(cx).active_tab().unwrap().running_query);
                })
                .unwrap()
        });
    }
}

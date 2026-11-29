//! Window chrome: the unified title bar, the AI-first sidebar (navigation, threads, and the
//! connection card), and soft toast notifications.

use super::*;
use crate::state::AgentThread;
use ds_design_system::{engine_badge, icon_button_base, icon_button_sized, type_scale};

impl StudioShell {
    pub(super) fn render_title_bar(
        &self,
        t: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let prod = self
            .selected_profile()
            .is_some_and(|p| p.environment.is_production());
        let theme_icon = if t.is_dark {
            IconName::Sun
        } else {
            IconName::Moon
        };

        TitleBar::new()
            .h(px(layout::TITLE_BAR_HEIGHT_PT))
            // Room for the native traffic lights (16 pt inset, three 12 pt lights, 14 pt gap).
            .pl(px(82.0))
            .border_color(t.canvas)
            .bg(t.canvas)
            .child(
                div()
                    .flex()
                    .items_center()
                    .w_full()
                    .h_full()
                    .gap(px(6.0))
                    .pr(px(12.0))
                    .child(
                        icon_button_sized(t, 32.0, false)
                            .id("tb-new-thread")
                            .child(lucide(IconName::SquarePen, 16.0, t.text_secondary))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start_new_thread(window, cx);
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("tb-search")
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .w(px(420.0))
                            .max_w(gpui_kit::relative(0.44))
                            .h(px(30.0))
                            .pl(px(12.0))
                            .pr(px(6.0))
                            .rounded_full()
                            .bg(t.surface)
                            .shadow(t.shadow_low())
                            .cursor_pointer()
                            .child(lucide(IconName::Search, 14.0, t.text_muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(type_scale::BODY))
                                    .text_color(t.text_muted)
                                    .child("Search, jump, or ask the agent"),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(6.0))
                                    .h(px(20.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(radii::INNER))
                                    .bg(t.surface_raised)
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text_secondary)
                                    .child("⌘K"),
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_command_palette(window, cx);
                            })),
                    )
                    .child(div().flex_1())
                    .when(prod, |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .h(px(26.0))
                                .px(px(10.0))
                                .rounded_full()
                                .bg(t.prod_bg)
                                .text_size(px(type_scale::SMALL))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.prod_fg)
                                .child(lucide(IconName::ShieldAlert, 13.0, t.prod_fg))
                                .child("Production · read-only"),
                        )
                    })
                    .child(
                        icon_button_sized(t, 32.0, false)
                            .id("tb-theme")
                            .child(lucide(theme_icon, 16.0, t.text_secondary))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let next = if this.tokens(window).is_dark {
                                    ThemeMode::Light
                                } else {
                                    ThemeMode::Dark
                                };
                                this.apply_theme(next, window, cx);
                            })),
                    ),
            )
    }

    /// The connection rail: one engine tile per saved connection (Slack-style workspaces),
    /// Add connection, then the app menus (Data & SQL, Connections, Activity, Settings).
    pub(super) fn render_connection_rail(
        &self,
        t: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let route = self.vm.route.unwrap_or(AppRoute::Ask);

        let mut connections = div()
            .id("rail-connections")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.0))
            .pt(px(4.0));
        for p in &self.vm.profiles {
            let pid = p.id;
            let selected = self.vm.selected_profile_id == Some(pid);
            let connected = self.vm.active_profile_ids.contains(&pid);
            let connecting = self.vm.connecting.contains_key(&pid);
            let tip = rail_tooltip(p, connected, connecting);
            connections = connections.child(
                div()
                    .id(SharedString::from(format!("rail-conn-{pid}")))
                    .relative()
                    .flex_shrink_0()
                    .w(px(layout::RAIL_WIDTH_PT))
                    .h(px(40.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    // Selection marker on the rail edge, as in Slack; the ring below repeats it
                    // so it never relies on colour alone.
                    .when(selected, |el| {
                        el.child(
                            div()
                                .absolute()
                                .left(px(0.0))
                                .top(px(10.0))
                                .w(px(3.0))
                                .h(px(20.0))
                                .rounded_r(px(3.0))
                                .bg(t.text_primary),
                        )
                    })
                    .child(
                        div()
                            .size(px(40.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(12.0))
                            .border_2()
                            .border_color(if selected { t.accent } else { t.rail })
                            .when(!selected, |el| el.hover(|s| s.border_color(t.border)))
                            .child(engine_badge(t, p.engine, 32.0)),
                    )
                    .when(connected || connecting, |el| {
                        el.child(
                            div()
                                .absolute()
                                .right(px(6.0))
                                .bottom(px(0.0))
                                .size(px(11.0))
                                .rounded_full()
                                .border_2()
                                .border_color(t.rail)
                                .bg(if connected { t.success } else { t.info }),
                        )
                    })
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_connection(pid, cx);
                    })),
            );
        }
        connections = connections.child(
            icon_button_sized(t, 40.0, false)
                .id("rail-add-connection")
                .rounded(px(12.0))
                .border_1()
                .border_color(t.border)
                .child(lucide(IconName::Plus, 18.0, t.text_secondary))
                .tooltip(|window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new("Add connection").build(window, cx)
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_connection_wizard(None, window, cx);
                })),
        );

        let menu = |id: &'static str, icon: IconName, label: &'static str, active: bool| {
            icon_button_sized(t, 36.0, active)
                .id(id)
                .child(lucide(
                    icon,
                    18.0,
                    if active {
                        t.text_primary
                    } else {
                        t.text_secondary
                    },
                ))
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(label).build(window, cx)
                })
        };

        div()
            .w(px(layout::RAIL_WIDTH_PT + 8.0))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.0))
            .pt(px(6.0))
            .pb(px(12.0))
            .bg(t.rail)
            .child(connections)
            .child(div().w(px(28.0)).h(px(1.0)).my(px(4.0)).bg(t.border))
            .child(
                menu(
                    "rail-chats",
                    IconName::MessagesSquare,
                    "Chats",
                    route == AppRoute::Ask,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vm.route = Some(AppRoute::Ask);
                    cx.notify();
                })),
            )
            .child(
                menu(
                    "rail-workspace",
                    IconName::Table2,
                    "Data & SQL",
                    route == AppRoute::Workspace,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vm.route = Some(AppRoute::Workspace);
                    cx.notify();
                })),
            )
            .child(
                menu(
                    "rail-trace",
                    IconName::GitBranch,
                    "Record trace",
                    route == AppRoute::Trace,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vm.route = Some(AppRoute::Trace);
                    cx.notify();
                })),
            )
            .child(
                menu(
                    "rail-connections-page",
                    IconName::Database,
                    "Connections",
                    route == AppRoute::CloudAccounts,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vm.route = Some(AppRoute::CloudAccounts);
                    cx.notify();
                })),
            )
            .child(
                menu(
                    "rail-activity",
                    IconName::Activity,
                    "Activity",
                    route == AppRoute::QueryHistory,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vm.route = Some(AppRoute::QueryHistory);
                    cx.notify();
                })),
            )
            .child(
                menu(
                    "rail-settings",
                    IconName::Settings2,
                    "Settings",
                    route == AppRoute::Settings,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vm.route = Some(AppRoute::Settings);
                    cx.notify();
                })),
            )
    }

    /// The chat sidebar: the selected connection's header, New chat, and that connection's
    /// chat sessions, newest first.
    pub(super) fn render_app_sidebar(
        &self,
        t: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let route = self.vm.route.unwrap_or(AppRoute::Ask);
        let profile = self.selected_profile();
        let now = Utc::now();

        let header: AnyElement = match profile {
            Some(p) => {
                let pid = p.id;
                let prof = p.clone();
                let connected = self.vm.active_profile_ids.contains(&pid);
                let connecting = self.vm.connecting.contains_key(&pid);
                let mut detail = if connected {
                    format!("Connected · {}", p.engine.display_name())
                } else if connecting {
                    format!("Connecting… · {}", p.engine.display_name())
                } else {
                    format!("Not connected · {}", p.engine.display_name())
                };
                if p.readonly && !p.environment.is_production() {
                    detail.push_str(" · read-only");
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .px(px(4.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(type_scale::HEADING_3))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text_primary)
                                    .child(p.name.clone()),
                            )
                            .child(env_badge(t, p.environment)),
                    )
                    .child(
                        div()
                            .id("sidebar-conn-status")
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .h(px(22.0))
                            .cursor_pointer()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .size(px(8.0))
                                    .rounded_full()
                                    .when(connected, |el| el.bg(t.success))
                                    .when(connecting && !connected, |el| el.bg(t.info))
                                    .when(!connected && !connecting, |el| {
                                        el.border_1().border_color(t.text_muted)
                                    }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(type_scale::SMALL))
                                    .text_color(t.text_secondary)
                                    .child(detail),
                            )
                            .when(!connected && !connecting, |el| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .text_size(px(type_scale::SMALL))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(t.accent)
                                        .child(lucide(IconName::Plug, 13.0, t.accent))
                                        .child("Connect"),
                                )
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.vm.active_profile_ids.contains(&pid) {
                                    this.vm.route = Some(AppRoute::Workspace);
                                    cx.notify();
                                } else if !this.vm.connecting.contains_key(&pid) {
                                    this.connect_profile(prof.clone(), cx);
                                }
                            })),
                    )
                    .into_any_element()
            }
            None => div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .p(px(12.0))
                .rounded(px(radii::CONTAINER))
                .bg(t.surface)
                .shadow(t.shadow_low())
                .child(
                    div()
                        .text_size(px(type_scale::BODY))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child("No connection yet"),
                )
                .child(
                    div()
                        .text_size(px(type_scale::SMALL))
                        .line_height(px(18.0))
                        .text_color(t.text_secondary)
                        .child("Add one to start chatting about its data."),
                )
                .child(
                    div()
                        .id("sidebar-add-conn")
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(6.0))
                        .h(px(32.0))
                        .rounded(px(radii::ELEMENT))
                        .bg(t.surface_raised)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_hover))
                        .text_size(px(type_scale::BODY))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text_primary)
                        .child(lucide(IconName::Plus, 14.0, t.text_primary))
                        .child("Add connection")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_connection_wizard(None, window, cx);
                        })),
                )
                .into_any_element(),
        };

        // Chats of the selected connection, most recently active first.
        let selected = self.vm.selected_profile_id;
        let mut chats: Vec<&AgentThread> = self
            .vm
            .ask
            .threads
            .iter()
            .filter(|th| th.profile_id == selected)
            .collect();
        chats.sort_by_key(|th| std::cmp::Reverse(thread_last_activity(th)));

        let mut list = div()
            .id("sidebar-threads")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .px(px(10.0))
                    .pt(px(4.0))
                    .pb(px(4.0))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(type_scale::SMALL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_muted)
                            .child("Chats"),
                    )
                    .when(!chats.is_empty(), |el| {
                        el.child(
                            div()
                                .text_size(px(type_scale::CAPTION))
                                .text_color(t.text_muted)
                                .child(chats.len().to_string()),
                        )
                    }),
            );
        if chats.is_empty() {
            let text = match profile {
                Some(p) => format!(
                    "No chats on {} yet. Ask a question and it becomes a chat here.",
                    p.name
                ),
                None => "Each question you ask becomes a chat here.".to_string(),
            };
            list = list.child(
                div()
                    .px(px(10.0))
                    .py(px(2.0))
                    .text_size(px(12.5))
                    .line_height(px(18.0))
                    .text_color(t.text_muted)
                    .child(text),
            );
        }
        for th in chats {
            let tid = th.id;
            let active = route == AppRoute::Ask && self.vm.ask.active_thread_id == Some(tid);
            let review = super::ask::waits_on_write(th);
            let busy = th.is_busy();
            let questions = th.turns.len();
            let meta = format!(
                "{} · {} {} · {}",
                th.agent.label(),
                questions,
                if questions == 1 {
                    "question"
                } else {
                    "questions"
                },
                relative_age(thread_last_activity(th), now)
            );
            list = list.child(
                div()
                    .id(SharedString::from(format!("thread-{tid}")))
                    .flex()
                    .items_start()
                    .gap(px(10.0))
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded(px(radii::ELEMENT))
                    .cursor_pointer()
                    .when(active, |el| {
                        el.bg(t.surface)
                            .border_1()
                            .border_color(t.border)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!active, |el| el.hover(|s| s.bg(t.surface_hover)))
                    .child(div().pt(px(2.0)).child(lucide(
                        IconName::MessageSquare,
                        15.0,
                        if active { t.text_primary } else { t.text_muted },
                    )))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(type_scale::BODY))
                                    .font_weight(if active {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(t.text_primary)
                                    .child(th.title.clone()),
                            )
                            .child(
                                div()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(t.text_muted)
                                    .child(meta),
                            ),
                    )
                    .when(review && !busy, |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .h(px(18.0))
                                .px(px(7.0))
                                .flex()
                                .items_center()
                                .rounded_full()
                                .bg(t.warning_bg)
                                .text_size(px(type_scale::CAPTION))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.warning)
                                .child("Review"),
                        )
                    })
                    // The agent is working: the spinner in the chat itself carries the text cue.
                    .when(busy, |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .mt(px(6.0))
                                .size(px(6.0))
                                .rounded_full()
                                .bg(t.info),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.vm.ask.active_thread_id = Some(tid);
                        this.vm.route = Some(AppRoute::Ask);
                        cx.notify();
                    })),
            );
        }

        div()
            .w(px(layout::SIDEBAR_DEFAULT_PT))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .pl(px(4.0))
            .pr(px(10.0))
            .pt(px(8.0))
            .pb(px(12.0))
            .bg(t.rail)
            .child(header)
            .child(
                div()
                    .id("sidebar-new-thread")
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .h(px(36.0))
                    .px(px(12.0))
                    .rounded(px(radii::ELEMENT))
                    .bg(t.accent)
                    .shadow(t.shadow_low())
                    .cursor_pointer()
                    .hover(|s| s.bg(t.accent_hover))
                    .child(lucide(IconName::MessageSquarePlus, 16.0, t.on_accent))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(type_scale::BODY))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.on_accent)
                            .child("New chat"),
                    )
                    .child(
                        div()
                            .text_size(px(type_scale::SMALL))
                            .text_color(t.on_accent)
                            .opacity(0.7)
                            .child("⌘N"),
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.start_new_thread(window, cx);
                    })),
            )
            .child(list)
    }

    /// Makes `pid` the active connection: the sidebar shows its chats, and the chat view
    /// opens its most recent chat (or a new one). Data & SQL stays where it is.
    pub(super) fn select_connection(&mut self, pid: Uuid, cx: &mut Context<Self>) {
        self.vm.selected_profile_id = Some(pid);
        let route = self.vm.route.unwrap_or(AppRoute::Ask);
        if route != AppRoute::Workspace {
            self.vm.route = Some(AppRoute::Ask);
        }
        let keep = self
            .vm
            .ask
            .active_thread()
            .is_some_and(|th| th.profile_id == Some(pid));
        if !keep {
            self.vm.ask.active_thread_id = self
                .vm
                .ask
                .threads
                .iter()
                .filter(|th| th.profile_id == Some(pid))
                .max_by_key(|th| thread_last_activity(th))
                .map(|th| th.id);
        }
        cx.notify();
    }

    /// Soft floating notifications for errors and information.
    pub(super) fn render_toasts(&self, t: &AstryxTokens, cx: &mut Context<Self>) -> AnyElement {
        let (icon, bg, fg, title, body, is_error) = if let Some((msg, rem)) = &self.vm.banner_error
        {
            (
                IconName::CircleAlert,
                t.danger_bg,
                t.danger,
                msg.clone(),
                rem.clone(),
                true,
            )
        } else if let Some(info) = &self.vm.banner_info {
            (
                IconName::Info,
                t.popover,
                t.text_primary,
                info.clone(),
                None,
                false,
            )
        } else {
            return div().into_any_element();
        };
        div()
            .absolute()
            .bottom(px(20.0))
            .right(px(20.0))
            .w(px(380.0))
            .flex()
            .items_start()
            .gap(px(10.0))
            .px(px(14.0))
            .py(px(12.0))
            .rounded(px(radii::PANEL))
            .bg(bg)
            .border_1()
            .border_color(t.border)
            .shadow(t.shadow_high())
            .child(lucide(icon, 16.0, fg))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(type_scale::LABEL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(fg)
                            .child(title),
                    )
                    .when_some(body, |el, b| {
                        el.child(
                            div()
                                .text_size(px(type_scale::SMALL))
                                .text_color(fg)
                                .child(b),
                        )
                    }),
            )
            .child(
                icon_button_base(t, false)
                    .id("toast-dismiss")
                    .child(lucide(IconName::X, 14.0, fg))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if is_error {
                            this.vm.banner_error = None;
                        } else {
                            this.vm.banner_info = None;
                        }
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
}

/// When the chat last changed: its newest question, or its creation.
pub(super) fn thread_last_activity(th: &AgentThread) -> chrono::DateTime<Utc> {
    th.turns
        .iter()
        .map(|t| t.asked_at)
        .max()
        .unwrap_or(th.created_at)
        .max(th.created_at)
}

/// Compact age for chat rows: "now", "5m", "3h", "2d", then the UK date.
pub(super) fn relative_age(at: chrono::DateTime<Utc>, now: chrono::DateTime<Utc>) -> String {
    let secs = (now - at).num_seconds().max(0);
    match secs {
        0..=59 => "now".to_string(),
        60..=3_599 => format!("{}m", secs / 60),
        3_600..=86_399 => format!("{}h", secs / 3_600),
        86_400..=604_799 => format!("{}d", secs / 86_400),
        _ => at.format("%d/%m/%Y").to_string(),
    }
}

/// Rail tooltip: the connection's name, environment, engine, and state in words.
fn rail_tooltip(p: &ConnectionProfile, connected: bool, connecting: bool) -> SharedString {
    let state = if connected {
        "connected"
    } else if connecting {
        "connecting"
    } else {
        "not connected"
    };
    format!(
        "{} · {} · {} · {}",
        p.name,
        p.environment.label(),
        p.engine.display_name(),
        state
    )
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_are_compact_and_dates_are_british() {
        let now = chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 11, 28, 12, 0, 0).unwrap();
        let ago = |s: i64| now - chrono::Duration::seconds(s);
        assert_eq!(relative_age(ago(5), now), "now");
        assert_eq!(relative_age(ago(5 * 60), now), "5m");
        assert_eq!(relative_age(ago(3 * 3_600), now), "3h");
        assert_eq!(relative_age(ago(2 * 86_400), now), "2d");
        assert_eq!(relative_age(ago(30 * 86_400), now), "29/10/2026");
    }
}

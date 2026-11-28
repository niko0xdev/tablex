//! Window chrome: the unified title bar, the AI-first sidebar (navigation, threads, and the
//! connection card), and soft toast notifications.

use super::*;
use ds_design_system::{
    engine_badge, icon_button_base, icon_button_sized, monogram_tinted, type_scale,
};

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
                            .id("tb-sidebar")
                            .child(lucide(IconName::PanelLeft, 16.0, t.text_secondary))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_sidebar(window, cx);
                            })),
                    )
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
                                .h(px(26.0))
                                .px(px(10.0))
                                .rounded_full()
                                .bg(t.prod_bg)
                                .text_size(px(type_scale::SMALL))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.prod_fg)
                                .child("■ Production · read-only"),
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

    pub(super) fn render_app_sidebar(
        &self,
        t: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let route = self.vm.route.unwrap_or(AppRoute::Ask);
        let on_home = route == AppRoute::Ask && self.vm.ask.active_thread_id.is_none();

        let nav_item = |id: &'static str, icon: IconName, label: &'static str, active: bool| {
            let fg = if active {
                t.text_primary
            } else {
                t.text_secondary
            };
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(10.0))
                .h(px(32.0))
                .px(px(10.0))
                .rounded(px(radii::ELEMENT))
                .cursor_pointer()
                .when(active, |el| el.bg(t.surface_raised))
                .when(!active, |el| el.hover(|s| s.bg(t.surface_hover)))
                .child(lucide(icon, 16.0, fg))
                .child(
                    div()
                        .text_size(px(type_scale::BODY))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(fg)
                        .child(label),
                )
        };

        let nav = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                nav_item("nav-ask", IconName::Sparkle, "Ask", on_home).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.start_new_thread(window, cx);
                    },
                )),
            )
            .child(
                nav_item(
                    "nav-workspace",
                    IconName::Table,
                    "Data & SQL",
                    route == AppRoute::Workspace,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vm.route = Some(AppRoute::Workspace);
                    cx.notify();
                })),
            )
            .child(
                nav_item(
                    "nav-connections",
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
                nav_item(
                    "nav-activity",
                    IconName::Clock,
                    "Activity",
                    route == AppRoute::QueryHistory,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.vm.route = Some(AppRoute::QueryHistory);
                    cx.notify();
                })),
            );

        // Threads
        let mut threads = div()
            .id("sidebar-threads")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .px(px(10.0))
                    .pt(px(8.0))
                    .pb(px(4.0))
                    .text_size(px(type_scale::SMALL))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text_muted)
                    .child("Threads"),
            );
        if self.vm.ask.threads.is_empty() {
            threads = threads.child(
                div()
                    .px(px(10.0))
                    .py(px(2.0))
                    .text_size(px(12.5))
                    .line_height(px(18.0))
                    .text_color(t.text_muted)
                    .child("Each question you ask becomes a thread here."),
            );
        }
        for th in &self.vm.ask.threads {
            let tid = th.id;
            let active = route == AppRoute::Ask && self.vm.ask.active_thread_id == Some(tid);
            let review = super::ask::waits_on_write(th);
            let busy = th.is_busy();
            threads = threads.child(
                div()
                    .id(SharedString::from(format!("thread-{tid}")))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .h(px(32.0))
                    .px(px(10.0))
                    .rounded(px(radii::ELEMENT))
                    .cursor_pointer()
                    .when(active, |el| el.bg(t.surface_raised))
                    .when(!active, |el| el.hover(|s| s.bg(t.surface_hover)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(type_scale::BODY))
                            .text_color(t.text_primary)
                            .child(th.title.clone()),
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
                    // The agent is working: a small info dot (the tooltip-free text cue is
                    // the thread itself, which shows "Planning…" with a spinner).
                    .when(busy, |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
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

        // Connection card
        let profile = self.selected_profile();
        let connected = profile.is_some_and(|p| self.vm.active_profile_ids.contains(&p.id));
        let conn_card = match profile {
            Some(p) => {
                let pid = p.id;
                let prof = p.clone();
                let mut detail = if connected {
                    format!("Connected · {}", p.engine.display_name())
                } else {
                    format!(
                        "Not connected · {} · click to connect",
                        p.engine.display_name()
                    )
                };
                if p.readonly && !p.environment.is_production() {
                    detail.push_str(" · read-only");
                }
                div()
                    .id("sidebar-conn")
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(t.surface)
                    .shadow(t.shadow_low())
                    .cursor_pointer()
                    .child(engine_badge(t, p.engine, 32.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .size(px(8.0))
                                            .rounded_full()
                                            .when(connected, |el| el.bg(t.success))
                                            .when(!connected, |el| {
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
                                            .text_size(px(type_scale::BODY))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.text_primary)
                                            .child(p.name.clone()),
                                    )
                                    .child(env_badge(t, p.environment)),
                            )
                            .child(
                                div()
                                    .pl(px(16.0))
                                    .text_size(px(type_scale::SMALL))
                                    .text_color(t.text_secondary)
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(detail),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.vm.active_profile_ids.contains(&pid) {
                            this.vm.route = Some(AppRoute::Workspace);
                            cx.notify();
                        } else {
                            this.connect_profile(prof.clone(), cx);
                        }
                    }))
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
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .size(px(8.0))
                                .rounded_full()
                                .border_1()
                                .border_color(t.text_muted),
                        )
                        .child(
                            div()
                                .text_size(px(type_scale::BODY))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .child("No connection yet"),
                        ),
                )
                .child(
                    div()
                        .id("sidebar-add-conn")
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(px(32.0))
                        .rounded(px(radii::ELEMENT))
                        .bg(t.surface_raised)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_hover))
                        .text_size(px(type_scale::BODY))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text_primary)
                        .child("Add connection")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_connection_wizard(None, window, cx);
                        })),
                )
                .into_any_element(),
        };

        div()
            .w(px(layout::SIDEBAR_DEFAULT_PT))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .pl(px(12.0))
            .pr(px(10.0))
            .pt(px(6.0))
            .pb(px(12.0))
            .bg(t.rail)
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
                    .child(lucide(IconName::SquarePen, 16.0, t.on_accent))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(type_scale::BODY))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.on_accent)
                            .child("New thread"),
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
            .child(nav)
            .child(threads)
            .child(conn_card)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .pl(px(4.0))
                    .pr(px(2.0))
                    .pt(px(2.0))
                    .child(monogram_tinted(
                        "LW",
                        28.0,
                        12.0,
                        t.accent_secondary_bg,
                        t.accent_secondary,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(type_scale::BODY))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_primary)
                            .child("Local workspace"),
                    )
                    .child(
                        icon_button_sized(t, 32.0, route == AppRoute::Settings)
                            .id("sidebar-settings")
                            .child(lucide(IconName::Settings2, 16.0, t.text_secondary))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.route = Some(AppRoute::Settings);
                                cx.notify();
                            })),
                    ),
            )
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

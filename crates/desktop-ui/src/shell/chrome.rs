//! chrome view and behaviour for the Database Studio shell.

use super::*;

impl StudioShell {
    // -------------------------------------------------------------------------
    // Grok-style Ultra-Minimal Top TitleBar with Centered Pill Command Bar
    // -------------------------------------------------------------------------
    pub(super) fn render_top_bar(&self, tokens: &AstryxTokens, cx: &mut Context<Self>) -> impl IntoElement {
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
    pub(super) fn render_activity_rail(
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
    pub(super) fn render_sidebar(&self, tokens: &AstryxTokens, cx: &mut Context<Self>) -> impl IntoElement {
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
    // Persistent Bottom Status Bar
    // -------------------------------------------------------------------------
    pub(super) fn render_status_bar(&self, tokens: &AstryxTokens) -> impl IntoElement {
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

//! Explorer column on the Data & SQL page: saved connections and the schema tree.
//!
//! A calm 260 pt column on `surface` with a hairline right border. Connection rows reveal
//! their inline actions on hover (and stay visible while selected); the schema tree lists
//! namespaces with tables and views, and approximate row counts as captions.

use super::*;
use ds_design_system::{ButtonSize, ButtonTone, icon_button_base, sizes, soft_button, type_scale};
use ds_domain::{AppError, ErrorCategory, SchemaObjectKind};
use std::cell::RefCell;
use std::collections::HashSet;

/// Most objects listed per namespace before the tree points at the filter instead.
const MAX_OBJECTS_PER_NAMESPACE: usize = 200;
/// Most user namespaces listed per connection.
const MAX_NAMESPACES: usize = 12;

/// View-local explorer state (delete confirmation, collapsed namespaces, refreshes in
/// flight). It only affects presentation, so it lives beside the view rather than in the
/// shared view model. GPUI renders and dispatches on the main thread.
#[derive(Default)]
struct ExplorerUi {
    confirm_delete: Option<Uuid>,
    collapsed: HashSet<(Uuid, String)>,
    refreshing: HashSet<Uuid>,
}

thread_local! {
    static EXPLORER_UI: RefCell<ExplorerUi> = RefCell::new(ExplorerUi::default());
}

fn with_ui<R>(f: impl FnOnce(&mut ExplorerUi) -> R) -> R {
    EXPLORER_UI.with(|ui| f(&mut ui.borrow_mut()))
}

/// Formats an approximate row count as a short caption ("~1.2k rows"). Negative values
/// mean the engine has no estimate, so nothing is shown.
fn approx_rows_caption(n: Option<i64>) -> Option<String> {
    let n = n.filter(|n| *n >= 0)?;
    let text = if n < 1_000 {
        n.to_string()
    } else if n < 1_000_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else if n < 1_000_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else {
        format!("{:.1}B", n as f64 / 1_000_000_000.0)
    };
    Some(format!("~{text}"))
}

impl StudioShell {
    pub(super) fn render_explorer(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens;
        let raw_filter = self.profile_search_input.read(cx).value().to_string();
        let search_filter = raw_filter.trim().to_ascii_lowercase();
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

        // Target for the header "New SQL tab" action: the selected profile if connected,
        // otherwise the first connected one.
        let sql_target = self
            .vm
            .selected_profile_id
            .filter(|id| self.vm.active_profile_ids.contains(id))
            .or_else(|| self.vm.active_profile_ids.first().copied());
        let any_refreshing = with_ui(|ui| !ui.refreshing.is_empty());

        // Header: title and quiet icon actions.
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(44.0))
            .px(px(14.0))
            .child(
                div()
                    .text_size(px(type_scale::BODY))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child("Explorer"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(
                        icon_button_base(t, any_refreshing)
                            .id("explorer-refresh")
                            .child(lucide(
                                if any_refreshing {
                                    IconName::LoaderCircle
                                } else {
                                    IconName::RefreshCw
                                },
                                15.0,
                                t.text_secondary,
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let pids = this.vm.active_profile_ids.clone();
                                for pid in pids {
                                    this.refresh_explorer_profile(pid, None, cx);
                                }
                            })),
                    )
                    .child(
                        icon_button_base(t, false)
                            .id("explorer-new-sql")
                            .when(sql_target.is_none(), |el| el.opacity(0.45))
                            .child(lucide(IconName::SquareTerminal, 15.0, t.text_secondary))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(pid) = sql_target {
                                    this.open_new_sql_tab(pid, window, cx);
                                } else {
                                    this.vm.banner_info = Some(
                                        "Connect to a database first to open a SQL editor."
                                            .to_string(),
                                    );
                                    cx.notify();
                                }
                            })),
                    ),
            );

        // Rounded search input.
        let search = div().px(px(12.0)).pb(px(8.0)).child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .h(px(sizes::ELEMENT_MD))
                .px(px(10.0))
                .rounded(px(radii::ELEMENT))
                .bg(t.sunken)
                .border_1()
                .border_color(t.border_subtle)
                .child(lucide(IconName::Search, 14.0, t.text_muted))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(type_scale::LABEL))
                        .child(Input::new(&self.profile_search_input).appearance(false)),
                ),
        );

        let mut list_box = div()
            .id("explorer-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(2.0))
            .px(px(8.0))
            .pb(px(8.0))
            .overflow_y_scroll();

        if self.vm.profiles.is_empty() {
            list_box = list_box.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.0))
                    .mx(px(4.0))
                    .mt(px(8.0))
                    .p(px(16.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(t.sunken)
                    .child(lucide(IconName::Database, 20.0, t.text_secondary))
                    .child(
                        div()
                            .text_size(px(type_scale::LABEL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_primary)
                            .child("No connections yet"),
                    )
                    .child(
                        div()
                            .text_center()
                            .text_size(px(type_scale::SMALL))
                            .line_height(px(17.0))
                            .text_color(t.text_secondary)
                            .child("Add PostgreSQL, MySQL, or SQLite to browse tables here."),
                    )
                    .child(
                        soft_button(
                            t,
                            ButtonTone::Secondary,
                            ButtonSize::Small,
                            "New connection",
                            false,
                        )
                        .id("explorer-empty-new")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_connection_wizard(None, window, cx);
                        })),
                    ),
            );
        } else if filtered_profiles.is_empty() {
            list_box = list_box.child(
                div()
                    .px(px(8.0))
                    .py(px(10.0))
                    .text_size(px(type_scale::SMALL))
                    .text_color(t.text_secondary)
                    .child(format!(
                        "No connections match \u{201c}{}\u{201d}.",
                        raw_filter.trim()
                    )),
            );
        } else {
            for prof in &filtered_profiles {
                list_box = list_box.child(self.render_connection_row(t, prof, cx));
                if self.vm.active_profile_ids.contains(&prof.id) {
                    list_box = list_box.child(self.render_schema_tree(t, prof.id, cx));
                }
            }
        }

        let hover = t.surface_hover;
        let footer = div()
            .px(px(8.0))
            .py(px(8.0))
            .border_t_1()
            .border_color(t.border_subtle)
            .child(
                div()
                    .id("explorer-manage-connections")
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .h(px(sizes::ELEMENT_SM + 4.0))
                    .px(px(8.0))
                    .rounded(px(radii::ELEMENT))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .child(lucide(IconName::Database, 14.0, t.text_secondary))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(type_scale::LABEL))
                            .text_color(t.text_secondary)
                            .child("Manage connections"),
                    )
                    .child(lucide(IconName::ChevronRight, 13.0, t.text_muted))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.vm.route = Some(AppRoute::CloudAccounts);
                        cx.notify();
                    })),
            );

        div()
            .flex()
            .flex_col()
            .w(px(layout::SIDEBAR_DEFAULT_PT))
            .flex_shrink_0()
            .h_full()
            .overflow_hidden()
            .bg(t.surface)
            .border_r_1()
            .border_color(t.border)
            .child(header)
            .child(search)
            .child(list_box)
            .child(footer)
    }

    /// One saved connection: status dot, name, environment badge, engine and host caption,
    /// and inline actions (connect or disconnect, new SQL, clone, delete).
    fn render_connection_row(
        &self,
        t: &AstryxTokens,
        prof: &ConnectionProfile,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let pid = prof.id;
        let is_connected = self.vm.active_profile_ids.contains(&pid);
        let is_selected = self.vm.selected_profile_id == Some(pid);
        let confirming_delete = with_ui(|ui| ui.confirm_delete == Some(pid));
        let group = SharedString::from(format!("conn-group-{pid}"));

        let location = if prof.engine.is_file_based() {
            prof.sqlite_path
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("SQLite file")
                .to_string()
        } else {
            format!("{}:{}", prof.host, prof.port)
        };
        let caption = format!(
            "{} \u{00b7} {} \u{00b7} {}",
            if is_connected {
                "Connected"
            } else {
                "Not connected"
            },
            prof.engine.display_name(),
            location
        );

        let action = |id: String, icon: IconName, colour: gpui_kit::Hsla| {
            icon_button_base(t, false)
                .id(SharedString::from(id))
                .size(px(24.0))
                .rounded(px(radii::INNER))
                .child(lucide(icon, 13.0, colour))
        };

        let prof_connect = prof.clone();
        let prof_clone = prof.clone();
        let actions = div()
            .flex()
            .items_center()
            .gap(px(1.0))
            .flex_shrink_0()
            .when(!is_selected && !confirming_delete, |el| {
                el.invisible().group_hover(group.clone(), |s| s.visible())
            })
            .child(
                action(
                    format!("conn-toggle-{pid}"),
                    if is_connected {
                        IconName::Unplug
                    } else {
                        IconName::Plug
                    },
                    t.text_secondary,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if is_connected {
                        this.disconnect_profile(pid, cx);
                    } else {
                        this.connect_profile(prof_connect.clone(), cx);
                    }
                })),
            )
            .child(
                action(
                    format!("conn-sql-{pid}"),
                    IconName::SquareTerminal,
                    t.text_secondary,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_new_sql_tab(pid, window, cx);
                })),
            )
            .child(
                action(
                    format!("conn-clone-{pid}"),
                    IconName::Copy,
                    t.text_secondary,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let copy = prof_clone.cloned_with_name(format!("{} (copy)", prof_clone.name));
                    let _ = this.services.repo.upsert_profile(&copy);
                    this.vm.profiles = this.services.repo.list_profiles().unwrap_or_default();
                    cx.notify();
                })),
            )
            .child(
                action(format!("conn-del-{pid}"), IconName::Trash, t.text_secondary).on_click(
                    cx.listener(move |_, _, _, cx| {
                        with_ui(|ui| ui.confirm_delete = Some(pid));
                        cx.notify();
                    }),
                ),
            );

        let hover = t.surface_hover;
        let row = div()
            .id(SharedString::from(format!("prof-row-{pid}")))
            .group(group)
            .flex()
            .flex_col()
            .gap(px(2.0))
            .px(px(10.0))
            .py(px(8.0))
            .rounded(px(radii::ELEMENT))
            .cursor_pointer()
            .when(is_selected, |el| el.bg(t.surface_raised))
            .when(!is_selected, |el| el.hover(move |s| s.bg(hover)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.vm.selected_profile_id = Some(pid);
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_shrink_0()
                            .size(px(7.0))
                            .rounded_full()
                            .when(is_connected, |el| el.bg(t.success))
                            .when(!is_connected, |el| {
                                el.border_1().border_color(t.border_strong)
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(type_scale::LABEL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_primary)
                            .child(prof.name.clone()),
                    )
                    .child(env_badge(t, prof.environment)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .pl(px(15.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(type_scale::CAPTION))
                            .text_color(t.text_secondary)
                            .child(caption),
                    )
                    .child(actions),
            );

        let mut wrap = div().flex().flex_col().gap(px(4.0)).child(row);
        if confirming_delete {
            let name = prof.name.clone();
            wrap = wrap.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .mx(px(4.0))
                    .p(px(12.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(t.danger_bg)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(lucide(IconName::TriangleAlert, 13.0, t.danger))
                            .child(
                                div()
                                    .text_size(px(type_scale::SMALL))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.danger)
                                    .child(format!("Delete \u{201c}{name}\u{201d}?")),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(type_scale::CAPTION))
                            .line_height(px(15.0))
                            .text_color(t.danger)
                            .child(
                                "This removes the saved connection from Database Studio. The database itself is not changed.",
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(6.0))
                            .child(
                                soft_button(t, ButtonTone::Ghost, ButtonSize::Small, "Cancel", false)
                                    .id(SharedString::from(format!("conn-del-cancel-{pid}")))
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        with_ui(|ui| ui.confirm_delete = None);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                soft_button(t, ButtonTone::Primary, ButtonSize::Small, "Delete", false)
                                    .id(SharedString::from(format!("conn-del-confirm-{pid}")))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        with_ui(|ui| ui.confirm_delete = None);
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
                    ),
            );
        }
        wrap
    }

    /// Schema tree for a connected profile: namespaces with chevrons, then tables and views.
    fn render_schema_tree(
        &self,
        t: &AstryxTokens,
        pid: Uuid,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut tree = div().flex().flex_col().gap(px(1.0)).pl(px(8.0)).pb(px(6.0));
        let Some(namespaces) = self.vm.explorer.namespaces.get(&pid) else {
            return tree.child(
                div()
                    .pl(px(22.0))
                    .py(px(4.0))
                    .text_size(px(type_scale::CAPTION))
                    .text_color(t.text_secondary)
                    .child("Loading schema\u{2026}"),
            );
        };
        let user_ns: Vec<_> = namespaces.iter().filter(|n| !n.is_system).collect();
        if user_ns.is_empty() {
            return tree.child(
                div()
                    .pl(px(22.0))
                    .py(px(4.0))
                    .text_size(px(type_scale::CAPTION))
                    .text_color(t.text_secondary)
                    .child("No user schemas found."),
            );
        }

        let hover = t.surface_hover;
        for ns in user_ns.iter().take(MAX_NAMESPACES) {
            let ns_name = ns.name.clone();
            let objects = self.vm.explorer.objects.get(&(pid, ns_name.clone()));
            let collapsed = with_ui(|ui| ui.collapsed.contains(&(pid, ns_name.clone())));
            let expanded = objects.is_some() && !collapsed;
            let ns_click = ns_name.clone();
            let loaded = objects.is_some();

            tree = tree.child(
                div()
                    .id(SharedString::from(format!("ns-{pid}-{ns_name}")))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .h(px(28.0))
                    .px(px(6.0))
                    .rounded(px(radii::INNER))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if loaded {
                            with_ui(|ui| {
                                let key = (pid, ns_click.clone());
                                if !ui.collapsed.remove(&key) {
                                    ui.collapsed.insert(key);
                                }
                            });
                            cx.notify();
                        } else {
                            this.refresh_explorer_profile(pid, Some(ns_click.clone()), cx);
                        }
                    }))
                    .child(lucide(
                        if expanded {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        },
                        12.0,
                        t.text_muted,
                    ))
                    .child(lucide(
                        if expanded {
                            IconName::FolderOpen
                        } else {
                            IconName::Folder
                        },
                        14.0,
                        t.text_secondary,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(type_scale::LABEL))
                            .text_color(t.text_primary)
                            .child(ns_name.clone()),
                    )
                    .children(objects.map(|o| {
                        div()
                            .text_size(px(type_scale::CAPTION))
                            .text_color(t.text_secondary)
                            .child(o.len().to_string())
                    })),
            );

            let Some(objs) = objects.filter(|_| expanded) else {
                continue;
            };
            if objs.is_empty() {
                tree = tree.child(
                    div()
                        .pl(px(46.0))
                        .py(px(4.0))
                        .text_size(px(type_scale::CAPTION))
                        .text_color(t.text_secondary)
                        .child("No tables or views."),
                );
            }
            for obj in objs.iter().take(MAX_OBJECTS_PER_NAMESPACE) {
                let tname = obj.name.clone();
                let is_active_tbl = self.active_tab().is_some_and(|tab| {
                    tab.profile_id == pid
                        && tab.namespace.as_deref() == Some(ns_name.as_str())
                        && tab.table.as_deref() == Some(tname.as_str())
                });
                let icon = match obj.kind {
                    SchemaObjectKind::Table => IconName::Table2,
                    SchemaObjectKind::View | SchemaObjectKind::MaterializedView => IconName::Eye,
                };
                let ns_for_open = ns_name.clone();
                let tname_for_open = tname.clone();
                tree = tree.child(
                    div()
                        .id(SharedString::from(format!("tbl-{pid}-{ns_name}-{tname}")))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .h(px(28.0))
                        .pl(px(30.0))
                        .pr(px(8.0))
                        .rounded(px(radii::INNER))
                        .cursor_pointer()
                        .when(is_active_tbl, |el| el.bg(t.surface_raised))
                        .when(!is_active_tbl, |el| el.hover(move |s| s.bg(hover)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.vm.selected_profile_id = Some(pid);
                            this.open_table_tab(
                                pid,
                                ns_for_open.clone(),
                                tname_for_open.clone(),
                                cx,
                            );
                        }))
                        .child(lucide(
                            icon,
                            14.0,
                            if is_active_tbl {
                                t.text_primary
                            } else {
                                t.text_secondary
                            },
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(type_scale::LABEL))
                                .font_weight(if is_active_tbl {
                                    FontWeight::MEDIUM
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(t.text_primary)
                                .child(tname),
                        )
                        .children(approx_rows_caption(obj.approx_row_count).map(|c| {
                            div()
                                .flex_shrink_0()
                                .font_family(type_scale::MONO_FAMILY)
                                .text_size(px(type_scale::CAPTION))
                                .text_color(t.text_secondary)
                                .child(c)
                        })),
                );
            }
            if objs.len() > MAX_OBJECTS_PER_NAMESPACE {
                tree = tree.child(
                    div()
                        .pl(px(30.0))
                        .py(px(4.0))
                        .text_size(px(type_scale::CAPTION))
                        .text_color(t.text_secondary)
                        .child(format!(
                            "{} more not shown. Open a SQL tab to query them.",
                            objs.len() - MAX_OBJECTS_PER_NAMESPACE
                        )),
                );
            }
        }
        if user_ns.len() > MAX_NAMESPACES {
            tree = tree.child(
                div()
                    .pl(px(22.0))
                    .py(px(4.0))
                    .text_size(px(type_scale::CAPTION))
                    .text_color(t.text_secondary)
                    .child(format!(
                        "{} more schemas not shown.",
                        user_ns.len() - MAX_NAMESPACES
                    )),
            );
        }
        tree
    }

    /// Reloads namespaces and object lists for a connected profile from the server. With
    /// `extra_namespace` set, that namespace is loaded as well (first expansion); otherwise
    /// every namespace already in the explorer is refreshed. Runs off the render path.
    fn refresh_explorer_profile(
        &mut self,
        pid: Uuid,
        extra_namespace: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let mut wanted: Vec<String> = self
            .vm
            .explorer
            .objects
            .keys()
            .filter(|(p, _)| *p == pid)
            .map(|(_, ns)| ns.clone())
            .collect();
        let force = extra_namespace.is_none();
        if let Some(ns) = extra_namespace
            && !wanted.contains(&ns)
        {
            wanted.push(ns);
        }
        with_ui(|ui| ui.refreshing.insert(pid));
        cx.notify();

        let services = self.services.clone();
        let handle = self.tokio.clone();
        cx.spawn(async move |this, cx| {
            let res = handle
                .spawn(async move {
                    let conn = services.orchestrator.get_active(pid).await.ok_or_else(|| {
                        AppError::new(
                            ErrorCategory::NetworkUnreachable,
                            "Connection is disconnected; reconnect to refresh the explorer.",
                        )
                    })?;
                    let namespaces = services
                        .metadata
                        .list_namespaces(pid, conn.generation, &conn.session, force)
                        .await?;
                    if wanted.is_empty()
                        && let Some(first) = namespaces
                            .iter()
                            .find(|n| !n.is_system)
                            .or_else(|| namespaces.first())
                    {
                        wanted.push(first.name.clone());
                    }
                    let mut objects = Vec::with_capacity(wanted.len());
                    for ns in wanted {
                        let objs = services
                            .metadata
                            .list_objects(pid, conn.generation, &ns, &conn.session, force)
                            .await?;
                        objects.push((ns, objs));
                    }
                    Ok::<_, AppError>((namespaces, objects))
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                with_ui(|ui| ui.refreshing.remove(&pid));
                match res {
                    Ok(Ok((namespaces, objects))) => {
                        this.vm.explorer.namespaces.insert(pid, namespaces);
                        for (ns, objs) in objects {
                            with_ui(|ui| ui.collapsed.remove(&(pid, ns.clone())));
                            this.vm.explorer.objects.insert((pid, ns), objs);
                        }
                    }
                    Ok(Err(e)) => {
                        this.vm.banner_error = Some((e.message, e.remediation));
                    }
                    Err(e) => {
                        this.vm.banner_error =
                            Some((format!("Explorer refresh failed: {e}"), None));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::approx_rows_caption;

    #[test]
    fn approx_rows_caption_formats_and_hides_unknown_estimates() {
        assert_eq!(approx_rows_caption(None), None);
        assert_eq!(approx_rows_caption(Some(-1)), None);
        assert_eq!(approx_rows_caption(Some(42)).as_deref(), Some("~42"));
        assert_eq!(approx_rows_caption(Some(1_260)).as_deref(), Some("~1.3k"));
        assert_eq!(
            approx_rows_caption(Some(3_400_000)).as_deref(),
            Some("~3.4M")
        );
    }
}

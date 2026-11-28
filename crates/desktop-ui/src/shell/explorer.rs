//! Explorer column on the Data & SQL page: the active connection and its schema tree.
//!
//! A 240 pt column with a hairline right border: the connection header (status dot, name,
//! environment pill, engine and route), a filter for tables and views, the namespace tree
//! with tables and a "Views" group, and a footer with "New SQL tab" and a schema refresh.
//! Connection management (connect, clone, delete) lives on the Connections page.

use super::cloud::hop_name;
use super::data::page_button;
use super::settings::{PageInput, page_input_value};
use super::*;
use ds_design_system::{ButtonTone, engine_glyph, sizes, type_scale};
use ds_domain::{AppError, ErrorCategory, SchemaObject, SchemaObjectKind};
use std::cell::RefCell;
use std::collections::HashSet;

/// Most objects listed per namespace before the tree points at the filter instead.
const MAX_OBJECTS_PER_NAMESPACE: usize = 200;
/// Most user namespaces listed per connection.
const MAX_NAMESPACES: usize = 12;
/// Explorer column width.
const EXPLORER_W: f32 = 240.0;
/// Key and placeholder of the explorer filter input.
const FILTER_KEY: &str = "explorer-filter";
const FILTER_PLACEHOLDER: &str = "Filter tables and views";

/// View-local explorer state (collapsed namespaces and view groups, refreshes in flight). It only affects presentation, so it lives beside the
/// view rather than in the shared view model. GPUI renders on the main thread.
#[derive(Default)]
struct ExplorerUi {
    collapsed: HashSet<(Uuid, String)>,
    views_collapsed: HashSet<(Uuid, String)>,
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

/// Engine and route caption under the connection name, e.g. `PostgreSQL · via SSH tunnel`.
pub(super) fn engine_route_caption(p: &ConnectionProfile) -> String {
    let engine = p.engine.display_name();
    if p.engine.is_file_based() {
        return format!("{engine} \u{00b7} local file");
    }
    match p.transport.hops.first() {
        None | Some(ds_domain::TransportHop::Direct) => format!("{engine} \u{00b7} direct"),
        Some(h) => format!("{engine} \u{00b7} via {}", hop_name(h)),
    }
}

/// Environment pill: symbol + label on the environment tint.
pub(super) fn env_pill(t: &AstryxTokens, env: Environment) -> gpui_kit::Div {
    let (bg, fg) = match env {
        Environment::Production => (t.prod_bg, t.prod_fg),
        Environment::Staging => (t.warning_bg, t.warning),
        Environment::Dev => (t.success_bg, t.success),
        Environment::Local => (t.surface_raised, t.text_secondary),
    };
    super::data::tint_pill(
        format!("{} {}", env_symbol(env), env.label()),
        bg,
        fg,
        type_scale::CAPTION,
        20.0,
        8.0,
    )
}

impl StudioShell {
    /// The connection the explorer shows: the selected profile when it is connected,
    /// otherwise the first connected one, otherwise the selected (or first) profile.
    fn explorer_profile(&self) -> Option<&ConnectionProfile> {
        let active = &self.vm.active_profile_ids;
        let id = self
            .vm
            .selected_profile_id
            .filter(|id| active.contains(id))
            .or_else(|| active.first().copied())
            .or(self.vm.selected_profile_id);
        id.and_then(|id| self.vm.profiles.iter().find(|p| p.id == id))
            .or_else(|| self.vm.profiles.first())
    }

    pub(super) fn render_explorer(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens;
        let filter = page_input_value(cx, FILTER_KEY).trim().to_ascii_lowercase();
        let profile = self.explorer_profile().cloned();
        let connected = profile
            .as_ref()
            .is_some_and(|p| self.vm.active_profile_ids.contains(&p.id));
        let refreshing = profile
            .as_ref()
            .is_some_and(|p| with_ui(|ui| ui.refreshing.contains(&p.id)));

        // Header: status dot, name, environment pill, and the engine and route.
        let header = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .pt(px(14.0))
            .px(px(14.0))
            .pb(px(8.0))
            .children(profile.as_ref().map(|p| {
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
                            .when(!connected, |el| el.border_1().border_color(t.border_strong)),
                    )
                    .child(engine_glyph(t, p.engine, 16.0))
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
                    .child(env_pill(t, p.environment))
            }))
            .children(profile.as_ref().map(|p| {
                div()
                    .pl(px(40.0))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(type_scale::SMALL))
                    .text_color(t.text_muted)
                    .child(if connected && p.readonly {
                        format!("{} \u{00b7} read-only", p.engine.display_name())
                    } else if connected {
                        engine_route_caption(p)
                    } else {
                        format!("Not connected \u{00b7} {}", p.engine.display_name())
                    })
            }))
            .when(profile.is_none(), |el| {
                el.child(
                    div()
                        .text_size(px(type_scale::BODY))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child("No connection"),
                )
            });

        // Filter for tables and views.
        let search = div().pt(px(4.0)).px(px(12.0)).pb(px(8.0)).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .h(px(sizes::ELEMENT_MD))
                .px(px(10.0))
                .rounded(px(radii::ELEMENT))
                .bg(t.surface_raised)
                .child(lucide(IconName::Search, 14.0, t.text_muted))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(type_scale::LABEL))
                        .child(PageInput {
                            key: FILTER_KEY,
                            placeholder: FILTER_PLACEHOLDER,
                            icon: None,
                            shell: cx.weak_entity(),
                            on_enter: None,
                            plain: true,
                        }),
                ),
        );

        let mut tree = div()
            .id("explorer-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(1.0))
            .pt(px(2.0))
            .px(px(8.0))
            .pb(px(12.0))
            .overflow_y_scroll();

        match (&profile, connected) {
            (None, _) => {
                tree = tree.child(self.render_explorer_note(
                    t,
                    "No connections yet",
                    "Add PostgreSQL, MySQL, or SQLite to browse tables here.",
                    Some(("explorer-empty-new", "New connection", None)),
                    cx,
                ));
            }
            (Some(p), false) => {
                tree = tree.child(self.render_explorer_note(
                    t,
                    "Not connected",
                    "Connect to browse its tables and views.",
                    Some(("explorer-connect", "Connect", Some(p.clone()))),
                    cx,
                ));
            }
            (Some(p), true) => {
                tree = self.render_schema_tree(t, tree, p.id, &filter, cx);
            }
        }

        // Footer: new SQL tab and schema refresh.
        let hover = t.surface_hover;
        let sql_target = profile.as_ref().filter(|_| connected).map(|p| p.id);
        let refresh_target = sql_target;
        let footer = div()
            .flex()
            .gap(px(6.0))
            .pt(px(8.0))
            .px(px(12.0))
            .pb(px(12.0))
            .border_t_1()
            .border_color(t.border_subtle)
            .child(
                page_button(
                    t,
                    ButtonTone::Secondary,
                    Some(IconName::Plus),
                    "New SQL tab",
                    sizes::ELEMENT_SM,
                    sql_target.is_none(),
                )
                .flex_1()
                .text_size(px(type_scale::LABEL))
                .id("explorer-new-sql")
                .when_some(sql_target, |el, pid| {
                    el.on_click(cx.listener(move |this, _, window, cx| {
                        this.open_new_sql_tab(pid, window, cx);
                    }))
                }),
            )
            .child(
                div()
                    .id("explorer-refresh")
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .size(px(28.0))
                    .rounded(px(radii::ELEMENT))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .child(lucide(
                        if refreshing {
                            IconName::LoaderCircle
                        } else {
                            IconName::RefreshCw
                        },
                        14.0,
                        t.text_secondary,
                    ))
                    .when_some(refresh_target, |el, pid| {
                        el.on_click(cx.listener(move |this, _, _, cx| {
                            this.refresh_explorer_profile(pid, None, cx);
                        }))
                    }),
            );

        div()
            .flex()
            .flex_col()
            .w(px(EXPLORER_W))
            .flex_shrink_0()
            .h_full()
            .overflow_hidden()
            .bg(t.surface)
            .border_r_1()
            .border_color(t.border)
            .child(header)
            .child(search)
            .child(tree)
            .child(footer)
    }

    /// Quiet note in the tree area with one action (new connection or connect).
    fn render_explorer_note(
        &self,
        t: &AstryxTokens,
        title: &'static str,
        body: &'static str,
        action: Option<(&'static str, &'static str, Option<ConnectionProfile>)>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(6.0))
            .mx(px(4.0))
            .mt(px(6.0))
            .p(px(12.0))
            .rounded(px(radii::CONTAINER))
            .bg(t.sunken)
            .child(
                div()
                    .text_size(px(type_scale::LABEL))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(type_scale::SMALL))
                    .line_height(px(17.0))
                    .text_color(t.text_secondary)
                    .child(body),
            )
            .children(action.map(|(id, label, prof)| {
                page_button(
                    t,
                    ButtonTone::Secondary,
                    None,
                    label,
                    sizes::ELEMENT_SM,
                    false,
                )
                .mt(px(4.0))
                .id(id)
                .on_click(cx.listener(
                    move |this, _, window, cx| match prof.clone() {
                        Some(p) => this.connect_profile(p, cx),
                        None => this.open_connection_wizard(None, window, cx),
                    },
                ))
            }))
    }

    /// Schema tree for a connected profile: namespaces with their tables, then a "Views"
    /// group. Rows reveal a Structure button on hover.
    fn render_schema_tree(
        &self,
        t: &AstryxTokens,
        mut tree: gpui_kit::Stateful<gpui_kit::Div>,
        pid: Uuid,
        filter: &str,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let note = |text: String| {
            div()
                .pl(px(28.0))
                .py(px(4.0))
                .text_size(px(type_scale::SMALL))
                .text_color(t.text_muted)
                .child(text)
        };
        let Some(namespaces) = self.vm.explorer.namespaces.get(&pid) else {
            return tree.child(note("Loading schema\u{2026}".to_string()));
        };
        let user_ns: Vec<_> = namespaces.iter().filter(|n| !n.is_system).collect();
        if user_ns.is_empty() {
            return tree.child(note("No user schemas found.".to_string()));
        }

        let hover = t.surface_hover;
        for ns in user_ns.iter().take(MAX_NAMESPACES) {
            let ns_name = ns.name.clone();
            let objects = self.vm.explorer.objects.get(&(pid, ns_name.clone()));
            let collapsed = with_ui(|ui| ui.collapsed.contains(&(pid, ns_name.clone())));
            let expanded = objects.is_some() && !collapsed;
            let ns_click = ns_name.clone();
            let loaded = objects.is_some();
            let matches = |o: &&SchemaObject| {
                filter.is_empty() || o.name.to_ascii_lowercase().contains(filter)
            };
            let tables: Vec<&SchemaObject> = objects
                .map(|objs| {
                    objs.iter()
                        .filter(|o| o.kind == SchemaObjectKind::Table)
                        .filter(matches)
                        .collect()
                })
                .unwrap_or_default();
            let views: Vec<&SchemaObject> = objects
                .map(|objs| {
                    objs.iter()
                        .filter(|o| o.kind != SchemaObjectKind::Table)
                        .filter(matches)
                        .collect()
                })
                .unwrap_or_default();
            let table_total = objects.map(|o| {
                o.iter()
                    .filter(|o| o.kind == SchemaObjectKind::Table)
                    .count()
            });

            tree = tree.child(
                div()
                    .id(SharedString::from(format!("ns-{pid}-{ns_name}")))
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(6.0))
                    .h(px(28.0))
                    .px(px(8.0))
                    .rounded(px(8.0))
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
                        14.0,
                        t.text_primary,
                    ))
                    .child(lucide(IconName::Layers, 14.0, t.text_muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::CODE))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_primary)
                            .child(ns_name.clone()),
                    )
                    .children(table_total.map(|n| {
                        div()
                            .text_size(px(type_scale::CAPTION))
                            .text_color(t.text_muted)
                            .child(format!("{n} table{}", if n == 1 { "" } else { "s" }))
                    })),
            );

            if !expanded {
                continue;
            }
            if tables.is_empty() && views.is_empty() {
                tree = tree.child(note(if filter.is_empty() {
                    "No tables or views.".to_string()
                } else {
                    "Nothing matches the filter.".to_string()
                }));
                continue;
            }
            for obj in tables.iter().take(MAX_OBJECTS_PER_NAMESPACE) {
                tree = tree.child(self.render_object_row(t, pid, &ns_name, obj, 28.0, cx));
            }
            if tables.len() > MAX_OBJECTS_PER_NAMESPACE {
                tree = tree.child(note(format!(
                    "{} more not shown. Filter or open a SQL tab.",
                    tables.len() - MAX_OBJECTS_PER_NAMESPACE
                )));
            }
            if !views.is_empty() {
                let key = (pid, ns_name.clone());
                let views_open = !with_ui(|ui| ui.views_collapsed.contains(&key));
                tree = tree.child(
                    div()
                        .id(SharedString::from(format!("views-{pid}-{ns_name}")))
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(6.0))
                        .h(px(28.0))
                        .mt(px(4.0))
                        .pl(px(22.0))
                        .pr(px(8.0))
                        .rounded(px(8.0))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            with_ui(|ui| {
                                if !ui.views_collapsed.remove(&key) {
                                    ui.views_collapsed.insert(key.clone());
                                }
                            });
                            cx.notify();
                        }))
                        .child(lucide(
                            if views_open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            },
                            14.0,
                            t.text_secondary,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(type_scale::LABEL))
                                .text_color(t.text_secondary)
                                .child("Views"),
                        )
                        .child(
                            div()
                                .text_size(px(type_scale::CAPTION))
                                .text_color(t.text_muted)
                                .child(views.len().to_string()),
                        ),
                );
                if views_open {
                    for obj in views.iter().take(MAX_OBJECTS_PER_NAMESPACE) {
                        tree = tree.child(self.render_object_row(t, pid, &ns_name, obj, 42.0, cx));
                    }
                }
            }
        }
        if user_ns.len() > MAX_NAMESPACES {
            tree = tree.child(note(format!(
                "{} more schemas not shown.",
                user_ns.len() - MAX_NAMESPACES
            )));
        }
        tree
    }

    /// One table or view row: icon, mono name, row estimate, and a hover Structure button.
    fn render_object_row(
        &self,
        t: &AstryxTokens,
        pid: Uuid,
        ns_name: &str,
        obj: &SchemaObject,
        indent: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let hover = t.surface_hover;
        let tname = obj.name.clone();
        let is_table = obj.kind == SchemaObjectKind::Table;
        let is_active = self.active_tab().is_some_and(|tab| {
            tab.profile_id == pid
                && tab.namespace.as_deref() == Some(ns_name)
                && tab.table.as_deref() == Some(tname.as_str())
        });
        let group = SharedString::from(format!("obj-{pid}-{ns_name}-{tname}"));
        let (ns_open, t_open) = (ns_name.to_string(), tname.clone());
        let (ns_struct, t_struct) = (ns_name.to_string(), tname.clone());
        div()
            .id(SharedString::from(format!("tbl-{pid}-{ns_name}-{tname}")))
            .group(group.clone())
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(8.0))
            .h(px(28.0))
            .pl(px(indent))
            .pr(px(8.0))
            .rounded(px(8.0))
            .cursor_pointer()
            .when(is_active, |el| el.bg(t.surface_raised))
            .when(!is_active, |el| el.hover(move |s| s.bg(hover)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.vm.selected_profile_id = Some(pid);
                this.open_table_tab(pid, ns_open.clone(), t_open.clone(), cx);
                if let Some(tab) = this.active_tab_mut()
                    && tab.kind == TabKind::Structure
                {
                    tab.kind = TabKind::Data;
                }
            }))
            .child(lucide(
                if is_table {
                    IconName::Table
                } else {
                    IconName::Eye
                },
                14.0,
                t.text_muted,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_family(type_scale::MONO_FAMILY)
                    .text_size(px(type_scale::CODE))
                    .font_weight(if is_active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if is_active {
                        t.text_primary
                    } else {
                        t.text_secondary
                    })
                    .child(tname.clone()),
            )
            .children(approx_rows_caption(obj.approx_row_count).map(|c| {
                div()
                    .flex_shrink_0()
                    .font_family(type_scale::MONO_FAMILY)
                    .text_size(px(type_scale::CAPTION))
                    .text_color(t.text_muted)
                    .group_hover(group.clone(), |s| s.invisible())
                    .child(c)
            }))
            .when(is_table, |el| {
                el.child(
                    div()
                        .id(SharedString::from(format!(
                            "struct-{pid}-{ns_name}-{tname}"
                        )))
                        .absolute()
                        .right(px(4.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(22.0))
                        .rounded(px(radii::INNER))
                        .invisible()
                        .group_hover(group.clone(), |s| s.visible())
                        .hover(move |s| s.bg(hover))
                        .child(lucide(IconName::Layers, 13.0, t.text_secondary))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.vm.selected_profile_id = Some(pid);
                            this.open_table_tab(pid, ns_struct.clone(), t_struct.clone(), cx);
                            if let Some(tab) = this.active_tab_mut() {
                                tab.kind = TabKind::Structure;
                            }
                            cx.notify();
                        })),
                )
                .relative()
            })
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

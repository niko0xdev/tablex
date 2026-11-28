//! Structure canvas: columns, indexes, foreign keys, and a synthesised DDL preview.

use super::data::{page_button, sql_runs, tint_pill};
use super::*;
use ds_design_system::{ButtonTone, sizes, type_scale};
use gpui_kit::Div;

/// Second sentence of the DDL warning shown for engines whose DDL commits implicitly.
const DDL_COMMIT_BODY: &str =
    "ALTER and CREATE cannot be rolled back with the rest of a transaction.";

/// MySQL and MariaDB end the open transaction before every DDL statement.
fn ddl_commits_immediately(engine: EngineKind) -> bool {
    matches!(engine, EngineKind::Mysql | EngineKind::MariaDb)
}

fn ddl_commit_title(engine: EngineKind) -> String {
    format!("{} commits DDL immediately.", engine.display_name())
}

/// First keyword of a statement, skipping leading whitespace and comments.
fn first_keyword(statement: &str) -> String {
    let mut s = statement.trim_start();
    loop {
        if let Some(rest) = s.strip_prefix("--") {
            s = rest
                .split_once('\n')
                .map(|(_, r)| r)
                .unwrap_or("")
                .trim_start();
        } else if let Some(rest) = s.strip_prefix("/*") {
            s = rest
                .split_once("*/")
                .map(|(_, r)| r)
                .unwrap_or("")
                .trim_start();
        } else if let Some(rest) = s.strip_prefix('#') {
            s = rest
                .split_once('\n')
                .map(|(_, r)| r)
                .unwrap_or("")
                .trim_start();
        } else {
            break;
        }
    }
    s.split(|c: char| !c.is_ascii_alphabetic())
        .next()
        .unwrap_or("")
        .to_ascii_uppercase()
}

/// True when any statement in `sql` is DDL (CREATE, ALTER, DROP, TRUNCATE, or RENAME).
fn contains_ddl(engine: EngineKind, sql: &str) -> bool {
    ds_db_core::split_statements(engine, sql).iter().any(|st| {
        matches!(
            first_keyword(&st.text).as_str(),
            "CREATE" | "ALTER" | "DROP" | "TRUNCATE" | "RENAME"
        )
    })
}

/// The note added to the run confirmation when DDL is about to run on MySQL or MariaDB.
pub(super) fn ddl_run_note(engine: EngineKind, sql: &str) -> Option<String> {
    (ddl_commits_immediately(engine) && contains_ddl(engine, sql))
        .then(|| format!("{} {DDL_COMMIT_BODY}", ddl_commit_title(engine)))
}

/// Suggested questions about one table, each started as a new thread.
fn table_questions(namespace: &str, table: &str) -> [String; 3] {
    [
        format!("Who references {namespace}.{table}?"),
        format!("Find duplicate rows in {namespace}.{table}"),
        format!("Suggest missing indexes for {namespace}.{table}"),
    ]
}

/// Short chip labels for [`table_questions`], in the same order.
fn table_question_labels(table: &str) -> [String; 3] {
    [
        format!("Who references {table}?"),
        "Find duplicate rows".to_string(),
        "Suggest missing indexes".to_string(),
    ]
}

/// Bordered section card with a title row ("Columns  8") and an optional trailing element.
fn section_card(
    t: &AstryxTokens,
    title: &str,
    count: Option<usize>,
    trailing: Option<AnyElement>,
) -> Div {
    div()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .rounded(px(radii::CONTAINER))
        .border_1()
        .border_color(t.border)
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .px(px(14.0))
                .py(px(10.0))
                .border_b_1()
                .border_color(t.border)
                .child(
                    div()
                        .text_size(px(type_scale::HEADING_3))
                        .line_height(px(20.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(title.to_string()),
                )
                .children(count.map(|n| {
                    div()
                        .text_size(px(type_scale::SMALL))
                        .text_color(t.text_muted)
                        .child(n.to_string())
                }))
                .children(trailing),
        )
}

/// Index method and columns, e.g. `btree (email)`, from the server definition when it
/// names a method, otherwise just the columns.
fn index_summary(ix: &ds_domain::IndexMeta) -> String {
    let cols = format!("({})", ix.columns.join(", "));
    ix.definition
        .as_deref()
        .and_then(|d| {
            let lower = d.to_ascii_lowercase();
            let at = lower.find(" using ")?;
            let method = d[at + 7..].split_whitespace().next()?.to_ascii_lowercase();
            Some(format!("{method} {cols}"))
        })
        .unwrap_or(cols)
}

fn mono(t: &AstryxTokens, text: impl Into<String>) -> Div {
    div()
        .font_family(type_scale::MONO_FAMILY)
        .text_size(px(type_scale::CODE))
        .text_color(t.text_primary)
        .child(text.into())
}

/// The five column cells of the Columns table share these widths.
fn col_cell(i: usize) -> Div {
    let d = div()
        .flex_shrink_0()
        .px(px(if i == 0 { 14.0 } else { 10.0 }));
    match i {
        0 => d.flex_1().min_w(px(150.0)),
        1 => d.flex_1().min_w(px(130.0)),
        2 => d.w(px(84.0)),
        3 => d.flex_1().min_w(px(150.0)),
        _ => d.flex_1().min_w(px(170.0)),
    }
}

impl StudioShell {
    /// "Ask about this table": the explain action and suggestion chips that each start a
    /// thread with that question.
    fn render_ask_about_table(
        &self,
        t: &AstryxTokens,
        pid: Uuid,
        ns: &str,
        table: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let agent = self
            .vm
            .ask
            .resolved_agent()
            .map(|a| a.kind.label())
            .unwrap_or("The agent");
        let ai = &self.vm.settings.ai;
        let privacy = if ai.share_result_rows {
            format!(
                "{agent} sees the schema, and up to {} result rows per step when it summarises.",
                ai.result_row_limit
            )
        } else {
            format!(
                "{agent} sees the schema only. Rows stay on this Mac unless you turn on sharing."
            )
        };
        let hover = t.surface_hover;
        let chips = div().flex().flex_wrap().gap(px(8.0)).pl(px(38.0)).children(
            table_questions(ns, table)
                .into_iter()
                .zip(table_question_labels(table))
                .enumerate()
                .map(|(i, (question, label))| {
                    div()
                        .id(SharedString::from(format!("struct-ask-{i}")))
                        .flex()
                        .items_center()
                        .h(px(30.0))
                        .px(px(12.0))
                        .rounded_full()
                        .bg(t.surface_raised)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .text_size(px(type_scale::LABEL))
                        .text_color(t.text_primary)
                        .child(label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.vm.selected_profile_id = Some(pid);
                            this.start_new_thread(window, cx);
                            this.submit_question(Some(question.clone()), window, cx);
                        }))
                }),
        );
        let (explain_ns, explain_table) = (ns.to_string(), table.to_string());
        div()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .px(px(16.0))
            .py(px(14.0))
            .rounded(px(radii::CONTAINER))
            .border_1()
            .border_color(t.border)
            .bg(t.surface)
            .shadow(t.shadow_low())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex_shrink_0()
                            .size(px(28.0))
                            .rounded_full()
                            .bg(t.accent_secondary_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(lucide(IconName::Sparkle, 14.0, t.accent_secondary)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(type_scale::HEADING_3))
                                    .line_height(px(20.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text_primary)
                                    .child("Ask about this table"),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::SMALL))
                                    .text_color(t.text_muted)
                                    .child(privacy),
                            ),
                    )
                    .child(
                        div()
                            .id("struct-explain-agent")
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(6.0))
                            .h(px(32.0))
                            .px(px(14.0))
                            .rounded(px(radii::ELEMENT))
                            .bg(t.accent)
                            .cursor_pointer()
                            .text_size(px(type_scale::LABEL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.on_accent)
                            .child(format!("Explain the {table} table"))
                            .child(lucide(IconName::ArrowRight, 14.0, t.on_accent))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.vm.selected_profile_id = Some(pid);
                                this.start_new_thread(window, cx);
                                this.submit_question(
                                    Some(format!(
                                        "Explain the {explain_ns}.{explain_table} table: its columns, keys, and how other tables relate to it"
                                    )),
                                    window,
                                    cx,
                                );
                            })),
                    ),
            )
            .child(chips)
    }

    pub(super) fn render_structure_tab(
        &self,
        tokens: &AstryxTokens,
        tab: &OpenWorkspaceTab,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens;
        let tid = tab.id;
        let pid = tab.profile_id;
        let profile = self.vm.profiles.iter().find(|p| p.id == pid);
        let engine = profile.map(|p| p.engine).unwrap_or(EngineKind::Postgres);
        let profile_name = profile.map(|p| p.name.clone()).unwrap_or_default();
        let ns = tab.namespace.clone().unwrap_or_else(|| "main".to_string());
        let table = tab.table.clone().unwrap_or_default();
        let agent = self
            .vm
            .ask
            .resolved_agent()
            .map(|a| a.kind.label())
            .unwrap_or("the agent");

        let mut content = div()
            .id(SharedString::from(format!("struct-scroll-{tid}")))
            .flex()
            .flex_col()
            .size_full()
            .pt(px(14.0))
            .px(px(16.0))
            .pb(px(20.0))
            .gap(px(14.0))
            .bg(t.surface)
            .overflow_y_scroll();

        let Some(ref meta) = tab.table_meta else {
            return content.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.0))
                    .py(px(48.0))
                    .child(lucide(IconName::LoaderCircle, 20.0, t.info))
                    .child(
                        div()
                            .text_size(px(type_scale::LABEL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_primary)
                            .child("Loading structure\u{2026}"),
                    )
                    .child(
                        div()
                            .text_size(px(type_scale::SMALL))
                            .text_color(t.text_secondary)
                            .child("Reading columns, keys, and indexes from the catalogue."),
                    ),
            );
        };
        let ddl = synthesize_table_ddl(engine, meta);

        // Dialect warning: MySQL and MariaDB commit implicitly on DDL.
        if ddl_commits_immediately(engine) {
            let code = |s: &'static str| div().font_family(type_scale::MONO_FAMILY).child(s);
            content = content.child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_start()
                    .gap(px(12.0))
                    .px(px(14.0))
                    .py(px(12.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(t.warning_bg)
                    .child(
                        div()
                            .pt(px(2.0))
                            .child(lucide(IconName::TriangleAlert, 16.0, t.warning)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .text_size(px(type_scale::BODY))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text_primary)
                                    .child(format!(
                                        "\u{25b3} {} commits implicitly on DDL",
                                        engine.display_name()
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .text_size(px(type_scale::CODE))
                                    .text_color(t.text_secondary)
                                    .child(format!("On {profile_name},\u{00a0}"))
                                    .child(code("CREATE"))
                                    .child(",\u{00a0}")
                                    .child(code("ALTER"))
                                    .child(", and\u{00a0}")
                                    .child(code("DROP"))
                                    .child("\u{00a0}end the open transaction first. A schema change cannot be rolled back together with the data changes around it."),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::CODE))
                                    .text_color(t.text_secondary)
                                    .child("What to do: commit data changes first, then run each schema change as its own reviewed step."),
                            ),
                    ),
            );
        } else if let Some(ref warn) = meta.ddl_warning {
            content = content.child(state_banner(
                t,
                SemanticTone::Warning,
                format!("{} note", engine.display_name()),
                warn.clone(),
                None,
            ));
        }

        content = content.child(self.render_ask_about_table(t, pid, &ns, &table, cx));

        // Title: schema-qualified name, kind and estimate, Open data and Copy DDL.
        let estimate = self
            .vm
            .explorer
            .objects
            .get(&(pid, ns.clone()))
            .and_then(|objs| objs.iter().find(|o| o.name == table))
            .and_then(|o| o.approx_row_count)
            .filter(|n| *n >= 0);
        let kind = match meta.kind {
            ds_domain::SchemaObjectKind::Table => "Table",
            ds_domain::SchemaObjectKind::View => "View",
            ds_domain::SchemaObjectKind::MaterializedView => "Materialised view",
        };
        let mut facts = vec![kind.to_string()];
        if let Some(n) = estimate {
            let approx = if n < 1_000 {
                n.to_string()
            } else if n < 1_000_000 {
                format!("{:.1}k", n as f64 / 1_000.0)
            } else {
                format!("{:.1}M", n as f64 / 1_000_000.0)
            };
            facts.push(format!("~{approx} rows (estimate)"));
        }
        facts.push(engine.display_name().to_string());
        let ddl_copy = ddl.clone();
        content = content.child(
            div()
                .flex_shrink_0()
                .flex()
                .flex_wrap()
                .items_end()
                .gap(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(240.0))
                        .gap(px(2.0))
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .text_size(px(type_scale::HEADING_1))
                                .line_height(px(28.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .child(
                                    div()
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(t.text_muted)
                                        .child(format!("{ns}.")),
                                )
                                .child(table.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(type_scale::CODE))
                                .text_color(t.text_secondary)
                                .child(facts.join(" \u{00b7} ")),
                        ),
                )
                .child(
                    page_button(
                        t,
                        ButtonTone::Secondary,
                        Some(IconName::Table),
                        "Open data",
                        sizes::ELEMENT_MD,
                        false,
                    )
                    .id("struct-open-data")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let mut needs_load = false;
                        if let Some(tab) = this.vm.tabs.iter_mut().find(|x| x.id == tid) {
                            tab.kind = TabKind::Data;
                            needs_load = tab.browse_page.is_none();
                        }
                        if needs_load {
                            this.reload_table_tab(tid, cx);
                        }
                        cx.notify();
                    })),
                )
                .child(
                    page_button(
                        t,
                        ButtonTone::Secondary,
                        Some(IconName::Copy),
                        "Copy DDL",
                        sizes::ELEMENT_MD,
                        false,
                    )
                    .id("struct-copy-ddl")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                            ddl_copy.clone(),
                        ));
                        this.vm.banner_info = Some("DDL copied to the clipboard.".to_string());
                        cx.notify();
                    })),
                ),
        );

        // Columns
        let header_cell = |i: usize, label: &'static str| {
            col_cell(i)
                .text_size(px(type_scale::SMALL))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_secondary)
                .child(label)
        };
        let mut cols = section_card(t, "Columns", Some(meta.columns.len()), None).child(
            div()
                .flex()
                .items_center()
                .h(px(32.0))
                .bg(t.sunken)
                .border_b_1()
                .border_color(t.border)
                .child(header_cell(0, "Name"))
                .child(header_cell(1, "Type"))
                .child(header_cell(2, "Nullable"))
                .child(header_cell(3, "Default"))
                .child(header_cell(4, "Keys")),
        );
        if meta.columns.is_empty() {
            cols = cols.child(
                div()
                    .px(px(14.0))
                    .py(px(10.0))
                    .text_size(px(type_scale::CODE))
                    .text_color(t.text_secondary)
                    .child("No columns reported for this object."),
            );
        }
        for col in &meta.columns {
            let outbound = meta
                .foreign_keys
                .iter()
                .find(|fk| fk.columns.len() == 1 && fk.columns[0] == col.name);
            let mut keys = div().flex().flex_wrap().items_center().gap(px(4.0));
            if col.is_primary_key {
                keys = keys.child(tint_pill(
                    "\u{25c6} PK",
                    t.accent_secondary_bg,
                    t.accent_secondary,
                    type_scale::CAPTION,
                    18.0,
                    7.0,
                ));
            }
            if col.is_unique && !col.is_primary_key {
                keys = keys.child(tint_pill(
                    "\u{25c7} UNIQUE",
                    t.info_bg,
                    t.info,
                    type_scale::CAPTION,
                    18.0,
                    7.0,
                ));
            }
            if let Some(fk) = outbound {
                keys = keys.child(
                    tint_pill(
                        "\u{2192} FK\u{00a0}",
                        t.surface_raised,
                        t.text_secondary,
                        type_scale::CAPTION,
                        18.0,
                        7.0,
                    )
                    .child(
                        div()
                            .font_family(type_scale::MONO_FAMILY)
                            .font_weight(FontWeight::NORMAL)
                            .child(format!(
                                "{}.{}",
                                fk.referenced_table,
                                fk.referenced_columns.join(", ")
                            )),
                    ),
                );
            }
            let (def, def_fg) = match col.default_expr.as_deref() {
                Some(d) => (d.to_string(), t.text_secondary),
                None => ("\u{2013}".to_string(), t.text_muted),
            };
            cols = cols.child(
                div()
                    .flex()
                    .items_center()
                    .min_h(px(34.0))
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .child(col_cell(0).child(mono(t, col.name.clone()).font_weight(
                        if col.is_primary_key {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        },
                    )))
                    .child(
                        col_cell(1)
                            .child(mono(t, col.data_type.clone()).text_color(t.syntax_keyword)),
                    )
                    .child(
                        col_cell(2)
                            .text_size(px(type_scale::CODE))
                            .text_color(if col.nullable {
                                t.text_muted
                            } else {
                                t.text_primary
                            })
                            .child(if col.nullable { "Yes" } else { "No" }),
                    )
                    .child(
                        col_cell(3)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::SMALL))
                            .text_color(def_fg)
                            .child(def),
                    )
                    .child(col_cell(4).py(px(4.0)).child(keys)),
            );
        }
        content = content.child(cols);

        // Indexes and foreign keys, side by side.
        let mut idx = section_card(t, "Indexes", Some(meta.indexes.len()), None);
        if meta.indexes.is_empty() {
            let ask_ns = ns.clone();
            let ask_table = table.clone();
            idx = idx.child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(6.0))
                    .px(px(14.0))
                    .py(px(16.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(px(type_scale::LABEL))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_primary)
                            .child(lucide(IconName::TriangleAlert, 14.0, t.warning))
                            .child("No indexes on this table."),
                    )
                    .child(
                        div()
                            .text_size(px(type_scale::CODE))
                            .text_color(t.text_secondary)
                            .child(if meta.stable_key_columns().is_none() {
                                "Lookups on any column scan the whole table. Without a primary key or non-null unique key, rows cannot be edited in the grid either."
                            } else {
                                "Lookups on any column scan the whole table."
                            }),
                    )
                    .child(
                        page_button(
                            t,
                            ButtonTone::Secondary,
                            Some(IconName::Sparkle),
                            format!("Suggest indexes with {agent}"),
                            sizes::ELEMENT_SM,
                            false,
                        )
                        .mt(px(4.0))
                        .id("struct-suggest-indexes")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.vm.selected_profile_id = Some(pid);
                            this.start_new_thread(window, cx);
                            this.submit_question(
                                Some(format!(
                                    "Suggest missing indexes for {ask_ns}.{ask_table}"
                                )),
                                window,
                                cx,
                            );
                        })),
                    ),
            );
        } else {
            let mut list = div().flex().flex_col().py(px(4.0));
            for ix in &meta.indexes {
                let def = index_summary(ix);
                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .px(px(14.0))
                        .py(px(8.0))
                        .child(
                            mono(t, ix.name.clone())
                                .font_weight(FontWeight::MEDIUM)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis(),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(type_scale::SMALL))
                                .text_color(t.text_secondary)
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .font_family(type_scale::MONO_FAMILY)
                                        .child(def),
                                )
                                .when(ix.is_unique || ix.is_primary, |el| {
                                    el.child(tint_pill(
                                        "\u{25c7} unique",
                                        t.info_bg,
                                        t.info,
                                        10.5,
                                        16.0,
                                        6.0,
                                    ))
                                }),
                        ),
                );
            }
            idx = idx.child(list);
        }

        let mut fks = section_card(t, "Foreign keys", Some(meta.foreign_keys.len()), None).child(
            div()
                .px(px(14.0))
                .pt(px(8.0))
                .pb(px(2.0))
                .text_size(px(type_scale::SMALL))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_muted)
                .child("References"),
        );
        if meta.foreign_keys.is_empty() {
            fks = fks.child(
                div()
                    .px(px(14.0))
                    .pt(px(4.0))
                    .pb(px(10.0))
                    .text_size(px(type_scale::CODE))
                    .text_color(t.text_secondary)
                    .child("None. This table does not reference other tables."),
            );
        } else {
            let mut list = div().flex().flex_col().pb(px(8.0));
            for fk in &meta.foreign_keys {
                let mut rules = Vec::new();
                if let Some(ref d) = fk.on_delete {
                    rules.push(format!("on delete {}", d.to_ascii_lowercase()));
                }
                if let Some(ref u) = fk.on_update {
                    rules.push(format!("on update {}", u.to_ascii_lowercase()));
                }
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(14.0))
                        .py(px(5.0))
                        .child(mono(t, format!("{table}.{}", fk.columns.join(", "))))
                        .child(lucide(IconName::ArrowRight, 12.0, t.text_muted))
                        .child(
                            mono(
                                t,
                                format!(
                                    "{}.{}",
                                    fk.referenced_table,
                                    fk.referenced_columns.join(", ")
                                ),
                            )
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis(),
                        )
                        .when(!rules.is_empty(), |el| {
                            el.child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(t.text_muted)
                                    .whitespace_nowrap()
                                    .child(rules.join(" \u{00b7} ")),
                            )
                        }),
                );
            }
            fks = fks.child(list);
        }
        content = content.child(
            div()
                .flex_shrink_0()
                .flex()
                .items_start()
                .gap(px(14.0))
                .child(idx.flex_1().min_w_0())
                .child(fks.flex_1().min_w_0()),
        );

        // DDL preview with line numbers.
        let note = if meta.ddl.is_some() {
            "From the server\u{2019}s own definition".to_string()
        } else {
            format!("Synthesised from catalogue metadata for {ns}.{table}")
        };
        let ddl_open = ddl.clone();
        let hover = t.surface_hover;
        let open_sql = div()
            .id("struct-open-sql")
            .flex()
            .flex_shrink_0()
            .items_center()
            .h(px(28.0))
            .px(px(10.0))
            .rounded(px(radii::ELEMENT))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .text_size(px(type_scale::CODE))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.text_primary)
            .child("Open in SQL tab")
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_new_sql_tab(pid, window, cx);
                if let Some(tab) = this.active_tab_mut() {
                    tab.sql_text = ddl_open.clone();
                }
                let text = ddl_open.clone();
                this.sql_input
                    .update(cx, |inp, cx| inp.set_value(text, window, cx));
                cx.notify();
            }))
            .into_any_element();
        let mut code = div()
            .flex()
            .flex_col()
            .py(px(10.0))
            .bg(t.sunken)
            .font_family(type_scale::MONO_FAMILY)
            .text_size(px(type_scale::CODE))
            .line_height(px(20.0));
        for (n, line) in ddl.lines().enumerate() {
            code = code.child(
                div()
                    .flex()
                    .h(px(20.0))
                    .child(
                        div()
                            .flex_shrink_0()
                            .w(px(40.0))
                            .pr(px(12.0))
                            .flex()
                            .justify_end()
                            .text_size(px(11.5))
                            .text_color(t.text_muted)
                            .child((n + 1).to_string()),
                    )
                    .child(
                        div().flex().whitespace_nowrap().children(
                            sql_runs(t, line)
                                .into_iter()
                                .map(|(s, c)| div().text_color(c).child(s)),
                        ),
                    ),
            );
        }
        content = content.child(
            section_card(
                t,
                "DDL preview",
                None,
                Some(
                    div()
                        .flex()
                        .flex_1()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(type_scale::SMALL))
                                .text_color(t.text_muted)
                                .child(note),
                        )
                        .child(open_sql)
                        .into_any_element(),
                ),
            )
            .child(code),
        );

        content
    }
}

#[cfg(test)]
mod tests {
    use super::{contains_ddl, ddl_run_note, first_keyword, table_questions};
    use ds_domain::EngineKind;

    #[test]
    fn detects_ddl_after_comments_and_in_any_statement() {
        assert_eq!(first_keyword("  -- note\n/* x */ alter table t"), "ALTER");
        assert!(contains_ddl(
            EngineKind::Mysql,
            "SELECT 1; CREATE INDEX i ON t (a);"
        ));
        assert!(!contains_ddl(EngineKind::Mysql, "SELECT 'CREATE TABLE x'"));
        assert!(!contains_ddl(
            EngineKind::Mysql,
            "UPDATE t SET a = 1 WHERE id = 2"
        ));
    }

    #[test]
    fn only_mysql_and_mariadb_get_the_implicit_commit_note() {
        let note = ddl_run_note(EngineKind::Mysql, "ALTER TABLE t ADD c int").unwrap();
        assert_eq!(
            note,
            "MySQL commits DDL immediately. ALTER and CREATE cannot be rolled back with the rest of a transaction."
        );
        assert!(ddl_run_note(EngineKind::MariaDb, "DROP TABLE t").is_some());
        assert!(ddl_run_note(EngineKind::Postgres, "ALTER TABLE t ADD c int").is_none());
        assert!(ddl_run_note(EngineKind::Mysql, "SELECT 1").is_none());
    }

    #[test]
    fn table_questions_name_the_qualified_table() {
        let q = table_questions("shop", "customers");
        assert_eq!(q[0], "Who references shop.customers?");
        assert!(q[2].contains("missing indexes"));
    }
}

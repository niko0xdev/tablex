//! Structure canvas: columns, indexes, foreign keys, and a synthesised DDL preview.

use super::data::action_button;
use super::*;
use ds_design_system::{ButtonTone, type_scale};
use gpui_kit::Div;

/// Card with a title, an optional count caption, and quiet rows below.
fn titled_card(t: &AstryxTokens, title: &str, count: Option<usize>) -> Div {
    card_surface(t).gap(px(4.0)).child(
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .pb(px(6.0))
            .child(
                div()
                    .text_size(px(type_scale::LABEL + 0.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child(title.to_string()),
            )
            .children(count.map(|n| {
                div()
                    .text_size(px(type_scale::CAPTION))
                    .text_color(t.text_secondary)
                    .child(n.to_string())
            })),
    )
}

/// One row inside a structure card, separated from the previous one by a hairline.
fn card_row(t: &AstryxTokens, first: bool) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .py(px(8.0))
        .when(!first, |el| el.border_t_1().border_color(t.border_subtle))
}

fn empty_note(t: &AstryxTokens, text: &'static str) -> Div {
    div()
        .py(px(6.0))
        .text_size(px(type_scale::SMALL))
        .text_color(t.text_secondary)
        .child(text)
}

fn mono(t: &AstryxTokens, text: impl Into<String>, primary: bool) -> Div {
    div()
        .font_family(type_scale::MONO_FAMILY)
        .text_size(px(type_scale::CODE))
        .text_color(if primary {
            t.text_primary
        } else {
            t.text_secondary
        })
        .child(text.into())
}

impl StudioShell {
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
        let env = profile.map(|p| p.environment);
        let ns = tab.namespace.clone().unwrap_or_else(|| "main".to_string());
        let table = tab.table.clone().unwrap_or_default();

        let ask_ns = ns.clone();
        let ask_table = table.clone();
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .min_w_0()
                    .child(lucide(IconName::Layers, 16.0, t.text_secondary))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(type_scale::HEADING_3))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_primary)
                            .child(format!("{ns}.{table}")),
                    )
                    .children(env.map(|e| env_badge(t, e)))
                    .child(self.render_canvas_mode_switch(t, tid, TabKind::Structure, cx)),
            )
            .child(
                action_button(
                    t,
                    ButtonTone::Secondary,
                    Some(IconName::Sparkles),
                    "Explain with agent",
                    None,
                    false,
                )
                .id("struct-explain-agent")
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.vm.selected_profile_id = Some(pid);
                    this.start_new_thread(window, cx);
                    this.submit_question(
                        Some(format!(
                            "Explain the {ask_ns}.{ask_table} table: its columns, keys, and how other tables relate to it"
                        )),
                        window,
                        cx,
                    );
                })),
            );

        let mut content = div()
            .id(SharedString::from(format!("struct-scroll-{tid}")))
            .flex()
            .flex_col()
            .size_full()
            .p(px(20.0))
            .gap(px(16.0))
            .bg(t.surface)
            .overflow_y_scroll()
            .child(header);

        let Some(ref meta) = tab.table_meta else {
            return content.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.0))
                    .py(px(48.0))
                    .child(lucide(IconName::LoaderCircle, 20.0, t.text_secondary))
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

        if let Some(ref warn) = meta.ddl_warning {
            content = content.child(state_banner(
                t,
                SemanticTone::Warning,
                format!("{} note", engine.display_name()),
                warn.clone(),
                None,
            ));
        }

        // Columns
        let mut cols_card = titled_card(t, "Columns", Some(meta.columns.len()));
        if meta.columns.is_empty() {
            cols_card = cols_card.child(empty_note(t, "No columns reported for this object."));
        }
        for (i, col) in meta.columns.iter().enumerate() {
            let mut pills = div().flex().flex_wrap().items_center().gap(px(4.0));
            if col.is_primary_key {
                pills = pills.child(status_pill(t, "PK", SemanticTone::Accent));
            }
            if col.is_unique && !col.is_primary_key {
                pills = pills.child(status_pill(t, "UNIQUE", SemanticTone::Violet));
            }
            pills = pills.child(status_pill(
                t,
                if col.nullable { "NULL" } else { "NOT NULL" },
                SemanticTone::Neutral,
            ));
            if let Some(ref d) = col.default_expr {
                pills = pills.child(status_pill(
                    t,
                    format!("default {d}"),
                    SemanticTone::Neutral,
                ));
            }
            cols_card = cols_card.child(
                card_row(t, i == 0)
                    .items_start()
                    .child(
                        div()
                            .w(px(200.0))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(mono(t, col.name.clone(), true).font_weight(FontWeight::MEDIUM))
                            .children(col.comment.clone().filter(|c| !c.is_empty()).map(|c| {
                                div()
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(t.text_secondary)
                                    .child(c)
                            })),
                    )
                    .child(div().w(px(180.0)).flex_shrink_0().child(mono(
                        t,
                        col.data_type.clone(),
                        false,
                    )))
                    .child(div().flex_1().min_w_0().child(pills)),
            );
        }
        content = content.child(cols_card);

        // Indexes
        let mut idx_card = titled_card(t, "Indexes", Some(meta.indexes.len()));
        if meta.indexes.is_empty() {
            idx_card = idx_card.child(empty_note(t, "No indexes on this table."));
        }
        for (i, idx) in meta.indexes.iter().enumerate() {
            let mut row = card_row(t, i == 0)
                .child(
                    div()
                        .w(px(200.0))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .child(mono(t, idx.name.clone(), true)),
                )
                .child(div().flex_1().min_w_0().child(mono(
                    t,
                    format!("({})", idx.columns.join(", ")),
                    false,
                )));
            if idx.is_primary {
                row = row.child(status_pill(t, "PRIMARY", SemanticTone::Accent));
            } else if idx.is_unique {
                row = row.child(status_pill(t, "UNIQUE", SemanticTone::Violet));
            }
            idx_card = idx_card.child(row);
        }
        content = content.child(idx_card);

        // Foreign keys
        let mut fk_card = titled_card(t, "Foreign keys", Some(meta.foreign_keys.len()));
        if meta.foreign_keys.is_empty() {
            fk_card = fk_card.child(empty_note(t, "No foreign keys on this table."));
        }
        for (i, fk) in meta.foreign_keys.iter().enumerate() {
            let target = match fk.referenced_namespace.as_deref() {
                Some(rns) => format!("{rns}.{}", fk.referenced_table),
                None => fk.referenced_table.clone(),
            };
            let mut rules = Vec::new();
            if let Some(ref d) = fk.on_delete {
                rules.push(format!("on delete {}", d.to_ascii_lowercase()));
            }
            if let Some(ref u) = fk.on_update {
                rules.push(format!("on update {}", u.to_ascii_lowercase()));
            }
            fk_card = fk_card.child(
                card_row(t, i == 0)
                    .items_start()
                    .child(
                        div()
                            .w(px(200.0))
                            .flex_shrink_0()
                            .overflow_hidden()
                            .child(mono(t, fk.name.clone(), true)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(mono(
                                t,
                                format!(
                                    "({}) \u{2192} {target} ({})",
                                    fk.columns.join(", "),
                                    fk.referenced_columns.join(", ")
                                ),
                                false,
                            ))
                            .when(!rules.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_size(px(type_scale::CAPTION))
                                        .text_color(t.text_secondary)
                                        .child(rules.join(" \u{00b7} ")),
                                )
                            }),
                    ),
            );
        }
        content = content.child(fk_card);

        // DDL preview
        content = content.child(
            card_surface(t)
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(type_scale::LABEL + 0.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .child("DDL preview"),
                        )
                        .child(
                            div()
                                .text_size(px(type_scale::CAPTION))
                                .text_color(t.text_secondary)
                                .child(format!(
                                    "Synthesised from catalogue metadata for {}",
                                    engine.display_name()
                                )),
                        ),
                )
                .child(super::ask::sql_block(
                    t,
                    &synthesize_table_ddl(engine, meta),
                )),
        );

        content
    }
}

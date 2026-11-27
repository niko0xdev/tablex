//! schema view and behaviour for the Database Studio shell.

use super::*;

impl StudioShell {
    // -------------------------------------------------------------------------
    // Structure & Constraints (UI11 + UI12)
    // -------------------------------------------------------------------------
    pub(super) fn render_structure_tab(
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
}

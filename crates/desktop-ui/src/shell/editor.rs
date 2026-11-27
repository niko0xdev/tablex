//! editor view and behaviour for the Database Studio shell.

use super::*;

impl StudioShell {
    // -------------------------------------------------------------------------
    // SQL Editor & Streaming Results (UI10)
    // -------------------------------------------------------------------------
    pub(super) fn render_sql_tab(
        &self,
        tokens: &AstryxTokens,
        tab: &OpenWorkspaceTab,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut container = div()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .bg(tokens.canvas)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(40.0))
                    .px(px(12.0))
                    .bg(tokens.surface)
                    .border_b_1()
                    .border_color(tokens.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                Button::new("sql-run-stmt")
                                    .small()
                                    .primary()
                                    .label("Run (⌘↩)")
                                    .disabled(tab.running_query)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.execute_active_sql(false, false, cx);
                                    })),
                            )
                            .child(
                                Button::new("sql-run-all")
                                    .small()
                                    .outline()
                                    .label("Run All (⌘⇧↩)")
                                    .disabled(tab.running_query)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.execute_active_sql(true, false, cx);
                                    })),
                            )
                            .child(
                                Button::new("sql-cancel")
                                    .small()
                                    .ghost()
                                    .label("Cancel")
                                    .disabled(!tab.running_query)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.cancel_active_sql(cx);
                                    })),
                            )
                            .child(
                                Button::new("sql-save-draft")
                                    .small()
                                    .ghost()
                                    .label("Save Draft (⌘S)")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let persist = this.vm.settings.persist_sql_drafts;
                                        let draft_tab = this.active_tab_mut().map(|t| {
                                            t.dirty = false;
                                            WorkspaceTab {
                                                id: t.id,
                                                profile_id: t.profile_id,
                                                title: t.title.clone(),
                                                kind: t.kind,
                                                namespace: t.namespace.clone(),
                                                object_name: t.table.clone(),
                                                sql_draft: t.sql_text.clone(),
                                                dirty: false,
                                            }
                                        });
                                        if let Some(wt) = draft_tab {
                                            if persist {
                                                let _ = this.services.repo.save_draft(&wt);
                                            }
                                            this.vm.banner_info = Some(
                                                "Draft saved locally (database not modified)."
                                                    .to_string(),
                                            );
                                            cx.notify();
                                        }
                                    })),
                            ),
                    )
                    .child(status_pill(
                        tokens,
                        if tab.running_query {
                            "RUNNING"
                        } else {
                            "READY"
                        },
                        if tab.running_query {
                            SemanticTone::Accent
                        } else {
                            SemanticTone::Neutral
                        },
                    )),
            );

        if let Some(ref reason) = self.vm.pending_destructive_confirm {
            container = container.child(
                div()
                    .p(px(10.0))
                    .bg(tokens.surface)
                    .border_b_1()
                    .border_color(tokens.danger)
                    .child(state_banner(
                        tokens,
                        SemanticTone::Danger,
                        "Confirm Potentially Destructive SQL",
                        reason.clone(),
                        Some(
                            "Click 'Confirm & Execute' only if you intend to modify/drop data."
                                .to_string(),
                        ),
                    ))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.0))
                            .pt(px(8.0))
                            .child(
                                Button::new("confirm-destructive-run")
                                    .small()
                                    .primary()
                                    .label("Confirm & Execute")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.execute_active_sql(false, true, cx);
                                    })),
                            )
                            .child(
                                Button::new("cancel-destructive-run")
                                    .small()
                                    .outline()
                                    .label("Cancel")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.vm.pending_destructive_confirm = None;
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        }

        // Full-bleed Tree-sitter SQL Editor
        container = container.child(
            div()
                .h(px(240.0))
                .p(px(10.0))
                .border_b_1()
                .border_color(tokens.border)
                .child(Editor::new(&self.sql_input).h_full()),
        );

        // Results pane
        let mut results_box = div()
            .id("sql-results-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .overflow_scroll();

        if let Some(ref res) = tab.query_result {
            results_box = results_box.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(tokens.surface)
                    .border_b_1()
                    .border_color(tokens.border)
                    .child(status_pill(
                        tokens,
                        format!("{:?}", res.status),
                        if res.error.is_some() {
                            SemanticTone::Danger
                        } else {
                            SemanticTone::Success
                        },
                    ))
                    .child(
                        div()
                            .font_family("SF Mono")
                            .text_size(px(11.0))
                            .text_color(tokens.text_secondary)
                            .child(format!(
                                "{} ms · {} rows · affected: {:?}",
                                res.metrics.elapsed_ms,
                                res.metrics.rows_received,
                                res.metrics.affected_rows
                            )),
                    ),
            );

            if let Some(ref err) = res.error {
                results_box = results_box.child(div().p(px(12.0)).child(state_banner(
                    tokens,
                    SemanticTone::Danger,
                    format!("Query Error ({:?})", err.category),
                    err.message.clone(),
                    err.remediation.clone(),
                )));
            }

            if let Some(first_set) = res.result_sets.first()
                && !first_set.columns.is_empty()
            {
                let mut hdr = div()
                    .flex()
                    .h(px(28.0))
                    .items_center()
                    .bg(tokens.surface_raised)
                    .border_b_1()
                    .border_color(tokens.border);
                for c in &first_set.columns {
                    hdr = hdr.child(
                        div()
                            .w(px(160.0))
                            .flex_shrink_0()
                            .px(px(10.0))
                            .border_r_1()
                            .border_color(tokens.border_subtle)
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.text_primary)
                            .child(c.name.clone()),
                    );
                }
                results_box = results_box.child(hdr);

                for (r_idx, row) in first_set.rows.iter().take(100).enumerate() {
                    let mut r_el = div()
                        .flex()
                        .h(px(26.0))
                        .items_center()
                        .bg(if r_idx % 2 == 0 {
                            tokens.canvas
                        } else {
                            tokens.surface
                        })
                        .border_b_1()
                        .border_color(tokens.border_subtle);
                    for cell in &row.cells {
                        r_el = r_el.child(
                            div()
                                .w(px(160.0))
                                .flex_shrink_0()
                                .px(px(10.0))
                                .border_r_1()
                                .border_color(tokens.border_subtle)
                                .font_family("SF Mono")
                                .text_size(px(11.5))
                                .text_color(if cell.is_null() {
                                    tokens.text_muted
                                } else {
                                    tokens.text_primary
                                })
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(cell.display_truncated(30)),
                        );
                    }
                    results_box = results_box.child(r_el);
                }
            }
        } else {
            results_box = results_box.child(
                div()
                    .p(px(24.0))
                    .text_size(px(12.0))
                    .text_color(tokens.text_muted)
                    .child("Press ⌘↩ to execute the statement under cursor and stream typed results here."),
            );
        }

        container.child(results_box)
    }
}

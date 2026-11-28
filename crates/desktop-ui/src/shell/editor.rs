//! SQL canvas: toolbar, the Tree-sitter editor in a soft frame, the destructive-statement
//! confirmation, and the results split with metrics, errors, and "Fix with agent".

use super::data::{
    GRID_RENDER_CAP, action_button, grid_cell, grid_gutter, grid_header_cell, grid_header_row,
    grid_value, grid_width, is_numeric,
};
use super::*;
use crate::state::EditorFixState;
use ds_agent::DiffKind;
use ds_design_system::{ButtonTone, monogram, type_scale};
use ds_domain::QueryStatus;

impl StudioShell {
    pub(super) fn render_sql_tab(
        &self,
        tokens: &AstryxTokens,
        tab: &OpenWorkspaceTab,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens;
        let profile = self.vm.profiles.iter().find(|p| p.id == tab.profile_id);
        let env = profile.map(|p| p.environment);
        let read_only = profile.is_some_and(|p| p.readonly);
        let profile_name = profile
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "this connection".to_string());
        let running = tab.running_query;
        // The cancel request is tracked through the shell's info banner (see `cancel_active_sql`).
        let cancelling = running
            && self
                .vm
                .banner_info
                .as_deref()
                .is_some_and(|b| b.starts_with("Cancell"));
        let confirm_reason = self.vm.pending_destructive_confirm.clone();

        let (status_label, status_tone) = if cancelling {
            ("Cancelling\u{2026}".to_string(), SemanticTone::Warning)
        } else if running {
            ("Running\u{2026}".to_string(), SemanticTone::Accent)
        } else if confirm_reason.is_some() {
            ("Needs confirmation".to_string(), SemanticTone::Warning)
        } else if let Some(ref res) = tab.query_result {
            result_status(res)
        } else {
            ("Ready".to_string(), SemanticTone::Neutral)
        };

        // Toolbar (40 pt)
        let toolbar = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .h(px(40.0))
            .px(px(12.0))
            .border_b_1()
            .border_color(t.border_subtle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        action_button(
                            t,
                            ButtonTone::Primary,
                            Some(IconName::Play),
                            "Run",
                            Some("\u{2318}\u{21a9}"),
                            running,
                        )
                        .id("sql-run-stmt")
                        .when(!running, |el| {
                            el.on_click(cx.listener(|this, _, _, cx| {
                                this.execute_active_sql(false, false, cx);
                            }))
                        }),
                    )
                    .child(
                        action_button(
                            t,
                            ButtonTone::Secondary,
                            None,
                            "Run all",
                            Some("\u{21e7}\u{2318}\u{21a9}"),
                            running,
                        )
                        .id("sql-run-all")
                        .when(!running, |el| {
                            el.on_click(cx.listener(|this, _, _, cx| {
                                this.execute_active_sql(true, false, cx);
                            }))
                        }),
                    )
                    .when(running, |el| {
                        el.child(
                            action_button(
                                t,
                                ButtonTone::Ghost,
                                Some(IconName::CircleStop),
                                if cancelling {
                                    "Cancelling\u{2026}"
                                } else {
                                    "Cancel"
                                },
                                None,
                                cancelling,
                            )
                            .id("sql-cancel")
                            .when(!cancelling, |el| {
                                el.on_click(cx.listener(|this, _, _, cx| {
                                    this.cancel_active_sql(cx);
                                }))
                            }),
                        )
                    })
                    .child(
                        action_button(
                            t,
                            ButtonTone::Ghost,
                            Some(IconName::Save),
                            "Save draft",
                            Some("\u{2318}S"),
                            false,
                        )
                        .id("sql-save-draft")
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
                                    "Draft saved locally (database not modified).".to_string(),
                                );
                                cx.notify();
                            }
                        })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(6.0))
                    .when(read_only, |el| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .h(px(20.0))
                                .px(px(8.0))
                                .rounded_full()
                                .bg(t.surface_raised)
                                .text_size(px(type_scale::CAPTION))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.text_secondary)
                                .child(lucide(IconName::Lock, 11.0, t.text_secondary))
                                .child("Read-only"),
                        )
                    })
                    .children(env.map(|e| env_badge(t, e)))
                    .child(status_pill(t, status_label, status_tone)),
            );

        let mut container = div()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .bg(t.surface)
            .child(toolbar);

        // Destructive confirmation card (nothing has run yet).
        if let Some(reason) = confirm_reason {
            container = container.child(
                div().flex_shrink_0().px(px(12.0)).pt(px(12.0)).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .p(px(14.0))
                        .rounded(px(radii::CONTAINER))
                        .bg(t.danger_bg)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(lucide(IconName::TriangleAlert, 15.0, t.danger))
                                .child(
                                    div()
                                        .text_size(px(type_scale::LABEL))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.danger)
                                        .child("Confirm before running"),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(type_scale::SMALL))
                                .text_color(t.danger)
                                .child(reason),
                        )
                        .child(
                            div()
                                .text_size(px(type_scale::SMALL))
                                .line_height(px(18.0))
                                .text_color(t.danger)
                                .child(format!(
                                    "Nothing has run yet. This statement can change or remove data on {profile_name}. Confirm only if that is what you intend."
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(8.0))
                                .pt(px(2.0))
                                .child(
                                    action_button(
                                        t,
                                        ButtonTone::Primary,
                                        None,
                                        "Confirm and run",
                                        None,
                                        false,
                                    )
                                    .id("confirm-destructive-run")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.execute_active_sql(false, true, cx);
                                    })),
                                )
                                .child(
                                    action_button(
                                        t,
                                        ButtonTone::Secondary,
                                        None,
                                        "Cancel",
                                        None,
                                        false,
                                    )
                                    .id("cancel-destructive-run")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.vm.pending_destructive_confirm = None;
                                        cx.notify();
                                    })),
                                ),
                        ),
                ),
            );
        }

        // Tree-sitter editor in a soft rounded frame.
        container = container.child(
            div().flex_shrink_0().px(px(12.0)).pt(px(12.0)).child(
                div()
                    .h(px(240.0))
                    .rounded(px(radii::CONTAINER))
                    .overflow_hidden()
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.border)
                    .shadow(t.shadow_low())
                    .child(Editor::new(&self.sql_input).bordered(false).h_full()),
            ),
        );

        // Results split
        let mut results = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .m(px(12.0))
            .rounded(px(radii::CONTAINER))
            .overflow_hidden()
            .bg(t.surface)
            .border_1()
            .border_color(t.border);

        match tab.query_result {
            Some(ref res) => {
                results = results.child(metrics_bar(t, res));
                if let Some(ref err) = res.error {
                    let agent_label = self
                        .vm
                        .ask
                        .resolved_agent()
                        .map(|a| a.kind.label().to_string());
                    let fix_message = match err.error_code {
                        Some(ref code) => format!("SQLSTATE {code}: {}", err.message),
                        None => err.message.clone(),
                    };
                    let mut card = div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .p(px(14.0))
                        .rounded(px(radii::CONTAINER))
                        .bg(t.danger_bg)
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(lucide(IconName::CircleAlert, 15.0, t.danger))
                                .child(
                                    div()
                                        .text_size(px(type_scale::LABEL))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.danger)
                                        .child("Query failed"),
                                )
                                .child(status_pill(
                                    t,
                                    format!("{:?}", err.category),
                                    SemanticTone::Danger,
                                ))
                                .children(err.error_code.clone().map(|code| {
                                    div()
                                        .font_family(type_scale::MONO_FAMILY)
                                        .text_size(px(type_scale::CAPTION))
                                        .text_color(t.danger)
                                        .child(format!("SQLSTATE {code}"))
                                })),
                        )
                        .child(
                            div()
                                .font_family(type_scale::MONO_FAMILY)
                                .text_size(px(type_scale::CODE))
                                .line_height(px(18.0))
                                .text_color(t.danger)
                                .child(err.message.clone()),
                        )
                        .children(err.detail.clone().map(|d| {
                            div()
                                .text_size(px(type_scale::SMALL))
                                .text_color(t.danger)
                                .child(d)
                        }))
                        .children(err.remediation.clone().map(|r| {
                            div()
                                .text_size(px(type_scale::SMALL))
                                .text_color(t.danger)
                                .child(format!("What to do: {r}"))
                        }));
                    let fix_state = self.vm.ask.editor_fixes.get(&tab.id).cloned();
                    let asking = matches!(fix_state, Some(EditorFixState::Asking { .. }));
                    if let Some(label) = agent_label {
                        let fix_message = fix_message.clone();
                        card = card.child(
                            div().flex().pt(px(2.0)).child(
                                action_button(
                                    t,
                                    ButtonTone::Primary,
                                    Some(IconName::Sparkles),
                                    format!("Fix with {label}"),
                                    None,
                                    asking,
                                )
                                .id("sql-fix-with-agent")
                                .when(!asking, |el| {
                                    el.on_click(cx.listener(move |this, _, _, cx| {
                                        let sql = this.sql_input.read(cx).value().to_string();
                                        this.ask_agent_to_fix(sql, fix_message.clone(), cx);
                                    }))
                                }),
                            ),
                        );
                    }
                    let fix_card = fix_state.map(|state| {
                        self.render_fix_card(t, tab.id, state, fix_message.clone(), cx)
                    });
                    results = results.child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .p(px(12.0))
                            .child(card)
                            .children(fix_card),
                    );
                }

                match res.result_sets.first() {
                    Some(set) if !set.columns.is_empty() => {
                        let total_w = grid_width(set.columns.len());
                        let mut hdr = grid_header_row(t);
                        for col in &set.columns {
                            hdr = hdr.child(grid_header_cell(t, &col.name, &col.type_name, None));
                        }
                        let mut body = div()
                            .id("sql-results-y")
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll();
                        if set.rows.is_empty() {
                            body = body.child(
                                div()
                                    .px(px(14.0))
                                    .py(px(20.0))
                                    .text_size(px(type_scale::SMALL))
                                    .text_color(t.text_secondary)
                                    .child("The query returned 0 rows."),
                            );
                        }
                        let row_h = self.vm.settings.density.row_height_pt();
                        let hover = t.surface_hover;
                        for (r_idx, row) in set.rows.iter().take(GRID_RENDER_CAP).enumerate() {
                            let mut r_el = div()
                                .flex()
                                .flex_shrink_0()
                                .items_center()
                                .h(px(row_h))
                                .border_b_1()
                                .border_color(t.border_subtle)
                                .hover(move |s| s.bg(hover))
                                .child(grid_gutter(t, (r_idx + 1).to_string()));
                            for cell in &row.cells {
                                r_el = r_el.child(
                                    grid_cell(t, is_numeric(cell)).child(grid_value(t, cell)),
                                );
                            }
                            body = body.child(r_el);
                        }
                        results = results.child(
                            div()
                                .id("sql-results-x")
                                .flex_1()
                                .min_h_0()
                                .overflow_x_scroll()
                                .child(
                                    div()
                                        .w(px(total_w))
                                        .h_full()
                                        .flex()
                                        .flex_col()
                                        .child(hdr)
                                        .child(body),
                                ),
                        );
                        let mut notes = Vec::new();
                        if set.rows.len() > GRID_RENDER_CAP {
                            notes.push(format!(
                                "Showing the first {GRID_RENDER_CAP} of {} rows received.",
                                set.rows.len()
                            ));
                        }
                        if res.result_sets.len() > 1 {
                            notes.push(format!(
                                "{} result sets returned; showing the first.",
                                res.result_sets.len()
                            ));
                        }
                        if !notes.is_empty() {
                            results = results.child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(14.0))
                                    .py(px(8.0))
                                    .border_t_1()
                                    .border_color(t.border_subtle)
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(t.text_secondary)
                                    .child(notes.join(" ")),
                            );
                        }
                    }
                    _ if res.error.is_none() => {
                        let affected = res
                            .metrics
                            .affected_rows
                            .map(|n| format!("{n} row{} affected.", if n == 1 { "" } else { "s" }))
                            .unwrap_or_else(|| {
                                "Statement completed with no result set.".to_string()
                            });
                        results = results.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .px(px(14.0))
                                .py(px(20.0))
                                .text_size(px(type_scale::SMALL))
                                .text_color(t.text_secondary)
                                .child(lucide(IconName::CircleCheck, 14.0, t.success))
                                .child(affected),
                        );
                    }
                    _ => {}
                }
            }
            None => {
                let hint = |key: &'static str, text: &'static str| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(keycap(t, key))
                        .child(
                            div()
                                .text_size(px(type_scale::SMALL))
                                .text_color(t.text_secondary)
                                .child(text),
                        )
                };
                results = results.child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(10.0))
                        .p(px(24.0))
                        .child(lucide(
                            if running {
                                IconName::LoaderCircle
                            } else {
                                IconName::SquareTerminal
                            },
                            20.0,
                            t.text_secondary,
                        ))
                        .child(
                            div()
                                .text_size(px(type_scale::LABEL))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text_primary)
                                .child(if running {
                                    "Running\u{2026}"
                                } else {
                                    "Results appear here"
                                }),
                        )
                        .when(!running, |el| {
                            el.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(hint(
                                        "\u{2318}\u{21a9}",
                                        "Run the statement under the cursor",
                                    ))
                                    .child(hint("\u{21e7}\u{2318}\u{21a9}", "Run every statement"))
                                    .child(hint(
                                        "\u{2318}S",
                                        "Save the draft locally; nothing is committed",
                                    )),
                            )
                        }),
                );
            }
        }

        container.child(results)
    }
}

impl StudioShell {
    /// The inline "Fix with agent" card under the error banner.
    fn render_fix_card(
        &self,
        t: &AstryxTokens,
        tab_id: Uuid,
        state: EditorFixState,
        fix_message: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let agent = match &state {
            EditorFixState::Asking { agent, .. }
            | EditorFixState::Ready { agent, .. }
            | EditorFixState::Failed { agent, .. } => *agent,
        };
        let header = |title: String, trailing: Option<String>| {
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(monogram(t, agent.monogram(), 24.0))
                .child(
                    div()
                        .text_size(px(type_scale::LABEL))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(title),
                )
                .child(
                    div()
                        .px(px(8.0))
                        .py(px(1.0))
                        .rounded_full()
                        .bg(t.surface_raised)
                        .text_size(px(type_scale::CAPTION))
                        .text_color(t.text_secondary)
                        .child("Schema only · no rows shared"),
                )
                .child(div().flex_1())
                .children(trailing.map(|x| {
                    div()
                        .text_size(px(type_scale::CAPTION))
                        .text_color(t.text_secondary)
                        .child(x)
                }))
        };
        let continue_link = {
            let fix_message = fix_message.clone();
            action_button(
                t,
                ButtonTone::Ghost,
                Some(IconName::MessageSquare),
                "Continue in a thread",
                None,
                false,
            )
            .id("sql-fix-thread")
            .on_click(cx.listener(move |this, _, window, cx| {
                let sql = this.sql_input.read(cx).value().to_string();
                this.continue_fix_in_thread(sql, fix_message.clone(), window, cx);
            }))
        };
        let dismiss = |label: &'static str| {
            action_button(t, ButtonTone::Ghost, None, label, None, false)
                .id("sql-fix-dismiss")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.dismiss_editor_fix(tab_id, cx);
                }))
        };
        let frame = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .rounded(px(radii::CONTAINER))
            .bg(t.surface)
            .border_1()
            .border_color(t.border)
            .shadow(t.shadow_low());

        match state {
            EditorFixState::Asking { .. } => frame
                .child(header(
                    format!("{} is looking for a fix", agent.label()),
                    None,
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .text_size(px(type_scale::SMALL))
                        .text_color(t.text_secondary)
                        .child(super::ask::spinner("sql-fix-spin", 14.0, t.text_secondary))
                        .child("Reading the error and the schema. Nothing runs."),
                )
                .child(div().flex().gap(px(6.0)).child(dismiss("Stop")))
                .into_any_element(),
            EditorFixState::Failed {
                message,
                remediation,
                ..
            } => frame
                .child(header(
                    format!("{} could not suggest a fix", agent.label()),
                    None,
                ))
                .child(
                    div()
                        .text_size(px(type_scale::SMALL))
                        .line_height(px(18.0))
                        .text_color(t.text_primary)
                        .child(message),
                )
                .children(remediation.map(|r| {
                    div()
                        .text_size(px(type_scale::SMALL))
                        .text_color(t.text_secondary)
                        .child(format!("What to do: {r}"))
                }))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .child(dismiss("Dismiss"))
                        .child(continue_link),
                )
                .into_any_element(),
            EditorFixState::Ready {
                original,
                fix,
                asked_at,
                ..
            } => {
                let changes = fix.changes(&original);
                let shown = changes.len().min(FIX_DIFF_MAX_LINES);
                let mut diff = div()
                    .flex()
                    .flex_col()
                    .rounded(px(radii::ELEMENT))
                    .border_1()
                    .border_color(t.border_subtle)
                    .overflow_hidden()
                    .font_family(type_scale::MONO_FAMILY)
                    .text_size(px(type_scale::CODE));
                for line in changes.iter().take(shown) {
                    let removed = line.kind == DiffKind::Removed;
                    let (bg, fg, sign, label) = if removed {
                        (t.danger_bg, t.danger, "\u{2212}", "Removed")
                    } else {
                        (t.success_bg, t.success, "+", "Added")
                    };
                    let number = line.old_line.or(line.new_line).unwrap_or(0);
                    diff = diff.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .px(px(10.0))
                            .py(px(3.0))
                            .bg(bg)
                            .child(
                                div()
                                    .w(px(28.0))
                                    .text_color(t.text_secondary)
                                    .child(number.to_string()),
                            )
                            .child(
                                div()
                                    .w(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(sign),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_color(t.text_primary)
                                    .child(if line.text.is_empty() {
                                        format!("({label} blank line)")
                                    } else {
                                        line.text.clone()
                                    }),
                            ),
                    );
                }
                let more = changes.len() - shown;
                let tab_for_apply = tab_id;
                frame
                    .child(header(
                        format!("{} suggests a fix", agent.label()),
                        Some(asked_at.format("%H:%M UTC").to_string()),
                    ))
                    .child(
                        div()
                            .text_size(px(type_scale::SMALL + 0.5))
                            .line_height(px(19.0))
                            .text_color(t.text_primary)
                            .child(fix.explanation.clone()),
                    )
                    .child(diff)
                    .when(more > 0, |el| {
                        el.child(
                            div()
                                .text_size(px(type_scale::CAPTION))
                                .text_color(t.text_secondary)
                                .child(format!(
                                    "{more} more changed line{} not shown. Apply to see the full text in the editor.",
                                    if more == 1 { "" } else { "s" }
                                )),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                action_button(
                                    t,
                                    ButtonTone::Primary,
                                    Some(IconName::Check),
                                    "Apply to editor",
                                    None,
                                    false,
                                )
                                .id("sql-fix-apply")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.apply_editor_fix(tab_for_apply, window, cx);
                                })),
                            )
                            .child(dismiss("Dismiss"))
                            .child(continue_link)
                            .child(div().flex_1())
                            .child(
                                div()
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(t.text_secondary)
                                    .child("Applying edits the editor only. Nothing runs until you press Run."),
                            ),
                    )
                    .into_any_element()
            }
        }
    }
}

/// Changed lines shown in the inline fix card before "N more" is used.
const FIX_DIFF_MAX_LINES: usize = 14;

/// Label and tone for a finished query.
fn result_status(res: &ds_engine::QueryExecutionResult) -> (String, SemanticTone) {
    if res.error.is_some() || res.status == QueryStatus::Failed {
        return ("\u{2715} Error".to_string(), SemanticTone::Danger);
    }
    match res.status {
        QueryStatus::Cancelled => ("Cancelled".to_string(), SemanticTone::Neutral),
        QueryStatus::PartialCapReached => {
            ("Preview cap reached".to_string(), SemanticTone::Warning)
        }
        _ if res.metrics.preview_capped => {
            ("Preview cap reached".to_string(), SemanticTone::Warning)
        }
        QueryStatus::Completed => ("\u{2713} Completed".to_string(), SemanticTone::Success),
        other => (format!("{other:?}"), SemanticTone::Neutral),
    }
}

/// Metrics bar above the results: status, rows, timing, affected rows, and cap notes.
fn metrics_bar(t: &AstryxTokens, res: &ds_engine::QueryExecutionResult) -> impl IntoElement {
    let (label, tone) = result_status(res);
    let mut parts = vec![
        format!(
            "{} row{}",
            res.metrics.rows_received,
            if res.metrics.rows_received == 1 {
                ""
            } else {
                "s"
            }
        ),
        format!("{} ms", res.metrics.elapsed_ms),
    ];
    if let Some(n) = res.metrics.affected_rows {
        parts.push(format!("{n} affected"));
    }
    if res.metrics.preview_capped {
        parts.push("preview cap reached".to_string());
    }
    if !res.metrics.warnings.is_empty() {
        parts.push(format!(
            "{} warning{}",
            res.metrics.warnings.len(),
            if res.metrics.warnings.len() == 1 {
                ""
            } else {
                "s"
            }
        ));
    }
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(10.0))
        .h(px(36.0))
        .px(px(14.0))
        .border_b_1()
        .border_color(t.border_subtle)
        .child(status_pill(t, label, tone))
        .child(
            div()
                .font_family(type_scale::MONO_FAMILY)
                .text_size(px(type_scale::CAPTION))
                .text_color(t.text_secondary)
                .child(parts.join(" \u{00b7} ")),
        )
}

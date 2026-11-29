//! SQL canvas: toolbar, the Tree-sitter editor in a soft frame, the destructive-statement
//! confirmation, and the results split with metrics, errors, and "Fix with agent".

use super::data::{
    GRID_RENDER_CAP, action_button, grid_cell, grid_gutter, grid_header_cell, grid_header_row,
    grid_value, grid_width, is_numeric,
};
use super::*;
use crate::state::EditorFixState;
use ds_agent::DiffKind;
use ds_design_system::{ButtonTone, type_scale};
use ds_domain::QueryStatus;

impl StudioShell {
    pub(super) fn save_sql_draft(&mut self, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab().filter(|tab| tab.kind == TabKind::Sql) else {
            return;
        };

        if !self.vm.settings.persist_sql_drafts {
            self.vm.banner_info =
                Some("Draft kept in this tab. Local draft storage is off.".to_string());
            cx.notify();
            return;
        }

        let draft = WorkspaceTab {
            id: tab.id,
            profile_id: tab.profile_id,
            title: tab.title.clone(),
            kind: tab.kind,
            namespace: tab.namespace.clone(),
            object_name: tab.table.clone(),
            sql_draft: self.sql_input.read(cx).value().to_string(),
            dirty: false,
        };
        match self.services.repo.save_draft(&draft) {
            Ok(()) => {
                if let Some(tab) = self.active_tab_mut() {
                    tab.sql_text = draft.sql_draft;
                    tab.dirty = false;
                }
                self.vm.banner_info =
                    Some("Draft saved locally (database not modified).".to_string());
            }
            Err(error) => {
                self.vm.banner_error = Some((error.message, error.remediation));
            }
        }
        cx.notify();
    }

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

        let agent_label = self
            .vm
            .ask
            .resolved_agent()
            .map(|a| a.kind.label().to_string());
        let kbd = |text: &'static str, colour: gpui_kit::Hsla| {
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(colour)
                .child(text)
        };
        let tool = |id: &'static str| {
            div()
                .id(id)
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(8.0))
                .h(px(32.0))
                .px(px(12.0))
                .rounded(px(radii::ELEMENT))
                .text_size(px(type_scale::LABEL))
                .font_weight(FontWeight::MEDIUM)
        };

        // Toolbar
        let toolbar = div()
            .flex()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .px(px(12.0))
            .py(px(10.0))
            .child(if running {
                tool("sql-run-stmt")
                    .bg(t.accent)
                    .opacity(0.72)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.on_accent)
                    .child(super::ask::spinner("sql-run-spin", 14.0, t.on_accent))
                    .child("Running…")
            } else {
                tool("sql-run-stmt")
                    .bg(t.accent)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.accent_hover))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.on_accent)
                    .child(lucide(IconName::Play, 14.0, t.on_accent))
                    .child("Run")
                    .child(kbd("⌘↩", t.on_accent).opacity(0.72))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.execute_active_sql(false, false, cx);
                    }))
            })
            .child(
                tool("sql-run-all")
                    .bg(t.surface_raised)
                    .text_color(if running {
                        t.text_disabled
                    } else {
                        t.text_primary
                    })
                    .when(!running, |el| {
                        el.cursor_pointer()
                            .hover(|s| s.bg(t.surface_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.execute_active_sql(true, false, cx);
                            }))
                    })
                    .child("Run all")
                    .child(kbd("⌘⇧↩", t.text_muted)),
            )
            .child(
                tool("sql-cancel")
                    .gap(px(6.0))
                    .border_1()
                    .border_color(if running && !cancelling {
                        t.danger
                    } else {
                        t.border
                    })
                    .text_color(if running && !cancelling {
                        t.danger
                    } else {
                        t.text_disabled
                    })
                    .child(lucide(
                        IconName::Square,
                        12.0,
                        if running && !cancelling {
                            t.danger
                        } else {
                            t.text_disabled
                        },
                    ))
                    .child(if cancelling {
                        "Cancelling…"
                    } else {
                        "Cancel"
                    })
                    .when(running && !cancelling, |el| {
                        el.cursor_pointer()
                            .hover(|s| s.bg(t.surface_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.cancel_active_sql(cx);
                            }))
                    }),
            )
            .child(div().w(px(1.0)).h(px(20.0)).mx(px(2.0)).bg(t.border))
            .child(
                tool("sql-save-draft")
                    .px(px(10.0))
                    .text_color(t.text_secondary)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_hover))
                    .child(lucide(IconName::Save, 14.0, t.text_secondary))
                    .child("Save draft")
                    .child(kbd("⌘S", t.text_muted))
                    .on_click(cx.listener(|this, _, _, cx| this.save_sql_draft(cx))),
            )
            .child(div().flex_1())
            .when(read_only, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .h(px(22.0))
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
            .when_some(agent_label.clone(), |el, label| {
                let pid = tab.profile_id;
                el.child(
                    tool("sql-explain")
                        .gap(px(6.0))
                        .text_color(t.text_primary)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_hover))
                        .child(lucide(IconName::Sparkle, 14.0, t.text_primary))
                        .child(format!("Explain with {label}"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let sql = this.sql_input.read(cx).value().trim().to_string();
                            if sql.is_empty() {
                                return;
                            }
                            this.vm.selected_profile_id = Some(pid);
                            this.vm.ask.active_thread_id = None;
                            this.vm.route = Some(AppRoute::Ask);
                            this.submit_question_in_mode(
                                Some(format!("Explain what this SQL does:\n{sql}")),
                                Some(ds_domain::AgentMode::Plan),
                                window,
                                cx,
                            );
                        })),
                )
            });

        let mut container = div()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .bg(t.surface)
            .child(toolbar);

        // The editor (Tree-sitter) on the sunken ground; shorter while a confirmation shows.
        container = container.child(
            div().flex_shrink_0().px(px(12.0)).child(
                div()
                    .h(px(if confirm_reason.is_some() {
                        136.0
                    } else {
                        356.0
                    }))
                    .py(px(8.0))
                    .rounded(px(radii::CONTAINER))
                    .overflow_hidden()
                    .bg(t.sunken)
                    .border_1()
                    .border_color(t.border)
                    .key_context("SqlEditor")
                    .child(Editor::new(&self.sql_input).bordered(false).h_full()),
            ),
        );

        // Destructive confirmation (nothing has run yet).
        if let Some(reason) = confirm_reason.clone() {
            let sql = tab.sql_text.clone();
            let facts = ds_agent::describe_write(&sql);
            let mut where_line = format!("△ Write · {}", facts.verb);
            if let Some(target) = &facts.target {
                where_line.push_str(&format!(" on {target}"));
            }
            where_line.push_str(&format!(" · {profile_name}"));
            if let Some(e) = env {
                where_line.push_str(&format!(" ({} {})", env_symbol(e), e.label()));
            }
            where_line.push_str(". Nothing has run yet.");
            container = container.child(
                div().flex_shrink_0().px(px(12.0)).pt(px(10.0)).child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(12.0))
                        .px(px(14.0))
                        .py(px(12.0))
                        .rounded(px(radii::CONTAINER))
                        .bg(t.warning_bg)
                        .child(div().mt(px(2.0)).child(lucide(
                            IconName::TriangleAlert,
                            16.0,
                            t.warning,
                        )))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(type_scale::BODY))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.text_primary)
                                        .child(reason),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(t.text_secondary)
                                        .child(where_line),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(8.0))
                                        .mt(px(6.0))
                                        .child(
                                            tool("cancel-destructive-run")
                                                .bg(t.surface)
                                                .shadow(t.shadow_low())
                                                .text_color(t.text_primary)
                                                .cursor_pointer()
                                                .child("Cancel")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.vm.pending_destructive_confirm = None;
                                                    cx.notify();
                                                })),
                                        )
                                        .child(
                                            tool("confirm-destructive-run")
                                                .px(px(14.0))
                                                .bg(t.accent)
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(t.on_accent)
                                                .cursor_pointer()
                                                .hover(|s| s.bg(t.accent_hover))
                                                .child("Confirm and run")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.execute_active_sql(false, true, cx);
                                                })),
                                        ),
                                ),
                        ),
                ),
            );
        }

        // Results split
        let error = tab.query_result.as_ref().and_then(|r| r.error.as_ref());
        let row_count = tab
            .query_result
            .as_ref()
            .and_then(|r| r.result_sets.first())
            .map(|set| set.rows.len());
        let seg = |id: &'static str, on: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(6.0))
                .h(px(26.0))
                .px(px(10.0))
                .rounded(px(8.0))
                .when(on, |el| el.bg(t.surface).shadow(t.shadow_low()))
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_primary)
        };
        let results_head = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(4.0))
            .h(px(38.0))
            .px(px(12.0))
            .child(
                div()
                    .flex()
                    .gap(px(2.0))
                    .p(px(2.0))
                    .rounded(px(radii::ELEMENT))
                    .bg(t.surface_raised)
                    .child(
                        seg("sql-out-results", error.is_none())
                            .child("Results")
                            .child(
                                div()
                                    .font_family(type_scale::MONO_FAMILY)
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(t.text_muted)
                                    .child(match row_count {
                                        Some(n) => super::ask::group_thousands(n as u64),
                                        None => "–".to_string(),
                                    }),
                            ),
                    )
                    .child(
                        seg("sql-out-messages", error.is_some())
                            .child("Messages")
                            .when(error.is_some(), |el| {
                                el.child(
                                    div()
                                        .h(px(16.0))
                                        .px(px(6.0))
                                        .flex()
                                        .items_center()
                                        .rounded_full()
                                        .bg(t.danger_bg)
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.danger)
                                        .gap(px(3.0))
                                        .child(lucide(IconName::X, 10.0, t.danger))
                                        .child("1"),
                                )
                            }),
                    ),
            )
            .child(div().flex_1())
            .when(running, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .h(px(22.0))
                        .px(px(10.0))
                        .rounded_full()
                        .bg(t.info_bg)
                        .text_size(px(type_scale::SMALL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.info)
                        .child(super::ask::spinner("sql-stream-spin", 12.0, t.info))
                        .child(if cancelling {
                            "Cancelling…"
                        } else {
                            "Running · results appear when it finishes"
                        }),
                )
            })
            .child(
                div()
                    .text_size(px(type_scale::SMALL))
                    .text_color(t.text_muted)
                    .child(profile_name.clone()),
            );
        let mut results = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .mt(px(10.0))
            .border_t_1()
            .border_color(t.border)
            .child(results_head);

        let engine_name = profile
            .map(|p| p.engine.display_name().to_string())
            .unwrap_or_default();
        let metrics_line = |main: String, sub: String| {
            div()
                .flex()
                .flex_shrink_0()
                .flex_wrap()
                .items_center()
                .gap(px(10.0))
                .h(px(36.0))
                .px(px(16.0))
                .text_size(px(type_scale::SMALL))
                .text_color(t.text_secondary)
                .child(div().font_family(type_scale::MONO_FAMILY).child(main))
                .child(div().text_color(t.text_muted).child("·"))
                .child(div().text_color(t.text_muted).child(sub))
                .child(div().flex_1())
                .child(div().text_color(t.text_muted).child(engine_name.clone()))
        };

        match tab.query_result {
            Some(ref res) if !running => {
                if let Some(ref err) = res.error {
                    let fix_message = match err.error_code {
                        Some(ref code) => format!("SQLSTATE {code}: {}", err.message),
                        None => err.message.clone(),
                    };
                    let mut code = format!("ERROR: {}", err.message);
                    if let Some(ref c) = err.error_code {
                        code.push_str(&format!(" (SQLSTATE {c})"));
                    }
                    if let Some(ref d) = err.detail {
                        code.push('\n');
                        code.push_str(d);
                    }
                    let fix_state = self.vm.ask.editor_fixes.get(&tab.id).cloned();
                    let asking = matches!(fix_state, Some(EditorFixState::Asking { .. }));
                    let card = div()
                        .flex()
                        .items_start()
                        .gap(px(12.0))
                        .px(px(14.0))
                        .py(px(12.0))
                        .rounded(px(radii::CONTAINER))
                        .bg(t.danger_bg)
                        .child(
                            div()
                                .mt(px(2.0))
                                .child(lucide(IconName::CircleX, 16.0, t.danger)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(type_scale::BODY))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.danger)
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(lucide(IconName::CircleX, 15.0, t.danger))
                                        .child("Query failed"),
                                )
                                .child(
                                    div()
                                        .font_family(type_scale::MONO_FAMILY)
                                        .text_size(px(type_scale::CODE))
                                        .line_height(px(18.0))
                                        .text_color(t.text_primary)
                                        .child(code),
                                )
                                .children(err.remediation.clone().map(|r| {
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(t.text_secondary)
                                        .child(format!("What to do: {r}"))
                                })),
                        )
                        .when_some(agent_label.clone(), |el, label| {
                            let fix_message = fix_message.clone();
                            el.child(
                                tool("sql-fix-with-agent")
                                    .gap(px(6.0))
                                    .bg(t.surface)
                                    .shadow(t.shadow_low())
                                    .text_color(if asking {
                                        t.text_disabled
                                    } else {
                                        t.text_primary
                                    })
                                    .child(lucide(
                                        IconName::Sparkle,
                                        14.0,
                                        if asking {
                                            t.text_disabled
                                        } else {
                                            t.text_primary
                                        },
                                    ))
                                    .child(format!("Fix with {label}"))
                                    .when(!asking, |el| {
                                        el.cursor_pointer().on_click(cx.listener(
                                            move |this, _, _, cx| {
                                                let sql =
                                                    this.sql_input.read(cx).value().to_string();
                                                this.ask_agent_to_fix(sql, fix_message.clone(), cx);
                                            },
                                        ))
                                    }),
                            )
                        });
                    let fix_card = fix_state.map(|state| {
                        self.render_fix_card(t, tab.id, state, fix_message.clone(), cx)
                    });
                    results = results.child(
                        div()
                            .id("sql-messages")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .px(px(12.0))
                            .child(card)
                            .children(fix_card),
                    );
                    results = results.child(metrics_line(
                        format!("Failed after {} ms", res.metrics.elapsed_ms),
                        "no rows changed".to_string(),
                    ));
                    return container.child(results);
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
                                .flex_1()
                                .min_h_0()
                                .mx(px(12.0))
                                .rounded(px(radii::CONTAINER))
                                .border_1()
                                .border_color(t.border)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .id("sql-results-x")
                                        .size_full()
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
                                ),
                        );
                    }
                    _ => {
                        let affected = res
                            .metrics
                            .affected_rows
                            .map(|n| format!("{n} row{} affected.", if n == 1 { "" } else { "s" }))
                            .unwrap_or_else(|| {
                                "Statement completed with no result set.".to_string()
                            });
                        results = results.child(
                            div()
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(8.0))
                                .text_size(px(12.5))
                                .text_color(t.text_secondary)
                                .child(lucide(IconName::CircleCheck, 14.0, t.success))
                                .child(affected),
                        );
                    }
                }
                let rows = res.metrics.rows_received;
                let mut main = format!(
                    "{} row{} · {} ms",
                    super::ask::group_thousands(rows as u64),
                    if rows == 1 { "" } else { "s" },
                    res.metrics.elapsed_ms
                );
                if let Some(n) = res.metrics.affected_rows {
                    main.push_str(&format!(" · {n} affected"));
                }
                let mut sub = Vec::new();
                if res.result_sets.len() > 1 {
                    sub.push(format!(
                        "{} result sets, showing the first",
                        res.result_sets.len()
                    ));
                }
                if res
                    .result_sets
                    .first()
                    .is_some_and(|s| s.rows.len() > GRID_RENDER_CAP)
                {
                    sub.push(format!("first {GRID_RENDER_CAP} rows shown"));
                }
                if res.metrics.preview_capped {
                    sub.push("preview cap reached".to_string());
                }
                if !res.metrics.warnings.is_empty() {
                    sub.push(format!(
                        "{} warning{}",
                        res.metrics.warnings.len(),
                        if res.metrics.warnings.len() == 1 {
                            ""
                        } else {
                            "s"
                        }
                    ));
                }
                let (status, _) = result_status(res);
                if sub.is_empty() {
                    sub.push(status);
                }
                results = results.child(metrics_line(main, sub.join(" · ")));
            }
            _ => {
                let (title, body) = if confirm_reason.is_some() {
                    (
                        "Nothing has run yet",
                        "Results appear here after you confirm the statement.",
                    )
                } else if running {
                    (
                        "Running…",
                        "Results appear here when the statement finishes.",
                    )
                } else {
                    (
                        "Results appear here",
                        "Run the statement under the cursor with ⌘↩, or every statement with ⌘⇧↩.",
                    )
                };
                results = results
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(4.0))
                            .px(px(12.0))
                            .child(if running {
                                super::ask::spinner("sql-empty-spin", 18.0, t.text_muted)
                                    .into_any_element()
                            } else {
                                lucide(IconName::SquareTerminal, 18.0, t.text_muted)
                                    .into_any_element()
                            })
                            .child(
                                div()
                                    .text_size(px(type_scale::LABEL))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.text_primary)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .max_w(px(420.0))
                                    .text_center()
                                    .text_size(px(12.5))
                                    .text_color(t.text_muted)
                                    .child(body),
                            ),
                    )
                    .child(metrics_line(
                        if running {
                            "Running".to_string()
                        } else {
                            "Not run".to_string()
                        },
                        if confirm_reason.is_some() {
                            "Write · waits for your confirmation".to_string()
                        } else if running {
                            "Cancel stops it safely".to_string()
                        } else {
                            "⌘S saves the draft only".to_string()
                        },
                    ));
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
                .child(ds_design_system::monogram_tinted(
                    agent.monogram(),
                    22.0,
                    10.0,
                    t.accent_secondary_bg,
                    t.accent_secondary,
                ))
                .child(
                    div()
                        .text_size(px(type_scale::LABEL))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(title),
                )
                .child(
                    div()
                        .h(px(18.0))
                        .px(px(8.0))
                        .flex()
                        .items_center()
                        .rounded_full()
                        .bg(t.surface_raised)
                        .text_size(px(type_scale::CAPTION))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text_secondary)
                        .child("Schema only · no rows shared"),
                )
                .child(div().flex_1())
                .children(trailing.map(|x| {
                    div()
                        .text_size(px(type_scale::SMALL))
                        .text_color(t.text_muted)
                        .child(x)
                }))
        };
        let continue_link = {
            let fix_message = fix_message.clone();
            action_button(
                t,
                ButtonTone::Ghost,
                Some(IconName::MessageSquare),
                "Continue in a chat",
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
            div()
                .flex()
                .items_center()
                .h(px(28.0))
                .px(px(12.0))
                .rounded_full()
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_hover))
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_secondary)
                .child(label)
                .id("sql-fix-dismiss")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.dismiss_editor_fix(tab_id, cx);
                }))
        };
        let frame = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .px(px(14.0))
            .py(px(12.0))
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
                    .text_size(px(type_scale::CODE))
                    .line_height(px(22.0));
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
                            .bg(bg)
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .w(px(28.0))
                                    .text_right()
                                    .text_size(px(11.5))
                                    .text_color(t.text_muted)
                                    .child(number.to_string()),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .w(px(24.0))
                                    .text_center()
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
                        Some(
                            if chrono::Utc::now().signed_duration_since(asked_at)
                                < chrono::Duration::minutes(1)
                            {
                                "just now".to_string()
                            } else {
                                asked_at.format("%H:%M UTC").to_string()
                            },
                        ),
                    ))
                    .child(
                        div()
                            .text_size(px(type_scale::LABEL))
                            .line_height(px(19.0))
                            .text_color(t.text_secondary)
                            .child(super::ask::inline_code(
                                &fix.explanation,
                                t.text_primary,
                            )),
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
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("sql-fix-apply")
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .h(px(28.0))
                                    .px(px(12.0))
                                    .rounded_full()
                                    .bg(t.accent)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.accent_hover))
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.on_accent)
                                    .child(lucide(IconName::Check, 13.0, t.on_accent))
                                    .child("Apply to editor")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.apply_editor_fix(tab_for_apply, window, cx);
                                    })),
                            )
                            .child(dismiss("Dismiss"))
                            .child(div().flex_1())
                            .child(
                                div()
                                    .text_size(px(type_scale::SMALL))
                                    .text_color(t.text_muted)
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

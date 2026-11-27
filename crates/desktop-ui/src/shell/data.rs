//! data view and behaviour for the Database Studio shell.

use super::*;

impl StudioShell {
    // -------------------------------------------------------------------------
    // Native IDE Tab Bar & Central Workspace (UI08)
    // -------------------------------------------------------------------------
    pub(super) fn render_workspace_center(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if self.vm.tabs.is_empty() {
            return div()
                .size_full()
                .child(self.render_workspace_empty(tokens, cx));
        }

        let mut tab_bar = div()
            .flex()
            .items_end()
            .gap(px(1.0))
            .h(px(34.0))
            .px(px(6.0))
            .bg(tokens.surface)
            .border_b_1()
            .border_color(tokens.border);

        for tab in &self.vm.tabs {
            let tid = tab.id;
            let active = self.vm.active_tab_id == Some(tid);
            let icon = match tab.kind {
                TabKind::Sql => IconName::SquareTerminal,
                TabKind::Structure => IconName::Layers,
                _ => IconName::Table2,
            };

            tab_bar = tab_bar.child(
                div()
                    .id(SharedString::from(format!("tab-sel-{tid}")))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .h(px(30.0))
                    .px(px(10.0))
                    .rounded_t(px(radii::MD))
                    .cursor_pointer()
                    .bg(if active {
                        tokens.canvas
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .border_t_2()
                    .border_l_1()
                    .border_r_1()
                    .border_color(if active {
                        tokens.accent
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
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.vm.active_tab_id = Some(tid);
                        if let Some(t) = this.vm.tabs.iter().find(|t| t.id == tid)
                            && t.kind == TabKind::Sql
                        {
                            let draft = t.sql_text.clone();
                            this.sql_input.update(cx, |inp, cx| {
                                inp.set_value(draft, window, cx);
                            });
                        }
                        cx.notify();
                    }))
                    .child(lucide(
                        icon,
                        12.0,
                        if active {
                            tokens.accent
                        } else {
                            tokens.text_muted
                        },
                    ))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(if active {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if active {
                                tokens.text_primary
                            } else {
                                tokens.text_secondary
                            })
                            .child(if tab.dirty {
                                format!("● {}", tab.title)
                            } else {
                                tab.title.clone()
                            }),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("tab-close-{tid}")))
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(16.0))
                            .rounded(px(radii::SM))
                            .hover(|s| s.bg(tokens.surface_hover))
                            .child(lucide(IconName::Close, 10.0, tokens.text_muted))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.vm.tabs.retain(|t| t.id != tid);
                                if this.vm.active_tab_id == Some(tid) {
                                    this.vm.active_tab_id = this.vm.tabs.last().map(|t| t.id);
                                }
                                cx.notify();
                            })),
                    ),
            );
        }

        if let Some(pid) = self.vm.selected_profile_id {
            tab_bar = tab_bar.child(
                div()
                    .id("tab-add-sql")
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(26.0))
                    .px(px(7.0))
                    .mb(px(2.0))
                    .ml(px(4.0))
                    .rounded(px(radii::SM))
                    .cursor_pointer()
                    .hover(|s| s.bg(tokens.surface_hover))
                    .text_size(px(12.0))
                    .text_color(tokens.text_secondary)
                    .child("+")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_new_sql_tab(pid, window, cx);
                    })),
            );
        }

        let body = match self.active_tab() {
            Some(tab) if tab.kind == TabKind::Sql => {
                self.render_sql_tab(tokens, tab, cx).into_any_element()
            }
            Some(tab) if tab.kind == TabKind::Structure => self
                .render_structure_tab(tokens, tab, cx)
                .into_any_element(),
            Some(tab) => self.render_data_tab(tokens, tab, cx).into_any_element(),
            None => self.render_workspace_empty(tokens, cx).into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .child(tab_bar)
            .child(div().flex_1().size_full().overflow_hidden().child(body))
    }

    // -------------------------------------------------------------------------
    // Spreadsheet-Grade Data Grid (UI09) + Pending Changes (UI13) + Inspector
    // -------------------------------------------------------------------------
    pub(super) fn render_data_tab(
        &self,
        tokens: &AstryxTokens,
        tab: &OpenWorkspaceTab,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tid = tab.id;
        let row_h = self.vm.settings.density.row_height_pt();
        let pending_count = tab.pending_edits.len();

        let toolbar = div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(40.0))
            .px(px(12.0))
            .gap(px(10.0))
            .bg(tokens.canvas)
            .border_b_1()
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
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.text_primary)
                            .child(lucide(IconName::Table2, 13.0, tokens.accent))
                            .child(format!(
                                "{} / {}",
                                tab.namespace.as_deref().unwrap_or("main"),
                                tab.table.as_deref().unwrap_or("")
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .p(px(2.0))
                            .rounded(px(radii::MD))
                            .bg(tokens.surface_raised)
                            .child(
                                div()
                                    .id("seg-data")
                                    .px(px(8.0))
                                    .py(px(2.5))
                                    .rounded(px(radii::SM))
                                    .bg(tokens.canvas)
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tokens.text_primary)
                                    .child("Data"),
                            )
                            .child(
                                div()
                                    .id("seg-struct")
                                    .px(px(8.0))
                                    .py(px(2.5))
                                    .rounded(px(radii::SM))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(tokens.surface_hover))
                                    .text_size(px(11.5))
                                    .text_color(tokens.text_secondary)
                                    .child("Structure")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(t) =
                                            this.vm.tabs.iter_mut().find(|t| t.id == tid)
                                        {
                                            t.kind = TabKind::Structure;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w(px(210.0))
                            .child(Input::new(&self.filter_input).small()),
                    )
                    .child(
                        Button::new("grid-refresh")
                            .small()
                            .outline()
                            .label("Refresh")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.reload_table_tab(tid, cx);
                            })),
                    )
                    .child(
                        Button::new("grid-export-csv")
                            .small()
                            .ghost()
                            .label("CSV")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.export_active_table(ExportFormat::Csv, cx);
                            })),
                    )
                    .child(
                        Button::new("grid-export-json")
                            .small()
                            .ghost()
                            .label("JSON")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.export_active_table(ExportFormat::JsonArray, cx);
                            })),
                    )
                    .when(pending_count > 0, |el| {
                        el.child(
                            Button::new("grid-review-pending")
                                .small()
                                .primary()
                                .label(format!("Review Pending ({pending_count})"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                                        t.show_pending_panel = !t.show_pending_panel;
                                    }
                                    cx.notify();
                                })),
                        )
                    }),
            );

        // Clean spreadsheet grid
        let mut grid_wrap = div()
            .flex()
            .flex_col()
            .flex_1()
            .size_full()
            .overflow_hidden()
            .bg(tokens.canvas);

        if let Some(ref page) = tab.browse_page {
            if let Some(ref warn) = page.performance_warning {
                grid_wrap = grid_wrap.child(div().p(px(8.0)).child(state_banner(
                    tokens,
                    SemanticTone::Warning,
                    "Pagination Notice",
                    warn.clone(),
                    None,
                )));
            }

            let mut table_scroll = div()
                .id(SharedString::from(format!("grid-scroll-{tid}")))
                .flex()
                .flex_col()
                .flex_1()
                .overflow_scroll();

            // Sticky-feel crisp column header row
            let mut hdr = div()
                .flex()
                .items_center()
                .h(px(30.0))
                .bg(tokens.surface)
                .border_b_1()
                .border_color(tokens.border)
                .child(
                    div()
                        .w(px(44.0))
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_end()
                        .pr(px(8.0))
                        .border_r_1()
                        .border_color(tokens.border_subtle)
                        .font_family("SF Mono")
                        .text_size(px(10.5))
                        .text_color(tokens.text_muted)
                        .child("#"),
                );

            for (c_idx, col) in page.columns.iter().enumerate() {
                let col_name = col.name.clone();
                let sort_arrow = match &tab.sort_by {
                    Some((c, SortDirection::Asc)) if c == &col_name => " ↑",
                    Some((c, SortDirection::Desc)) if c == &col_name => " ↓",
                    _ => "",
                };
                let next_dir = match &tab.sort_by {
                    Some((c, SortDirection::Asc)) if c == &col_name => SortDirection::Desc,
                    _ => SortDirection::Asc,
                };
                hdr = hdr.child(
                    div()
                        .id(SharedString::from(format!("sort-{tid}-{c_idx}")))
                        .w(px(164.0))
                        .flex_shrink_0()
                        .h_full()
                        .px(px(10.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .border_r_1()
                        .border_color(tokens.border_subtle)
                        .cursor_pointer()
                        .hover(|s| s.bg(tokens.surface_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                                t.sort_by = Some((col_name.clone(), next_dir));
                                t.page_offset = 0;
                            }
                            this.reload_table_tab(tid, cx);
                        }))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_primary)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(format!("{}{sort_arrow}", col.name)),
                        )
                        .child(
                            div()
                                .font_family("SF Mono")
                                .text_size(px(10.0))
                                .text_color(tokens.text_muted)
                                .child(col.type_name.to_ascii_lowercase()),
                        ),
                );
            }
            table_scroll = table_scroll.child(hdr);

            if page.rows.is_empty() {
                table_scroll = table_scroll.child(div().p(px(24.0)).child(state_banner(
                    tokens,
                    SemanticTone::Neutral,
                    "No Rows Returned",
                    "This table or filter returned 0 rows.",
                    None,
                )));
            } else {
                for (r_idx, row) in page.rows.iter().take(100).enumerate() {
                    let row_num = page.page_offset + r_idx + 1;
                    let row_bg = if r_idx % 2 == 0 {
                        tokens.canvas
                    } else {
                        tokens.surface
                    };
                    let mut r_el = div()
                        .flex()
                        .items_center()
                        .h(px(row_h))
                        .bg(row_bg)
                        .border_b_1()
                        .border_color(tokens.border_subtle)
                        .hover(|s| s.bg(tokens.surface_raised))
                        .child(
                            div()
                                .w(px(44.0))
                                .h_full()
                                .flex()
                                .items_center()
                                .justify_end()
                                .pr(px(8.0))
                                .border_r_1()
                                .border_color(tokens.border_subtle)
                                .font_family("SF Mono")
                                .text_size(px(10.5))
                                .text_color(tokens.text_muted)
                                .child(row_num.to_string()),
                        );

                    for (c_idx, cell) in row.cells.iter().enumerate() {
                        let selected = tab.selected_cell == Some((r_idx, c_idx));
                        let is_numeric = matches!(
                            cell,
                            TypedValue::Int(_)
                                | TypedValue::UInt(_)
                                | TypedValue::Decimal(_)
                                | TypedValue::Float(_)
                        );
                        let is_null = cell.is_null();
                        let display = cell.display_truncated(34);
                        let full = cell.display_full();

                        r_el = r_el.child(
                            div()
                                .id(SharedString::from(format!("cell-{tid}-{r_idx}-{c_idx}")))
                                .w(px(164.0))
                                .flex_shrink_0()
                                .h_full()
                                .px(px(10.0))
                                .flex()
                                .items_center()
                                .when(is_numeric, |s| s.justify_end())
                                .border_r_1()
                                .border_color(if selected {
                                    tokens.accent
                                } else {
                                    tokens.border_subtle
                                })
                                .when(selected, |s| {
                                    s.bg(tokens.selection)
                                        .border_1()
                                        .border_color(tokens.accent)
                                })
                                .cursor_pointer()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                                        t.selected_cell = Some((r_idx, c_idx));
                                    }
                                    this.cell_edit_input.update(cx, |inp, cx| {
                                        inp.set_value(full.clone(), window, cx);
                                    });
                                    cx.notify();
                                }))
                                .child(if is_null {
                                    div()
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded(px(3.0))
                                        .bg(tokens.surface_raised)
                                        .font_family("SF Mono")
                                        .text_size(px(10.0))
                                        .text_color(tokens.text_muted)
                                        .child("NULL")
                                } else {
                                    div()
                                        .when(is_numeric, |s| s.font_family("SF Mono"))
                                        .text_size(px(12.0))
                                        .text_color(tokens.text_primary)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(display)
                                }),
                        );
                    }
                    table_scroll = table_scroll.child(r_el);
                }
            }

            grid_wrap = grid_wrap.child(table_scroll);

            // Clean pagination bar
            let can_prev = tab.page_offset > 0;
            let can_next = page.has_more;
            grid_wrap = grid_wrap.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(34.0))
                    .px(px(12.0))
                    .bg(tokens.surface)
                    .border_t_1()
                    .border_color(tokens.border)
                    .child(
                        div()
                            .font_family("SF Mono")
                            .text_size(px(11.0))
                            .text_color(tokens.text_secondary)
                            .child(format!(
                                "{} rows · offset {} · {} ms",
                                page.rows.len(),
                                page.page_offset,
                                page.elapsed_ms
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                Button::new("page-prev")
                                    .xsmall()
                                    .outline()
                                    .label("← Prev")
                                    .disabled(!can_prev)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(t) =
                                            this.vm.tabs.iter_mut().find(|t| t.id == tid)
                                        {
                                            t.page_offset =
                                                t.page_offset.saturating_sub(t.page_size);
                                        }
                                        this.reload_table_tab(tid, cx);
                                    })),
                            )
                            .child(
                                Button::new("page-next")
                                    .xsmall()
                                    .outline()
                                    .label("Next →")
                                    .disabled(!can_next)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(t) =
                                            this.vm.tabs.iter_mut().find(|t| t.id == tid)
                                        {
                                            t.page_offset += t.page_size;
                                        }
                                        this.reload_table_tab(tid, cx);
                                    })),
                            ),
                    ),
            );
        } else {
            grid_wrap = grid_wrap.child(div().p(px(24.0)).child(state_banner(
                tokens,
                SemanticTone::Accent,
                "Loading Table Data...",
                "Streaming first page from server.",
                None,
            )));
        }

        // Pending changes review drawer (UI13)
        if tab.show_pending_panel && !tab.pending_edits.is_empty() {
            let engine = self
                .vm
                .profiles
                .iter()
                .find(|p| p.id == tab.profile_id)
                .map(|p| p.engine)
                .unwrap_or(EngineKind::Postgres);
            let previews = tab
                .pending_edits
                .preview_statements(engine)
                .unwrap_or_default();
            let mut panel = div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .p(px(12.0))
                .bg(tokens.surface)
                .border_t_2()
                .border_color(tokens.warning)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(section_header(
                            tokens,
                            format!(
                                "Pending Changes ({}) — Parameterized SQL Preview",
                                previews.len()
                            ),
                        ))
                        .child(
                            div()
                                .flex()
                                .gap(px(6.0))
                                .child(
                                    Button::new("pending-undo")
                                        .xsmall()
                                        .outline()
                                        .label("Undo Last")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(t) =
                                                this.vm.tabs.iter_mut().find(|t| t.id == tid)
                                            {
                                                t.pending_edits.undo_last();
                                            }
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("pending-discard")
                                        .xsmall()
                                        .ghost()
                                        .label("Discard All")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(t) =
                                                this.vm.tabs.iter_mut().find(|t| t.id == tid)
                                            {
                                                t.pending_edits.discard_all();
                                                t.show_pending_panel = false;
                                                t.dirty = false;
                                            }
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("pending-commit")
                                        .xsmall()
                                        .primary()
                                        .label("Commit Changes")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.commit_active_pending_edits(cx);
                                        })),
                                ),
                        ),
                );
            for (idx, (_, stmt)) in previews.iter().enumerate() {
                let conflict = tab
                    .pending_edits
                    .items()
                    .get(idx)
                    .and_then(|e| e.conflict.clone());
                panel = panel.child(
                    div()
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(radii::SM))
                        .bg(tokens.canvas)
                        .border_1()
                        .border_color(if conflict.is_some() {
                            tokens.danger
                        } else {
                            tokens.border
                        })
                        .font_family("SF Mono")
                        .text_size(px(11.0))
                        .text_color(tokens.text_primary)
                        .child(format!(
                            "{}  [params: {}]{}",
                            stmt.sql,
                            stmt.params.len(),
                            conflict
                                .map(|c| format!(" — CONFLICT: {c}"))
                                .unwrap_or_default()
                        )),
                );
            }
            grid_wrap = grid_wrap.child(panel);
        }

        // Right-hand Cell Inspector (284pt)
        let inspector = if self.vm.show_inspector {
            let mut insp = div()
                .w(px(layout::INSPECTOR_DEFAULT_PT))
                .flex_shrink_0()
                .h_full()
                .flex()
                .flex_col()
                .bg(tokens.surface)
                .border_l_1()
                .border_color(tokens.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(12.0))
                        .py(px(8.0))
                        .border_b_1()
                        .border_color(tokens.border_subtle)
                        .child(section_header(tokens, "Cell Inspector")),
                );
            if let Some((col_name, val)) = tab.selected_cell_value() {
                insp = insp
                    .child(cell_inspector_panel(tokens, &col_name, &val))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .p(px(12.0))
                            .border_t_1()
                            .border_color(tokens.border_subtle)
                            .child(section_header(tokens, "Stage Safe Edit"))
                            .child(Input::new(&self.cell_edit_input).small())
                            .child(
                                Button::new("stage-cell-edit")
                                    .small()
                                    .primary()
                                    .label("Stage Update (Not Committed)")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.stage_selected_cell_edit(cx);
                                    })),
                            ),
                    );
            } else {
                insp = insp.child(
                    div()
                        .p(px(16.0))
                        .text_size(px(12.0))
                        .text_color(tokens.text_muted)
                        .child("Click any cell in the grid to inspect full values or stage safe optimistic edits."),
                );
            }
            Some(insp)
        } else {
            None
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .child(toolbar)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .size_full()
                    .overflow_hidden()
                    .child(grid_wrap)
                    .children(inspector),
            )
    }

    /// Empty Data & SQL canvas: point people at the explorer or back to the agent.
    pub(super) fn render_workspace_empty(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        use ds_design_system::{ButtonSize, ButtonTone, soft_button, type_scale};
        let pid = self.vm.selected_profile_id;
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.0))
            .p(px(32.0))
            .child(
                div()
                    .size(px(44.0))
                    .rounded_full()
                    .bg(tokens.surface_raised)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(lucide(IconName::Table2, 20.0, tokens.text_primary)),
            )
            .child(
                div()
                    .text_size(px(type_scale::HEADING_1))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.text_primary)
                    .child("Nothing open yet"),
            )
            .child(
                div()
                    .max_w(px(460.0))
                    .text_center()
                    .text_size(px(type_scale::BODY))
                    .line_height(px(21.0))
                    .text_color(tokens.text_secondary)
                    .child("Pick a table in the explorer to browse and edit it, open a SQL editor, or ask the agent and open its steps here."),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        soft_button(tokens, ButtonTone::Primary, ButtonSize::Medium, "Ask the agent", false)
                            .id("ws-empty-ask")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start_new_thread(window, cx);
                            })),
                    )
                    .child(
                        soft_button(tokens, ButtonTone::Secondary, ButtonSize::Medium, "New SQL editor", pid.is_none())
                            .id("ws-empty-sql")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(pid) = pid {
                                    this.open_new_sql_tab(pid, window, cx);
                                }
                            })),
                    ),
            )
    }
}

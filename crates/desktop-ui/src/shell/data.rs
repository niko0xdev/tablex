//! Data & SQL canvas: the soft tab strip, the data grid with staged edits and the cell
//! inspector, and the shared grid primitives the SQL results reuse.

use super::*;
use ds_design_system::{ButtonSize, ButtonTone, icon_button_base, sizes, soft_button, type_scale};
use ds_domain::{ColumnMeta, Row};
use gpui_kit::{Div, Hsla};
use std::collections::HashMap;

/// Row-number gutter width.
pub(super) const GRID_GUTTER_W: f32 = 44.0;
/// Fixed column width for grid cells.
pub(super) const GRID_COL_W: f32 = 164.0;
/// Sticky header height.
pub(super) const GRID_HEADER_H: f32 = 30.0;
/// Most rows painted per grid; the footer says when a page holds more.
pub(super) const GRID_RENDER_CAP: usize = 200;

/// True for values that read best right-aligned in a monospace face.
pub(super) fn is_numeric(v: &TypedValue) -> bool {
    matches!(
        v,
        TypedValue::Int(_) | TypedValue::UInt(_) | TypedValue::Decimal(_) | TypedValue::Float(_)
    )
}

/// Total painted width of a grid with `ncols` columns.
pub(super) fn grid_width(ncols: usize) -> f32 {
    GRID_GUTTER_W + GRID_COL_W * ncols as f32
}

/// Sticky header row on `sunken` with a hairline bottom border.
pub(super) fn grid_header_row(t: &AstryxTokens) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .h(px(GRID_HEADER_H))
        .bg(t.sunken)
        .border_b_1()
        .border_color(t.border)
        .child(grid_gutter(t, "#"))
}

/// Row-number gutter cell.
pub(super) fn grid_gutter(t: &AstryxTokens, text: impl Into<String>) -> Div {
    div()
        .w(px(GRID_GUTTER_W))
        .flex_shrink_0()
        .h_full()
        .flex()
        .items_center()
        .justify_end()
        .pr(px(8.0))
        .border_r_1()
        .border_color(t.border_subtle)
        .font_family(type_scale::MONO_FAMILY)
        .text_size(px(type_scale::CAPTION))
        .text_color(t.text_secondary)
        .child(text.into())
}

/// Header cell body: column name with an optional sort arrow, and the column type in mono.
pub(super) fn grid_header_cell(
    t: &AstryxTokens,
    name: &str,
    type_name: &str,
    sort: Option<SortDirection>,
) -> Div {
    let arrow = match sort {
        Some(SortDirection::Asc) => Some("\u{2191}"),
        Some(SortDirection::Desc) => Some("\u{2193}"),
        None => None,
    };
    div()
        .w(px(GRID_COL_W))
        .flex_shrink_0()
        .h_full()
        .px(px(10.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .border_r_1()
        .border_color(t.border_subtle)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .min_w_0()
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(type_scale::SMALL))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(name.to_string()),
                )
                .children(arrow.map(|a| {
                    div()
                        .text_size(px(type_scale::SMALL))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(a)
                })),
        )
        .child(
            div()
                .flex_shrink_0()
                .font_family(type_scale::MONO_FAMILY)
                .text_size(px(type_scale::CAPTION))
                .text_color(t.text_secondary)
                .child(type_name.to_ascii_lowercase()),
        )
}

/// Body cell shell: fixed width, hairline right border, content aligned by value kind.
pub(super) fn grid_cell(t: &AstryxTokens, numeric: bool) -> Div {
    div()
        .w(px(GRID_COL_W))
        .flex_shrink_0()
        .h_full()
        .px(px(10.0))
        .flex()
        .items_center()
        .when(numeric, |s| s.justify_end())
        .border_r_1()
        .border_color(t.border_subtle)
        .overflow_hidden()
        .whitespace_nowrap()
}

/// Cell content: a muted NULL pill, a right-aligned monospace number, or plain text.
pub(super) fn grid_value(t: &AstryxTokens, v: &TypedValue) -> Div {
    if v.is_null() {
        return div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .h(px(16.0))
            .px(px(6.0))
            .rounded_full()
            .bg(t.surface_raised)
            .font_family(type_scale::MONO_FAMILY)
            .text_size(px(type_scale::CAPTION))
            .text_color(t.text_muted)
            .child("NULL");
    }
    let base = div()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_color(t.text_primary)
        .child(v.display_truncated(48));
    if is_numeric(v) {
        base.font_family(type_scale::MONO_FAMILY)
            .text_size(px(type_scale::CODE))
    } else {
        base.text_size(px(type_scale::LABEL))
    }
}

/// Soft button with an optional leading icon and a trailing shortcut hint, following the
/// `soft_button` tones. Callers add `.id()` and, when enabled, `.on_click()`.
/// Shown beside the commit actions: the draft shortcut never writes to the database.
const SAVE_IS_NOT_COMMIT: &str = "⌘S saves drafts only – it never commits.";

pub(super) fn action_button(
    t: &AstryxTokens,
    tone: ButtonTone,
    icon: Option<IconName>,
    label: impl Into<String>,
    shortcut: Option<&'static str>,
    disabled: bool,
) -> Div {
    let (bg, fg, hover): (Hsla, Hsla, Hsla) = match tone {
        ButtonTone::Primary => (t.accent, t.on_accent, t.accent_hover),
        ButtonTone::Secondary => (t.surface_raised, t.text_primary, t.surface_hover),
        ButtonTone::Ghost => (
            gpui_kit::transparent_black(),
            t.text_primary,
            t.surface_hover,
        ),
        ButtonTone::Destructive => (t.danger_bg, t.danger, t.danger_bg),
    };
    let (bg, fg) = if disabled {
        (t.surface_raised, t.text_disabled)
    } else {
        (bg, fg)
    };
    let el = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .h(px(sizes::ELEMENT_SM))
        .px(px(10.0))
        .rounded(px(radii::ELEMENT))
        .bg(bg)
        .text_size(px(type_scale::LABEL))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .children(icon.map(|i| lucide(i, 14.0, fg)))
        .child(label.into())
        .children(shortcut.map(|s| {
            div()
                .text_size(px(type_scale::CAPTION))
                .opacity(0.7)
                .child(s)
        }));
    if disabled {
        el
    } else {
        el.cursor_pointer().hover(move |s| s.bg(hover))
    }
}

/// Maps staged UPDATE edits onto the visible page: (row, column) -> staged value.
fn staged_cells(
    columns: &[ColumnMeta],
    rows: &[Row],
    edits: &[PendingEdit],
) -> HashMap<(usize, usize), TypedValue> {
    let col_idx = |name: &str| columns.iter().position(|c| c.name == name);
    let mut out = HashMap::new();
    for edit in edits {
        let EditOp::Update {
            key, new_values, ..
        } = &edit.op
        else {
            continue;
        };
        let key_idx: Option<Vec<(usize, &TypedValue)>> = key
            .columns
            .iter()
            .map(|(name, v)| col_idx(name).map(|i| (i, v)))
            .collect();
        let Some(key_idx) = key_idx.filter(|k| !k.is_empty()) else {
            continue;
        };
        let Some(r) = rows.iter().position(|row| {
            key_idx
                .iter()
                .all(|(i, v)| row.cells.get(*i).is_some_and(|c| c == *v))
        }) else {
            continue;
        };
        for (name, v) in new_values {
            if let Some(c) = col_idx(name) {
                out.insert((r, c), v.clone());
            }
        }
    }
    out
}

impl StudioShell {
    // -------------------------------------------------------------------------
    // Tab strip and active canvas
    // -------------------------------------------------------------------------
    pub(super) fn render_workspace_center(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens;
        if self.vm.tabs.is_empty() {
            return div()
                .size_full()
                .bg(t.surface)
                .child(self.render_workspace_empty(t, cx));
        }

        let hover = t.surface_hover;
        let mut tabs_row = div()
            .id("ws-tab-strip")
            .flex()
            .items_center()
            .gap(px(2.0))
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_x_scroll();

        for tab in &self.vm.tabs {
            let tid = tab.id;
            let active = self.vm.active_tab_id == Some(tid);
            let icon = match tab.kind {
                TabKind::Sql => IconName::SquareTerminal,
                TabKind::Structure => IconName::Layers,
                _ => IconName::Table2,
            };
            let fg = if active {
                t.text_primary
            } else {
                t.text_secondary
            };

            tabs_row = tabs_row.child(
                div()
                    .id(SharedString::from(format!("tab-sel-{tid}")))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .h(px(26.0))
                    .pl(px(10.0))
                    .pr(px(4.0))
                    .rounded(px(radii::ELEMENT))
                    .cursor_pointer()
                    .when(active, |el| el.bg(t.surface_raised))
                    .when(!active, |el| el.hover(move |s| s.bg(hover)))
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
                    .child(lucide(icon, 13.0, fg))
                    .child(
                        div()
                            .max_w(px(180.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(type_scale::LABEL))
                            .font_weight(if active {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(fg)
                            .child(tab.title.clone()),
                    )
                    .when(tab.dirty, |el| {
                        el.child(
                            div()
                                .text_size(px(type_scale::CAPTION))
                                .text_color(t.text_secondary)
                                .child("\u{25cf}"),
                        )
                    })
                    .child(
                        div()
                            .id(SharedString::from(format!("tab-close-{tid}")))
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(18.0))
                            .rounded(px(radii::INNER))
                            .hover(move |s| s.bg(hover))
                            .child(lucide(IconName::X, 11.0, t.text_secondary))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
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
            tabs_row = tabs_row.child(
                icon_button_base(t, false)
                    .id("tab-add-sql")
                    .size(px(26.0))
                    .ml(px(2.0))
                    .child(lucide(IconName::Plus, 14.0, t.text_secondary))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_new_sql_tab(pid, window, cx);
                    })),
            );
        }

        let tab_strip = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .h(px(34.0))
            .px(px(8.0))
            .bg(t.surface)
            .border_b_1()
            .border_color(t.border_subtle)
            .child(tabs_row);

        let body = match self.active_tab() {
            Some(tab) if tab.kind == TabKind::Sql => {
                self.render_sql_tab(t, tab, cx).into_any_element()
            }
            Some(tab) if tab.kind == TabKind::Structure => {
                self.render_structure_tab(t, tab, cx).into_any_element()
            }
            Some(tab) => self.render_data_tab(t, tab, cx).into_any_element(),
            None => self.render_workspace_empty(t, cx).into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .bg(t.surface)
            .child(tab_strip)
            .child(div().flex_1().min_h_0().overflow_hidden().child(body))
    }

    /// Segmented Data / Structure switch shown on table canvases.
    pub(super) fn render_canvas_mode_switch(
        &self,
        t: &AstryxTokens,
        tid: Uuid,
        current: TabKind,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let hover = t.surface_hover;
        let segment = |id: &'static str, label: &'static str, kind: TabKind| {
            let active = current == kind;
            div()
                .id(id)
                .flex()
                .items_center()
                .h(px(24.0))
                .px(px(10.0))
                .rounded(px(radii::INNER + 2.0))
                .text_size(px(type_scale::SMALL))
                .font_weight(if active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if active {
                    t.text_primary
                } else {
                    t.text_secondary
                })
                .when(active, |el| el.bg(t.surface).shadow(t.shadow_low()))
                .when(!active, |el| {
                    el.cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(tab) = this.vm.tabs.iter_mut().find(|x| x.id == tid) {
                                tab.kind = kind;
                            }
                            cx.notify();
                        }))
                })
                .child(label)
        };
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(2.0))
            .p(px(2.0))
            .rounded(px(radii::ELEMENT))
            .bg(t.surface_raised)
            .child(segment("seg-data", "Data", TabKind::Data))
            .child(segment("seg-struct", "Structure", TabKind::Structure))
    }

    // -------------------------------------------------------------------------
    // Data grid, staged edits, and the cell inspector
    // -------------------------------------------------------------------------
    pub(super) fn render_data_tab(
        &self,
        tokens: &AstryxTokens,
        tab: &OpenWorkspaceTab,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = tokens;
        let tid = tab.id;
        let pid = tab.profile_id;
        let row_h = self.vm.settings.density.row_height_pt();
        let pending_count = tab.pending_edits.len();
        let profile = self.vm.profiles.iter().find(|p| p.id == pid);
        let env = profile.map(|p| p.environment);
        let read_only = profile.is_some_and(|p| p.readonly);
        let profile_name = profile.map(|p| p.name.clone()).unwrap_or_default();
        let engine = profile.map(|p| p.engine).unwrap_or(EngineKind::Postgres);
        let no_stable_key = tab
            .table_meta
            .as_ref()
            .is_some_and(|m| m.stable_key_columns().is_none());
        let ns = tab.namespace.clone().unwrap_or_else(|| "main".to_string());
        let table = tab.table.clone().unwrap_or_default();
        let filter_text = self.filter_input.read(cx).value().trim().to_string();

        // Header: table identity, environment, mode switch, and agent and export actions.
        let ask_ns = ns.clone();
        let ask_table = table.clone();
        let header = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .h(px(44.0))
            .px(px(14.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .min_w_0()
                    .child(lucide(IconName::Table2, 15.0, t.text_secondary))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(type_scale::BODY))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_primary)
                            .child(format!("{ns}.{table}")),
                    )
                    .children(env.map(|e| env_badge(t, e)))
                    .when(read_only, |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_shrink_0()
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
                    .child(self.render_canvas_mode_switch(t, tid, TabKind::Data, cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        action_button(
                            t,
                            ButtonTone::Ghost,
                            Some(IconName::Sparkles),
                            "Ask about this table",
                            None,
                            false,
                        )
                        .id("grid-ask-table")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.vm.selected_profile_id = Some(pid);
                            this.start_new_thread(window, cx);
                            this.submit_question(
                                Some(format!(
                                    "Tell me about the {ask_ns}.{ask_table} table: what it stores and anything unusual in it"
                                )),
                                window,
                                cx,
                            );
                        })),
                    )
                    .child(div().w(px(1.0)).h(px(16.0)).mx(px(4.0)).bg(t.border))
                    .child(
                        action_button(t, ButtonTone::Ghost, Some(IconName::Download), "CSV", None, false)
                            .id("grid-export-csv")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.export_active_table(ExportFormat::Csv, cx);
                            })),
                    )
                    .child(
                        action_button(t, ButtonTone::Ghost, None, "JSON", None, false)
                            .id("grid-export-json")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.export_active_table(ExportFormat::JsonArray, cx);
                            })),
                    )
                    .child(
                        icon_button_base(t, self.vm.show_inspector)
                            .id("grid-toggle-inspector")
                            .child(lucide(IconName::PanelRight, 15.0, t.text_secondary))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.show_inspector = !this.vm.show_inspector;
                                cx.notify();
                            })),
                    ),
            );

        // Filter bar: rounded WHERE input, refresh, and the pending-changes toggle.
        let filter_bar = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(8.0))
            .px(px(14.0))
            .pb(px(10.0))
            .border_b_1()
            .border_color(t.border_subtle)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .max_w(px(520.0))
                    .items_center()
                    .gap(px(8.0))
                    .h(px(sizes::ELEMENT_MD))
                    .px(px(10.0))
                    .rounded(px(radii::ELEMENT))
                    .bg(t.sunken)
                    .border_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::CAPTION))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_secondary)
                            .child("WHERE"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::CODE))
                            .child(Input::new(&self.filter_input).appearance(false)),
                    ),
            )
            .child(
                action_button(
                    t,
                    ButtonTone::Secondary,
                    Some(IconName::RefreshCw),
                    "Refresh",
                    None,
                    false,
                )
                .id("grid-refresh")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.reload_table_tab(tid, cx);
                })),
            )
            .child(div().flex_1())
            .when(pending_count > 0, |el| {
                el.child(
                    action_button(
                        t,
                        ButtonTone::Secondary,
                        None,
                        if tab.show_pending_panel {
                            "Hide pending changes"
                        } else {
                            "Review pending changes"
                        },
                        None,
                        false,
                    )
                    .id("grid-review-pending")
                    .child(status_pill(
                        t,
                        pending_count.to_string(),
                        SemanticTone::Warning,
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                            t.show_pending_panel = !t.show_pending_panel;
                        }
                        cx.notify();
                    })),
                )
            });

        // State banners: read-only lock, no stable key, and large OFFSET.
        let mut banners: Vec<AnyElement> = Vec::new();
        if read_only {
            let is_prod = env == Some(Environment::Production);
            let (bg, fg) = if is_prod {
                (t.prod_bg, t.prod_fg)
            } else {
                (t.sunken, t.text_primary)
            };
            banners.push(
                div()
                    .flex()
                    .items_start()
                    .gap(px(10.0))
                    .px(px(14.0))
                    .py(px(10.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(bg)
                    .child(lucide(IconName::Lock, 15.0, fg))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(type_scale::LABEL))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(if is_prod {
                                        "Production, read-only"
                                    } else {
                                        "Read-only connection"
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::SMALL))
                                    .text_color(fg)
                                    .child(format!(
                                        "Editing is turned off for {profile_name}. You can still browse, filter, and export."
                                    )),
                            ),
                    )
                    .into_any_element(),
            );
        } else if no_stable_key {
            banners.push(
                state_banner(
                    t,
                    SemanticTone::Warning,
                    "Editing is unavailable for this table",
                    "It has no primary key or non-null unique key, so edited rows cannot be matched safely.",
                    Some("Add a primary key, or write an explicit UPDATE in a SQL tab.".to_string()),
                )
                .into_any_element(),
            );
        }
        if let Some(warn) = tab
            .browse_page
            .as_ref()
            .and_then(|p| p.performance_warning.clone())
        {
            banners.push(
                state_banner(t, SemanticTone::Warning, "Large offset", warn, None)
                    .into_any_element(),
            );
        }

        // Grid
        let mut grid_area = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden();

        if !banners.is_empty() {
            grid_area = grid_area.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .gap(px(8.0))
                    .px(px(14.0))
                    .pt(px(10.0))
                    .children(banners),
            );
        }

        if let Some(ref page) = tab.browse_page {
            let staged = staged_cells(&page.columns, &page.rows, tab.pending_edits.items());
            let total_w = grid_width(page.columns.len());

            let header_hover = t.surface_hover;
            let mut hdr = grid_header_row(t);
            for (c_idx, col) in page.columns.iter().enumerate() {
                let col_name = col.name.clone();
                let sort = match &tab.sort_by {
                    Some((c, dir)) if c == &col_name => Some(*dir),
                    _ => None,
                };
                let next_dir = match sort {
                    Some(SortDirection::Asc) => SortDirection::Desc,
                    _ => SortDirection::Asc,
                };
                hdr = hdr.child(
                    grid_header_cell(t, &col.name, &col.type_name, sort)
                        .id(SharedString::from(format!("sort-{tid}-{c_idx}")))
                        .cursor_pointer()
                        .hover(move |s| s.bg(header_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                                t.sort_by = Some((col_name.clone(), next_dir));
                                t.page_offset = 0;
                            }
                            this.reload_table_tab(tid, cx);
                        })),
                );
            }

            let mut body = div()
                .id(SharedString::from(format!("grid-y-{tid}")))
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll();

            if page.rows.is_empty() {
                body = body.child(
                    div()
                        .w(px(total_w.min(560.0)))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(6.0))
                        .py(px(40.0))
                        .child(lucide(IconName::Table2, 20.0, t.text_secondary))
                        .child(
                            div()
                                .text_size(px(type_scale::LABEL))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text_primary)
                                .child("No rows"),
                        )
                        .child(
                            div()
                                .text_size(px(type_scale::SMALL))
                                .text_color(t.text_secondary)
                                .child(if filter_text.is_empty() {
                                    "This table returned 0 rows.".to_string()
                                } else {
                                    format!("0 rows match WHERE {filter_text}.")
                                }),
                        ),
                );
            }

            for (r_idx, row) in page.rows.iter().take(GRID_RENDER_CAP).enumerate() {
                let row_num = page.page_offset + r_idx + 1;
                let hover = t.surface_hover;
                let mut r_el = div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .h(px(row_h))
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .hover(move |s| s.bg(hover))
                    .child(grid_gutter(t, row_num.to_string()));

                for (c_idx, cell) in row.cells.iter().enumerate() {
                    let selected = tab.selected_cell == Some((r_idx, c_idx));
                    let staged_val = staged.get(&(r_idx, c_idx));
                    let shown = staged_val.unwrap_or(cell);
                    let full = cell.display_full();

                    let mut cell_el = grid_cell(t, is_numeric(shown))
                        .id(SharedString::from(format!("cell-{tid}-{r_idx}-{c_idx}")))
                        .relative()
                        .cursor_pointer()
                        .when(staged_val.is_some() && !selected, |s| s.bg(t.warning_bg))
                        .when(selected, |s| {
                            s.bg(t.selection).border_2().border_color(t.focus_ring)
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                                t.selected_cell = Some((r_idx, c_idx));
                            }
                            this.cell_edit_input.update(cx, |inp, cx| {
                                inp.set_value(full.clone(), window, cx);
                            });
                            cx.notify();
                        }))
                        .child(grid_value(t, shown));
                    if staged_val.is_some() {
                        cell_el = cell_el.child(
                            div()
                                .absolute()
                                .top_0()
                                .right_0()
                                .size(px(6.0))
                                .rounded_bl(px(radii::INNER))
                                .bg(t.warning),
                        );
                    }
                    r_el = r_el.child(cell_el);
                }
                body = body.child(r_el);
            }

            grid_area = grid_area.child(
                div()
                    .id(SharedString::from(format!("grid-x-{tid}")))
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

            // Footer: row count, timing, and paging.
            let can_prev = tab.page_offset > 0;
            let can_next = page.has_more;
            let capped = page.rows.len() > GRID_RENDER_CAP;
            grid_area = grid_area.child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .h(px(40.0))
                    .px(px(14.0))
                    .border_t_1()
                    .border_color(t.border_subtle)
                    .child(
                        div()
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::CAPTION))
                            .text_color(t.text_secondary)
                            .child(format!(
                                "{} row{} \u{00b7} offset {} \u{00b7} {} ms{}",
                                page.rows.len(),
                                if page.rows.len() == 1 { "" } else { "s" },
                                page.page_offset,
                                page.elapsed_ms,
                                if capped {
                                    format!(" \u{00b7} showing first {GRID_RENDER_CAP}")
                                } else {
                                    String::new()
                                }
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                action_button(
                                    t,
                                    ButtonTone::Secondary,
                                    None,
                                    "\u{2190} Prev",
                                    None,
                                    !can_prev,
                                )
                                .id("page-prev")
                                .when(can_prev, |el| {
                                    el.on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(t) =
                                            this.vm.tabs.iter_mut().find(|t| t.id == tid)
                                        {
                                            t.page_offset =
                                                t.page_offset.saturating_sub(t.page_size);
                                        }
                                        this.reload_table_tab(tid, cx);
                                    }))
                                }),
                            )
                            .child(
                                action_button(
                                    t,
                                    ButtonTone::Secondary,
                                    None,
                                    "Next \u{2192}",
                                    None,
                                    !can_next,
                                )
                                .id("page-next")
                                .when(can_next, |el| {
                                    el.on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(t) =
                                            this.vm.tabs.iter_mut().find(|t| t.id == tid)
                                        {
                                            t.page_offset += t.page_size;
                                        }
                                        this.reload_table_tab(tid, cx);
                                    }))
                                }),
                            ),
                    ),
            );
        } else {
            grid_area = grid_area.child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(8.0))
                    .child(lucide(IconName::LoaderCircle, 20.0, t.text_secondary))
                    .child(
                        div()
                            .text_size(px(type_scale::LABEL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_primary)
                            .child("Loading rows\u{2026}"),
                    )
                    .child(
                        div()
                            .text_size(px(type_scale::SMALL))
                            .text_color(t.text_secondary)
                            .child(format!(
                                "Fetching the first page of {ns}.{table} from the server."
                            )),
                    ),
            );
        }

        if tab.show_pending_panel && !tab.pending_edits.is_empty() {
            grid_area = grid_area.child(self.render_pending_drawer(t, tab, engine, read_only, cx));
        }

        let inspector = self
            .vm
            .show_inspector
            .then(|| self.render_cell_inspector(t, tab, read_only, no_stable_key, cx));

        div()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .bg(t.surface)
            .child(header)
            .child(filter_bar)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(grid_area)
                    .children(inspector),
            )
    }

    /// Docked review card for staged edits: parameterised SQL per edit, conflicts, and
    /// Undo last / Discard all / Commit changes. Nothing is written until Commit.
    fn render_pending_drawer(
        &self,
        t: &AstryxTokens,
        tab: &OpenWorkspaceTab,
        engine: EngineKind,
        read_only: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tid = tab.id;
        let count = tab.pending_edits.len();
        let previews = tab.pending_edits.preview_statements(engine);

        let mut list = div()
            .id(SharedString::from(format!("pending-list-{tid}")))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .max_h(px(200.0))
            .overflow_y_scroll();
        match previews {
            Ok(previews) => {
                for (idx, (_, stmt)) in previews.iter().enumerate() {
                    let conflict = tab
                        .pending_edits
                        .items()
                        .get(idx)
                        .and_then(|e| e.conflict.clone());
                    let n_params = stmt.params.len();
                    list = list.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .px(px(12.0))
                            .py(px(8.0))
                            .rounded(px(radii::ELEMENT))
                            .bg(t.sunken)
                            .border_1()
                            .border_color(if conflict.is_some() {
                                t.danger
                            } else {
                                t.border_subtle
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_start()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .font_family(type_scale::MONO_FAMILY)
                                            .text_size(px(type_scale::CODE))
                                            .line_height(px(18.0))
                                            .text_color(t.text_primary)
                                            .child(stmt.sql.trim().to_string()),
                                    )
                                    .child(status_pill(
                                        t,
                                        format!(
                                            "{n_params} param{}",
                                            if n_params == 1 { "" } else { "s" }
                                        ),
                                        SemanticTone::Neutral,
                                    )),
                            )
                            .children(conflict.map(|c| {
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(px(type_scale::SMALL))
                                    .text_color(t.danger)
                                    .child(lucide(IconName::TriangleAlert, 13.0, t.danger))
                                    .child(format!(
                                        "Conflict: the server value no longer matches. {c}"
                                    ))
                            })),
                    );
                }
            }
            Err(e) => {
                list = list.child(state_banner(
                    t,
                    SemanticTone::Danger,
                    "Could not build the SQL preview",
                    e.message,
                    e.remediation,
                ));
            }
        }

        div()
            .flex_shrink_0()
            .m(px(12.0))
            .flex()
            .flex_col()
            .rounded(px(radii::CONTAINER))
            .overflow_hidden()
            .bg(t.surface)
            .border_1()
            .border_color(t.border)
            .shadow(t.shadow_med())
            .child(div().h(px(2.0)).w_full().bg(t.warning))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .p(px(14.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_size(px(type_scale::LABEL))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.text_primary)
                                            .child("Pending changes"),
                                    )
                                    .child(status_pill(t, count.to_string(), SemanticTone::Warning))
                                    .child(
                                        div()
                                            .text_size(px(type_scale::SMALL))
                                            .text_color(t.text_secondary)
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .child("Staged locally, not committed. Parameterised SQL below."),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(type_scale::CAPTION))
                                            .text_color(t.text_secondary)
                                            .child(SAVE_IS_NOT_COMMIT),
                                    )
                                    .child(
                                        action_button(t, ButtonTone::Ghost, Some(IconName::Undo2), "Undo last", None, false)
                                            .id("pending-undo")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(t) =
                                                    this.vm.tabs.iter_mut().find(|t| t.id == tid)
                                                {
                                                    t.pending_edits.undo_last();
                                                    if t.pending_edits.is_empty() {
                                                        t.show_pending_panel = false;
                                                        t.dirty = false;
                                                    }
                                                }
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        action_button(t, ButtonTone::Ghost, None, "Discard all", None, false)
                                            .id("pending-discard")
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
                                        action_button(t, ButtonTone::Primary, None, "Commit changes", None, read_only)
                                            .id("pending-commit")
                                            .when(!read_only, |el| {
                                                el.on_click(cx.listener(|this, _, _, cx| {
                                                    this.commit_active_pending_edits(cx);
                                                }))
                                            }),
                                    ),
                            ),
                    )
                    .child(list),
            )
    }

    /// Right-hand cell inspector: full value, staged value, and the stage-edit form.
    fn render_cell_inspector(
        &self,
        t: &AstryxTokens,
        tab: &OpenWorkspaceTab,
        read_only: bool,
        no_stable_key: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut column = div()
            .id(SharedString::from(format!("inspector-{}", tab.id)))
            .w(px(layout::INSPECTOR_DEFAULT_PT))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(12.0))
            .border_l_1()
            .border_color(t.border_subtle)
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(section_header(t, "Cell inspector"))
                    .child(
                        icon_button_base(t, false)
                            .id("inspector-hide")
                            .size(px(24.0))
                            .child(lucide(IconName::X, 13.0, t.text_secondary))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.vm.show_inspector = false;
                                cx.notify();
                            })),
                    ),
            );

        let Some((col_name, val)) = tab.selected_cell_value() else {
            return column.child(
                div()
                    .p(px(14.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(t.sunken)
                    .text_size(px(type_scale::SMALL))
                    .line_height(px(18.0))
                    .text_color(t.text_secondary)
                    .child("Select a cell to see its full value and stage an edit."),
            );
        };

        let staged = tab
            .browse_page
            .as_ref()
            .zip(tab.selected_cell)
            .and_then(|(page, rc)| {
                staged_cells(&page.columns, &page.rows, tab.pending_edits.items()).remove(&rc)
            });
        let blocked_reason = if read_only {
            Some("Editing is turned off for this read-only connection.")
        } else if no_stable_key {
            Some("Editing needs a primary key or non-null unique key.")
        } else {
            None
        };
        let can_stage = blocked_reason.is_none();

        let mut card = div()
            .flex()
            .flex_col()
            .rounded(px(radii::CONTAINER))
            .bg(t.surface)
            .border_1()
            .border_color(t.border)
            .shadow(t.shadow_low())
            .child(cell_inspector_panel(t, &col_name, &val));

        if let Some(sv) = staged {
            card = card.child(
                div()
                    .mx(px(12.0))
                    .mb(px(10.0))
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(radii::ELEMENT))
                    .bg(t.warning_bg)
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(type_scale::CAPTION))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.warning)
                            .child("Staged value (not committed)"),
                    )
                    .child(
                        div()
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::SMALL))
                            .text_color(t.warning)
                            .child(sv.display_full()),
                    ),
            );
        }

        card = card.child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .p(px(12.0))
                .border_t_1()
                .border_color(t.border_subtle)
                .child(
                    div()
                        .text_size(px(type_scale::SMALL))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_secondary)
                        .child("New value"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .h(px(sizes::ELEMENT_MD))
                        .px(px(10.0))
                        .rounded(px(radii::ELEMENT))
                        .bg(t.sunken)
                        .border_1()
                        .border_color(t.border_subtle)
                        .font_family(type_scale::MONO_FAMILY)
                        .text_size(px(type_scale::CODE))
                        .child(
                            div().flex_1().min_w_0().child(
                                Input::new(&self.cell_edit_input)
                                    .appearance(false)
                                    .disabled(!can_stage),
                            ),
                        ),
                )
                .child(
                    div()
                        .text_size(px(type_scale::CAPTION))
                        .line_height(px(15.0))
                        .text_color(t.text_secondary)
                        .child(blocked_reason.unwrap_or(
                            "Type NULL for SQL NULL. Edits are staged here and only written when you commit.",
                        )),
                )
                .child(
                    soft_button(t, ButtonTone::Primary, ButtonSize::Small, "Stage edit", !can_stage)
                        .id("stage-cell-edit")
                        .when(can_stage, |el| {
                            el.on_click(cx.listener(|this, _, _, cx| {
                                this.stage_selected_cell_edit(cx);
                            }))
                        }),
                ),
        );

        column = column.child(card);
        column
    }

    /// Empty Data & SQL canvas: point people at the explorer or back to the agent.
    pub(super) fn render_workspace_empty(
        &self,
        tokens: &AstryxTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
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

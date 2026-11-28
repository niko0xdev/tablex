//! Data & SQL canvas: the folder-style tab strip, the table toolbar, the data grid with
//! staged edits and the cell inspector, the pending-changes drawer, and the shared grid
//! primitives the SQL results reuse.

use super::*;
use ds_design_system::{ButtonSize, ButtonTone, icon_button_base, sizes, soft_button, type_scale};
use ds_domain::{ColumnMeta, Row};
use gpui_kit::{ClickEvent, Div, Hsla};
use std::cell::RefCell;
use std::collections::HashMap;

/// Row-number gutter width.
pub(super) const GRID_GUTTER_W: f32 = 48.0;
/// Fixed column width for SQL result grid cells.
pub(super) const GRID_COL_W: f32 = 164.0;
/// Sticky header height of the SQL result grid (name over type).
pub(super) const GRID_HEADER_H: f32 = 40.0;
/// Most rows painted per grid; the footer says when a page holds more.
pub(super) const GRID_RENDER_CAP: usize = 200;
/// Header height of the table data grid.
const DATA_HEADER_H: f32 = 44.0;
/// Tab strip height and the height of one folder tab.
const TAB_STRIP_H: f32 = 42.0;
const TAB_H: f32 = 32.0;

/// View-local state for the data canvas: which tab has the cell inspector open. Only
/// presentation, so it lives beside the view. GPUI renders on the main thread.
#[derive(Default)]
struct DataUi {
    inspecting: Option<Uuid>,
}

thread_local! {
    static DATA_UI: RefCell<DataUi> = RefCell::new(DataUi::default());
}

fn with_data_ui<R>(f: impl FnOnce(&mut DataUi) -> R) -> R {
    DATA_UI.with(|ui| f(&mut ui.borrow_mut()))
}

/// True for values that read best right-aligned in a monospace face.
pub(super) fn is_numeric(v: &TypedValue) -> bool {
    matches!(
        v,
        TypedValue::Int(_) | TypedValue::UInt(_) | TypedValue::Decimal(_) | TypedValue::Float(_)
    )
}

/// True for values shown in the monospace face (numbers, times, identifiers).
fn is_mono(v: &TypedValue) -> bool {
    is_numeric(v)
        || matches!(
            v,
            TypedValue::Date(_)
                | TypedValue::Time(_)
                | TypedValue::Timestamp(_)
                | TypedValue::Uuid(_)
                | TypedValue::Bytes(_)
        )
}

/// True when a column type is numeric, so its header and cells align right.
fn numeric_type(type_name: &str) -> bool {
    let t = type_name.to_ascii_lowercase();
    [
        "int", "serial", "numeric", "decimal", "float", "double", "real", "money", "number",
    ]
    .iter()
    .any(|k| t.contains(k))
        && !t.contains("interval")
        && !t.contains("point")
}

/// Column width for the table grid: wide enough for the header and a typical value of the
/// column type. The last column stretches to fill the card.
fn data_col_width(col: &ColumnMeta, is_key: bool) -> f32 {
    let t = col.type_name.to_ascii_lowercase();
    let by_type: f32 = if t.contains("timestamp") || t.contains("datetime") {
        150.0
    } else if t.contains("uuid") {
        290.0
    } else if t.contains("json") {
        220.0
    } else if t.contains("bool") || t.starts_with("char") || t.starts_with("bpchar") {
        80.0
    } else if t.contains("date") || t.contains("time") {
        110.0
    } else if t.contains("numeric") || t.contains("decimal") || t.contains("money") {
        112.0
    } else if numeric_type(&t) {
        76.0
    } else if t.contains("text") || t.contains("char") {
        100.0
    } else {
        120.0
    };
    let name_w = col.name.chars().count() as f32 * 7.4 + 20.0 + if is_key { 30.0 } else { 0.0 };
    let type_w = col.type_name.chars().count() as f32 * 6.7 + 20.0;
    by_type.max(name_w).max(type_w).min(360.0)
}

/// Row height of the table grid for a density setting.
fn data_row_height(density: UiDensity) -> f32 {
    match density {
        UiDensity::Compact => 26.0,
        UiDensity::Comfortable => 30.0,
        UiDensity::Spacious => 40.0,
    }
}

/// Total painted width of a SQL result grid with `ncols` columns.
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
        .child(grid_gutter(t, "#").border_color(t.border))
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
        .px(px(10.0))
        .border_r_1()
        .border_color(t.border)
        .font_family(type_scale::MONO_FAMILY)
        .text_size(px(type_scale::CAPTION))
        .text_color(t.text_muted)
        .child(text.into())
}

/// Two-line header label: the column name (with an optional key pill and sort arrow) over
/// its type in mono.
fn header_label(
    t: &AstryxTokens,
    name: &str,
    type_name: &str,
    sort: Option<SortDirection>,
    key: bool,
    right: bool,
) -> Div {
    let arrow = match sort {
        Some(SortDirection::Asc) => Some(IconName::ArrowUp),
        Some(SortDirection::Desc) => Some(IconName::ArrowDown),
        None => None,
    };
    div()
        .flex()
        .flex_col()
        .justify_center()
        .min_w_0()
        .when(right, |el| el.items_end())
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
                        .text_size(px(type_scale::CODE))
                        .line_height(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(name.to_string()),
                )
                .when(key, |el| {
                    el.child(tint_pill(
                        "PK",
                        t.accent_secondary_bg,
                        t.accent_secondary,
                        10.0,
                        14.0,
                        5.0,
                    ))
                })
                .children(arrow.map(|a| lucide(a, 12.0, t.text_secondary))),
        )
        .child(
            div()
                .whitespace_nowrap()
                .font_family(type_scale::MONO_FAMILY)
                .text_size(px(type_scale::CAPTION))
                .line_height(px(14.0))
                .text_color(t.text_muted)
                .child(type_name.to_ascii_lowercase()),
        )
}

/// Header cell body for the SQL result grid: column name over its type.
pub(super) fn grid_header_cell(
    t: &AstryxTokens,
    name: &str,
    type_name: &str,
    sort: Option<SortDirection>,
) -> Div {
    div()
        .w(px(GRID_COL_W))
        .flex_shrink_0()
        .h_full()
        .px(px(10.0))
        .flex()
        .items_center()
        .border_r_1()
        .border_color(t.border_subtle)
        .child(header_label(t, name, type_name, sort, false, false))
}

/// Body cell shell: fixed width, content aligned by value kind.
pub(super) fn grid_cell(t: &AstryxTokens, numeric: bool) -> Div {
    let _ = t;
    div()
        .w(px(GRID_COL_W))
        .flex_shrink_0()
        .h_full()
        .px(px(10.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .when(numeric, |s| s.justify_end())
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
            .text_size(px(10.5))
            .font_weight(FontWeight::MEDIUM)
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
    if is_mono(v) {
        base.font_family(type_scale::MONO_FAMILY)
            .text_size(px(type_scale::CODE))
    } else {
        base.text_size(px(type_scale::LABEL))
    }
}

/// Status-like text values ("paid", "pending", "cancelled") in a `status` or `state` column
/// read as pills: a symbol, the value, and a tint chosen from the word itself. Unknown words
/// get a neutral pill without a symbol; the value is never changed.
fn status_value_pill(t: &AstryxTokens, column: &str, v: &TypedValue) -> Option<Div> {
    let col = column.to_ascii_lowercase();
    if !matches!(col.as_str(), "status" | "state") {
        return None;
    }
    let TypedValue::Text(word) = v else {
        return None;
    };
    if word.is_empty() || word.len() > 18 || word.contains(char::is_whitespace) {
        return None;
    }
    let w = word.to_ascii_lowercase();
    let (symbol, bg, fg) = match w.as_str() {
        "paid" | "done" | "completed" | "complete" | "success" | "succeeded" | "active"
        | "delivered" | "shipped" | "ok" => ("\u{2713} ", t.success_bg, t.success),
        "pending" | "new" | "queued" | "waiting" | "draft" | "processing" => {
            ("\u{25cb} ", t.surface_raised, t.text_secondary)
        }
        "open" => ("\u{25cb} ", t.info_bg, t.info),
        "refunded" | "reversed" => ("\u{21ba} ", t.accent_secondary_bg, t.accent_secondary),
        "cancelled" | "canceled" | "failed" | "error" | "rejected" | "declined" => {
            ("\u{2715} ", t.danger_bg, t.danger)
        }
        "overdue" | "late" | "expired" | "warning" => ("\u{25b3} ", t.warning_bg, t.warning),
        "void" | "inactive" | "archived" | "closed" => {
            ("\u{2013} ", t.surface_raised, t.text_secondary)
        }
        _ => ("", t.surface_raised, t.text_secondary),
    };
    Some(
        tint_pill(format!("{symbol}{word}"), bg, fg, 11.5, 18.0, 8.0)
            .font_weight(FontWeight::MEDIUM),
    )
}

/// Tinted pill: `label` on `bg` in `fg`, at a font size, line height, and side padding.
/// [`tint_pill`] led by a Lucide icon.
pub(super) fn tint_pill_icon(
    icon: IconName,
    label: impl Into<String>,
    bg: Hsla,
    fg: Hsla,
    size: f32,
    line: f32,
    pad: f32,
) -> Div {
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(5.0))
        .h(px(line))
        .px(px(pad))
        .rounded_full()
        .bg(bg)
        .text_size(px(size))
        .line_height(px(line))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .whitespace_nowrap()
        .child(lucide(icon, size, fg))
        .child(label.into())
}

pub(super) fn tint_pill(
    label: impl Into<String>,
    bg: Hsla,
    fg: Hsla,
    size: f32,
    line: f32,
    pad: f32,
) -> Div {
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .h(px(line))
        .px(px(pad))
        .rounded_full()
        .bg(bg)
        .text_size(px(size))
        .line_height(px(line))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .whitespace_nowrap()
        .child(label.into())
}

/// Page-level button following the design: `height` 32 (label 13) or 28 (label 12.5),
/// radius 10, optional leading icon. Destructive is a quiet danger-coloured text button.
/// Callers add `.id()` and, when enabled, `.on_click()`.
pub(super) fn page_button(
    t: &AstryxTokens,
    tone: ButtonTone,
    icon: Option<IconName>,
    label: impl Into<String>,
    height: f32,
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
        ButtonTone::Destructive => (gpui_kit::transparent_black(), t.danger, t.danger_bg),
    };
    let fg = if disabled { t.text_disabled } else { fg };
    let bg = if disabled && tone != ButtonTone::Ghost && tone != ButtonTone::Destructive {
        t.surface_raised
    } else {
        bg
    };
    let small = height < 30.0;
    let el = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .h(px(height))
        .px(px(if small { 10.0 } else { 12.0 }))
        .rounded(px(radii::ELEMENT))
        .bg(bg)
        .whitespace_nowrap()
        .text_size(px(if small {
            type_scale::CODE
        } else {
            type_scale::LABEL
        }))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .children(icon.map(|i| lucide(i, 14.0, fg)))
        .child(label.into());
    if disabled {
        el
    } else {
        el.cursor_pointer().hover(move |s| s.bg(hover))
    }
}

/// Shown beside the commit actions: the draft shortcut never writes to the database.
const SAVE_IS_NOT_COMMIT: &str = "⌘S saves drafts only – it never commits";

/// Soft button with an optional leading icon and a trailing shortcut hint, following the
/// `soft_button` tones. Callers add `.id()` and, when enabled, `.on_click()`.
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

/// SQL keywords coloured by [`sql_runs`].
const SQL_KEYWORDS: &[&str] = &[
    "SELECT",
    "FROM",
    "WHERE",
    "AND",
    "OR",
    "NOT",
    "IN",
    "IS",
    "NULL",
    "AS",
    "ON",
    "JOIN",
    "LEFT",
    "RIGHT",
    "INNER",
    "OUTER",
    "FULL",
    "CROSS",
    "GROUP",
    "BY",
    "ORDER",
    "HAVING",
    "LIMIT",
    "OFFSET",
    "ASC",
    "DESC",
    "DISTINCT",
    "UNION",
    "ALL",
    "WITH",
    "CASE",
    "WHEN",
    "THEN",
    "ELSE",
    "END",
    "INSERT",
    "INTO",
    "VALUES",
    "UPDATE",
    "SET",
    "DELETE",
    "RETURNING",
    "CREATE",
    "TABLE",
    "INDEX",
    "VIEW",
    "ALTER",
    "DROP",
    "TRUNCATE",
    "PRIMARY",
    "KEY",
    "UNIQUE",
    "REFERENCES",
    "DEFAULT",
    "CONSTRAINT",
    "FOREIGN",
    "GENERATED",
    "ALWAYS",
    "IDENTITY",
    "CASCADE",
    "RESTRICT",
    "NO",
    "ACTION",
    "CHECK",
    "INTERVAL",
    "EXPLAIN",
    "ANALYZE",
    "BETWEEN",
    "LIKE",
    "ILIKE",
    "EXISTS",
    "IF",
    "BIGINT",
    "INTEGER",
    "INT",
    "SMALLINT",
    "TEXT",
    "BOOLEAN",
    "TIMESTAMPTZ",
    "TIMESTAMP",
    "VARCHAR",
    "CHAR",
    "NUMERIC",
    "DATE",
    "DATETIME",
    "TINYINT",
    "UNSIGNED",
    "AUTO_INCREMENT",
    "ENGINE",
    "CHARSET",
    "TRUE",
    "FALSE",
    "CURRENT_TIMESTAMP",
    "WITHOUT",
    "ROWID",
];

/// Splits SQL into coloured runs following the SQL palette: keywords, strings, numbers
/// and `$n` / `?` placeholders, function names, comments, and the rest.
pub(super) fn sql_runs(t: &AstryxTokens, sql: &str) -> Vec<(String, Hsla)> {
    let mut out: Vec<(String, Hsla)> = Vec::new();
    let push = |out: &mut Vec<(String, Hsla)>, s: String, c: Hsla| {
        if let Some(last) = out.last_mut()
            && last.1 == c
        {
            last.0.push_str(&s);
            return;
        }
        out.push((s, c));
    };
    let chars: Vec<char> = sql.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '-' && chars.get(i + 1) == Some(&'-') {
            let start = i;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            push(&mut out, chars[start..i].iter().collect(), t.syntax_comment);
        } else if c == '\'' {
            let start = i;
            i += 1;
            while i < chars.len() && chars[i] != '\'' {
                i += 1;
            }
            i = (i + 1).min(chars.len());
            push(&mut out, chars[start..i].iter().collect(), t.syntax_string);
        } else if c.is_ascii_digit() {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            push(&mut out, chars[start..i].iter().collect(), t.syntax_number);
        } else if c == '$' || c == '?' {
            let start = i;
            i += 1;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            push(&mut out, chars[start..i].iter().collect(), t.syntax_number);
        } else if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let colour = if SQL_KEYWORDS.contains(&word.to_ascii_uppercase().as_str()) {
                t.syntax_keyword
            } else if chars[i..].iter().find(|c| !c.is_whitespace()) == Some(&'(') {
                t.syntax_function
            } else {
                t.text_primary
            };
            push(&mut out, word, colour);
        } else {
            push(&mut out, c.to_string(), t.text_primary);
            i += 1;
        }
    }
    out
}

/// SQL as one text run with syntax colours, so it can wrap or end in an ellipsis like plain
/// text.
pub(super) fn sql_text(t: &AstryxTokens, sql: &str) -> gpui_kit::StyledText {
    let mut highlights = Vec::new();
    let mut at = 0;
    for (s, c) in sql_runs(t, sql) {
        let end = at + s.len();
        highlights.push((
            at..end,
            gpui_kit::HighlightStyle {
                color: Some(c),
                ..Default::default()
            },
        ));
        at = end;
    }
    gpui_kit::StyledText::new(sql.to_string()).with_highlights(highlights)
}

/// A bound parameter as a short SQL-like literal for the pending-change preview.
fn param_literal(v: &TypedValue) -> String {
    match v {
        TypedValue::Null => "NULL".to_string(),
        TypedValue::Default => "DEFAULT".to_string(),
        v if is_numeric(v) => v.display_truncated(32),
        TypedValue::Bool(b) => b.to_string(),
        v => format!("'{}'", v.display_truncated(32)),
    }
}

/// "was …" caption for a staged edit: the original value of the first changed column.
fn was_caption(edit: &PendingEdit) -> Option<String> {
    match &edit.op {
        EditOp::Update {
            original_values, ..
        } => original_values
            .first()
            .map(|(_, v)| format!("was {}", param_literal(v))),
        EditOp::Delete { .. } => Some("deletes the row".to_string()),
        EditOp::Insert { .. } => Some("new row".to_string()),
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

/// Thousands separators for row counts in the footer ("12,480").
fn group_thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Footer summary of the visible page: `Rows 1–50 · 38 ms`, with the total only when the
/// page is known to be the last one (no row count is guessed).
fn rows_caption(offset: usize, shown: usize, has_more: bool, elapsed_ms: u64) -> String {
    if shown == 0 {
        return format!("No rows · {elapsed_ms} ms");
    }
    let first = offset + 1;
    let last = offset + shown;
    if has_more {
        format!(
            "Rows {}–{} · {elapsed_ms} ms",
            group_thousands(first),
            group_thousands(last)
        )
    } else {
        format!(
            "Rows {}–{} of {} · {elapsed_ms} ms",
            group_thousands(first),
            group_thousands(last),
            group_thousands(last)
        )
    }
}

/// How a sort reads in the footer: newest/oldest first for times, otherwise the direction.
fn sort_phrase(type_name: &str, dir: SortDirection) -> &'static str {
    let t = type_name.to_ascii_lowercase();
    let temporal = t.contains("time") || t.contains("date");
    match (temporal, dir) {
        (true, SortDirection::Desc) => "newest first",
        (true, SortDirection::Asc) => "oldest first",
        (false, SortDirection::Desc) => "descending",
        (false, SortDirection::Asc) => "ascending",
    }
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
            .items_end()
            .gap(px(2.0))
            .flex_shrink_1()
            .min_w_0()
            .h_full()
            .overflow_x_scroll();

        for tab in &self.vm.tabs {
            let tid = tab.id;
            let active = self.vm.active_tab_id == Some(tid);
            let group = SharedString::from(format!("tab-group-{tid}"));
            let profile = self.vm.profiles.iter().find(|p| p.id == tab.profile_id);
            let prod_lock = profile
                .is_some_and(|p| p.readonly && p.environment == Environment::Production)
                && tab.kind != TabKind::Sql;
            let icon = match tab.kind {
                TabKind::Sql => IconName::FileCode,
                TabKind::Structure => IconName::List,
                _ => IconName::Table,
            };
            let fg = if active {
                t.text_primary
            } else {
                t.text_secondary
            };
            let label: AnyElement = match tab.kind {
                TabKind::Sql => div()
                    .max_w(px(220.0))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(tab.title.clone())
                    .into_any_element(),
                TabKind::Structure => div()
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .child(
                        div()
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::CODE))
                            .child(tab.table.clone().unwrap_or_else(|| tab.title.clone())),
                    )
                    .child("\u{00a0}\u{00b7} structure")
                    .into_any_element(),
                _ => div()
                    .max_w(px(220.0))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .font_family(type_scale::MONO_FAMILY)
                    .text_size(px(type_scale::CODE))
                    .child(tab.table.clone().unwrap_or_else(|| tab.title.clone()))
                    .into_any_element(),
            };

            let close = div()
                .id(SharedString::from(format!("tab-close-{tid}")))
                .flex()
                .items_center()
                .justify_center()
                .size(px(20.0))
                .rounded(px(radii::INNER))
                .hover(move |s| s.bg(hover))
                .when(!active, |el| {
                    el.w_0()
                        .overflow_hidden()
                        .group_hover(group.clone(), |s| s.w(px(20.0)))
                })
                .child(lucide(IconName::X, 12.0, t.text_muted))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.vm.tabs.retain(|t| t.id != tid);
                    if this.vm.active_tab_id == Some(tid) {
                        this.vm.active_tab_id = this.vm.tabs.last().map(|t| t.id);
                    }
                    cx.notify();
                }));

            tabs_row = tabs_row.child(
                div()
                    .id(SharedString::from(format!("tab-sel-{tid}")))
                    .group(group.clone())
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .h(px(TAB_H))
                    .pl(px(12.0))
                    .pr(px(if active { 8.0 } else { 2.0 }))
                    .rounded_tl(px(radii::ELEMENT))
                    .rounded_tr(px(radii::ELEMENT))
                    .cursor_pointer()
                    .text_size(px(type_scale::BODY))
                    .text_color(fg)
                    .when(active, |el| {
                        el.mb(px(-1.0))
                            .bg(t.surface)
                            .border_t_1()
                            .border_l_1()
                            .border_r_1()
                            .border_color(t.border)
                            .font_weight(FontWeight::MEDIUM)
                    })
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
                    .child(lucide(icon, 14.0, t.text_muted))
                    .child(label)
                    .when(prod_lock, |el| {
                        el.child(lucide(IconName::Lock, 12.0, t.prod_fg))
                    })
                    .when(tab.dirty && tab.kind == TabKind::Sql, |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .size(px(7.0))
                                .rounded_full()
                                .bg(t.text_secondary),
                        )
                    })
                    .child(close),
            );
        }

        if let Some(pid) = self.vm.selected_profile_id {
            tabs_row = tabs_row.child(
                icon_button_base(t, false)
                    .id("tab-add-sql")
                    .size(px(28.0))
                    .ml(px(2.0))
                    .mb(px(3.0))
                    .rounded(px(radii::ELEMENT))
                    .child(lucide(IconName::Plus, 14.0, t.text_secondary))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_new_sql_tab(pid, window, cx);
                    })),
            );
        }

        // Right side: where the active canvas points.
        let crumb: Option<AnyElement> = self.active_tab().map(|tab| {
            let pname = self
                .vm
                .profiles
                .iter()
                .find(|p| p.id == tab.profile_id)
                .map(|p| p.name.clone())
                .unwrap_or_default();
            match (tab.kind, tab.namespace.as_ref(), tab.table.as_ref()) {
                (TabKind::Sql, _, _) => div()
                    .text_size(px(type_scale::SMALL))
                    .text_color(t.text_muted)
                    .child(if tab.dirty {
                        "Draft \u{00b7} not saved"
                    } else {
                        "Draft saved"
                    })
                    .into_any_element(),
                (_, Some(ns), Some(table)) => div()
                    .font_family(type_scale::MONO_FAMILY)
                    .text_size(px(type_scale::SMALL))
                    .text_color(t.text_muted)
                    .whitespace_nowrap()
                    .child(format!("{pname} \u{203a} {ns}.{table}"))
                    .into_any_element(),
                _ => div().into_any_element(),
            }
        });

        let tab_strip = div()
            .flex()
            .flex_shrink_0()
            .items_end()
            .gap(px(12.0))
            .h(px(TAB_STRIP_H))
            .px(px(10.0))
            .bg(t.surface)
            .border_b_1()
            .border_color(t.border)
            .child(tabs_row)
            .child(div().flex_1())
            .children(crumb.map(|c| div().h_full().flex().items_center().child(c)));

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
        let row_h = data_row_height(self.vm.settings.density);
        let pending_count = tab.pending_edits.len();
        let profile = self.vm.profiles.iter().find(|p| p.id == pid);
        let env = profile.map(|p| p.environment);
        let read_only = profile.is_some_and(|p| p.readonly);
        let is_prod = env == Some(Environment::Production);
        let profile_name = profile.map(|p| p.name.clone()).unwrap_or_default();
        let engine = profile.map(|p| p.engine).unwrap_or(EngineKind::Postgres);
        let no_stable_key = tab
            .table_meta
            .as_ref()
            .is_some_and(|m| m.stable_key_columns().is_none());
        let ns = tab.namespace.clone().unwrap_or_else(|| "main".to_string());
        let table = tab.table.clone().unwrap_or_default();
        let filter_text = self.filter_input.read(cx).value().trim().to_string();
        let loading = tab.browse_page.is_none();
        let pk_cols: Vec<String> = tab
            .table_meta
            .as_ref()
            .map(|m| m.primary_key_columns.clone())
            .unwrap_or_default();

        // Toolbar: WHERE filter, Refresh, Export (CSV | JSON), and Ask about this table.
        let ask_ns = ns.clone();
        let ask_table = table.clone();
        let raised = t.surface_raised;
        let hover = t.surface_hover;
        let export_seg = |id: &'static str, label: &'static str, last: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .h_full()
                .pl(px(10.0))
                .pr(px(if last { 12.0 } else { 10.0 }))
                .border_l_1()
                .border_color(t.border)
                .text_size(px(type_scale::CODE))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if loading {
                    t.text_disabled
                } else {
                    t.text_primary
                })
                .when(!loading, |el| {
                    el.cursor_pointer().hover(move |s| s.bg(hover))
                })
                .child(label)
        };
        let ask_fg = if loading {
            t.text_disabled
        } else {
            t.text_primary
        };
        let toolbar = div()
            .flex()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .px(px(12.0))
            .py(px(10.0))
            .when(loading, |el| el.opacity(0.55))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w(px(280.0))
                    .items_center()
                    .gap(px(8.0))
                    .h(px(sizes::ELEMENT_MD))
                    .px(px(10.0))
                    .rounded(px(radii::ELEMENT))
                    .bg(t.sunken)
                    .border_1()
                    .border_color(t.border)
                    .child(lucide(IconName::Funnel, 14.0, t.text_muted))
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::SMALL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.syntax_keyword)
                            .child("WHERE"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::CODE))
                            .child(
                                Input::new(&self.filter_input)
                                    .appearance(false)
                                    .disabled(loading)
                                    .px_0()
                                    .text_size(px(type_scale::CODE)),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(type_scale::CAPTION))
                            .text_color(t.text_muted)
                            .child("\u{21a9} to apply"),
                    ),
            )
            .child(
                page_button(
                    t,
                    ButtonTone::Secondary,
                    Some(IconName::RefreshCw),
                    "Refresh",
                    sizes::ELEMENT_MD,
                    false,
                )
                .id("grid-refresh")
                .when(!loading, |el| {
                    el.on_click(cx.listener(move |this, _, _, cx| {
                        this.reload_table_tab(tid, cx);
                    }))
                }),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .h(px(sizes::ELEMENT_MD))
                    .rounded(px(radii::ELEMENT))
                    .bg(raised)
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .pl(px(12.0))
                            .pr(px(8.0))
                            .text_size(px(type_scale::LABEL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_secondary)
                            .child(lucide(IconName::Download, 14.0, t.text_secondary))
                            .child("Export"),
                    )
                    .child(
                        export_seg("grid-export-csv", "CSV", false).when(!loading, |el| {
                            el.on_click(cx.listener(|this, _, _, cx| {
                                this.export_active_table(ExportFormat::Csv, cx);
                            }))
                        }),
                    )
                    .child(
                        export_seg("grid-export-json", "JSON", true).when(!loading, |el| {
                            el.on_click(cx.listener(|this, _, _, cx| {
                                this.export_active_table(ExportFormat::JsonArray, cx);
                            }))
                        }),
                    ),
            )
            .child(
                div()
                    .id("grid-ask-table")
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(6.0))
                    .h(px(sizes::ELEMENT_MD))
                    .pl(px(12.0))
                    .pr(px(14.0))
                    .rounded_full()
                    .border_1()
                    .border_color(t.border)
                    .bg(t.surface)
                    .when(!loading, |el| el.shadow(t.shadow_low()))
                    .text_size(px(type_scale::LABEL))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ask_fg)
                    .child(lucide(
                        IconName::Sparkle,
                        14.0,
                        if loading {
                            t.text_disabled
                        } else {
                            t.accent_secondary
                        },
                    ))
                    .child("Ask about this table")
                    .when(!loading, |el| {
                        el.cursor_pointer()
                            .hover(move |s| s.bg(hover))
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
                            }))
                    }),
            )
            .when(pending_count > 0 && !tab.show_pending_panel, |el| {
                el.child(
                    div()
                        .id("grid-review-pending")
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(6.0))
                        .h(px(sizes::ELEMENT_MD))
                        .px(px(12.0))
                        .rounded(px(radii::ELEMENT))
                        .bg(t.warning_bg)
                        .cursor_pointer()
                        .text_size(px(type_scale::LABEL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.warning)
                        .child(format!(
                            "\u{25b3} {pending_count} pending change{}",
                            if pending_count == 1 { "" } else { "s" }
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                                t.show_pending_panel = true;
                            }
                            cx.notify();
                        })),
                )
            });

        // State banners: production lock, no stable key, and large OFFSET.
        let mut banners: Vec<AnyElement> = Vec::new();
        if read_only {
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
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(radii::CONTAINER))
                    .bg(bg)
                    .child(div().pt(px(2.0)).child(lucide(IconName::Lock, 16.0, fg)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(type_scale::BODY))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(if is_prod {
                                        format!(
                                            "\u{25a0} {profile_name} is read-only. Editing is turned off for production profiles."
                                        )
                                    } else {
                                        format!(
                                            "{profile_name} is read-only. Editing is turned off for this profile."
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::CODE))
                                    .text_color(t.text_secondary)
                                    .child(if is_prod {
                                        "You can still browse, filter, and export. Changes go through a reviewed SQL tab on a non-production profile."
                                    } else {
                                        "You can still browse, filter, and export."
                                    }),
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

        // Grid columns: from the loaded page, or the table metadata while loading.
        let columns: Vec<ColumnMeta> = match (&tab.browse_page, &tab.table_meta) {
            (Some(page), _) => page.columns.clone(),
            (None, Some(meta)) => meta
                .columns
                .iter()
                .map(|c| ColumnMeta {
                    name: c.name.clone(),
                    type_name: c.data_type.clone(),
                    nullable: Some(c.nullable),
                })
                .collect(),
            (None, None) => Vec::new(),
        };
        let widths: Vec<f32> = columns
            .iter()
            .map(|c| data_col_width(c, pk_cols.contains(&c.name)))
            .collect();
        let total_w = GRID_GUTTER_W + widths.iter().sum::<f32>();
        let skel_widths = widths.clone();
        let ncols = columns.len();
        let cell_shell = move |c_idx: usize, right: bool| {
            let w = widths.get(c_idx).copied().unwrap_or(GRID_COL_W);
            let last = c_idx + 1 == ncols;
            div()
                .flex_shrink_0()
                .when(last, |el| el.flex_1())
                .w(px(w))
                .min_w(px(w))
                .h_full()
                .px(px(10.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .when(right, |s| s.justify_end())
                .overflow_hidden()
                .whitespace_nowrap()
        };

        let header_hover = t.surface_hover;
        let mut hdr = div()
            .flex()
            .flex_shrink_0()
            .w_full()
            .h(px(DATA_HEADER_H))
            .bg(t.sunken)
            .border_b_1()
            .border_color(t.border)
            .child(grid_gutter(t, "#"));
        for (c_idx, col) in columns.iter().enumerate() {
            let col_name = col.name.clone();
            let sort = match &tab.sort_by {
                Some((c, dir)) if c == &col_name => Some(*dir),
                _ => None,
            };
            let next_dir = match sort {
                Some(SortDirection::Asc) => SortDirection::Desc,
                _ => SortDirection::Asc,
            };
            let right = numeric_type(&col.type_name);
            hdr = hdr.child(
                cell_shell(c_idx, right)
                    .id(SharedString::from(format!("sort-{tid}-{c_idx}")))
                    .border_r_1()
                    .border_color(t.border_subtle)
                    .cursor_pointer()
                    .hover(move |s| s.bg(header_hover))
                    .child(header_label(
                        t,
                        &col.name,
                        &col.type_name,
                        sort,
                        pk_cols.contains(&col.name),
                        right,
                    ))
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
            .w_full()
            .overflow_y_scroll();

        if let Some(ref page) = tab.browse_page {
            let staged = staged_cells(&page.columns, &page.rows, tab.pending_edits.items());
            if page.rows.is_empty() {
                body = body.child(
                    div()
                        .w(px(total_w.min(560.0)))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(6.0))
                        .py(px(40.0))
                        .child(lucide(IconName::Table, 20.0, t.text_secondary))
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
                let row_selected = tab.selected_cell.is_some_and(|(r, _)| r == r_idx);
                let hover = t.surface_hover;
                let mut r_el = div()
                    .flex()
                    .flex_shrink_0()
                    .w_full()
                    .h(px(row_h))
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .hover(move |s| s.bg(hover))
                    .child(
                        grid_gutter(t, row_num.to_string())
                            .bg(if row_selected {
                                t.surface_raised
                            } else {
                                t.sunken
                            })
                            .text_color(if row_selected {
                                t.text_primary
                            } else {
                                t.text_muted
                            }),
                    );

                for (c_idx, cell) in row.cells.iter().enumerate() {
                    let selected = tab.selected_cell == Some((r_idx, c_idx));
                    let staged_val = staged.get(&(r_idx, c_idx));
                    let shown = staged_val.unwrap_or(cell);
                    let full = cell.display_full();
                    let right = page
                        .columns
                        .get(c_idx)
                        .is_some_and(|c| numeric_type(&c.type_name))
                        || is_numeric(shown);

                    let cell_el = cell_shell(c_idx, right)
                        .id(SharedString::from(format!("cell-{tid}-{r_idx}-{c_idx}")))
                        .cursor_pointer()
                        .when(staged_val.is_some() && !selected, |s| s.bg(t.warning_bg))
                        .when(selected, |s| {
                            s.bg(t.selection)
                                .border_2()
                                .border_color(t.focus_ring)
                                .rounded(px(4.0))
                        })
                        .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                            if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                                t.selected_cell = Some((r_idx, c_idx));
                            }
                            if ev.click_count() >= 2 {
                                with_data_ui(|ui| ui.inspecting = Some(tid));
                                this.vm.show_inspector = true;
                            }
                            this.cell_edit_input.update(cx, |inp, cx| {
                                inp.set_value(full.clone(), window, cx);
                            });
                            cx.notify();
                        }))
                        .child(
                            page.columns
                                .get(c_idx)
                                .and_then(|c| status_value_pill(t, &c.name, shown))
                                .unwrap_or_else(|| grid_value(t, shown)),
                        )
                        .when(staged_val.is_some(), |el| {
                            el.child(lucide(IconName::Pencil, 12.0, t.warning))
                        });
                    r_el = r_el.child(cell_el);
                }
                body = body.child(r_el);
            }
        } else {
            // Loading: skeleton bars where rows will appear.
            const BAR_W: [f32; 7] = [0.6, 0.55, 0.7, 0.4, 0.58, 0.36, 0.82];
            for i in 0..14usize {
                let mut r_el = div()
                    .flex()
                    .flex_shrink_0()
                    .w_full()
                    .h(px(row_h))
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .opacity((1.0 - i as f32 * 0.05).max(0.35))
                    .child(
                        div()
                            .w(px(GRID_GUTTER_W))
                            .flex_shrink_0()
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_end()
                            .px(px(10.0))
                            .border_r_1()
                            .border_color(t.border)
                            .child(div().w(px(14.0)).h(px(8.0)).rounded_full().bg(raised)),
                    );
                for (c_idx, col) in columns.iter().enumerate() {
                    let w = skel_widths.get(c_idx).copied().unwrap_or(GRID_COL_W);
                    let frac = BAR_W[c_idx % BAR_W.len()];
                    let frac = if c_idx == 2 && i % 3 == 0 { 0.44 } else { frac };
                    r_el = r_el.child(
                        cell_shell(c_idx, numeric_type(&col.type_name)).child(
                            div()
                                .w(px(((w - 20.0) * frac).max(12.0)))
                                .h(px(10.0))
                                .rounded_full()
                                .bg(raised),
                        ),
                    );
                }
                body = body.child(r_el);
            }
        }

        let grid_card = div()
            .flex_1()
            .min_h_0()
            .mx(px(12.0))
            .rounded(px(radii::CONTAINER))
            .border_1()
            .border_color(t.border)
            .overflow_hidden()
            .child(
                div()
                    .id(SharedString::from(format!("grid-x-{tid}")))
                    .size_full()
                    .overflow_x_scroll()
                    .child(
                        div()
                            .min_w(px(total_w))
                            .w_full()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(hdr)
                            .child(body),
                    ),
            );

        // Footer: rows, timing, sort, and paging.
        let can_prev = tab.page_offset > 0;
        let can_next = tab.browse_page.as_ref().is_some_and(|p| p.has_more);
        let sort_note = tab.sort_by.as_ref().map(|(c, dir)| {
            let ty = columns
                .iter()
                .find(|m| &m.name == c)
                .map(|m| m.type_name.clone())
                .unwrap_or_default();
            (c.clone(), sort_phrase(&ty, *dir))
        });
        let footer_left: AnyElement = match tab.browse_page.as_ref() {
            Some(page) => {
                let capped = page.rows.len() > GRID_RENDER_CAP;
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .min_w_0()
                    .child(
                        div()
                            .font_family(type_scale::MONO_FAMILY)
                            .text_size(px(type_scale::SMALL))
                            .whitespace_nowrap()
                            .child(rows_caption(
                                page.page_offset,
                                page.rows.len(),
                                page.has_more,
                                page.elapsed_ms,
                            )),
                    )
                    .when(capped, |el| {
                        el.child(div().text_color(t.text_muted).child("\u{00b7}"))
                            .child(
                                div()
                                    .text_color(t.text_muted)
                                    .whitespace_nowrap()
                                    .child(format!("Showing the first {GRID_RENDER_CAP}")),
                            )
                    })
                    .children(sort_note.map(|(c, phrase)| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(div().text_color(t.text_muted).child("\u{00b7}"))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .whitespace_nowrap()
                                    .text_color(t.text_muted)
                                    .child("Sorted by\u{00a0}")
                                    .child(div().font_family(type_scale::MONO_FAMILY).child(c))
                                    .child(format!(", {phrase}")),
                            )
                    }))
                    .into_any_element()
            }
            None => div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .min_w_0()
                .child(lucide(IconName::LoaderCircle, 14.0, t.info))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .whitespace_nowrap()
                        .child("Loading rows\u{2026} Fetching the first page of\u{00a0}")
                        .child(
                            div()
                                .font_family(type_scale::MONO_FAMILY)
                                .child(format!("{ns}.{table}")),
                        )
                        .child("\u{00a0}from the server."),
                )
                .into_any_element(),
        };
        let prev_fg = if can_prev {
            t.text_primary
        } else {
            t.text_disabled
        };
        let next_fg = if can_next {
            t.text_primary
        } else {
            t.text_disabled
        };
        let footer = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(12.0))
            .h(px(44.0))
            .pl(px(16.0))
            .pr(px(12.0))
            .text_size(px(type_scale::SMALL))
            .text_color(t.text_secondary)
            .child(footer_left)
            .child(div().flex_1())
            .child(
                div()
                    .id("page-prev")
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(4.0))
                    .h(px(28.0))
                    .pl(px(6.0))
                    .pr(px(10.0))
                    .rounded(px(radii::ELEMENT))
                    .text_size(px(type_scale::CODE))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(prev_fg)
                    .child(lucide(IconName::ChevronLeft, 14.0, prev_fg))
                    .child("Prev")
                    .when(can_prev, |el| {
                        el.cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                                    t.page_offset = t.page_offset.saturating_sub(t.page_size);
                                }
                                this.reload_table_tab(tid, cx);
                            }))
                    }),
            )
            .child(
                div()
                    .id("page-next")
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(4.0))
                    .h(px(28.0))
                    .pl(px(10.0))
                    .pr(px(6.0))
                    .rounded(px(radii::ELEMENT))
                    .bg(raised)
                    .text_size(px(type_scale::CODE))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(next_fg)
                    .child("Next")
                    .child(lucide(IconName::ChevronRight, 14.0, next_fg))
                    .when(can_next, |el| {
                        el.cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                                    t.page_offset += t.page_size;
                                }
                                this.reload_table_tab(tid, cx);
                            }))
                    }),
            );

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
                    .px(px(12.0))
                    .pt(px(10.0))
                    .children(banners),
            );
        }
        grid_area = grid_area.child(toolbar).child(grid_card);
        if tab.show_pending_panel && !tab.pending_edits.is_empty() {
            grid_area = grid_area.child(self.render_pending_drawer(t, tab, engine, read_only, cx));
        }
        grid_area = grid_area.child(footer);

        let inspecting = with_data_ui(|ui| ui.inspecting == Some(tid));
        let inspector = (self.vm.show_inspector && inspecting && !loading)
            .then(|| self.render_cell_inspector(t, tab, read_only, no_stable_key, cx));

        div()
            .flex()
            .size_full()
            .overflow_hidden()
            .bg(t.surface)
            .child(grid_area)
            .children(inspector)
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
        let hover = t.surface_hover;

        let mut list = div()
            .id(SharedString::from(format!("pending-list-{tid}")))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .px(px(12.0))
            .max_h(px(220.0))
            .overflow_y_scroll();
        match previews {
            Ok(previews) => {
                for (idx, (_, stmt)) in previews.iter().enumerate() {
                    let edit = tab.pending_edits.items().get(idx);
                    let conflict = edit.and_then(|e| e.conflict.clone());
                    let n_params = stmt.params.len();
                    let params = stmt
                        .params
                        .iter()
                        .enumerate()
                        .map(|(i, v)| format!("${} = {}", i + 1, param_literal(v)))
                        .collect::<Vec<_>>()
                        .join(" \u{00b7} ");
                    let sql = sql_text(t, stmt.sql.trim());
                    list = list.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .px(px(10.0))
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
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .size(px(20.0))
                                            .rounded_full()
                                            .bg(t.warning_bg)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(px(type_scale::CAPTION))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.warning)
                                            .child((idx + 1).to_string()),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .font_family(type_scale::MONO_FAMILY)
                                                    .text_size(px(type_scale::CODE))
                                                    .line_height(px(18.0))
                                                    .child(sql),
                                            )
                                            .when(!params.is_empty(), |el| {
                                                el.child(
                                                    div()
                                                        .font_family(type_scale::MONO_FAMILY)
                                                        .text_size(px(11.5))
                                                        .line_height(px(16.0))
                                                        .text_color(t.text_muted)
                                                        .overflow_hidden()
                                                        .whitespace_nowrap()
                                                        .text_ellipsis()
                                                        .child(params),
                                                )
                                            }),
                                    )
                                    .child(tint_pill(
                                        format!(
                                            "{n_params} param{}",
                                            if n_params == 1 { "" } else { "s" }
                                        ),
                                        t.surface_raised,
                                        t.text_secondary,
                                        type_scale::CAPTION,
                                        18.0,
                                        8.0,
                                    ))
                                    .children(edit.and_then(was_caption).map(|w| {
                                        div()
                                            .flex_shrink_0()
                                            .text_size(px(type_scale::SMALL))
                                            .text_color(t.text_muted)
                                            .child(w)
                                    })),
                            )
                            .children(conflict.map(|c| {
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .pl(px(30.0))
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

        let header = div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .pt(px(10.0))
            .pb(px(8.0))
            .pl(px(14.0))
            .pr(px(12.0))
            .child(tint_pill(
                "\u{25b3} Not committed",
                t.warning_bg,
                t.warning,
                11.5,
                20.0,
                8.0,
            ))
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(type_scale::HEADING_3))
                    .line_height(px(20.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_primary)
                    .child(format!(
                        "{count} pending change{}",
                        if count == 1 { "" } else { "s" }
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(type_scale::SMALL))
                    .text_color(t.text_muted)
                    .child("Staged locally, not committed. Parameterised SQL below."),
            )
            .child(
                div()
                    .id("pending-hide")
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .size(px(28.0))
                    .rounded(px(radii::ELEMENT))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .child(lucide(IconName::ChevronDown, 14.0, t.text_secondary))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                            t.show_pending_panel = false;
                        }
                        cx.notify();
                    })),
            );

        let actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .pt(px(10.0))
            .pb(px(12.0))
            .pl(px(14.0))
            .pr(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(type_scale::SMALL))
                    .text_color(t.text_secondary)
                    .child(lucide(IconName::Keyboard, 14.0, t.text_secondary))
                    .child(SAVE_IS_NOT_COMMIT),
            )
            .child(div().flex_1())
            .child(
                page_button(
                    t,
                    ButtonTone::Secondary,
                    Some(IconName::Undo2),
                    "Undo last",
                    sizes::ELEMENT_MD,
                    false,
                )
                .id("pending-undo")
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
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
                page_button(
                    t,
                    ButtonTone::Destructive,
                    None,
                    "Discard all",
                    sizes::ELEMENT_MD,
                    false,
                )
                .id("pending-discard")
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(t) = this.vm.tabs.iter_mut().find(|t| t.id == tid) {
                        t.pending_edits.discard_all();
                        t.show_pending_panel = false;
                        t.dirty = false;
                    }
                    cx.notify();
                })),
            )
            .child(
                page_button(
                    t,
                    ButtonTone::Primary,
                    Some(IconName::Check),
                    "Commit changes",
                    sizes::ELEMENT_MD,
                    read_only,
                )
                .px(px(14.0))
                .font_weight(FontWeight::SEMIBOLD)
                .id("pending-commit")
                .when(!read_only, |el| {
                    el.on_click(cx.listener(|this, _, _, cx| {
                        this.commit_active_pending_edits(cx);
                    }))
                }),
            );

        div()
            .flex_shrink_0()
            .mt(px(10.0))
            .mx(px(12.0))
            .flex()
            .flex_col()
            .rounded(px(radii::CONTAINER))
            .bg(t.popover)
            .border_1()
            .border_color(t.border)
            .shadow(t.shadow_med())
            .child(header)
            .child(list)
            .child(actions)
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
                            .on_click(cx.listener(|_, _, _, cx| {
                                with_data_ui(|ui| ui.inspecting = None);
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
                    .child(lucide(IconName::Table, 20.0, tokens.text_primary)),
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

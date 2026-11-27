//! Grok × Muse Neon GPUI primitives for Database Studio.
//!
//! Accessibility rule: never rely on color alone — every status/environment indicator
//! includes explicit text, shape/symbol, and luminous contrast borders.

use ds_domain::{DiagnosticStageResult, Environment, StageOutcome, TypedValue};
use gpui_kit::{Div, FontWeight, ParentElement as _, Styled as _, div, px};

use crate::tokens::{AstryxTokens, radii};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticTone {
    Neutral,
    Accent,
    Violet,
    Success,
    Warning,
    Danger,
}

pub fn env_badge(tokens: &AstryxTokens, env: Environment) -> Div {
    let (bg, fg, border, prefix) = match env {
        Environment::Production => (tokens.prod_bg, tokens.prod_fg, tokens.prod_border, "▲ "),
        Environment::Staging => (tokens.warning_bg, tokens.warning, tokens.warning, "◆ "),
        Environment::Dev => (tokens.selection, tokens.accent, tokens.accent, "● "),
        Environment::Local => (
            tokens.accent_secondary_bg,
            tokens.accent_secondary,
            tokens.accent_secondary,
            "◇ ",
        ),
    };
    div()
        .flex_shrink_0()
        .px(px(7.0))
        .py(px(1.5))
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_size(px(9.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .child(format!("{prefix}{}", env.label()))
}

pub fn status_pill(tokens: &AstryxTokens, label: impl Into<String>, tone: SemanticTone) -> Div {
    let (bg, fg, border) = match tone {
        SemanticTone::Neutral => (tokens.surface_raised, tokens.text_secondary, tokens.border),
        SemanticTone::Accent => (tokens.selection, tokens.accent, tokens.accent),
        SemanticTone::Violet => (
            tokens.accent_secondary_bg,
            tokens.accent_secondary,
            tokens.accent_secondary,
        ),
        SemanticTone::Success => (tokens.success_bg, tokens.success, tokens.success),
        SemanticTone::Warning => (tokens.warning_bg, tokens.warning, tokens.warning),
        SemanticTone::Danger => (tokens.danger_bg, tokens.danger, tokens.danger),
    };
    div()
        .flex_shrink_0()
        .px(px(8.0))
        .py(px(2.0))
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_size(px(10.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .child(label.into())
}

pub fn section_header(tokens: &AstryxTokens, title: impl Into<String>) -> Div {
    div()
        .text_size(px(10.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.text_muted)
        .py(px(2.0))
        .child(title.into().to_uppercase())
}

pub fn keycap(tokens: &AstryxTokens, shortcut: impl Into<String>) -> Div {
    div()
        .flex_shrink_0()
        .px(px(6.0))
        .py(px(2.0))
        .rounded(px(radii::SM))
        .bg(tokens.surface_raised)
        .border_1()
        .border_color(tokens.border)
        .font_family("SF Mono")
        .text_size(px(10.0))
        .text_color(tokens.accent)
        .child(shortcut.into())
}

/// Muse-style floating obsidian card with crisp hairline border.
pub fn card_surface(tokens: &AstryxTokens) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .p(px(16.0))
        .rounded(px(radii::LG))
        .bg(tokens.surface)
        .border_1()
        .border_color(tokens.border)
}

pub fn state_banner(
    tokens: &AstryxTokens,
    tone: SemanticTone,
    title: impl Into<String>,
    body: impl Into<String>,
    remediation: Option<String>,
) -> Div {
    let (bg, fg, border) = match tone {
        SemanticTone::Neutral => (tokens.surface, tokens.text_primary, tokens.border),
        SemanticTone::Accent => (tokens.selection, tokens.accent, tokens.accent),
        SemanticTone::Violet => (
            tokens.accent_secondary_bg,
            tokens.accent_secondary,
            tokens.accent_secondary,
        ),
        SemanticTone::Success => (tokens.success_bg, tokens.success, tokens.success),
        SemanticTone::Warning => (tokens.warning_bg, tokens.warning, tokens.warning),
        SemanticTone::Danger => (tokens.danger_bg, tokens.danger, tokens.danger),
    };

    let mut box_el = div()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .px(px(14.0))
        .py(px(11.0))
        .rounded(px(radii::LG))
        .bg(bg)
        .border_1()
        .border_color(border)
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .child(title.into()),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(tokens.text_primary)
                .child(body.into()),
        );

    if let Some(rem) = remediation {
        box_el = box_el.child(
            div()
                .text_size(px(11.5))
                .text_color(tokens.text_secondary)
                .child(format!("Remediation: {rem}")),
        );
    }
    box_el
}

pub fn diagnostic_stage_row(tokens: &AstryxTokens, stage: &DiagnosticStageResult) -> Div {
    let (badge, tone) = match stage.outcome {
        StageOutcome::Pending => ("PENDING", SemanticTone::Neutral),
        StageOutcome::Running => ("RUNNING", SemanticTone::Accent),
        StageOutcome::Passed => ("PASS", SemanticTone::Success),
        StageOutcome::Warning => ("WARN", SemanticTone::Warning),
        StageOutcome::Failed => ("FAIL", SemanticTone::Danger),
        StageOutcome::Skipped => ("SKIP", SemanticTone::Neutral),
    };

    let mut row = div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .px(px(14.0))
        .py(px(11.0))
        .rounded(px(radii::LG))
        .bg(tokens.surface)
        .border_1()
        .border_color(tokens.border)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(status_pill(tokens, badge, tone))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_primary)
                                .child(stage.title.clone()),
                        ),
                )
                .child(
                    div()
                        .font_family("SF Mono")
                        .text_size(px(11.0))
                        .text_color(tokens.accent)
                        .child(format!("{} ms", stage.duration_ms)),
                ),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(tokens.text_secondary)
                .child(stage.summary.clone()),
        );

    if let Some(ref rem) = stage.remediation {
        row = row.child(
            div()
                .text_size(px(11.5))
                .text_color(tokens.warning)
                .child(format!("Action: {rem}")),
        );
    }
    row
}

pub fn cell_inspector_panel(tokens: &AstryxTokens, column_name: &str, value: &TypedValue) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .p(px(12.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.text_primary)
                        .child(column_name.to_string()),
                )
                .child(status_pill(
                    tokens,
                    value.type_label(),
                    SemanticTone::Violet,
                )),
        )
        .child(
            div()
                .p(px(10.0))
                .rounded(px(radii::MD))
                .bg(tokens.canvas)
                .border_1()
                .border_color(tokens.border)
                .font_family("SF Mono")
                .text_size(px(11.5))
                .text_color(if value.is_null() {
                    tokens.text_muted
                } else {
                    tokens.text_primary
                })
                .child(value.display_full()),
        )
}

//! Aurora GPUI primitives for Database Studio.
//!
//! Pill buttons and chips, segmented tabs on a `soft` track, tinted status pills, cards with
//! a 1 pt `line` ring, pastel identity tiles, and calm notes. Accessibility rule: never rely
//! on colour alone, so every status or environment indicator carries text and a Lucide
//! icon as well as a tint.

use ds_domain::{DiagnosticStageResult, Environment, StageOutcome, TypedValue};
use gpui_kit::assets::IconName;
use gpui_kit::{
    Div, FontWeight, Hsla, InteractiveElement as _, ParentElement as _, Styled as _, div, px, svg,
};

use crate::tokens::{AstryxTokens, Tint, radii, sizes, type_scale};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticTone {
    Neutral,
    Accent,
    Violet,
    Success,
    Warning,
    Danger,
}

/// Background and foreground for a tinted tone.
pub fn tone_colours(tokens: &AstryxTokens, tone: SemanticTone) -> (Hsla, Hsla) {
    match tone {
        SemanticTone::Neutral => (tokens.surface_raised, tokens.text_secondary),
        SemanticTone::Accent => (tokens.info_bg, tokens.info),
        SemanticTone::Violet => (tokens.accent_secondary_bg, tokens.accent_secondary),
        SemanticTone::Success => (tokens.success_bg, tokens.success),
        SemanticTone::Warning => (tokens.warning_bg, tokens.warning),
        SemanticTone::Danger => (tokens.danger_bg, tokens.danger),
    }
}

/// A Lucide icon at `size` points, tinted `colour`.
pub fn lucide_icon(icon: IconName, size: f32, colour: Hsla) -> gpui_kit::Svg {
    svg()
        .path(icon.path())
        .size(px(size))
        .flex_shrink_0()
        .text_color(colour)
}

/// Lucide icon for an environment, shown with its name wherever an environment appears.
pub fn env_icon(env: Environment) -> IconName {
    match env {
        Environment::Local => IconName::Laptop,
        Environment::Dev => IconName::CodeXml,
        Environment::Staging => IconName::FlaskConical,
        Environment::Production => IconName::ShieldAlert,
    }
}

/// Text symbol for an environment, for plain-text contexts where an icon cannot go.
pub fn env_symbol(env: Environment) -> &'static str {
    match env {
        Environment::Local => "○",
        Environment::Dev => "◇",
        Environment::Staging => "△",
        Environment::Production => "■",
    }
}

pub fn env_badge(tokens: &AstryxTokens, env: Environment) -> Div {
    let (bg, fg) = match env {
        Environment::Production => (tokens.prod_bg, tokens.prod_fg),
        Environment::Staging => (tokens.warning_bg, tokens.warning),
        Environment::Dev => (tokens.success_bg, tokens.success),
        Environment::Local => (tokens.surface_raised, tokens.text_secondary),
    };
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .h(px(22.0))
        .px(px(10.0))
        .rounded_full()
        .bg(bg)
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .gap(px(4.0))
        .text_color(fg)
        .child(lucide_icon(env_icon(env), 11.0, fg))
        .child(env.label())
}

/// A status pill led by a Lucide icon.
pub fn status_pill_icon(
    tokens: &AstryxTokens,
    icon: IconName,
    label: impl Into<String>,
    tone: SemanticTone,
) -> Div {
    let (bg, fg) = tone_colours(tokens, tone);
    pill_with_icon(icon, label.into(), bg, fg)
}

/// A tinted pill: Lucide icon, then label.
pub fn pill_with_icon(icon: IconName, label: impl Into<String>, bg: Hsla, fg: Hsla) -> Div {
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(4.0))
        .h(px(20.0))
        .px(px(8.0))
        .rounded_full()
        .bg(bg)
        .text_size(px(type_scale::CAPTION))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .child(lucide_icon(icon, 11.0, fg))
        .child(label.into())
}

pub fn status_pill(tokens: &AstryxTokens, label: impl Into<String>, tone: SemanticTone) -> Div {
    let (bg, fg) = tone_colours(tokens, tone);
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(5.0))
        .h(px(22.0))
        .px(px(10.0))
        .rounded_full()
        .bg(bg)
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(label.into())
}

/// Sentence-case group label (Aurora `h6` / `secthead`: quiet 12–13 pt medium, never capitals).
pub fn section_header(tokens: &AstryxTokens, title: impl Into<String>) -> Div {
    div()
        .text_size(px(type_scale::SMALL))
        .font_weight(FontWeight::MEDIUM)
        .text_color(tokens.text_secondary)
        .py(px(2.0))
        .child(title.into())
}

pub fn keycap(tokens: &AstryxTokens, shortcut: impl Into<String>) -> Div {
    div()
        .flex_shrink_0()
        .px(px(6.0))
        .h(px(20.0))
        .flex()
        .items_center()
        .rounded(px(radii::INNER))
        .bg(tokens.surface_raised)
        .text_size(px(type_scale::CAPTION))
        .font_weight(FontWeight::MEDIUM)
        .text_color(tokens.text_secondary)
        .child(shortcut.into())
}

/// Aurora card: surface fill, 1 pt `line` ring, 12 pt radius, 16 pt padding.
pub fn card_surface(tokens: &AstryxTokens) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .p(px(16.0))
        .rounded(px(radii::CONTAINER))
        .bg(tokens.surface)
        .border_1()
        .border_color(tokens.border)
}

/// Floating panel used for popovers, the composer, and dialogs.
pub fn popover_surface(tokens: &AstryxTokens) -> Div {
    div()
        .flex()
        .flex_col()
        .rounded(px(radii::PANEL))
        .bg(tokens.popover)
        .border_1()
        .border_color(tokens.border)
        .shadow(tokens.shadow_high())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonTone {
    /// Violet fill (`.pill`).
    Primary,
    /// `soft` fill (`.pill.soft`).
    Secondary,
    /// No fill until hover (`.ctl`).
    Ghost,
    /// `soft` fill with danger text (`.pill.danger`).
    Destructive,
    /// Surface fill with a `line` ring (`.pill.line`).
    Line,
    /// Violet tint with deep violet text (`.pill.tint`).
    Tint,
    /// Solid danger fill for an irreversible confirm (purge, delete). Hover deepens the red
    /// instead of turning violet, so the action never reads as an ordinary primary button.
    DangerSolid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonSize {
    Small,
    Medium,
    Large,
}

/// `(fill, text, hover fill)` for a button tone. Shared by every pill button in the app.
pub fn button_colours(tokens: &AstryxTokens, tone: ButtonTone) -> (Hsla, Hsla, Hsla) {
    match tone {
        ButtonTone::Primary => (tokens.accent, tokens.on_accent, tokens.accent_hover),
        ButtonTone::Secondary => (
            tokens.surface_raised,
            tokens.text_primary,
            tokens.surface_hover,
        ),
        ButtonTone::Ghost => (
            gpui_kit::transparent_black(),
            tokens.text_primary,
            tokens.surface_hover,
        ),
        ButtonTone::Destructive => (tokens.surface_raised, tokens.danger, tokens.danger_bg),
        ButtonTone::Line => (tokens.surface, tokens.text_primary, tokens.surface_raised),
        ButtonTone::Tint => (
            tokens.accent_secondary_bg,
            tokens.accent_secondary,
            tokens.accent_secondary_bg,
        ),
        ButtonTone::DangerSolid => (
            tokens.danger_solid,
            tokens.on_danger,
            danger_hover(tokens.danger_solid),
        ),
    }
}

/// The danger fill one step further from its text colour: darker when the fill is dark (light
/// theme, white text), lighter when it is light (dark theme, dark text), so hover never lowers
/// the text contrast.
fn danger_hover(fill: Hsla) -> Hsla {
    let l = if fill.l < 0.5 {
        (fill.l - 0.06).max(0.0)
    } else {
        (fill.l + 0.06).min(0.95)
    };
    Hsla { l, ..fill }
}

/// Aurora pill button: full-round, 16 pt side padding (12 pt small), tone-driven fill.
/// Callers add `.id()` and `.on_click()`; pass `disabled` to render the inert state.
pub fn soft_button(
    tokens: &AstryxTokens,
    tone: ButtonTone,
    size: ButtonSize,
    label: impl Into<String>,
    disabled: bool,
) -> Div {
    let (bg, fg, hover) = button_colours(tokens, tone);
    let h = match size {
        ButtonSize::Small => sizes::ELEMENT_SM,
        ButtonSize::Medium => sizes::ELEMENT_MD,
        ButtonSize::Large => sizes::ELEMENT_LG,
    };
    let base = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .h(px(h))
        .px(px(if size == ButtonSize::Small {
            12.0
        } else {
            16.0
        }))
        .rounded_full()
        .text_size(px(if size == ButtonSize::Small {
            type_scale::SMALL
        } else {
            type_scale::LABEL
        }))
        .font_weight(if tone == ButtonTone::Primary || tone == ButtonTone::Tint {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .when_ring(tone == ButtonTone::Line && !disabled, tokens.border)
        .child(label.into());
    if disabled {
        base.bg(tokens.surface_raised)
            .text_color(tokens.text_disabled)
    } else {
        base.bg(bg)
            .text_color(fg)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
    }
}

/// Aurora chip for suggestions, follow-ups, and filters: `soft` pill, ink when selected.
pub fn chip(tokens: &AstryxTokens, label: impl Into<String>, selected: bool) -> Div {
    let base = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(6.0))
        .h(px(sizes::ELEMENT_MD))
        .px(px(14.0))
        .rounded_full()
        .text_size(px(type_scale::LABEL))
        .child(label.into());
    if selected {
        base.bg(tokens.text_primary)
            .text_color(tokens.on_ink)
            .font_weight(FontWeight::MEDIUM)
    } else {
        let hover = tokens.active;
        base.bg(tokens.surface_raised)
            .text_color(tokens.text_primary)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
    }
}

/// Segmented control track (Aurora `.tabs`): a `soft` pill holding [`segment`] items.
pub fn segmented_track(tokens: &AstryxTokens) -> Div {
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(2.0))
        .p(px(4.0))
        .rounded_full()
        .bg(tokens.surface_raised)
}

/// One segment inside a [`segmented_track`]: the selected segment lifts onto `surface`.
pub fn segment(tokens: &AstryxTokens, label: impl Into<String>, selected: bool) -> Div {
    let base = div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .h(px(sizes::ELEMENT_MD))
        .px(px(14.0))
        .rounded_full()
        .text_size(px(type_scale::LABEL))
        .child(label.into());
    if selected {
        base.bg(tokens.surface)
            .text_color(tokens.text_primary)
            .font_weight(FontWeight::SEMIBOLD)
            .shadow(tokens.shadow_low())
    } else {
        base.text_color(tokens.text_secondary)
            .cursor_pointer()
            .hover(|s| s.opacity(0.85))
    }
}

/// Navigation row (Aurora `.nav`): 34 pt, 10 pt radius, `act` fill and semibold when current.
pub fn nav_row(tokens: &AstryxTokens, current: bool) -> Div {
    let hover = tokens.surface_hover;
    let base = div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .h(px(34.0))
        .px(px(10.0))
        .rounded(px(radii::ELEMENT))
        .text_size(px(type_scale::BODY))
        .text_color(tokens.text_primary);
    if current {
        base.bg(tokens.active).font_weight(FontWeight::SEMIBOLD)
    } else {
        base.cursor_pointer().hover(move |s| s.bg(hover))
    }
}

/// Aurora switch: 38 × 22 pill, violet when on. The state is also announced by the
/// caller's label (never colour alone); `locked` dims it.
pub fn switch_toggle(tokens: &AstryxTokens, on: bool, locked: bool) -> Div {
    // On: `on_accent` knob, so it stays visible on the light violet of the dark theme.
    let knob = div()
        .absolute()
        .top(px(3.0))
        .size(px(16.0))
        .rounded_full()
        .bg(if on {
            tokens.on_accent
        } else {
            gpui_kit::white()
        });
    let knob = if on {
        knob.right(px(3.0))
    } else {
        knob.left(px(3.0))
    };
    div()
        .flex_shrink_0()
        .relative()
        .w(px(38.0))
        .h(px(22.0))
        .rounded_full()
        .bg(if on { tokens.accent } else { tokens.switch_off })
        .when_dimmed(locked)
        .child(knob)
}

/// Pastel identity tile (Aurora `.tile`): rounded square holding a glyph or monogram.
pub fn tint_tile(tokens: &AstryxTokens, tint: Tint, size: f32) -> Div {
    let (fg, bg) = tokens.tint(tint);
    div()
        .flex_shrink_0()
        .size(px(size))
        .rounded(px(if size >= 40.0 { 12.0 } else { 10.0 }))
        .flex()
        .items_center()
        .justify_center()
        .bg(bg)
        .text_color(fg)
        .font_weight(FontWeight::BOLD)
        .text_size(px((size * 0.4).max(11.0)))
}

/// Round icon button base (Aurora `.iconbtn`, 28 pt). Callers add the icon, `.id()`, and
/// `.on_click()`.
pub fn icon_button_base(tokens: &AstryxTokens, active: bool) -> Div {
    let hover = tokens.surface_hover;
    div()
        .flex_shrink_0()
        .size(px(sizes::ELEMENT_SM))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .text_color(tokens.text_secondary)
        .cursor_pointer()
        .when_active(active, tokens.surface_raised)
        .hover(move |s| s.bg(hover))
}

/// Round icon button of a given size (the title bar and sidebar use 32 pt).
pub fn icon_button_sized(tokens: &AstryxTokens, size: f32, active: bool) -> Div {
    icon_button_base(tokens, active).size(px(size))
}

trait WhenActive {
    fn when_active(self, active: bool, bg: Hsla) -> Self;
    fn when_ring(self, ring: bool, colour: Hsla) -> Self;
    fn when_dimmed(self, dimmed: bool) -> Self;
}

impl WhenActive for Div {
    fn when_active(self, active: bool, bg: Hsla) -> Self {
        if active { self.bg(bg) } else { self }
    }

    fn when_ring(self, ring: bool, colour: Hsla) -> Self {
        if ring {
            self.border_1().border_color(colour)
        } else {
            self
        }
    }

    fn when_dimmed(self, dimmed: bool) -> Self {
        if dimmed { self.opacity(0.6) } else { self }
    }
}

/// Circular monogram avatar (Aurora `.avatar`: lilac tile, bold initials).
pub fn monogram(tokens: &AstryxTokens, text: impl Into<String>, size: f32) -> Div {
    let (fg, bg) = tokens.tint(Tint::Lilac);
    div()
        .flex_shrink_0()
        .size(px(size))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(bg)
        .text_size(px((size * 0.43).max(10.0)))
        .font_weight(FontWeight::BOLD)
        .text_color(fg)
        .child(text.into())
}

/// Circular monogram with an explicit tint, e.g. the violet workspace badge or the
/// accent-filled agent avatar in a thread.
pub fn monogram_tinted(
    text: impl Into<String>,
    size: f32,
    font_size: f32,
    bg: Hsla,
    fg: Hsla,
) -> Div {
    div()
        .flex_shrink_0()
        .size(px(size))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(bg)
        .text_size(px(font_size))
        .font_weight(if font_size >= 12.0 {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::BOLD
        })
        .text_color(fg)
        .child(text.into())
}

pub fn state_banner(
    tokens: &AstryxTokens,
    tone: SemanticTone,
    title: impl Into<String>,
    body: impl Into<String>,
    remediation: Option<String>,
) -> Div {
    let (bg, fg) = tone_colours(tokens, tone);
    let (bg, fg) = if tone == SemanticTone::Neutral {
        (tokens.surface_raised, tokens.text_primary)
    } else {
        (bg, fg)
    };

    let mut box_el = div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .px(px(16.0))
        .py(px(12.0))
        .rounded(px(radii::PANEL))
        .bg(bg)
        .child(
            div()
                .text_size(px(type_scale::LABEL))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .child(title.into()),
        )
        .child(
            div()
                .text_size(px(type_scale::SMALL))
                .text_color(fg)
                .child(body.into()),
        );

    if let Some(rem) = remediation {
        box_el = box_el.child(
            div()
                .text_size(px(type_scale::SMALL))
                .text_color(fg)
                .opacity(0.9)
                .child(format!("What to do: {rem}")),
        );
    }
    box_el
}

pub fn diagnostic_stage_row(tokens: &AstryxTokens, stage: &DiagnosticStageResult) -> Div {
    let (badge, tone, symbol) = match stage.outcome {
        StageOutcome::Pending => ("Pending", SemanticTone::Neutral, IconName::Circle),
        StageOutcome::Running => ("Running", SemanticTone::Accent, IconName::LoaderCircle),
        StageOutcome::Passed => ("Pass", SemanticTone::Success, IconName::Check),
        StageOutcome::Warning => ("Warn", SemanticTone::Warning, IconName::TriangleAlert),
        StageOutcome::Failed => ("Fail", SemanticTone::Danger, IconName::X),
        StageOutcome::Skipped => ("Skip", SemanticTone::Neutral, IconName::Minus),
    };
    let (dot_bg, dot_fg) = tone_colours(tokens, tone);

    let mut row = div()
        .flex()
        .gap(px(12.0))
        .px(px(16.0))
        .py(px(14.0))
        .rounded(px(radii::CARD))
        .bg(tokens.surface)
        .border_1()
        .border_color(tokens.border)
        .child(
            div()
                .flex_shrink_0()
                .size(px(24.0))
                .rounded_full()
                .bg(dot_bg)
                .text_color(dot_fg)
                .flex()
                .items_center()
                .justify_center()
                .child(lucide_icon(symbol, 14.0, dot_fg)),
        );

    let mut body = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(type_scale::LABEL))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.text_primary)
                                .child(stage.title.clone()),
                        )
                        .child(status_pill(tokens, badge, tone)),
                )
                .child(
                    div()
                        .font_family(type_scale::MONO_FAMILY)
                        .text_size(px(type_scale::CAPTION))
                        .text_color(tokens.text_secondary)
                        .child(format!("{} ms", stage.duration_ms)),
                ),
        )
        .child(
            div()
                .text_size(px(type_scale::SMALL))
                .text_color(tokens.text_secondary)
                .child(stage.summary.clone()),
        );

    if let Some(ref rem) = stage.remediation {
        body = body.child(
            div()
                .mt(px(4.0))
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(radii::ELEMENT))
                .bg(tokens.warning_bg)
                .text_size(px(type_scale::SMALL))
                .text_color(tokens.warning)
                .child(format!("What to do: {rem}")),
        );
    }
    row = row.child(body);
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
                        .text_size(px(type_scale::LABEL))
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
                .rounded(px(radii::ELEMENT))
                .bg(tokens.sunken)
                .font_family(type_scale::MONO_FAMILY)
                .text_size(px(type_scale::SMALL))
                .text_color(if value.is_null() {
                    tokens.text_muted
                } else {
                    tokens.text_primary
                })
                .child(value.display_full()),
        )
}

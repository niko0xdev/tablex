//! Astryx Native semantic tokens for Database Studio.
//!
//! The palette follows the Astryx "Neutral" theme (as published on astryx.atmeta.com):
//! monochrome primary actions, soft warm-neutral surfaces, generous radii, and low,
//! diffuse shadows. Status colours are muted tints with dark-on-light (or light-on-dark)
//! text so every foreground/background pair meets WCAG 2.1 AA (>= 4.5:1).
//!
//! Field names are stable across the redesign so feature code reads semantic roles
//! (`surface`, `text_secondary`, `danger_bg`, …) and never raw hex values.

use ds_domain::{ThemeMode, UiDensity};
use gpui_kit::component::highlighter::{HighlightTheme, SyntaxColors};
use gpui_kit::component::{Theme, ThemeMode as ComponentThemeMode};
use gpui_kit::{App, BoxShadow, Hsla, Rgba, Window, point, px, rgb, rgba};

#[derive(Debug, Clone, Copy)]
pub struct AstryxTokens {
    pub is_dark: bool,
    /// Window background behind the sidebar and floating panels (`color-background-body`).
    pub canvas: Hsla,
    /// Sidebar background; equal to `canvas` so the main panel floats.
    pub rail: Hsla,
    /// Main panel and card background (`color-background-surface`).
    pub surface: Hsla,
    /// Neutral fill for chips, secondary buttons, and keycaps (`color-neutral`).
    pub surface_raised: Hsla,
    /// Hover overlay (`color-overlay-hover`).
    pub surface_hover: Hsla,
    /// Popovers, composer, and dialogs (`color-background-popover`).
    pub popover: Hsla,
    /// Sunken areas such as code blocks and the SQL editor gutter.
    pub sunken: Hsla,
    /// Modal scrim (`color-overlay`).
    pub scrim: Hsla,
    pub border: Hsla,
    pub border_subtle: Hsla,
    pub border_strong: Hsla,
    /// Focus ring colour (kept under its historical name).
    pub border_glow: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub text_disabled: Hsla,
    /// Primary action fill (`color-accent`): near-black in light, near-white in dark.
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_secondary: Hsla,
    pub accent_secondary_bg: Hsla,
    pub on_accent: Hsla,
    pub info: Hsla,
    pub info_bg: Hsla,
    pub selection: Hsla,
    pub focus_ring: Hsla,
    pub success: Hsla,
    pub success_bg: Hsla,
    pub danger: Hsla,
    pub danger_bg: Hsla,
    pub warning: Hsla,
    pub warning_bg: Hsla,
    pub prod_bg: Hsla,
    pub prod_fg: Hsla,
    pub prod_border: Hsla,
    /// Solid fill for a confirmed destructive action (`Delete 16 rows`).
    pub danger_solid: Hsla,
    pub on_danger: Hsla,
    /// Border of a write step card that still waits for review.
    pub warning_border: Hsla,
    /// Tree-sitter SQL palette (Astryx Neutral syntax tokens).
    pub syntax_keyword: Hsla,
    pub syntax_string: Hsla,
    pub syntax_number: Hsla,
    pub syntax_function: Hsla,
    pub syntax_comment: Hsla,
    shadow_ring: Option<Hsla>,
}

impl AstryxTokens {
    pub fn light() -> Self {
        Self {
            is_dark: false,
            canvas: rgb(0xF1F1F1).into(),
            rail: rgb(0xF1F1F1).into(),
            surface: rgb(0xFFFFFF).into(),
            surface_raised: rgba(0x0000000F).into(),
            surface_hover: rgba(0x0000000D).into(),
            popover: rgb(0xFFFFFF).into(),
            sunken: rgb(0xF7F7F7).into(),
            scrim: rgba(0x00000052).into(),
            border: rgba(0x00000014).into(),
            border_subtle: rgba(0x0000000D).into(),
            border_strong: rgb(0xD4D4D4).into(),
            border_glow: rgb(0x0074E2).into(),
            text_primary: rgb(0x0A0A0A).into(),
            text_secondary: rgb(0x474747).into(),
            text_muted: rgb(0x5E5E5E).into(),
            text_disabled: rgb(0x919191).into(),
            accent: rgb(0x1B1B1B).into(),
            accent_hover: rgb(0x333333).into(),
            accent_secondary: rgb(0x5C0E6C).into(),
            accent_secondary_bg: rgb(0xF7E6FB).into(),
            on_accent: rgb(0xFFFFFF).into(),
            info: rgb(0x0067CE).into(),
            info_bg: rgb(0xE3EEFF).into(),
            selection: rgba(0x0074E21F).into(),
            focus_ring: rgb(0x0074E2).into(),
            success: rgb(0x1F6B22).into(),
            success_bg: rgb(0xE3F2E2).into(),
            danger: rgb(0xB01F26).into(),
            danger_bg: rgb(0xFFE7E4).into(),
            warning: rgb(0x735A00).into(),
            warning_bg: rgb(0xFFF3CC).into(),
            prod_bg: rgb(0xFFE7E4).into(),
            prod_fg: rgb(0x8A0011).into(),
            prod_border: rgb(0xFFAEA7).into(),
            danger_solid: rgb(0xB01F26).into(),
            on_danger: rgb(0xFFFFFF).into(),
            warning_border: rgb(0xE9C46A).into(),
            syntax_keyword: rgb(0x6B187C).into(),
            syntax_string: rgb(0x0B5615).into(),
            syntax_number: rgb(0x733100).into(),
            syntax_function: rgb(0x00458C).into(),
            syntax_comment: rgb(0x525252).into(),
            shadow_ring: None,
        }
    }

    pub fn dark() -> Self {
        Self {
            is_dark: true,
            canvas: rgb(0x1B1B1B).into(),
            rail: rgb(0x1B1B1B).into(),
            surface: rgb(0x262626).into(),
            surface_raised: rgba(0xFFFFFF1A).into(),
            surface_hover: rgba(0xFFFFFF0D).into(),
            popover: rgb(0x303030).into(),
            sunken: rgb(0x1F1F1F).into(),
            scrim: rgba(0x00000099).into(),
            border: rgba(0xFFFFFF1A).into(),
            border_subtle: rgba(0xFFFFFF0F).into(),
            border_strong: rgb(0x525252).into(),
            border_glow: rgb(0x6D9CFE).into(),
            text_primary: rgb(0xF5F5F5).into(),
            text_secondary: rgb(0xA3A3A3).into(),
            text_muted: rgb(0x9A9A9A).into(),
            text_disabled: rgb(0x5C5C5C).into(),
            accent: rgb(0xF1F1F1).into(),
            accent_hover: rgb(0xFFFFFF).into(),
            accent_secondary: rgb(0xEAACF8).into(),
            accent_secondary_bg: rgb(0x4A2F51).into(),
            on_accent: rgb(0x111111).into(),
            info: rgb(0xA1CAFF).into(),
            info_bg: rgb(0x253C5A).into(),
            selection: rgba(0x6D9CFE33).into(),
            focus_ring: rgb(0x6D9CFE).into(),
            success: rgb(0x90CA90).into(),
            success_bg: rgb(0x2B422B).into(),
            danger: rgb(0xFFAEA7).into(),
            danger_bg: rgb(0x5B2B28).into(),
            warning: rgb(0xEEC448).into(),
            warning_bg: rgb(0x453A1C).into(),
            prod_bg: rgb(0x5B2B28).into(),
            prod_fg: rgb(0xFFAEA7).into(),
            prod_border: rgb(0xFA6762).into(),
            danger_solid: rgb(0xFFAEA7).into(),
            on_danger: rgb(0x3A0A06).into(),
            warning_border: rgb(0x7A6526).into(),
            syntax_keyword: rgb(0xEFA8FF).into(),
            syntax_string: rgb(0xA4D6A3).into(),
            syntax_number: rgb(0xFFB37E).into(),
            syntax_function: rgb(0xA1CAFF).into(),
            syntax_comment: rgb(0xB9B9B9).into(),
            shadow_ring: Some(rgba(0xFFFFFF14).into()),
        }
    }

    pub fn resolve(mode: ThemeMode, system_is_dark: bool) -> Self {
        match mode {
            ThemeMode::Light => Self::light(),
            ThemeMode::Dark => Self::dark(),
            ThemeMode::System => {
                if system_is_dark {
                    Self::dark()
                } else {
                    Self::light()
                }
            }
        }
    }

    fn shadow(&self, layers: &[(f32, f32, f32)], ring_alpha: f32) -> Vec<BoxShadow> {
        let mut out: Vec<BoxShadow> = layers
            .iter()
            .map(|&(y, blur, alpha)| BoxShadow {
                color: Hsla {
                    h: 0.0,
                    s: 0.0,
                    l: 0.0,
                    a: alpha,
                },
                offset: point(px(0.0), px(y)),
                blur_radius: px(blur),
                spread_radius: px(0.0),
                inset: false,
            })
            .collect();
        if let Some(ring) = self.shadow_ring {
            out.push(BoxShadow {
                color: Hsla {
                    a: ring_alpha,
                    ..ring
                },
                offset: point(px(0.0), px(0.0)),
                blur_radius: px(0.0),
                spread_radius: px(1.0),
                inset: true,
            });
        }
        out
    }

    /// `shadow-low`: resting cards and the floating main panel.
    pub fn shadow_low(&self) -> Vec<BoxShadow> {
        if self.is_dark {
            self.shadow(&[(1.0, 2.0, 0.30), (2.0, 8.0, 0.35)], 0.08)
        } else {
            self.shadow(&[(1.0, 2.0, 0.04), (2.0, 6.0, 0.06)], 0.0)
        }
    }

    /// `shadow-med`: the composer and hovered cards.
    pub fn shadow_med(&self) -> Vec<BoxShadow> {
        if self.is_dark {
            self.shadow(&[(2.0, 4.0, 0.35), (6.0, 16.0, 0.45)], 0.10)
        } else {
            self.shadow(&[(2.0, 4.0, 0.05), (6.0, 16.0, 0.08)], 0.0)
        }
    }

    /// `shadow-high`: popovers and dialogs.
    pub fn shadow_high(&self) -> Vec<BoxShadow> {
        if self.is_dark {
            self.shadow(&[(4.0, 8.0, 0.45), (16.0, 40.0, 0.60)], 0.12)
        } else {
            self.shadow(&[(4.0, 8.0, 0.08), (16.0, 40.0, 0.14)], 0.0)
        }
    }
}

/// Synchronises `gpui-component`'s global theme (Input, Editor, Button, TitleBar)
/// with the active Astryx palette.
pub fn sync_gpui_component_theme(mode: ThemeMode, window: &mut Window, cx: &mut App) {
    let sys_dark = matches!(
        window.appearance(),
        gpui_kit::WindowAppearance::Dark | gpui_kit::WindowAppearance::VibrantDark
    );
    let tokens = AstryxTokens::resolve(mode, sys_dark);
    let target = if tokens.is_dark {
        ComponentThemeMode::Dark
    } else {
        ComponentThemeMode::Light
    };
    Theme::change(target, Some(window), cx);

    let theme = Theme::global_mut(cx);
    theme.background = tokens.surface;
    theme.foreground = tokens.text_primary;
    theme.secondary = tokens.surface_raised;
    theme.secondary_foreground = tokens.text_primary;
    theme.secondary_hover = tokens.surface_hover;
    theme.muted = tokens.sunken;
    theme.muted_foreground = tokens.text_secondary;
    theme.border = tokens.border;
    theme.input = tokens.border_strong;
    theme.ring = tokens.focus_ring;
    theme.primary = tokens.accent;
    theme.primary_foreground = tokens.on_accent;
    theme.primary_hover = tokens.accent_hover;
    theme.accent = tokens.surface_hover;
    theme.accent_foreground = tokens.text_primary;
    theme.title_bar = tokens.canvas;
    theme.title_bar_border = tokens.canvas;
    theme.sidebar = tokens.rail;
    theme.sidebar_foreground = tokens.text_primary;
    theme.sidebar_border = tokens.border_subtle;
    theme.list_hover = tokens.surface_hover;
    theme.list_active = tokens.selection;
    theme.list_active_border = tokens.focus_ring;
    theme.popover = tokens.popover;
    theme.popover_foreground = tokens.text_primary;
    theme.radius = px(radii::ELEMENT);
    theme.radius_lg = px(radii::CONTAINER);

    if let Some(highlight) = astryx_highlight_theme(&tokens, &theme.highlight_theme) {
        theme.highlight_theme = std::sync::Arc::new(highlight);
    }
}

fn hex(c: Hsla) -> String {
    let rgba: Rgba = c.into();
    format!(
        "#{:02X}{:02X}{:02X}",
        (rgba.r * 255.0).round() as u8,
        (rgba.g * 255.0).round() as u8,
        (rgba.b * 255.0).round() as u8
    )
}

/// Applies the Astryx Neutral SQL syntax palette and editor colours on top of the
/// component library's default highlight theme. Returns `None` if the palette cannot be
/// expressed (the default theme then stays in place).
fn astryx_highlight_theme(tokens: &AstryxTokens, base: &HighlightTheme) -> Option<HighlightTheme> {
    let style = |c: Hsla| serde_json::json!({ "color": hex(c) });
    let italic = |c: Hsla| serde_json::json!({ "color": hex(c), "font_style": "italic" });
    let syntax = serde_json::json!({
        "keyword": style(tokens.syntax_keyword),
        "type": style(tokens.syntax_keyword),
        "string": style(tokens.syntax_string),
        "number": style(tokens.syntax_number),
        "constant": style(tokens.syntax_number),
        "boolean": style(tokens.syntax_number),
        "function": style(tokens.syntax_function),
        "comment": italic(tokens.syntax_comment),
        "comment_doc": italic(tokens.syntax_comment),
        "operator": style(tokens.syntax_comment),
        "punctuation": style(tokens.syntax_comment),
        "punctuation.bracket": style(tokens.syntax_comment),
        "punctuation.delimiter": style(tokens.syntax_comment),
        "variable": style(tokens.text_primary),
        "property": style(tokens.text_primary),
    });
    let syntax: SyntaxColors = serde_json::from_value(syntax).ok()?;
    let mut theme = base.clone();
    theme.style.syntax = syntax;
    theme.style.editor_background = Some(tokens.sunken);
    theme.style.editor_foreground = Some(tokens.text_primary);
    theme.style.editor_active_line = Some(tokens.surface_hover);
    theme.style.editor_line_number = Some(tokens.text_disabled);
    theme.style.editor_active_line_number = Some(tokens.text_secondary);
    theme.style.editor_gutter_background = Some(tokens.sunken);
    Some(theme)
}

pub mod spacing {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 24.0;
    pub const XXL: f32 = 32.0;
}

/// Astryx radius scale (`radius-inner`, `radius-element`, `radius-container`, `radius-page`, `radius-chat`).
pub mod radii {
    pub const INNER: f32 = 6.0;
    pub const ELEMENT: f32 = 10.0;
    pub const CONTAINER: f32 = 12.0;
    pub const PANEL: f32 = 16.0;
    pub const CHAT: f32 = 24.0;
    pub const PAGE: f32 = 28.0;
    // Historical aliases kept for feature code written against the previous scale.
    pub const SM: f32 = INNER;
    pub const MD: f32 = ELEMENT;
    pub const LG: f32 = CONTAINER;
    pub const XL: f32 = PANEL;
}

/// Astryx element heights (`size-element-sm|md|lg`).
pub mod sizes {
    pub const ELEMENT_SM: f32 = 28.0;
    pub const ELEMENT_MD: f32 = 32.0;
    pub const ELEMENT_LG: f32 = 36.0;
}

/// Astryx type scale (points).
pub mod type_scale {
    pub const DISPLAY: f32 = 30.0;
    pub const HEADING_1: f32 = 22.0;
    pub const HEADING_2: f32 = 18.0;
    pub const HEADING_3: f32 = 15.0;
    pub const BODY: f32 = 13.5;
    pub const LABEL: f32 = 13.0;
    pub const SMALL: f32 = 12.0;
    pub const CAPTION: f32 = 11.0;
    pub const CODE: f32 = 12.5;
    pub const MONO_FAMILY: &str = "Menlo";
}

pub mod layout {
    pub const RAIL_WIDTH_PT: f32 = 52.0;
    pub const SIDEBAR_DEFAULT_PT: f32 = 260.0;
    pub const SIDEBAR_MIN_PT: f32 = 200.0;
    pub const SIDEBAR_MAX_PT: f32 = 420.0;
    /// Narrowest window that still shows the Context panel beside the chat.
    pub const CONTEXT_PANEL_MIN_WINDOW_PT: f32 = 1180.0;
    pub const INSPECTOR_DEFAULT_PT: f32 = 300.0;
    /// Width of the chat's Context panel.
    pub const CONTEXT_PANEL_PT: f32 = 300.0;
    pub const THREAD_MAX_WIDTH_PT: f32 = 760.0;
    pub const COMPOSER_MAX_WIDTH_PT: f32 = 720.0;
    pub const NARROW_BREAKPOINT_PT: f32 = 1100.0;
    pub const TITLE_BAR_HEIGHT_PT: f32 = 44.0;
    pub const MIN_WINDOW_WIDTH_PT: f32 = 900.0;
    pub const MIN_WINDOW_HEIGHT_PT: f32 = 600.0;
}

pub fn density_row_height(density: UiDensity) -> f32 {
    density.row_height_pt()
}

pub fn wcag_contrast_ratio(fg_hex: u32, bg_hex: u32) -> f64 {
    let l1 = relative_luminance(rgb(fg_hex));
    let l2 = relative_luminance(rgb(bg_hex));
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

fn relative_luminance(c: Rgba) -> f64 {
    fn channel(v: f32) -> f64 {
        let v = f64::from(v);
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aa(fg: u32, bg: u32) {
        let ratio = wcag_contrast_ratio(fg, bg);
        assert!(
            ratio >= 4.5,
            "#{fg:06X} on #{bg:06X} is {ratio:.2}:1, below WCAG AA"
        );
    }

    #[test]
    fn neutral_light_pairs_meet_wcag_aa() {
        for bg in [0xFFFFFF, 0xF1F1F1, 0xF7F7F7] {
            aa(0x0A0A0A, bg);
            aa(0x474747, bg);
            aa(0x5E5E5E, bg);
        }
        aa(0xFFFFFF, 0x1B1B1B);
        aa(0x1F6B22, 0xE3F2E2);
        aa(0xB01F26, 0xFFE7E4);
        aa(0x735A00, 0xFFF3CC);
        aa(0x8A0011, 0xFFE7E4);
        aa(0x0067CE, 0xE3EEFF);
        aa(0x5C0E6C, 0xF7E6FB);
        for syn in [0x6B187C, 0x0B5615, 0x733100, 0x00458C, 0x525252] {
            aa(syn, 0xFFFFFF);
            aa(syn, 0xF7F7F7);
        }
    }

    #[test]
    fn neutral_dark_pairs_meet_wcag_aa() {
        for bg in [0x262626, 0x1B1B1B, 0x303030, 0x1F1F1F] {
            aa(0xF5F5F5, bg);
            aa(0xA3A3A3, bg);
            aa(0x9A9A9A, bg);
        }
        aa(0x111111, 0xF1F1F1);
        aa(0x90CA90, 0x2B422B);
        aa(0xFFAEA7, 0x5B2B28);
        aa(0xEEC448, 0x453A1C);
        aa(0xA1CAFF, 0x253C5A);
        aa(0xEAACF8, 0x4A2F51);
        for syn in [0xEFA8FF, 0xA4D6A3, 0xFFB37E, 0xA1CAFF, 0xB9B9B9] {
            aa(syn, 0x1F1F1F);
            aa(syn, 0x262626);
        }
    }

    #[test]
    fn syntax_palette_applies_to_the_highlight_theme() {
        let base = HighlightTheme::default_light();
        let themed = astryx_highlight_theme(&AstryxTokens::light(), &base)
            .expect("palette deserialises into SyntaxColors");
        assert_ne!(themed.style.syntax, base.style.syntax);
        assert_eq!(hex(AstryxTokens::light().syntax_keyword), "#6B187C");
        assert_eq!(hex(AstryxTokens::dark().syntax_string), "#A4D6A3");
    }

    #[test]
    fn dark_shadows_carry_an_inset_ring_and_light_shadows_do_not() {
        assert!(AstryxTokens::dark().shadow_high().iter().any(|s| s.inset));
        assert!(!AstryxTokens::light().shadow_high().iter().any(|s| s.inset));
    }
}

//! Aurora semantic tokens for Database Studio.
//!
//! The palette follows the Aurora workspace design system: warm paper neutrals (`page`,
//! `surf`, `soft`, `line`), a single violet accent for primary actions and focus, muted
//! status tints, and pastel tiles for identity marks. Every foreground/background text pair
//! meets WCAG 2.1 AA (>= 4.5:1); the tests below pin the pairs the interface uses.
//!
//! Field names are stable across redesigns so feature code reads semantic roles
//! (`surface`, `text_secondary`, `danger_bg`, …) and never raw hex values.

use ds_domain::{ThemeMode, UiDensity};
use gpui_kit::component::highlighter::{HighlightTheme, SyntaxColors};
use gpui_kit::component::{Theme, ThemeMode as ComponentThemeMode};
use gpui_kit::{App, BoxShadow, Hsla, Rgba, Window, point, px, rgb, rgba};

use crate::fonts;

#[derive(Debug, Clone, Copy)]
pub struct AstryxTokens {
    pub is_dark: bool,
    /// Window background behind the sidebar and the floating main panel (Aurora `page`).
    pub canvas: Hsla,
    /// Sidebar background; equal to `canvas` so the main panel floats.
    pub rail: Hsla,
    /// Main panel and card background (Aurora `surf`).
    pub surface: Hsla,
    /// Quiet fill for chips, secondary buttons, segmented controls, and keycaps (Aurora `soft`).
    pub surface_raised: Hsla,
    /// Translucent hover overlay, visible on both `surface` and `surface_raised`.
    pub surface_hover: Hsla,
    /// Selected navigation row and active segment track (Aurora `act`).
    pub active: Hsla,
    /// Popovers, the composer, and dialogs. In dark mode this equals `surface` so `soft`
    /// tracks and chips keep their contrast inside dialogs; the ring and shadow lift it.
    pub popover: Hsla,
    /// Sunken areas such as code blocks, the SQL editor, and command previews (Aurora `page`).
    pub sunken: Hsla,
    /// Modal scrim.
    pub scrim: Hsla,
    /// Hairline used as a 1 pt ring around cards and panels (Aurora `line`).
    pub border: Hsla,
    pub border_subtle: Hsla,
    /// Inputs and unchecked radios (Aurora `line-strong`).
    pub border_strong: Hsla,
    /// Track of a switch that is off: at least 3:1 against its white knob and the page, so the
    /// off state is visible (WCAG 1.4.11).
    pub switch_off: Hsla,
    /// Focus ring colour (kept under its historical name).
    pub border_glow: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub text_disabled: Hsla,
    /// Text on an ink fill, e.g. a selected filter chip (Aurora `on-ink`).
    pub on_ink: Hsla,
    /// Primary action fill and focus colour (Aurora `g`, violet).
    pub accent: Hsla,
    pub accent_hover: Hsla,
    /// Accent text on its tint, links, and the `Violet` tone (Aurora `g-d` on `g-t`).
    pub accent_secondary: Hsla,
    pub accent_secondary_bg: Hsla,
    pub on_accent: Hsla,
    /// Running and informational states (Aurora `bl`).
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
    /// Ring of a card that waits for review (Aurora amber at 45 %).
    pub warning_border: Hsla,
    /// Tree-sitter SQL palette, drawn from the Aurora pastel foregrounds.
    pub syntax_keyword: Hsla,
    pub syntax_string: Hsla,
    pub syntax_number: Hsla,
    pub syntax_function: Hsla,
    pub syntax_comment: Hsla,
    shadow_ring: Option<Hsla>,
}

/// Aurora pastel tiles for identity marks (engines, providers, avatars, quick actions).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tint {
    Lilac,
    Peach,
    Sky,
    Butter,
    Rose,
    Mint,
    Ink,
}

impl Tint {
    pub const ALL: [Tint; 7] = [
        Tint::Lilac,
        Tint::Peach,
        Tint::Sky,
        Tint::Butter,
        Tint::Rose,
        Tint::Mint,
        Tint::Ink,
    ];

    /// `(foreground, background)` hex colours for the given mode.
    pub fn hex(self, dark: bool) -> (u32, u32) {
        match (self, dark) {
            (Tint::Lilac, false) => (0x5B3FB5, 0xEFEAFC),
            (Tint::Lilac, true) => (0xBCAAF2, 0x2A2540),
            (Tint::Peach, false) => (0xA4502A, 0xFDEEE4),
            (Tint::Peach, true) => (0xF1B391, 0x36281F),
            (Tint::Sky, false) => (0x235F9A, 0xE6F1FB),
            (Tint::Sky, true) => (0x93C2EE, 0x1C2A38),
            (Tint::Butter, false) => (0x7D6310, 0xFBF4DC),
            (Tint::Butter, true) => (0xE5CF7F, 0x34301C),
            (Tint::Rose, false) => (0xA33A57, 0xFCEBEF),
            (Tint::Rose, true) => (0xF29DB4, 0x3A2229),
            (Tint::Mint, false) => (0x1F6B45, 0xE3F4EA),
            (Tint::Mint, true) => (0x86D7A8, 0x15291E),
            (Tint::Ink, false) => (0x1F1D1A, 0xECE9E4),
            (Tint::Ink, true) => (0xECEBE6, 0x252B28),
        }
    }
}

impl AstryxTokens {
    /// `(foreground, background)` of a pastel tile in the active mode.
    pub fn tint(&self, tint: Tint) -> (Hsla, Hsla) {
        let (fg, bg) = tint.hex(self.is_dark);
        (rgb(fg).into(), rgb(bg).into())
    }

    pub fn light() -> Self {
        Self {
            is_dark: false,
            canvas: rgb(0xF5F3EE).into(),
            rail: rgb(0xF5F3EE).into(),
            surface: rgb(0xFFFFFF).into(),
            surface_raised: rgb(0xEFECE5).into(),
            surface_hover: rgba(0x2A27230D).into(),
            active: rgb(0xEBE7DF).into(),
            popover: rgb(0xFFFFFF).into(),
            sunken: rgb(0xF5F3EE).into(),
            scrim: rgba(0x140F0A61).into(),
            border: rgb(0xE4E0D7).into(),
            border_subtle: rgb(0xECE9E2).into(),
            border_strong: rgb(0xD2CDC2).into(),
            switch_off: rgb(0x8C877D).into(),
            border_glow: rgb(0x6D28D9).into(),
            text_primary: rgb(0x1F1D1A).into(),
            text_secondary: rgb(0x5F5A52).into(),
            text_muted: rgb(0x69645A).into(),
            text_disabled: rgb(0x8A847A).into(),
            on_ink: rgb(0xFFFFFF).into(),
            accent: rgb(0x6D28D9).into(),
            accent_hover: rgb(0x5B21B6).into(),
            accent_secondary: rgb(0x5B21B6).into(),
            accent_secondary_bg: rgb(0xEFE9FF).into(),
            on_accent: rgb(0xFFFFFF).into(),
            info: rgb(0x0E7490).into(),
            info_bg: rgb(0xDCF4F8).into(),
            selection: rgba(0x6D28D91F).into(),
            focus_ring: rgb(0x6D28D9).into(),
            success: rgb(0x166534).into(),
            success_bg: rgb(0xDCFCE7).into(),
            danger: rgb(0xB42318).into(),
            danger_bg: rgb(0xFDECEA).into(),
            warning: rgb(0xA8570A).into(),
            warning_bg: rgb(0xFBF0E2).into(),
            prod_bg: rgb(0xFDECEA).into(),
            prod_fg: rgb(0x8F1C13).into(),
            prod_border: rgb(0xE7A59D).into(),
            danger_solid: rgb(0xB42318).into(),
            on_danger: rgb(0xFFFFFF).into(),
            warning_border: rgb(0xD8B391).into(),
            syntax_keyword: rgb(0x5B21B6).into(),
            syntax_string: rgb(0x1F6B45).into(),
            syntax_number: rgb(0xA4502A).into(),
            syntax_function: rgb(0x235F9A).into(),
            syntax_comment: rgb(0x5F5A52).into(),
            shadow_ring: None,
        }
    }

    pub fn dark() -> Self {
        Self {
            is_dark: true,
            canvas: rgb(0x1A1917).into(),
            rail: rgb(0x1A1917).into(),
            surface: rgb(0x232220).into(),
            surface_raised: rgb(0x2A2825).into(),
            surface_hover: rgba(0xFFFFFF0D).into(),
            active: rgb(0x302E2A).into(),
            popover: rgb(0x232220).into(),
            sunken: rgb(0x1A1917).into(),
            scrim: rgba(0x00000099).into(),
            border: rgb(0x34322E).into(),
            border_subtle: rgb(0x2C2A27).into(),
            border_strong: rgb(0x46433D).into(),
            switch_off: rgb(0x46433D).into(),
            border_glow: rgb(0xA78BFA).into(),
            text_primary: rgb(0xECEBE6).into(),
            text_secondary: rgb(0xA39F96).into(),
            text_muted: rgb(0x9A968D).into(),
            text_disabled: rgb(0x5F5B54).into(),
            on_ink: rgb(0x14131F).into(),
            accent: rgb(0xA78BFA).into(),
            accent_hover: rgb(0xB9A3FB).into(),
            accent_secondary: rgb(0xD8B4FE).into(),
            accent_secondary_bg: rgb(0x24164A).into(),
            on_accent: rgb(0x14131F).into(),
            info: rgb(0x22D3EE).into(),
            info_bg: rgb(0x0F2C36).into(),
            selection: rgba(0xA78BFA33).into(),
            focus_ring: rgb(0xA78BFA).into(),
            success: rgb(0x86EFAC).into(),
            success_bg: rgb(0x12301C).into(),
            danger: rgb(0xFF8A7C).into(),
            danger_bg: rgb(0x3A201C).into(),
            warning: rgb(0xF2A65A).into(),
            warning_bg: rgb(0x2F2416).into(),
            prod_bg: rgb(0x3A201C).into(),
            prod_fg: rgb(0xFFB4A9).into(),
            prod_border: rgb(0x8A3A30).into(),
            danger_solid: rgb(0xFF8A7C).into(),
            on_danger: rgb(0x2A0A06).into(),
            warning_border: rgb(0x805E3A).into(),
            syntax_keyword: rgb(0xBCAAF2).into(),
            syntax_string: rgb(0x86D7A8).into(),
            syntax_number: rgb(0xF1B391).into(),
            syntax_function: rgb(0x93C2EE).into(),
            syntax_comment: rgb(0xA39F96).into(),
            shadow_ring: Some(rgba(0xFFFFFF0F).into()),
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
                // Aurora shadows are warm: rgba(42, 39, 35, a) in light mode.
                color: Hsla {
                    h: if self.is_dark { 0.0 } else { 34.0 / 360.0 },
                    s: if self.is_dark { 0.0 } else { 0.09 },
                    l: if self.is_dark { 0.0 } else { 0.15 },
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

    /// Resting cards and the floating main panel. Aurora draws these with a 1 pt `line`
    /// ring rather than a shadow, so the light shadow is barely there.
    pub fn shadow_low(&self) -> Vec<BoxShadow> {
        if self.is_dark {
            self.shadow(&[(1.0, 2.0, 0.25)], 0.06)
        } else {
            self.shadow(&[(1.0, 2.0, 0.03)], 0.0)
        }
    }

    /// The composer and hovered cards (`0 6px 24px rgba(42, 39, 35, .06)`).
    pub fn shadow_med(&self) -> Vec<BoxShadow> {
        if self.is_dark {
            self.shadow(&[(6.0, 24.0, 0.30)], 0.08)
        } else {
            self.shadow(&[(6.0, 24.0, 0.06)], 0.0)
        }
    }

    /// Menus, popovers, and dialogs (Aurora `menu-sh`: `0 12px 32px`, .12 light, .40 dark).
    pub fn shadow_high(&self) -> Vec<BoxShadow> {
        if self.is_dark {
            self.shadow(&[(12.0, 32.0, 0.40)], 0.10)
        } else {
            self.shadow(&[(12.0, 32.0, 0.12)], 0.0)
        }
    }
}

/// Synchronises `gpui-component`'s global theme (Input, Editor, Button, TitleBar)
/// with the active Aurora palette and typefaces.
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
    theme.accent = tokens.surface_raised;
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
    theme.font_family = fonts::UI_FAMILY.into();
    theme.mono_font_family = fonts::MONO_FAMILY.into();
    theme.mono_font_size = px(type_scale::CODE);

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

/// Applies the Aurora SQL syntax palette and editor colours on top of the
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

/// Aurora radius scale. Buttons, chips, segmented tracks, and status pills are full pills
/// (`rounded_full`); these constants cover everything else.
pub mod radii {
    /// Inline code, keycaps, and harness tags.
    pub const INNER: f32 = 6.0;
    /// Navigation rows, inputs, and list rows.
    pub const ELEMENT: f32 = 10.0;
    /// Cards, the floating main panel, and banners' inner boxes.
    pub const CONTAINER: f32 = 12.0;
    /// Live cards, list rows with a ring, and quick-start tiles.
    pub const CARD: f32 = 14.0;
    /// Notes, approval cards, and dialogs.
    pub const PANEL: f32 = 16.0;
    /// The thread composer.
    pub const CHAT: f32 = 22.0;
    /// The home composer.
    pub const PAGE: f32 = 26.0;
    // Historical aliases kept for feature code written against the previous scale.
    pub const SM: f32 = INNER;
    pub const MD: f32 = ELEMENT;
    pub const LG: f32 = CONTAINER;
    pub const XL: f32 = PANEL;
}

/// Aurora control heights.
pub mod sizes {
    /// Small pills, chips inside dense rows, and icon buttons in toolbars.
    pub const ELEMENT_SM: f32 = 28.0;
    /// Small pill buttons (`.pill.sm`), chips, and segmented tabs.
    pub const ELEMENT_MD: f32 = 32.0;
    /// Standard pill buttons and navigation rows.
    pub const ELEMENT_LG: f32 = 36.0;
}

/// Aurora type scale (points). Plus Jakarta Sans for UI, IBM Plex Mono for code.
pub mod type_scale {
    pub const DISPLAY: f32 = 34.0;
    pub const HEADING_1: f32 = 26.0;
    pub const HEADING_2: f32 = 18.0;
    pub const HEADING_3: f32 = 15.0;
    pub const BODY: f32 = 14.0;
    pub const LABEL: f32 = 13.0;
    pub const SMALL: f32 = 12.5;
    pub const CAPTION: f32 = 11.5;
    pub const CODE: f32 = 12.5;
    pub const UI_FAMILY: &str = crate::fonts::UI_FAMILY;
    pub const MONO_FAMILY: &str = crate::fonts::MONO_FAMILY;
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
    pub const COMPOSER_MAX_WIDTH_PT: f32 = 760.0;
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

    fn non_text(fg: u32, bg: u32) {
        let ratio = wcag_contrast_ratio(fg, bg);
        assert!(
            ratio >= 3.0,
            "#{fg:06X} against #{bg:06X} is {ratio:.2}:1, below WCAG 1.4.11"
        );
    }

    #[test]
    fn switch_knob_and_track_meet_non_text_contrast() {
        // Light: white knob on the off track, which also sits on surf and page; white knob on
        // the violet on track.
        non_text(0xFFFFFF, 0x8C877D);
        non_text(0x8C877D, 0xF5F3EE);
        non_text(0xFFFFFF, 0x6D28D9);
        // Dark: white knob on the off track; dark `on_accent` knob on the light violet track.
        non_text(0xFFFFFF, 0x46433D);
        non_text(0x14131F, 0xA78BFA);
    }

    #[test]
    fn aurora_light_pairs_meet_wcag_aa() {
        // surf, page, soft, act
        for bg in [0xFFFFFF, 0xF5F3EE, 0xEFECE5, 0xEBE7DF] {
            aa(0x1F1D1A, bg);
            aa(0x5F5A52, bg);
            aa(0x69645A, bg);
        }
        aa(0xFFFFFF, 0x6D28D9);
        aa(0xFFFFFF, 0x5B21B6);
        aa(0xFFFFFF, 0x1F1D1A);
        aa(0xFFFFFF, 0xB42318);
        aa(0x5B21B6, 0xEFE9FF);
        aa(0x0E7490, 0xDCF4F8);
        aa(0x166534, 0xDCFCE7);
        aa(0xB42318, 0xFDECEA);
        aa(0xA8570A, 0xFBF0E2);
        aa(0x8F1C13, 0xFDECEA);
        for syn in [0x5B21B6, 0x1F6B45, 0xA4502A, 0x235F9A, 0x5F5A52] {
            aa(syn, 0xFFFFFF);
            aa(syn, 0xF5F3EE);
        }
    }

    #[test]
    fn aurora_dark_pairs_meet_wcag_aa() {
        // surf and popover, page, soft, act
        for bg in [0x232220, 0x1A1917, 0x2A2825, 0x302E2A] {
            aa(0xECEBE6, bg);
            aa(0xA39F96, bg);
            aa(0x9A968D, bg);
        }
        aa(0x14131F, 0xA78BFA);
        aa(0x14131F, 0xB9A3FB);
        aa(0x14131F, 0xECEBE6);
        aa(0x2A0A06, 0xFF8A7C);
        aa(0xD8B4FE, 0x24164A);
        aa(0x22D3EE, 0x0F2C36);
        aa(0x86EFAC, 0x12301C);
        aa(0xFF8A7C, 0x3A201C);
        aa(0xF2A65A, 0x2F2416);
        aa(0xFFB4A9, 0x3A201C);
        for syn in [0xBCAAF2, 0x86D7A8, 0xF1B391, 0x93C2EE, 0xA39F96] {
            aa(syn, 0x1A1917);
            aa(syn, 0x232220);
        }
    }

    #[test]
    fn pastel_tiles_keep_text_contrast_in_both_modes() {
        for tint in Tint::ALL {
            for dark in [false, true] {
                let (fg, bg) = tint.hex(dark);
                aa(fg, bg);
            }
        }
    }

    #[test]
    fn syntax_palette_applies_to_the_highlight_theme() {
        let base = HighlightTheme::default_light();
        let themed = astryx_highlight_theme(&AstryxTokens::light(), &base)
            .expect("palette deserialises into SyntaxColors");
        assert_ne!(themed.style.syntax, base.style.syntax);
        assert_eq!(hex(AstryxTokens::light().syntax_keyword), "#5B21B6");
        assert_eq!(hex(AstryxTokens::dark().syntax_string), "#86D7A8");
    }

    #[test]
    fn primary_action_is_the_aurora_violet() {
        assert_eq!(hex(AstryxTokens::light().accent), "#6D28D9");
        assert_eq!(hex(AstryxTokens::dark().accent), "#A78BFA");
        assert_eq!(hex(AstryxTokens::light().canvas), "#F5F3EE");
    }

    #[test]
    fn dark_shadows_carry_an_inset_ring_and_light_shadows_do_not() {
        assert!(AstryxTokens::dark().shadow_high().iter().any(|s| s.inset));
        assert!(!AstryxTokens::light().shadow_high().iter().any(|s| s.inset));
    }
}

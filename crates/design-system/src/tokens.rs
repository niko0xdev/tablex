//! Astryx Native semantic color, spacing, radius, typography, and density tokens,
//! plus full synchronization with `gpui-component`'s global `Theme`.

use ds_domain::{ThemeMode, UiDensity};
use gpui_kit::component::{Theme, ThemeMode as ComponentThemeMode};
use gpui_kit::{App, Hsla, Rgba, Window, rgb};

#[derive(Debug, Clone, Copy)]
pub struct AstryxTokens {
    pub is_dark: bool,
    pub canvas: Hsla,
    pub surface: Hsla,
    pub surface_raised: Hsla,
    pub surface_hover: Hsla,
    pub border: Hsla,
    pub border_subtle: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub text_disabled: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub on_accent: Hsla,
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
}

impl AstryxTokens {
    pub fn light() -> Self {
        Self {
            is_dark: false,
            canvas: rgb(0xFFFFFF).into(),
            surface: rgb(0xF6F7F9).into(),
            surface_raised: rgb(0xEFF1F5).into(),
            surface_hover: rgb(0xE8EBF0).into(),
            border: rgb(0xE0E3E8).into(),
            border_subtle: rgb(0xECEEF2).into(),
            text_primary: rgb(0x20242B).into(),
            text_secondary: rgb(0x59616E).into(),
            text_muted: rgb(0x767F8D).into(),
            text_disabled: rgb(0x9BA3B0).into(),
            accent: rgb(0x2463D4).into(),
            accent_hover: rgb(0x1D53B8).into(),
            on_accent: rgb(0xFFFFFF).into(),
            selection: rgb(0xE8EFFC).into(),
            focus_ring: rgb(0x2463D4).into(),
            success: rgb(0x217451).into(),
            success_bg: rgb(0xE8F5EE).into(),
            danger: rgb(0xB83232).into(),
            danger_bg: rgb(0xFDECEC).into(),
            warning: rgb(0x946000).into(),
            warning_bg: rgb(0xFEF5E4).into(),
            prod_bg: rgb(0xB83232).into(),
            prod_fg: rgb(0xFFFFFF).into(),
            prod_border: rgb(0x8C2020).into(),
        }
    }

    pub fn dark() -> Self {
        Self {
            is_dark: true,
            canvas: rgb(0x17191C).into(),
            surface: rgb(0x1E2025).into(),
            surface_raised: rgb(0x25282E).into(),
            surface_hover: rgb(0x2C3038).into(),
            border: rgb(0x32363E).into(),
            border_subtle: rgb(0x262930).into(),
            text_primary: rgb(0xEDF0F3).into(),
            text_secondary: rgb(0x969DA7).into(),
            text_muted: rgb(0x757D8A).into(),
            text_disabled: rgb(0x5A616E).into(),
            accent: rgb(0x85ABFA).into(),
            accent_hover: rgb(0x9BBBF8).into(),
            on_accent: rgb(0x111827).into(),
            selection: rgb(0x263854).into(),
            focus_ring: rgb(0x85ABFA).into(),
            success: rgb(0x69C79B).into(),
            success_bg: rgb(0x193126).into(),
            danger: rgb(0xF08080).into(),
            danger_bg: rgb(0x381D20).into(),
            warning: rgb(0xE9B85C).into(),
            warning_bg: rgb(0x352A16).into(),
            prod_bg: rgb(0xC93B3B).into(),
            prod_fg: rgb(0xFFFFFF).into(),
            prod_border: rgb(0xF08080).into(),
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
}

/// Synchronizes `gpui-component`'s global theme (used by Input, Editor, Button, TitleBar)
/// with the active Astryx Native Light/Dark palette so there is zero theme clashing.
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
    theme.background = tokens.canvas;
    theme.foreground = tokens.text_primary;
    theme.secondary = tokens.surface_raised;
    theme.secondary_foreground = tokens.text_primary;
    theme.secondary_hover = tokens.surface_hover;
    theme.muted = tokens.surface;
    theme.muted_foreground = tokens.text_secondary;
    theme.border = tokens.border;
    theme.input = tokens.border;
    theme.ring = tokens.focus_ring;
    theme.primary = tokens.accent;
    theme.primary_foreground = tokens.on_accent;
    theme.primary_hover = tokens.accent_hover;
    theme.accent = tokens.selection;
    theme.accent_foreground = tokens.text_primary;
    theme.title_bar = tokens.surface;
    theme.title_bar_border = tokens.border;
    theme.sidebar = tokens.surface;
    theme.sidebar_foreground = tokens.text_primary;
    theme.sidebar_border = tokens.border;
    theme.list_hover = tokens.surface_hover;
    theme.list_active = tokens.selection;
    theme.list_active_border = tokens.accent;
}

/// Astryx Native spacing scale (4 / 8 / 12 / 16 / 24 / 32 pt).
pub mod spacing {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 24.0;
    pub const XXL: f32 = 32.0;
}

/// Astryx Native corner radii (4 / 6 / 8 pt).
pub mod radii {
    pub const SM: f32 = 4.0;
    pub const MD: f32 = 6.0;
    pub const LG: f32 = 8.0;
}

/// Astryx Native layout geometry defaults.
pub mod layout {
    pub const SIDEBAR_DEFAULT_PT: f32 = 252.0;
    pub const SIDEBAR_MIN_PT: f32 = 180.0;
    pub const SIDEBAR_MAX_PT: f32 = 420.0;
    pub const INSPECTOR_DEFAULT_PT: f32 = 284.0;
    pub const MIN_WINDOW_WIDTH_PT: f32 = 900.0;
    pub const MIN_WINDOW_HEIGHT_PT: f32 = 600.0;
}

pub fn density_row_height(density: UiDensity) -> f32 {
    density.row_height_pt()
}

/// Computes WCAG 2.1 contrast ratio between two sRGB hex colors (0xRRGGBB).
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
    0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.7152 * 0.0 + 0.0722 * channel(c.b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantic_tokens_meet_wcag_aa_contrast() {
        assert!(wcag_contrast_ratio(0x20242B, 0xFFFFFF) >= 4.5);
        assert!(wcag_contrast_ratio(0x20242B, 0xF6F7F9) >= 4.5);
        assert!(wcag_contrast_ratio(0xEDF0F3, 0x17191C) >= 4.5);
        assert!(wcag_contrast_ratio(0xEDF0F3, 0x1E2025) >= 4.5);
        assert!(wcag_contrast_ratio(0x59616E, 0xFFFFFF) >= 4.5);
        assert!(wcag_contrast_ratio(0x969DA7, 0x17191C) >= 4.5);
        assert!(wcag_contrast_ratio(0xFFFFFF, 0x2463D4) >= 4.5);
        assert!(wcag_contrast_ratio(0x111827, 0x85ABFA) >= 4.5);
        assert!(wcag_contrast_ratio(0xFFFFFF, 0xB83232) >= 4.5);
        assert!(wcag_contrast_ratio(0xFFFFFF, 0xC93B3B) >= 4.5);
    }
}

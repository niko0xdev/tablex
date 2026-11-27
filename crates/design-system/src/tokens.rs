//! Astryx Native semantic color, spacing, radius, typography, and density tokens.

use ds_domain::{ThemeMode, UiDensity};
use gpui_kit::{Hsla, Rgba, rgb};

#[derive(Debug, Clone, Copy)]
pub struct AstryxTokens {
    pub is_dark: bool,
    pub canvas: Hsla,
    pub surface: Hsla,
    pub surface_raised: Hsla,
    pub border: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_disabled: Hsla,
    pub accent: Hsla,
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
            surface_raised: rgb(0xF0F2F5).into(),
            border: rgb(0xE0E3E8).into(),
            text_primary: rgb(0x20242B).into(),
            text_secondary: rgb(0x59616E).into(),
            text_disabled: rgb(0x8B93A1).into(),
            accent: rgb(0x2463D4).into(),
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
            surface: rgb(0x202226).into(),
            surface_raised: rgb(0x25282C).into(),
            border: rgb(0x373A40).into(),
            text_primary: rgb(0xEDF0F3).into(),
            text_secondary: rgb(0x969DA7).into(),
            text_disabled: rgb(0x636A75).into(),
            accent: rgb(0x85ABFA).into(),
            on_accent: rgb(0x111827).into(),
            selection: rgb(0x293B57).into(),
            focus_ring: rgb(0x85ABFA).into(),
            success: rgb(0x69C79B).into(),
            success_bg: rgb(0x1B3328).into(),
            danger: rgb(0xF08080).into(),
            danger_bg: rgb(0x3B1F22).into(),
            warning: rgb(0xE9B85C).into(),
            warning_bg: rgb(0x382D18).into(),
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
    pub const SIDEBAR_DEFAULT_PT: f32 = 240.0;
    pub const SIDEBAR_MIN_PT: f32 = 180.0;
    pub const SIDEBAR_MAX_PT: f32 = 420.0;
    pub const INSPECTOR_DEFAULT_PT: f32 = 280.0;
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
    0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantic_tokens_meet_wcag_aa_contrast() {
        // Primary text on canvas & surface (>= 4.5:1)
        assert!(wcag_contrast_ratio(0x20242B, 0xFFFFFF) >= 4.5);
        assert!(wcag_contrast_ratio(0x20242B, 0xF6F7F9) >= 4.5);
        assert!(wcag_contrast_ratio(0xEDF0F3, 0x17191C) >= 4.5);
        assert!(wcag_contrast_ratio(0xEDF0F3, 0x202226) >= 4.5);

        // Secondary text on canvas (>= 4.5:1)
        assert!(wcag_contrast_ratio(0x59616E, 0xFFFFFF) >= 4.5);
        assert!(wcag_contrast_ratio(0x969DA7, 0x17191C) >= 4.5);

        // On-accent contrast (>= 4.5:1)
        assert!(wcag_contrast_ratio(0xFFFFFF, 0x2463D4) >= 4.5);
        assert!(wcag_contrast_ratio(0x111827, 0x85ABFA) >= 4.5);

        // Prod badge contrast (>= 4.5:1)
        assert!(wcag_contrast_ratio(0xFFFFFF, 0xB83232) >= 4.5);
        assert!(wcag_contrast_ratio(0xFFFFFF, 0xC93B3B) >= 4.5);
    }
}

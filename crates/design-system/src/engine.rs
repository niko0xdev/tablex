//! Database engine marks: the brand glyph for each `EngineKind` on its own Aurora pastel
//! tile, so a connection's engine is recognisable at a glance.
//!
//! The glyphs are Simple Icons (CC0) masks embedded at compile time and served through
//! [`StudioAssets`], which wraps the gpui-kit icon catalogue. A mark never stands alone:
//! callers keep the engine or connection name next to it, so colour and shape are never the
//! only cue.

use std::borrow::Cow;

use ds_domain::EngineKind;
use gpui_kit::{
    AssetSource, Div, Hsla, ParentElement as _, Result, SharedString, Styled as _, div, px, rgb,
    svg,
};

use crate::tokens::{AstryxTokens, Tint};

const POSTGRES_SVG: &[u8] = include_bytes!("../assets/engines/postgresql.svg");
const MYSQL_SVG: &[u8] = include_bytes!("../assets/engines/mysql.svg");
const MARIADB_SVG: &[u8] = include_bytes!("../assets/engines/mariadb.svg");
const SQLITE_SVG: &[u8] = include_bytes!("../assets/engines/sqlite.svg");

pub const TABLEX_ICON_PATH: &str = "brand/tablex.png";
const TABLEX_PNG: &[u8] = include_bytes!("../assets/brand/tablex.png");

const STUDIO_ASSETS: [(&str, &[u8]); 5] = [
    (TABLEX_ICON_PATH, TABLEX_PNG),
    ("engines/postgresql.svg", POSTGRES_SVG),
    ("engines/mysql.svg", MYSQL_SVG),
    ("engines/mariadb.svg", MARIADB_SVG),
    ("engines/sqlite.svg", SQLITE_SVG),
];

/// The application mark, engine marks, and gpui-kit icon catalogue.
#[derive(Clone, Copy, Debug, Default)]
pub struct StudioAssets;

impl AssetSource for StudioAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = STUDIO_ASSETS.iter().find(|(p, _)| *p == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        gpui_kit::assets::AllAssets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut out = gpui_kit::assets::AllAssets.list(path)?;
        out.extend(
            STUDIO_ASSETS
                .iter()
                .map(|(p, _)| *p)
                .filter(|p| p.starts_with(path))
                .map(SharedString::from),
        );
        Ok(out)
    }
}

/// Asset path of the engine's mark, for `svg().path(..)`.
pub fn engine_icon_path(engine: EngineKind) -> &'static str {
    match engine {
        EngineKind::Postgres => "engines/postgresql.svg",
        EngineKind::Mysql => "engines/mysql.svg",
        EngineKind::MariaDb => "engines/mariadb.svg",
        EngineKind::Sqlite => "engines/sqlite.svg",
    }
}

/// The Aurora pastel tile an engine's mark sits on. Each engine gets a different tile so
/// neighbouring connections read apart even before the glyph shape is noticed.
pub fn engine_tint(engine: EngineKind) -> Tint {
    match engine {
        EngineKind::Postgres => Tint::Sky,
        EngineKind::Mysql => Tint::Butter,
        EngineKind::MariaDb => Tint::Peach,
        EngineKind::Sqlite => Tint::Mint,
    }
}

/// Tint for an engine mark as `(glyph, tile)` hex colours for the given mode, taken from
/// the Aurora pastel tiles (at least 4.5:1 in both modes).
pub fn engine_brand_hex(engine: EngineKind, dark: bool) -> (u32, u32) {
    engine_tint(engine).hex(dark)
}

/// Brand tint as GPUI colours: `(glyph, tile)`.
pub fn engine_brand(engine: EngineKind, tokens: &AstryxTokens) -> (Hsla, Hsla) {
    let (fg, bg) = engine_brand_hex(engine, tokens.is_dark);
    (rgb(fg).into(), rgb(bg).into())
}

/// The bare engine glyph at `size` points, tinted with its tile colour.
pub fn engine_glyph(tokens: &AstryxTokens, engine: EngineKind, size: f32) -> gpui_kit::Svg {
    let (fg, _) = engine_brand(engine, tokens);
    svg()
        .path(engine_icon_path(engine))
        .size(px(size))
        .flex_shrink_0()
        .text_color(fg)
}

/// A rounded tile holding the engine mark: the standard way to show a connection's engine
/// next to its name (sidebar card, explorer, connection cards, chips, palette rows).
pub fn engine_badge(tokens: &AstryxTokens, engine: EngineKind, size: f32) -> Div {
    let (_, bg) = engine_brand(engine, tokens);
    div()
        .flex_shrink_0()
        .size(px(size))
        .rounded(px((size * 0.3).round()))
        .bg(bg)
        .flex()
        .items_center()
        .justify_center()
        .child(engine_glyph(tokens, engine, (size * 0.62).round()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::wcag_contrast_ratio;

    const ALL: [EngineKind; 4] = [
        EngineKind::Postgres,
        EngineKind::Mysql,
        EngineKind::MariaDb,
        EngineKind::Sqlite,
    ];

    #[test]
    fn every_engine_has_an_embedded_mark() {
        for e in ALL {
            let bytes = StudioAssets
                .load(engine_icon_path(e))
                .expect("load")
                .expect("embedded");
            let text = std::str::from_utf8(&bytes).expect("utf-8");
            assert!(text.starts_with("<svg") && text.contains("<path"), "{e:?}");
            assert!(!text.contains("<script"), "{e:?}");
        }
    }

    #[test]
    fn other_paths_fall_through_to_the_icon_catalogue() {
        assert!(!matches!(
            StudioAssets.load("engines/oracle.svg"),
            Ok(Some(_))
        ));
        let listed = StudioAssets.list("engines/").unwrap();
        assert_eq!(listed.len(), 4);
    }

    #[test]
    fn marks_keep_non_text_contrast_on_their_tiles_in_both_modes() {
        for e in ALL {
            for dark in [false, true] {
                let (fg, bg) = engine_brand_hex(e, dark);
                let ratio = wcag_contrast_ratio(fg, bg);
                assert!(ratio >= 3.0, "{e:?} dark={dark}: {ratio:.2}");
            }
        }
    }
}

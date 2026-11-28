//! Database engine marks: the brand glyph for each `EngineKind`, tinted with the engine's
//! brand colour so a connection's engine is recognisable at a glance.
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

use crate::tokens::AstryxTokens;

const POSTGRES_SVG: &[u8] = include_bytes!("../assets/engines/postgresql.svg");
const MYSQL_SVG: &[u8] = include_bytes!("../assets/engines/mysql.svg");
const MARIADB_SVG: &[u8] = include_bytes!("../assets/engines/mariadb.svg");
const SQLITE_SVG: &[u8] = include_bytes!("../assets/engines/sqlite.svg");

const ENGINE_ASSETS: [(&str, &[u8]); 4] = [
    ("engines/postgresql.svg", POSTGRES_SVG),
    ("engines/mysql.svg", MYSQL_SVG),
    ("engines/mariadb.svg", MARIADB_SVG),
    ("engines/sqlite.svg", SQLITE_SVG),
];

/// The application's asset source: the engine marks plus every gpui-kit icon.
#[derive(Clone, Copy, Debug, Default)]
pub struct StudioAssets;

impl AssetSource for StudioAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = ENGINE_ASSETS.iter().find(|(p, _)| *p == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        gpui_kit::assets::AllAssets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut out = gpui_kit::assets::AllAssets.list(path)?;
        out.extend(
            ENGINE_ASSETS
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

/// Brand tint for an engine mark as `(glyph, tile)` hex colours for the given mode.
///
/// Light mode uses each project's own brand colour on a pale tile; dark mode lifts the
/// glyph so it keeps at least 3:1 against its tile (WCAG 1.4.11, non-text contrast).
pub fn engine_brand_hex(engine: EngineKind, dark: bool) -> (u32, u32) {
    match (engine, dark) {
        (EngineKind::Postgres, false) => (0x336791, 0xE6EEF6),
        (EngineKind::Postgres, true) => (0x9DBFE3, 0x22344A),
        (EngineKind::Mysql, false) => (0x00618A, 0xE3F1F6),
        (EngineKind::Mysql, true) => (0x7FC4E0, 0x1C3640),
        (EngineKind::MariaDb, false) => (0x003545, 0xF6ECE7),
        (EngineKind::MariaDb, true) => (0xE0A890, 0x40291F),
        (EngineKind::Sqlite, false) => (0x0F80CC, 0xE4F1FA),
        (EngineKind::Sqlite, true) => (0x8CCBF2, 0x183549),
    }
}

/// Brand tint as GPUI colours: `(glyph, tile)`.
pub fn engine_brand(engine: EngineKind, tokens: &AstryxTokens) -> (Hsla, Hsla) {
    let (fg, bg) = engine_brand_hex(engine, tokens.is_dark);
    (rgb(fg).into(), rgb(bg).into())
}

/// The bare engine glyph at `size` points, tinted with its brand colour.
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

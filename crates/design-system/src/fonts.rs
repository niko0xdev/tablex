//! Aurora typefaces, embedded at compile time: Plus Jakarta Sans for the interface and
//! IBM Plex Mono for SQL, values, and timings. See `assets/fonts/README.md` for provenance.

use std::borrow::Cow;

use gpui_kit::App;

/// UI family name, as registered by [`register_fonts`].
pub const UI_FAMILY: &str = "Plus Jakarta Sans";
/// Monospace family name, as registered by [`register_fonts`].
pub const MONO_FAMILY: &str = "IBM Plex Mono";

const FONT_FILES: [&[u8]; 9] = [
    include_bytes!("../assets/fonts/PlusJakartaSans-Regular.ttf"),
    include_bytes!("../assets/fonts/PlusJakartaSans-Medium.ttf"),
    include_bytes!("../assets/fonts/PlusJakartaSans-SemiBold.ttf"),
    include_bytes!("../assets/fonts/PlusJakartaSans-Bold.ttf"),
    include_bytes!("../assets/fonts/PlusJakartaSans-ExtraBold.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-Medium.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-SemiBold.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-Italic.ttf"),
];

/// Registers the embedded Aurora fonts with the text system. Call once, before the first
/// window opens. A failure leaves the system fonts in place and is logged, never fatal.
pub fn register_fonts(cx: &App) {
    let fonts = FONT_FILES.iter().map(|b| Cow::Borrowed(*b)).collect();
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        tracing::warn!(%err, "could not register the Aurora fonts; using system fonts");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_embedded_font_is_a_truetype_file() {
        for bytes in FONT_FILES {
            assert!(bytes.len() > 50_000);
            assert_eq!(&bytes[..4], &[0, 1, 0, 0], "TrueType sfnt header");
        }
    }
}

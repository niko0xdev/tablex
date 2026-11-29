//! The TableX mark shared with the macOS application bundle.

use std::sync::{Arc, LazyLock};

use gpui_kit::{Image, ImageFormat, Img, RenderImage, SvgRenderer, img};

use crate::StudioAssets;

static TABLEX_MARK: LazyLock<Arc<RenderImage>> = LazyLock::new(|| {
    Image::from_bytes(
        ImageFormat::Png,
        include_bytes!("../assets/brand/tablex.png").to_vec(),
    )
    .to_image_data(SvgRenderer::new(Arc::new(StudioAssets)))
    .expect("The embedded TableX mark is a valid PNG")
});

/// The app mark, decoded once so it is available on the first About frame.
pub fn tablex_mark() -> Img {
    img(Arc::clone(&TABLEX_MARK))
}

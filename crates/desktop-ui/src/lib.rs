//! Database Studio native macOS GPUI application shell implementing P0 screens UI01–UI16.

pub mod shell;
pub mod state;

pub use shell::{StudioShell, launch_desktop_app};

#[cfg(feature = "preview")]
pub use shell::preview::capture_previews;

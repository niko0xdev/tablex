//! Aurora design system for TableX: warm paper neutrals, a violet accent, pill
//! controls, floating surfaces, and the Plus Jakarta Sans and IBM Plex Mono typefaces.
//!
//! Type names keep their historical `Astryx` prefix so feature code reads stable semantic
//! roles; only the values and shapes behind them follow Aurora.

pub mod brand;
pub mod components;
pub mod engine;
pub mod fonts;
pub mod syntax;
pub mod tokens;

pub use components::*;
pub use engine::*;
pub use syntax::*;
pub use tokens::*;

//! Core domain types, invariants, typed values, errors, and port contracts.
//!
//! Architectural invariant: this crate MUST NOT depend on GPUI, cloud SDKs, or SQL drivers.

pub mod ai;
pub mod cloud;
pub mod connection;
pub mod error;
pub mod metadata;
pub mod ports;
pub mod query;
pub mod value;
pub mod workspace;

pub use ai::*;
pub use cloud::*;
pub use connection::*;
pub use error::*;
pub use metadata::*;
pub use ports::*;
pub use query::*;
pub use value::*;
pub use workspace::*;

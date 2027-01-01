//! Shared types and interfaces. Every other crate depends on this one and nothing else of ours.
//! Changing this file affects every part of the app.

pub mod fake;
pub mod model;
pub mod traits;
pub mod wire;

pub use model::*;
pub use traits::*;
pub use wire::*;

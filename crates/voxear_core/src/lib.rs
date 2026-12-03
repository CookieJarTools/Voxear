//! Foundations shared by every Voxear crate.

pub mod curve;
pub mod debug_draw;
pub mod ease;
pub mod launched_from;
pub mod logging;
pub mod memory;
pub mod profiling;
pub mod spring;
pub mod time;

pub use glam as math;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

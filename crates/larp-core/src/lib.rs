//! Shared plumbing for every larp crate and tool.
//!
//! * [`config`]: where the user's files live (never inside the repository).
//! * [`policy`]: the runtime half of rule #1, refusing to write
//!   game-derived data into the source tree.
//! * [`logging`]: one tracing setup for all binaries.
//! * [`sense`]: safe settings: the switches that break the game, and one line per value replaced.
//! * [`live`]: switches a bench flips while the game runs (`LARP_LIVE_FILE`).
//! * [`seed`]: the user's data folder made from the install where it lacks something.
//! * [`ui_plane`]: the interface plane's size on a native output (`LARP_UI_PLANE`).

pub mod config;
pub mod live;
pub mod logging;
pub mod pad;
pub mod policy;
pub mod seed;
pub mod sense;
pub mod switch;
pub mod ui_plane;

pub use config::Config;
pub use policy::{PolicyError, ensure_outside_repo};

/// Native ultrawide output selected and verified by the runner before GPU startup.
pub static NATIVE_OUTPUT: std::sync::OnceLock<(u32, u32)> = std::sync::OnceLock::new();

/// A line every crash report carries (`larp_loader`'s crash log): the GPU
/// layer's memory watch sets its summary here. Must take no lock.
pub static CRASH_NOTE: std::sync::OnceLock<fn() -> String> = std::sync::OnceLock::new();

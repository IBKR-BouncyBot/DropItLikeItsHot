//! The base of the dilih engine: what every other `dilih-*` crate may use.
//!
//! The dilih engine grows beside the `larp-*` crates and replaces them one
//! subsystem at a time (the plan is in the development notes). This crate
//! takes over from `larp-core`. So far it holds:
//!
//! * the **switch registry** ([`switch`]): every switch declared once, with
//!   its type, default, scope (read at start, live at a frame boundary, or
//!   part of a shader translation's cache key), owner and one line of
//!   documentation, and the only reads of a switch from the environment
//!   ([`env`]).
//!
//! Still to come: the snapshot that says where each value came from, where
//! the user's files live, and one logging set-up for all programs.
//!
//! It depends on no other crate of the workspace.

mod registry;
pub mod switch;

/// `std::env::var` and `var_os` for switches: `DILIH_<ID>` is read for
/// `LARP_<ID>` (see [`switch`]).
pub mod env {
    pub use crate::switch::{var, var_os};
}

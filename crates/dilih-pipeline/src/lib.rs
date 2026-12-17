//! The pipelines of the dilih engine.
//!
//! This crate takes over from `larp-pipeline` and from `larp-gpu`'s
//! `pipeline\`, `shader_cache` and `shader_replace`. So far it holds:
//!
//! * the **pipeline cache's policy** ([`cache`]): which held host pipelines
//!   are released when more are held than the budget (by count and by
//!   memory), its settings, the budget profile by the system's memory, and
//!   its counters. Plain data in, plain data out: no Windows type.
//!
//! Still in `larp-gpu` (`pipeline\`), behind the seam `pipeline\cache.rs`:
//! the host pipelines themselves, their keys, blobs, manifest, chunks and
//! precompile. They name D3D12 objects, the host's submissions and the
//! shader translator, which have no dilih crate yet; they move with
//! `dilih-d3d12` and `dilih-shader` (a dilih crate never depends on a larp one).
//!
//! It may depend on `dilih-core`, `dilih-abi`, `dilih-stats` and
//! `dilih-shader` only.

pub mod cache;

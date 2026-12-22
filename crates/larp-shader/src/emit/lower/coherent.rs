//! `LARP_GLC_COHERENT` (off by default): the writable views the console's code reaches with the
//! `glc` or `dlc` bit set are declared `globallycoherent`.
//!
//! On GFX10 a vector memory access names how far its data may stay in the compute unit's caches:
//! with `glc` a load misses the vector L0 cache and a store does not stay there, with `dlc` the
//! same holds for the shared L1 (GL1); either way the access is served by the L2, which every
//! compute unit sees. The console's compiler sets them where waves of one dispatch hand data to
//! each other through memory: one wave writes, a wave of another group reads it while the
//! dispatch still runs. On an atomic `glc` asks for the value from before instead (an atomic is
//! done in the L2 either way), so a returning atomic counts only with `=atomics`; `dlc` counts on
//! every access.
//!
//! The host's form of such a view is a UAV handle whose accesses the host driver may keep in its
//! caches; `globallycoherent` (bit 14 of the first dword of `dx.types.ResourceProperties`, and
//! the flag of a bound UAV's resource record) asks the driver for device-wide coherence on every
//! access through it. Where the console's code reaches a view with either bit anywhere, every
//! UAV handle of that view is so declared, not only the handles of the flagged accesses.
//!
//! A view is what [`View`] names: a root view by its root parameter, a table entry by its root
//! parameter and dword, a descriptor loaded from an address the code computes by its load, and
//! title memory reached through raw addresses as one. Handles that are not UAVs (a view read
//! through an SRV) are left alone: a read-only view has no coherence to declare.
//!
//! Part of the translation: the shader cache keys on it. A part of `Lower` kept in its own file
//! to keep `lower.rs` under the repository's file size limit.

#[allow(clippy::wildcard_imports)]
use super::*;
use super::super::GlcCoherent;
use std::collections::BTreeSet;

/// The globally coherent bit of `dx.types.ResourceProperties`' first dword.
pub(in crate::emit) const COHERENT: u32 = 0x4000;

/// A view of the program, as far as its descriptor's source tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::emit) enum View {
    /// A root view: its root parameter.
    Root(usize),
    /// A table entry: the root parameter of the table and the dword in it.
    Entry(usize, u32),
    /// The dwords from `first` of a descriptor load whose address the code computes.
    Load(Site, u8),
    /// Title memory reached through raw addresses (`Lower::memory`).
    Memory,
}

/// The views the console's code reaches with `glc` or `dlc` ([`Coherent::of`]), and those whose
/// handles the lowering so far declared globally coherent.
#[derive(Default)]
pub(in crate::emit) struct Coherent {
    reached: BTreeSet<View>,
    marked: BTreeSet<View>,
}

thread_local! {
    /// The views the last lowering that stood on this thread marked ([`last_views`]).
    static LAST: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The views the last program translated on this thread declared globally coherent: read right
/// after the translation, on the same thread.
pub fn last_views() -> u32 {
    LAST.get()
}

/// Forgets what an earlier program on this thread marked.
pub(in crate::emit) fn reset() {
    LAST.set(0);
}

/// Whether an access named `name` with `cache` asks for coherence in `mode`.
pub(in crate::emit) fn asks(name: &str, cache: &crate::gfx10::Cache, mode: GlcCoherent) -> bool {
    if name.contains("atomic") {
        cache.dlc || (mode == GlcCoherent::Atomics && cache.glc)
    } else {
        cache.glc || cache.dlc
    }
}

/// The view a descriptor source that picks no other source (a leaf of [`Source::leaves`]) is.
fn view_of(leaf: &Source, scalar: &HashMap<Site, Address>) -> Option<View> {
    match *leaf {
        Source::Loaded { load, first } => Some(match scalar.get(&load) {
            Some(a) if a.dynamic.is_none() && a.param != MEMORY && a.param != CODE => {
                View::Entry(a.param, a.offset / 4 + u32::from(first))
            }
            _ => View::Load(load, first),
        }),
        Source::Fetched { load, first } => Some(View::Load(load, first)),
        Source::Built { address, .. } => Some(View::Root(address.param)),
        _ => None,
    }
}

impl Coherent {
    /// The views the program `x` reaches with `glc` or `dlc` in `mode` (none when off).
    pub(in crate::emit) fn of(x: &Parts, scalar: &HashMap<Site, Address>, mode: GlcCoherent) -> Self {
        if mode == GlcCoherent::Off {
            return Coherent::default();
        }
        let mut reached = BTreeSet::new();
        for (b, block) in x.p.blocks.iter().enumerate() {
            for (i, inst) in block.insts.iter().enumerate() {
                let name = inst.name();
                let site = (b, i);
                match &inst.fields {
                    Fields::Buffer { cache, .. } | Fields::Image { cache, .. } if asks(name, cache, mode) => {
                        for d in x.res.descriptors.iter().filter(|d| d.site == site && d.role == Role::Resource) {
                            reached.extend(d.source.leaves().into_iter().filter_map(|l| view_of(l, scalar)));
                        }
                    }
                    Fields::Smem { cache, .. } if name.starts_with("s_buffer_") && asks(name, cache, mode) => {
                        for d in x.res.descriptors.iter().filter(|d| d.site == site && d.role == Role::Resource) {
                            reached.extend(d.source.leaves().into_iter().filter_map(|l| view_of(l, scalar)));
                        }
                    }
                    Fields::Flat { cache, .. } if !name.starts_with("scratch_") && asks(name, cache, mode) => {
                        match scalar.get(&site) {
                            Some(a) if a.param == MEMORY => {
                                reached.insert(View::Memory);
                            }
                            Some(a) if a.param != CODE => {
                                reached.insert(View::Root(a.param));
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
        }
        Coherent { reached, marked: BTreeSet::new() }
    }

    /// Whether one of the views `src` picks from is reached with `glc` or `dlc`; those are then
    /// marked.
    fn reaches(&mut self, src: &Source, scalar: &HashMap<Site, Address>) -> bool {
        if self.reached.is_empty() {
            return false;
        }
        let views: Vec<View> = src.leaves().into_iter().filter_map(|l| view_of(l, scalar)).collect();
        if !views.iter().any(|v| self.reached.contains(v)) {
            return false;
        }
        self.marked.extend(views.into_iter().filter(|v| self.reached.contains(v)));
        true
    }

    /// The views marked so far.
    pub(in crate::emit) fn marked(&self) -> usize {
        self.marked.len()
    }
}

impl Lower<'_> {
    /// `props` of a heap handle of the descriptor `src`: globally coherent where `src` is a UAV
    /// of a view the code reaches with `glc` or `dlc` ([`Coherent`]).
    pub(super) fn coherent_props(&mut self, src: &Source, sampler: bool, props: (u32, u32)) -> (u32, u32) {
        if sampler || props.0 & 0x1000 == 0 || matches!(src, Source::Built { .. }) {
            return props;
        }
        if self.coherent.reaches(src, &self.scalar) { (props.0 | COHERENT, props.1) } else { props }
    }

    /// Whether the root UAV of the built descriptor `src` is globally coherent ([`Coherent`]).
    pub(super) fn coherent_root(&mut self, src: &Source) -> bool {
        self.coherent.reaches(src, &self.scalar)
    }

    /// `props` of a handle of title memory reached through a raw address ([`Self::memory`]).
    pub(super) fn coherent_memory(&mut self, props: (u32, u32)) -> (u32, u32) {
        if self.coherent.reached.contains(&View::Memory) {
            self.coherent.marked.insert(View::Memory);
            (props.0 | COHERENT, props.1)
        } else {
            props
        }
    }

    /// Keeps the count of views marked for [`last_views`], when the lowering stands.
    pub(super) fn publish_coherent(&self) {
        LAST.set(self.coherent.marked() as u32);
    }
}

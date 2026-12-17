//! Clean-up passes from larp-more-better v0.4.1 (github.com/larp-more-better/larp-more-better,
//! GPL-3.0-or-later; its corresponding source, branch `source-v0.4.1`, tag `v0.4.1-src`,
//! commit 97d0b6f, engine ba57a1d), read from its source and ported by hand to this module's
//! types and the pass manager (`super::super::passes`). Each has its own switch:
//! [`FLM3`] (with `LARP_LMB_FLM3_CLASS`) and [`GUARD_SELECTS`] are on by default (`=0` turns
//! one off), the others off; `LARP_LMB_PASSES=<list>|all` adds several ([`passes`]).
//!
//! - [`DOM_LOADS`] (`LARP_LMB_DOM_LOADS`; its `DOM_LOADS` bit of `emit/bitcode/opt.rs`,
//!   `memory_regions` and the region keys of `merge`): a read through a view the program
//!   cannot write through gives the result of the same read in a block above it, while no
//!   path between them holds a store, an atomic, a barrier or another call with an effect.
//! - [`LOOP_READS`] (`LARP_LMB_LOOP_READS`; its `LICM` bit with `LARP_LICM_CBUF=1`, `licm`,
//!   `can_hoist`, `split_preheader` of `opt.rs`): what a loop makes of values from outside it
//!   is made once before it, reads included ([`loops`]).
//! - [`SINK`] (`LARP_LMB_SINK`; its `LARP_SHADER_SINK_LCA`, `sink_to_lca` of `opt.rs`): an
//!   instruction without an effect moves down to the one block all its readers are in or
//!   below ([`sink`]).
//! - [`BOUNDED_LOOPS`] (`LARP_LMB_BOUNDED_LOOPS`; its `LARP_BOUNDED_LOOPS`,
//!   `opt/bounded_loops.rs`): a loop proven to end within its iteration limit loses the
//!   limit's count and test ([`bounded_loops`]).
//! - [`FLM3`] (`LARP_LMB_FLM3`; its `LARP_FLM3`, `opt/flm3.rs`, which names
//!   "Native-Runtime-AMD" as its own origin): a legacy multiply `LARP_FAST_FP` keeps guarded
//!   is the plain product where its factors are found finite ([`flm3`]).
//!   `LARP_LMB_FLM3_CLASS` (on; [`flm3_class`]) asks it also in a program that tests a float's
//!   class, as the original does: ours holds the pass back there with it off.
//! - [`GUARD_SELECTS`] (`LARP_LMB_GUARD_SELECTS`; its `narrow_guarded_selects` of `opt.rs`,
//!   `opt/guarded_facts.rs` and `remove_guarded_selects` of `opt/vodka_passes.rs`): a select
//!   read only where its condition is known is the arm read there ([`guards`]).
//!
//! Not ported, and why: its `fuse_fmad_candidates` (nothing in its lowering marks a
//! candidate: the fusion never runs as shipped) and `LARP_E3_FMAD_CONTRACT` (inert as
//! shipped); the register-pressure budgets of its loop pass (`LARP_W32_PRESSURE_HOIST`, the
//! tune table, the cliff cap: off in its engine); its D2 passes (ours are the same passes
//! with later fixes).

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::OnceLock;

use super::super::{Bin, Cast, Const, Module, Op, Term, Ty, TypeDef, V, for_each_operand, pred, successors};
use super::{Effect, FixedFuncs, Tree, map_operands, mask, resolve, signed};
use crate::emit::shader::{ROOT_CBV_SPACE, SLOT_MEMORY};

mod bounded_loops;
mod flm3;
mod guards;
mod loops;
mod sink;
#[cfg(test)]
mod tests;

pub const DOM_LOADS: u8 = 1;
pub const LOOP_READS: u8 = 2;
pub const SINK: u8 = 4;
pub const BOUNDED_LOOPS: u8 = 8;
pub const FLM3: u8 = 16;
pub const GUARD_SELECTS: u8 = 32;
pub const ALL: u8 = 63;

/// Each pass: its word in `LARP_LMB_PASSES`, its own switch, its bit.
pub const PASSES: [(&str, &str, u8); 6] = [
    ("dom-loads", "LARP_LMB_DOM_LOADS", DOM_LOADS),
    ("loop-reads", "LARP_LMB_LOOP_READS", LOOP_READS),
    ("sink", "LARP_LMB_SINK", SINK),
    ("bounded-loops", "LARP_LMB_BOUNDED_LOOPS", BOUNDED_LOOPS),
    ("flm3", "LARP_LMB_FLM3", FLM3),
    ("guard-selects", "LARP_LMB_GUARD_SELECTS", GUARD_SELECTS),
];

/// The switches that turn these passes on: what a plain twin's translation and cache key
/// take as unset (`LARP_LMB_PASSES_LIVE`, `larp-gpu` `shader_cache`).
pub const SWITCHES: [&str; 8] = [
    "LARP_LMB_PASSES",
    "LARP_LMB_DOM_LOADS",
    "LARP_LMB_LOOP_READS",
    "LARP_LMB_SINK",
    "LARP_LMB_BOUNDED_LOOPS",
    "LARP_LMB_FLM3",
    "LARP_LMB_GUARD_SELECTS",
    "LARP_LMB_FLM3_CLASS",
];

thread_local! {
    /// [`without`]: the passes are off on this thread.
    static OFF: Cell<bool> = const { Cell::new(false) };
    /// A test's passes, in place of the switches'.
    #[cfg(test)]
    pub(crate) static TEST_PASSES: Cell<Option<u8>> = const { Cell::new(None) };
    /// A test's [`flm3_class`], in place of the switch's.
    #[cfg(test)]
    pub(crate) static TEST_FLM3_CLASS: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Runs `f` with every pass of this module off, as a run without their switches translates:
/// a program's plain twin (`LARP_LMB_PASSES_LIVE`).
pub fn without<R>(f: impl FnOnce() -> R) -> R {
    let was = OFF.replace(true);
    let r = f();
    OFF.set(was);
    r
}

/// `LARP_LMB_PASSES`' value as bits: words of [`PASSES`] between commas or spaces, or `all`
/// (or `1`) for every pass. A word that is none of them names nothing.
pub fn parse(value: Option<&str>) -> u8 {
    let mut bits = 0;
    for word in value.unwrap_or("").split([',', ' ']).map(str::trim) {
        bits |= match word {
            "all" | "1" => ALL,
            _ => PASSES.iter().find(|(w, ..)| *w == word).map_or(0, |p| p.2),
        };
    }
    bits
}

/// The passes the switches ask for, whatever the program: [`FLM3`] and [`GUARD_SELECTS`] are
/// on by default (their switches `=0` turn them off), the others off unless asked for.
pub fn asked() -> u8 {
    if OFF.get() {
        return 0;
    }
    #[cfg(test)]
    if let Some(p) = TEST_PASSES.get() {
        return p;
    }
    static SET: OnceLock<u8> = OnceLock::new();
    *SET.get_or_init(|| {
        let mut bits = parse(dilih_core::env::var("LARP_LMB_PASSES").ok().as_deref());
        for (_, switch, bit) in PASSES {
            if dilih_core::switch::on(switch) {
                bits |= bit;
            }
        }
        bits
    })
}

/// The passes of the program being translated: [`asked`], but none for a program
/// `by_hash` holds to fewer clean-up passes (what broke with those may break with these),
/// and no [`FLM3`] for the programs larp-more-better itself keeps on its sound multiply
/// ([`flm3::SOUND`]).
pub fn passes() -> u8 {
    let asked = asked();
    if asked == 0 {
        return 0;
    }
    let hash = crate::emit::by_hash::current_hash();
    if crate::emit::by_hash::opt_passes_of(hash).is_some() {
        return 0;
    }
    if flm3::SOUND.contains(&hash) { asked & !FLM3 } else { asked }
}

/// Whether the program `hash` is one larp-more-better keeps on its exact legacy multiply
/// ([`flm3::SOUND`]: the ray-traced reflection, lighting and shadow denoisers, the shadow masks
/// and the bloom and corona passes); `by_hash::denoiser_exact_mul_of` keeps them on it under
/// `LARP_FAST_FP` too.
pub(crate) fn sound(hash: u64) -> bool {
    flm3::SOUND.contains(&hash)
}

/// `LARP_LMB_FLM3_CLASS` (on by default; `=0` turns it off): with [`FLM3`], the lowering asks
/// the pass's analysis for each legacy multiply also in a program that tests a float's class
/// (`v_cmp_class_*`), where ours with the switch off keeps every guard as without the pass. The
/// original has no such hold (its `legacy_mul`, `emit/lower.rs`). The analysis takes what
/// the program reads as finite; a program that tests for NaN or infinity may be one that
/// reads them.
pub fn flm3_class() -> bool {
    if OFF.get() {
        return false;
    }
    #[cfg(test)]
    if let Some(on) = TEST_FLM3_CLASS.get() {
        return on;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| dilih_core::switch::on("LARP_LMB_FLM3_CLASS"))
}

/// Whether `a` dominates `b` in the tree of immediate dominators `idom` (the entry its own).
fn dominates(idom: &[usize], a: usize, mut b: usize) -> bool {
    loop {
        if b == a {
            return true;
        }
        let p = idom[b];
        if p == b || p == usize::MAX {
            return false;
        }
        b = p;
    }
}

/// Whether `f` (a call with an effect) is none of the known kinds: not a barrier, an output
/// write, a buffer or texture store or an atomic. After such a call (a discard) a lane may
/// not run on.
fn unknown_write(name: &str) -> bool {
    let name = name.strip_prefix("dx.op.").unwrap_or(name);
    !(name == "barrier"
        || name.starts_with("storeOutput")
        || name.starts_with("storeVertexOutput")
        || name.starts_with("storePrimitiveOutput")
        || matches!(name, "emitIndices" | "setMeshOutputCounts" | "emitStream" | "cutStream")
        || name.starts_with("bufferStore")
        || name.starts_with("rawBufferStore")
        || name.starts_with("textureStore")
        || name.starts_with("atomicBinOp")
        || name.starts_with("atomicCompareExchange"))
}

impl Module {
    /// [`DOM_LOADS`]: per block, the memory region it begins in. A region is a stretch of
    /// the program with no write in it: it begins at the entry, after each instruction
    /// with an effect ([`Effect::Writes`]: stores, atomics, barriers, outputs, discards),
    /// and at every block whose predecessors do not all end in one region (a loop's header
    /// among them: its back edge's block is walked after it). Two reads in one region,
    /// the first in a block above the second, have no write on any path between them.
    pub(super) fn memory_regions(&self, tree: &Tree, effects: &[Effect]) -> Vec<usize> {
        let n = self.blocks.len();
        let mut entry: Vec<_> = (0..n).collect();
        let mut exit = vec![None; n];
        for &b in &tree.order {
            if let Some((&p, rest)) = tree.preds[b].split_first()
                && let Some(region) = exit[p]
                && rest.iter().all(|&p| exit[p] == Some(region))
            {
                entry[b] = region;
            }
            let last_write = self.blocks[b].body.iter().rev().find(|&&i| self.class(effects, i) == Effect::Writes);
            exit[b] = Some(last_write.map_or(entry[b], |&i| n + i as usize));
        }
        entry
    }

    /// Whether `handle` is an annotated view the program cannot write through: its
    /// resource properties have neither the UAV bit (12) nor the ROV bit (13).
    fn annotated_read_only(&self, handle: V) -> bool {
        let V::Inst(a) = handle else { return false };
        let Op::Call(f, args) = &self.insts[a as usize].op else { return false };
        if self.funcs[*f as usize].name != "dx.op.annotateHandle" {
            return false;
        }
        let Some(&V::Const(props)) = args.get(2) else { return false };
        let Const::Aggregate(fields) = &self.consts[props as usize].1 else { return false };
        fields.first().and_then(|&w| self.int_k(V::Const(w))).is_some_and(|(_, kind)| kind & 0x3000 == 0)
    }

    /// [`DOM_LOADS`]: whether `i` is a read at places its arguments name (a buffer or
    /// texture load, a sample at a given level or gradient, a gather; not a sample that
    /// takes its level from the neighbouring pixels) of a view the program cannot write
    /// through.
    pub(super) fn region_read(&self, i: u32) -> bool {
        let Op::Call(f, args) = &self.insts[i as usize].op else { return false };
        let name = self.funcs[*f as usize].name.as_str();
        let short = name.strip_prefix("dx.op.").unwrap_or(name);
        ["rawBufferLoad.", "bufferLoad.", "textureLoad.", "sampleLevel.", "sampleGrad.", "sampleCmpLevelZero.", "textureGather."]
            .iter()
            .any(|p| short.starts_with(p))
            && args.get(1).is_some_and(|&h| self.annotated_read_only(h))
    }
}

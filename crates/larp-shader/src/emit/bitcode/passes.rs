//! The pass manager of the clean-up over a finished module (`docs/dev/DILIH-ENGINE.md`, M8):
//! each pass is a named unit with a contract ([`Pass`]), the order they run in is a table
//! ([`ORDER`]), and what a translation runs of it is a [`Pipeline`] built from the switches'
//! values in one place ([`Selection::from_switches`], [`Pipeline::build`]).
//!
//! The passes' own code is where it was (`opt.rs`, `opt/vodka*`, `d2.rs`); this module holds
//! what was spread through `Module::optimise_full`, `vodka_round`, `vodka_blocks` and
//! `vodka_last`: which pass runs for which bit, in which order, in how many rounds. The move
//! changed no translation (`emit/passes_golden_tests.rs` holds the bytes over a matrix of
//! switch combinations).
//!
//! To move: with `emit\bitcode` to the crate `dilih-shader` (M11; a larp crate may depend on
//! a dilih crate, never the reverse, and the module's types, which every pass reads, are
//! still here). Nothing in this file reads a switch but [`Selection::from_switches`] and
//! [`stats::on`]; `dilih-shader` takes the rest as it is and gets its [`Selection`] from
//! `TranslateOpts`.
//!
//! The passes ported from larp-more-better v0.4.1 (`opt::lmb`, each behind its own switch,
//! two of them on by default) are selected by [`Selection::lmb`], not by a bit of `LARP_SHADER_OPT`:
//! a selection's bits here are 64, `opt`'s pass bits in the low half and `lmb`'s above
//! ([`lmb_bit`]).
//!
//! A new pass: its code as a method of `Module`, its [`Pass`] in the list below with what it
//! needs, gives and keeps, a bit in `opt`, and one [`Slot`] in [`ORDER`].
//! `the_contracts_hold_over_the_corpus` then checks what it declared.

use super::Module;
use super::opt::lmb;
use super::opt::{
    BARRIERS, CFG, DEAD, DIAMONDS, FACTS, FIXED, FOLD, HEAP_HOIST, LEGACY_SWEEP, LICM, LINEAR, LOADS, NARROW, OptContext, REUSE, SCAN,
    SELECT_TREES, TABLE_LOADS, VODKA, WATERFALL, WAVE_UNIFORM, WIDE,
};

#[path = "passes/stats.rs"]
pub(crate) mod stats;

/// What holds of a module between two passes: the facts a pass may ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Facts(u8);

#[cfg_attr(not(test), allow(dead_code))]
impl Facts {
    pub const NONE: Self = Self(0);
    /// Every instruction of a reached block has an effect or a reader, and unreached blocks
    /// are empty (what [`DEAD_CODE`] leaves).
    pub const NO_DEAD: Self = Self(1);
    /// Every declared function has a call (the validator refuses a declaration nothing
    /// uses): asked of the module that is written ([`Pipeline::END`]).
    pub const DECLS_USED: Self = Self(2);
    pub const ALL: Self = Self(3);

    pub const fn and(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }
    pub const fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
    pub const fn has(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// What a pass reads besides the module.
pub(crate) struct Cx<'a> {
    /// The selection's pass bits: which of its forms a pass of several bits takes
    /// ([`MERGE`]).
    pub mask: u32,
    /// The selection's `opt::lmb` passes ([`MERGE`]: with [`lmb::DOM_LOADS`]).
    pub lmb: u8,
    /// A compute program that requires waves of 32 lanes ([`SCAN_LOOPS`]).
    pub wave32: bool,
    /// What the shader is (the D2 passes).
    pub ctx: &'a OptContext,
}

/// One pass: a named unit over the module, with its contract.
// (the contract is declared for the tests, which check it, and for whoever adds a pass)
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct Pass {
    pub name: &'static str,
    /// What it does, in a line (the bit's own text in `opt` says the rest).
    pub about: &'static str,
    /// The facts its result is written for. A pipeline built by number can leave one unmet,
    /// as before the manager ([`Pipeline::gaps`] names them); the shipped selections do not.
    pub needs: Facts,
    /// The facts that hold after it, whatever held before.
    pub gives: Facts,
    /// The facts that still hold after it if they held before. Every other one is lost.
    pub keeps: Facts,
    /// Runs it; whether it reports a change to the rounds (a pass outside the rounds whose
    /// code never reported one says `false`).
    pub run: fn(&mut Module, &Cx<'_>) -> bool,
}

const fn pass(name: &'static str, about: &'static str, run: fn(&mut Module, &Cx<'_>) -> bool) -> Pass {
    Pass { name, about, needs: Facts::NONE, gives: Facts::NONE, keeps: Facts::NONE, run }
}

// ---- the passes ----

/// `opt`'s walk over the dominator tree: `FOLD`, `REUSE`, `FACTS`, `LOADS`, `FIXED` and
/// their extra forms (`FOLD_MORE`, `EXACT`, `APART`) by `Cx::mask`.
pub(crate) static MERGE: Pass = pass("merge", "constants, identities, one instruction for one value, branch facts, one read for one place", |m, cx| {
    m.merge_regions(cx.mask, cx.lmb & lmb::DOM_LOADS != 0)
});
/// `opt::lmb`'s (`LARP_LMB_LOOP_READS`).
pub(crate) static LMB_LOOP_READS: Pass =
    pass("lmb-loop-reads", "what a loop makes of values from outside it, reads included, made once before it", |m, cx| m.hoist_loop_reads(cx.mask & FIXED != 0));
/// `opt::lmb`'s (`LARP_LMB_FLM3`), as the original: with [`FOLD`] and [`FACTS`].
pub(crate) static LMB_FLM3: Pass = pass("lmb-flm3", "legacy multiply guards over factors found finite left out", |m, cx| {
    cx.mask & (FOLD | FACTS) == FOLD | FACTS && m.simplify_legacy_mul_guards()
});
/// `opt::lmb`'s (`LARP_LMB_BOUNDED_LOOPS`), as the original: with [`FOLD`] and [`DEAD`] (dead
/// code takes the counter the test read).
pub(crate) static LMB_BOUNDED_LOOPS: Pass = pass("lmb-bounded-loops", "the iteration limit test of a loop proven to end within it left out", |m, cx| {
    cx.mask & (FOLD | DEAD) == FOLD | DEAD && m.strip_bounded_loop_guards()
});
/// `opt::lmb`'s (`LARP_LMB_GUARD_SELECTS`), in the rounds: inside a block, then across
/// blocks.
pub(crate) static LMB_GUARD_USES: Pass = pass("lmb-guard-uses", "selects read through where their condition is known", |m, _| {
    let narrowed = m.narrow_guarded_selects();
    m.simplify_guarded_uses() || narrowed
});
/// `opt::lmb`'s (`LARP_LMB_GUARD_SELECTS`), after the rounds, as the original.
pub(crate) static LMB_GUARD_SELECTS: Pass =
    pass("lmb-guard-selects", "selects every reader takes under their own condition left out", |m, _| m.remove_guarded_selects());
/// `opt::lmb`'s (`LARP_LMB_SINK`): instructions move, none is made or dropped.
pub(crate) static LMB_SINK: Pass = Pass {
    keeps: Facts::ALL,
    ..pass("lmb-sink", "instructions without an effect moved down to the block all their readers are in or below", |m, _| m.sink_to_readers())
};
pub(crate) static PRUNE: Pass = pass("prune", "a branch on a constant goes one way", |m, _| m.prune());
pub(crate) static SELECTS: Pass = pass("select-trees", "selects of selects", |m, _| m.simplify_select_trees());
pub(crate) static CFG_PASS: Pass = pass("cfg", "branches and jumps through empty blocks", |m, _| m.simplify_cfg());
pub(crate) static WIDE_LOADS: Pass = pass("wide-loads", "reads of consecutive dwords as one", |m, _| m.coalesce_raw_loads());
pub(crate) static HEAP_HANDLES: Pass = pass("heap-hoist", "heap handles made once above the blocks that make them", |m, _| m.hoist_heap_handles());
pub(crate) static WAVE_READS: Pass = pass("wave-uniform", "first-lane reads of values every lane holds alike", |m, _| m.fold_uniform_wave_reads());
pub(crate) static WATERFALLS: Pass = pass("waterfall", "a first-lane loop whose payload the loop does not make", |m, _| m.collapse_invariant_wave_waterfalls());
/// Only in a compute program of 32-lane waves (`Cx::wave32`).
pub(crate) static SCAN_LOOPS: Pass = pass("scan", "a lookup loop shared out over the lanes", |m, cx| cx.wave32 && m.rewrite_interval_scan_loops());
pub(crate) static LOOP_INVARIANTS: Pass = pass("licm", "loop-invariant arithmetic moved out of its loops", |m, _| m.hoist_loop_invariants());
pub(crate) static DIAMOND_SELECTS: Pass = pass("diamonds", "small two-armed branches as selects", |m, _| {
    if !m.blocks.is_empty() {
        m.fold_simple_diamonds();
    }
    false
});
pub(crate) static LINEAR_BLOCKS: Pass = pass("linear", "blocks reached by one jump joined", |m, _| {
    if !m.blocks.is_empty() {
        m.merge_linear_blocks();
    }
    false
});
pub(crate) static D2_WAVESPLIT: Pass = pass("d2-wavesplit", "wave operations on wave-uniform values folded", |m, cx| m.pass_wavesplit(cx.ctx));
pub(crate) static D2_LDSRANGE: Pass = pass("d2-ldsrange", "LDS bounds checks a proven index range makes true left out", |m, cx| m.pass_ldsrange(cx.ctx));
pub(crate) static D2_DESCHOIST: Pass = pass("d2-deschoist", "descriptor and address work hoisted, adjacent scalar SRV loads merged", |m, cx| m.pass_deschoist(cx.ctx));
pub(crate) static TABLE_READS: Pass =
    pass("table-loads", "reads of one table a few bytes apart, one above the other, as one", |m, _| m.merge_table_loads(false).any());
/// `LARP_LEGACY_SWEEP` (`opt::LEGACY_SWEEP`): with `opt::lmb`'s [`lmb::FLM3`] in the program.
pub(crate) static LEGACY_SWEEP_PASS: Pass =
    pass("legacy-sweep", "legacy multiply guards over factors now found finite left out or narrowed to one test", |m, cx| {
        if cx.lmb & lmb::FLM3 == 0 {
            return false;
        }
        let (plain, narrowed) = m.sweep_legacy_mul_guards();
        plain + narrowed > 0
    });
pub(crate) static D2_BARRIER: Pass = pass("d2-barrier", "group barriers a shader does not need left out or narrowed", |m, cx| m.pass_barrier(cx.ctx));
pub(crate) static D2_MEMFENCE: Pass = pass("d2-memfence", "adjacent memory fences coalesced", |m, cx| m.pass_memfence(cx.ctx));
pub(crate) static DEAD_CODE: Pass = Pass {
    gives: Facts::ALL,
    ..pass("dead", "instructions without an effect that nothing reads, unused declarations and tables", |m, _| {
        m.drop_dead();
        false
    })
};
/// Narrows by the components taken: one a dead instruction takes stays read.
pub(crate) static NARROW_LOADS: Pass = Pass {
    needs: Facts::NO_DEAD,
    keeps: Facts::ALL,
    ..pass("narrow-loads", "raw reads of the dwords used", |m, _| {
        if !m.blocks.is_empty() {
            m.narrow_raw_loads();
        }
        false
    })
};
pub(crate) static BARRIER_RUNS: Pass = Pass {
    keeps: Facts::ALL,
    ..pass("barriers", "barriers in a row", |m, _| {
        if !m.blocks.is_empty() {
            m.dedup_barriers();
        }
        false
    })
};
/// A pass of vodka's can take the last call of a function away; its declaration, left, is
/// refused by the validator. ([`DEAD_CODE`] does this itself.)
pub(crate) static UNUSED_DECLS: Pass = Pass {
    gives: Facts::DECLS_USED,
    keeps: Facts::ALL,
    ..pass("unused-decls", "declarations no call names", |m, _| {
        m.drop_unused_functions();
        false
    })
};

// ---- the order ----

/// A pass's place in the order, and the selection it runs for.
pub(crate) struct Slot {
    pub pass: &'static Pass,
    /// Runs when the selection has any of these bits ...
    pub when: u64,
    /// ... and none of these.
    pub unless: u64,
}

const fn slot(pass: &'static Pass, when: u32) -> Slot {
    Slot { pass, when: when as u64, unless: 0 }
}

/// An `opt::lmb` pass's bit among a selection's.
const fn lmb_bit(pass: u8) -> u64 {
    (pass as u64) << 32
}

const fn lmb_slot(pass: &'static Pass, bit: u8) -> Slot {
    Slot { pass, when: lmb_bit(bit), unless: 0 }
}

/// One stage of the order.
pub(crate) enum Stage {
    Once(Slot),
    /// Its passes in turn, again while one of them reports a change, at most `max` times;
    /// for a selection with any of `when`. `after`: only if one of these passes reported a
    /// change (empty: always).
    Rounds { max: u32, when: u64, body: &'static [Slot], after: &'static [&'static Pass] },
}

/// The selection bit of the D2 passes (`LARP_SHADER_D2`, [`Selection::d2`]): no bit of
/// `LARP_SHADER_OPT` (`opt::ALL` ends at `1 << 22`) nor a test's (`opt::D2_TEST`).
const D2: u32 = 1 << 31;
/// The bits [`MERGE`] works for.
const MERGED: u32 = FOLD | REUSE | FACTS | LOADS | FIXED;
/// vodka's passes that join the rounds.
const IN_ROUNDS: u32 = SELECT_TREES | CFG | WIDE | HEAP_HOIST | WAVE_UNIFORM | WATERFALL | SCAN;
/// What asks for the rounds: the above, [`lmb::DOM_LOADS`], which is [`MERGE`]'s too, and
/// [`lmb::GUARD_SELECTS`] ([`LMB_GUARD_USES`]).
const ROUNDS: u64 = (MERGED | IN_ROUNDS) as u64 | lmb_bit(lmb::DOM_LOADS | lmb::GUARD_SELECTS);

/// Values merged in one round can make two joins the same in the next (a loop's registers
/// that only go round), and a branch that goes one way leaves blocks with one way in.
/// ([`MERGE`] runs in every round there is, whichever bit asked for the rounds.)
static ROUND: [Slot; 10] = [
    Slot { pass: &MERGE, when: ROUNDS, unless: 0 },
    slot(&PRUNE, FOLD),
    slot(&SELECTS, SELECT_TREES),
    lmb_slot(&LMB_GUARD_USES, lmb::GUARD_SELECTS),
    slot(&CFG_PASS, CFG),
    slot(&WIDE_LOADS, WIDE),
    slot(&HEAP_HANDLES, HEAP_HOIST),
    slot(&WAVE_READS, WAVE_UNIFORM),
    slot(&WATERFALLS, WATERFALL),
    slot(&SCAN_LOOPS, SCAN),
];
/// The rounds after the D2 passes: without vodka's.
static ROUND_AFTER_D2: [Slot; 2] = [slot(&MERGE, MERGED), slot(&PRUNE, FOLD)];

/// The order of the clean-up: what `Module::optimise_full` did in code before the manager.
pub(crate) static ORDER: [Stage; 23] = [
    Stage::Rounds { max: 4, when: ROUNDS, body: &ROUND, after: &[] },
    Stage::Once(slot(&LOOP_INVARIANTS, LICM)),
    Stage::Once(lmb_slot(&LMB_LOOP_READS, lmb::LOOP_READS)),
    // What left its loops merged with what was already above them.
    Stage::Rounds { max: 4, when: ROUNDS, body: &ROUND, after: &[&LOOP_INVARIANTS, &LMB_LOOP_READS] },
    // (as the original has them: after the rounds, before D2; the rounds again for what a
    // guard or a limit test that went leaves to fold)
    Stage::Once(lmb_slot(&LMB_FLM3, lmb::FLM3)),
    Stage::Once(lmb_slot(&LMB_BOUNDED_LOOPS, lmb::BOUNDED_LOOPS)),
    Stage::Once(lmb_slot(&LMB_GUARD_SELECTS, lmb::GUARD_SELECTS)),
    Stage::Rounds { max: 4, when: ROUNDS, body: &ROUND, after: &[&LMB_FLM3, &LMB_BOUNDED_LOOPS, &LMB_GUARD_SELECTS] },
    Stage::Once(slot(&DIAMOND_SELECTS, DIAMONDS)),
    Stage::Once(slot(&LINEAR_BLOCKS, LINEAR)),
    Stage::Once(slot(&D2_WAVESPLIT, D2)),
    Stage::Once(slot(&D2_LDSRANGE, D2)),
    Stage::Once(slot(&D2_DESCHOIST, D2)),
    Stage::Once(slot(&D2_BARRIER, D2)),
    Stage::Once(slot(&D2_MEMFENCE, D2)),
    Stage::Once(slot(&TABLE_READS, TABLE_LOADS)),
    // (after everything that can make a factor a read or a constant late; the rounds fold
    // what a guard that went leaves, dead code takes the unread tests)
    Stage::Once(slot(&LEGACY_SWEEP_PASS, LEGACY_SWEEP)),
    Stage::Rounds {
        max: 4,
        when: MERGED as u64,
        body: &ROUND_AFTER_D2,
        after: &[&D2_WAVESPLIT, &D2_LDSRANGE, &D2_DESCHOIST, &D2_BARRIER, &D2_MEMFENCE, &TABLE_READS, &LEGACY_SWEEP_PASS],
    },
    Stage::Once(slot(&DEAD_CODE, DEAD)),
    Stage::Once(slot(&NARROW_LOADS, NARROW)),
    Stage::Once(slot(&BARRIER_RUNS, BARRIERS)),
    // (a pass after this line must keep `Facts::DECLS_USED`)
    Stage::Once(Slot { pass: &UNUSED_DECLS, when: VODKA as u64, unless: DEAD as u64 }),
    // (last, as the original: what the other passes left is what moves)
    Stage::Once(lmb_slot(&LMB_SINK, lmb::SINK)),
];

// ---- selection and pipeline ----

/// Which passes a translation runs: the switches' values, read in one place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Selection {
    /// `opt`'s pass bits (`emit::shader_opt`: `LARP_SHADER_OPT`, `LARP_DXIL_OPT`,
    /// `LARP_VODKA_PASSES`, `LARP_DXIL_EXACT`, `LARP_HEAP_INDEX_GUARD`, a program's hold in
    /// `by_hash`), of the passes over the module.
    pub mask: u32,
    /// `LARP_SHADER_D2`: the D2 passes, after the others.
    pub d2: bool,
    /// `opt::lmb`'s passes (`LARP_LMB_PASSES` and each pass's own switch; `lmb::passes`).
    pub lmb: u8,
}

impl Selection {
    /// The selection of the program being translated, from the switches. (A test names the
    /// D2 passes by their bits, `opt::D2_TEST`, in `TEST_SHADER_OPT`; the switch is not read.)
    pub(crate) fn from_switches() -> Self {
        let all = crate::emit::shader_opt();
        #[cfg(not(test))]
        let d2 = crate::emit::shader_d2();
        #[cfg(test)]
        let d2 = {
            let _the_switch = crate::emit::shader_d2;
            all & super::opt::D2_TEST != 0
        };
        Self { mask: all & (super::opt::MODULE | TABLE_LOADS | LEGACY_SWEEP), d2, lmb: lmb::passes() }
    }

    /// The selection of pass bits as a test gives them (`opt::D2_TEST`'s for D2), with a
    /// test's `opt::lmb` passes (`lmb::TEST_PASSES`; the switches' unless a test names them).
    #[cfg(test)]
    pub(crate) fn of_bits(passes: u32) -> Self {
        Self { mask: passes, d2: passes & super::opt::D2_TEST != 0, lmb: lmb::passes() }
    }

    fn runs(&self, when: u64, unless: u64) -> bool {
        let bits = u64::from((self.mask & !D2) | if self.d2 { D2 } else { 0 }) | lmb_bit(self.lmb);
        bits & when != 0 && bits & unless == 0
    }
}

/// A step of a built pipeline: a [`Stage`] with the passes the selection leaves.
pub(crate) enum Step {
    Once(&'static Pass),
    Rounds { max: u32, body: Vec<&'static Pass>, after: &'static [&'static Pass] },
}

/// The passes one selection runs, in order.
pub(crate) struct Pipeline {
    pub steps: Vec<Step>,
}

/// What [`Pipeline::run`] tells of each pass run: the pass, whether it reported a change,
/// its time, the module after it.
pub(crate) type Seen<'a> = &'a mut dyn FnMut(&'static Pass, bool, std::time::Duration, &Module);

impl Pipeline {
    /// What the module that is written must hold.
    #[cfg_attr(not(test), allow(dead_code))]
    pub const END: Facts = Facts::DECLS_USED;

    /// [`ORDER`], of the passes `sel` runs.
    pub(crate) fn build(sel: &Selection) -> Self {
        let mut steps = Vec::new();
        for stage in &ORDER {
            match stage {
                Stage::Once(s) if sel.runs(s.when, s.unless) => steps.push(Step::Once(s.pass)),
                Stage::Rounds { max, when, body, after } if sel.runs(*when, 0) => {
                    // (not after passes the selection leaves out)
                    let ran = |a: &&Pass| steps.iter().any(|s| matches!(s, Step::Once(p) if p.name == a.name));
                    if !after.is_empty() && !after.iter().any(ran) {
                        continue;
                    }
                    let body = body.iter().filter(|s| sel.runs(s.when, s.unless)).map(|s| s.pass).collect();
                    steps.push(Step::Rounds { max: *max, body, after });
                }
                _ => {}
            }
        }
        Self { steps }
    }

    /// Runs the pipeline over `m`. With `seen`, each pass run is timed and told.
    pub(crate) fn run(&self, m: &mut Module, cx: &Cx<'_>, mut seen: Option<Seen<'_>>) {
        let mut run = |p: &'static Pass, m: &mut Module| match seen.as_mut() {
            None => (p.run)(m, cx),
            Some(seen) => {
                let start = std::time::Instant::now();
                let changed = (p.run)(m, cx);
                seen(p, changed, start.elapsed(), m);
                changed
            }
        };
        // The passes outside the rounds that reported a change.
        let mut changed: Vec<&'static str> = Vec::new();
        for step in &self.steps {
            match step {
                Step::Once(p) => {
                    if run(p, m) {
                        changed.push(p.name);
                    }
                }
                Step::Rounds { max, body, after } => {
                    if !after.is_empty() && !after.iter().any(|p| changed.contains(&p.name)) {
                        continue;
                    }
                    for _ in 0..*max {
                        let mut any = false;
                        for &p in body {
                            any |= run(p, m);
                        }
                        if !any {
                            break;
                        }
                    }
                }
            }
        }
    }

    /// The passes in the order they first run.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn passes(&self) -> Vec<&'static Pass> {
        let mut out: Vec<&'static Pass> = Vec::new();
        for step in &self.steps {
            match step {
                Step::Once(p) => out.push(*p),
                Step::Rounds { body, .. } => out.extend(body),
            }
        }
        out
    }

    #[cfg_attr(not(test), allow(dead_code))]
    /// The needs this pipeline leaves unmet, and [`Self::END`] if it is: `pass: fact` lines.
    /// (A round's passes are taken once, in order: a fact a later pass of the round loses is
    /// not counted as held at the round's start.)
    pub(crate) fn gaps(&self) -> Vec<String> {
        let mut held = Facts::NONE;
        let mut gaps = Vec::new();
        for p in self.passes() {
            if !held.has(p.needs) {
                gaps.push(format!("{}: needs {:?}, held {held:?}", p.name, p.needs));
            }
            held = held.and(p.keeps).or(p.gives);
        }
        if !held.has(Self::END) && !self.steps.is_empty() {
            gaps.push(format!("the written module: needs {:?}, held {held:?}", Self::END));
        }
        gaps
    }
}

impl Module {
    /// Runs the clean-up passes `sel` names: of a compute program that requires waves of 32
    /// lanes (`wave32`) or not, with what the shader is (`ctx`) for the D2 passes.
    pub(crate) fn run_passes(&mut self, sel: &Selection, wave32: bool, ctx: &OptContext) {
        let pipeline = Pipeline::build(sel);
        let cx = Cx { mask: sel.mask, lmb: sel.lmb, wave32, ctx };
        if stats::on() {
            stats::record(&stats::measure(&pipeline, self, &cx));
        } else {
            pipeline.run(self, &cx, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::opt::{ALL, D2_TEST, DEFAULT, DXIL_OPT, tests::build_random_module};
    use super::*;

    fn names(sel: &Selection) -> Vec<String> {
        Pipeline::build(sel)
            .steps
            .iter()
            .map(|s| match s {
                Step::Once(p) => p.name.to_string(),
                Step::Rounds { max, body, after } => format!(
                    "{}{max}x[{}]",
                    if after.is_empty() { "" } else { "if changed: " },
                    body.iter().map(|p| p.name).collect::<Vec<_>>().join(" ")
                ),
            })
            .collect()
    }

    #[test]
    fn the_default_pipeline_is_the_order_as_written() {
        assert_eq!(
            names(&Selection { mask: DEFAULT | VODKA, d2: true, lmb: 0 }),
            [
                "4x[merge prune select-trees cfg wide-loads heap-hoist wave-uniform waterfall scan]",
                "diamonds",
                "linear",
                "d2-wavesplit",
                "d2-ldsrange",
                "d2-deschoist",
                "d2-barrier",
                "d2-memfence",
                "if changed: 4x[merge prune]",
                "dead",
                "narrow-loads",
                "barriers",
            ]
        );
        // 1.4's passes: the rounds and dead code.
        assert_eq!(names(&Selection { mask: DEFAULT, d2: false, lmb: 0 }), ["4x[merge prune]", "dead"]);
        // The loop pass and the rounds after it.
        assert_eq!(
            names(&Selection { mask: DEFAULT | DXIL_OPT, d2: false, lmb: 0 }),
            ["4x[merge prune]", "licm", "if changed: 4x[merge prune]", "dead"]
        );
        // Without dead code, vodka's passes drop the declarations they emptied; a vodka pass
        // alone still has the rounds' walk.
        assert_eq!(names(&Selection { mask: CFG, d2: false, lmb: 0 }), ["4x[merge cfg]", "unused-decls"]);
        assert_eq!(names(&Selection { mask: 0, d2: true, lmb: 0 })[..5], ["d2-wavesplit", "d2-ldsrange", "d2-deschoist", "d2-barrier", "d2-memfence"]);
        assert!(names(&Selection { mask: 0, d2: false, lmb: 0 }).is_empty());
        // A test's D2 bits are no selection bit of the order's.
        assert_eq!(names(&Selection::of_bits(DEFAULT)), names(&Selection { mask: DEFAULT | D2_TEST, d2: false, lmb: lmb::passes() }));
    }

    /// `LARP_MERGE_TABLE_LOADS`: the table reads after the D2 passes, the rounds after it when
    /// it changed something; without D2 too. Not in `ALL` (no `LARP_SHADER_OPT` number names it).
    #[test]
    fn the_table_reads_come_after_the_d2_passes() {
        let with = names(&Selection { mask: DEFAULT | VODKA | TABLE_LOADS, d2: true, lmb: 0 });
        let without = names(&Selection { mask: DEFAULT | VODKA, d2: true, lmb: 0 });
        let at = with.iter().position(|n| n == "table-loads").expect("the pass");
        assert_eq!(with[at - 1], "d2-memfence");
        assert_eq!(with[at + 1], "if changed: 4x[merge prune]");
        let mut left = with.clone();
        left.remove(at);
        assert_eq!(left, without);
        assert!(names(&Selection { mask: DEFAULT | TABLE_LOADS, d2: false, lmb: 0 }).contains(&"table-loads".to_string()));
        assert_eq!(ALL & TABLE_LOADS, 0);
        assert_eq!(super::super::opt::D2_TEST & TABLE_LOADS, 0);
        assert_eq!(D2 & TABLE_LOADS, 0);
        assert_eq!(Pipeline::build(&Selection { mask: DEFAULT | VODKA | TABLE_LOADS, d2: true, lmb: 0 }).gaps(), Vec::<String>::new());
    }

    /// `LARP_LEGACY_SWEEP`: the sweep after the D2 passes and the table reads, the rounds after it
    /// when it changed something, dead code after them; not a bit of `LARP_SHADER_OPT`.
    #[test]
    fn the_legacy_sweep_comes_last_before_the_rounds() {
        let with = names(&Selection { mask: DEFAULT | VODKA | TABLE_LOADS | LEGACY_SWEEP, d2: true, lmb: lmb::ALL });
        let without = names(&Selection { mask: DEFAULT | VODKA | TABLE_LOADS, d2: true, lmb: lmb::ALL });
        let at = with.iter().position(|n| n == "legacy-sweep").expect("the pass");
        assert_eq!(with[at - 1], "table-loads");
        assert_eq!(with[at + 1], "if changed: 4x[merge prune]");
        assert!(with[at + 2..].contains(&"dead".to_string()));
        let mut left = with.clone();
        left.remove(at);
        assert_eq!(left, without);
        assert!(names(&Selection { mask: DEFAULT | LEGACY_SWEEP, d2: false, lmb: lmb::FLM3 }).contains(&"legacy-sweep".to_string()));
        assert_eq!(ALL & LEGACY_SWEEP, 0);
        assert_eq!(super::super::opt::D2_TEST & LEGACY_SWEEP, 0);
        assert_eq!((D2 | TABLE_LOADS) & LEGACY_SWEEP, 0);
        assert_eq!(Pipeline::build(&Selection { mask: DEFAULT | VODKA | LEGACY_SWEEP, d2: true, lmb: lmb::ALL }).gaps(), Vec::<String>::new());
    }

    #[test]
    fn pass_names_are_their_own_and_every_pass_has_a_place() {
        let all = Pipeline::build(&Selection { mask: ALL, d2: true, lmb: 0 }).passes();
        let mut names: Vec<&str> = all.iter().map(|p| p.name).collect();
        names.push(UNUSED_DECLS.name); // (not with dead code)
        names.sort_unstable();
        let before = names.len();
        names.dedup();
        // `merge` and `prune` have three places each, vodka's of the rounds two, the others one.
        assert_eq!((before, names.len()), (9 + 1 + 9 + 2 + 5 + 2 + 3 + 1, 21));
        assert!(all.iter().all(|p| !p.about.is_empty()));
    }

    #[test]
    fn the_shipped_selections_leave_no_need_unmet() {
        for mask in [DEFAULT | VODKA, DEFAULT, DEFAULT | VODKA | DXIL_OPT, ALL] {
            for d2 in [true, false] {
                assert_eq!(Pipeline::build(&Selection { mask, d2, lmb: 0 }).gaps(), Vec::<String>::new(), "{mask:#x} d2={d2}");
            }
        }
        // By number, as before the manager: narrowing without dead code, and nothing that
        // drops emptied declarations.
        assert_eq!(Pipeline::build(&Selection { mask: NARROW, d2: false, lmb: 0 }).gaps().len(), 1);
        assert_eq!(Pipeline::build(&Selection { mask: FOLD, d2: false, lmb: 0 }).gaps().len(), 1);
    }

    /// Whether `m` holds each fact, by the passes that give them: one more run of them
    /// changes nothing.
    fn holds(m: &Module) -> Facts {
        let count = |m: &Module| m.blocks.iter().map(|b| b.phis.len() + b.body.len()).sum::<usize>();
        let mut dead = m.clone();
        dead.drop_dead();
        let mut decls = m.clone();
        decls.drop_unused_functions();
        let mut held = Facts::NONE;
        if count(&dead) == count(m) {
            held = held.or(Facts::NO_DEAD);
        }
        if decls.funcs.len() == m.funcs.len() {
            held = held.or(Facts::DECLS_USED);
        }
        held
    }

    #[test]
    fn the_contracts_hold_over_the_corpus() {
        let ctx = OptContext { is_compute: true, threads: Some([64, 1, 1]), wave_size: Some(32), host_wave: 32, ..OptContext::default() };
        let selections = [
            Selection { mask: DEFAULT | VODKA, d2: true, lmb: 0 },
            Selection { mask: ALL, d2: true, lmb: 0 },
            Selection { mask: VODKA, d2: false, lmb: 0 },
            Selection { mask: DEFAULT | VODKA, d2: true, lmb: lmb::ALL },
        ];
        for sel in selections {
            let pipeline = Pipeline::build(&sel);
            let modules = (0..50).map(build_random_module).chain((1..=50).map(super::super::opt::random_program));
            for (n, mut m) in modules.enumerate() {
                let mut before = holds(&m);
                let mut wrong = Vec::new();
                pipeline.run(
                    &mut m,
                    &Cx { mask: sel.mask, lmb: sel.lmb, wave32: true, ctx: &ctx },
                    Some(&mut |p: &'static Pass, _, _, m: &Module| {
                        let after = holds(m);
                        if !after.has(p.gives) || !after.has(before.and(p.keeps)) {
                            wrong.push(format!("{}: {before:?} -> {after:?}", p.name));
                        }
                        before = after;
                    }),
                );
                assert!(wrong.is_empty(), "module {n}, {sel:?}: {wrong:?}");
                if !pipeline.gaps().iter().any(|g| g.starts_with("the written module")) {
                    assert!(before.has(Pipeline::END), "module {n}, {sel:?}");
                }
            }
        }
    }
}

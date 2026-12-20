//! Tests of the passes of [`super`]: hand-built modules for what each pass must and must not
//! move, and the interpreter over random programs (`vodka::tests`) for the three that move
//! or merge code.

use super::super::super::passes::{Pipeline, Selection, Step};
use super::super::super::Attr;
use super::super::{ALL as EVERY, DEAD, DEFAULT, VODKA, random_program, run_program};
use super::*;

/// A module with what the tests read and write through.
struct Kit {
    m: Module,
    i32t: Ty,
    f32t: Ty,
    /// `dx.op.loadInput.i32(slot, 0)`, `dx.op.loadInput.f32(4, slot)`: values the passes know
    /// nothing of.
    input: V,
    finput: V,
    /// `dx.op.bufferStore.i32(a, b)`: a write, and what the tests read results from.
    store: V,
    fstore: V,
    annotate: V,
    props: Ty,
    /// `dx.op.rawBufferLoad.i32(139, handle, at)`.
    load: V,
    /// `dx.op.cbufferLoadLegacy.i32(59, handle, row)`.
    cbuffer: V,
    /// `dx.op.waveReadLaneFirst.i32(118, x)`.
    wave: V,
    /// `dx.op.unary.f32(code, x)`.
    unary: V,
    /// `dx.op.discard(82, c)`: a call with an effect of no known kind.
    discard: V,
}

fn kit() -> Kit {
    let mut m = Module::default();
    let (i32t, f32t, void, i1) = (m.int(32), m.float(), m.void(), m.int(1));
    let props = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
    let ii = m.func_ty(i32t, vec![i32t, i32t]);
    let iii = m.func_ty(i32t, vec![i32t, i32t, i32t]);
    let fi = m.func_ty(f32t, vec![i32t, i32t]);
    let ff = m.func_ty(f32t, vec![i32t, f32t]);
    let vff = m.func_ty(void, vec![f32t, f32t]);
    let ann = m.func_ty(i32t, vec![i32t, i32t, props]);
    let dis = m.func_ty(void, vec![i32t, i1]);
    let main_ty = m.func_ty(void, vec![]);
    let input = m.function("dx.op.loadInput.i32", ii, Some(Attr::ReadNone), false);
    let finput = m.function("dx.op.loadInput.f32", fi, Some(Attr::ReadNone), false);
    let store = m.function("dx.op.bufferStore.i32", ii, Some(Attr::NoUnwind), false);
    let fstore = m.function("dx.op.bufferStore.f32", vff, Some(Attr::NoUnwind), false);
    let annotate = m.function("dx.op.annotateHandle", ann, Some(Attr::ReadNone), false);
    let load = m.function("dx.op.rawBufferLoad.i32", iii, Some(Attr::ReadOnly), false);
    let cbuffer = m.function("dx.op.cbufferLoadLegacy.i32", iii, Some(Attr::ReadOnly), false);
    let wave = m.function("dx.op.waveReadLaneFirst.i32", ii, Some(Attr::NoUnwind), false);
    let unary = m.function("dx.op.unary.f32", ff, Some(Attr::ReadNone), false);
    let discard = m.function("dx.op.discard", dis, Some(Attr::NoUnwind), false);
    m.function("main", main_ty, None, true);
    Kit { m, i32t, f32t, input, finput, store, fstore, annotate, props, load, cbuffer, wave, unary, discard }
}

impl Kit {
    fn input(&mut self, b: usize, slot: u32) -> V {
        let (s, z) = (self.m.i32(slot), self.m.i32(0));
        self.m.call(b, self.input, vec![s, z])
    }
    fn finput(&mut self, b: usize, slot: u32) -> V {
        let (op, s) = (self.m.i32(4), self.m.i32(slot));
        self.m.call(b, self.finput, vec![op, s])
    }
    /// A handle on `source` annotated with the resource kind `kind` (11: a raw buffer SRV;
    /// with bit 12: a UAV).
    fn handle(&mut self, b: usize, source: V, kind: u32) -> V {
        let (op, kind, z) = (self.m.i32(216), self.m.i32(kind), self.m.i32(0));
        let desc = self.m.aggregate(self.props, &[kind, z]);
        self.m.call(b, self.annotate, vec![op, source, desc])
    }
    fn load(&mut self, b: usize, handle: V, at: V) -> V {
        let op = self.m.i32(139);
        self.m.call(b, self.load, vec![op, handle, at])
    }
    fn cbuffer(&mut self, b: usize, handle: V, row: V) -> V {
        let op = self.m.i32(59);
        self.m.call(b, self.cbuffer, vec![op, handle, row])
    }
    fn store(&mut self, b: usize, a: V, v: V) -> V {
        self.m.call(b, self.store, vec![a, v])
    }
    /// What `make` appends to block `b` goes in front of the block's last `keep`
    /// instructions (its own compare and the like).
    fn before_last<R>(&mut self, b: usize, keep: usize, make: impl FnOnce(&mut Self) -> R) -> R {
        let at = self.m.blocks[b].body.len() - keep;
        let end = self.m.blocks[b].body.split_off(at);
        let r = make(self);
        self.m.blocks[b].body.extend(end);
        r
    }
}

fn id(v: V) -> u32 {
    let V::Inst(i) = v else { panic!("{v:?}") };
    i
}

/// The block `v` stands in.
fn at(m: &Module, v: V) -> usize {
    m.blocks.iter().position(|b| b.body.contains(&id(v)) || b.phis.contains(&id(v))).unwrap_or_else(|| panic!("{v:?} is in no block"))
}

/// The arguments of the stores of block `b`.
fn stores(m: &Module, b: usize) -> Vec<Vec<V>> {
    m.blocks[b]
        .body
        .iter()
        .filter_map(|&i| match &m.insts[i as usize].op {
            Op::Call(f, args) if m.funcs[*f as usize].name.starts_with("dx.op.bufferStore") => Some(args.clone()),
            _ => None,
        })
        .collect()
}

// ---- the switches ----

#[test]
fn the_list_names_passes_and_all_names_every_one() {
    assert_eq!(parse(None), 0);
    assert_eq!(parse(Some("")), 0);
    assert_eq!(parse(Some("0")), 0);
    assert_eq!(parse(Some("all")), ALL);
    assert_eq!(parse(Some("1")), ALL);
    assert_eq!(parse(Some("dom-loads, sink")), DOM_LOADS | SINK);
    assert_eq!(parse(Some("loop-reads,bounded-loops,flm3,nothing")), LOOP_READS | BOUNDED_LOOPS | FLM3);
    assert_eq!(parse(Some("guard-selects")), GUARD_SELECTS);
    assert_eq!(PASSES.iter().fold(0, |a, p| a | p.2), ALL);
    // Every pass's own switch and the list's are the ones a twin's key leaves out.
    assert_eq!(SWITCHES[0], "LARP_LMB_PASSES");
    assert_eq!(&SWITCHES[1..7], PASSES.map(|p| p.1));
    // (and the switch that only widens one of them)
    assert_eq!(SWITCHES[7..], ["LARP_LMB_FLM3_CLASS"]);
    assert_eq!(flm3::SOUND.len(), 53);
}

#[test]
fn a_twin_gets_no_pass() {
    TEST_PASSES.set(Some(ALL));
    assert_eq!(passes(), ALL);
    assert_eq!(without(passes), 0);
    assert_eq!(passes(), ALL);
    TEST_FLM3_CLASS.set(Some(true));
    assert!(flm3_class());
    assert!(!without(flm3_class));
    TEST_FLM3_CLASS.set(None);
    TEST_PASSES.set(None);
    // (the run's environment leaves the `LARP_LMB_*` switches unset)
    assert_eq!(asked(), FLM3 | GUARD_SELECTS, "the two on by default, no other unless a switch says so");
    assert!(flm3_class(), "on unless its switch says otherwise");
}

/// The passes' places in the order, and none of them in a selection without them.
#[test]
fn the_passes_have_their_places_in_the_order() {
    let names = |sel: &Selection| -> Vec<String> {
        Pipeline::build(sel)
            .steps
            .iter()
            .map(|s| match s {
                Step::Once(p) => p.name.to_string(),
                Step::Rounds { body, after, .. } => {
                    format!("{}[{}]", if after.is_empty() { "" } else { "if changed: " }, body.iter().map(|p| p.name).collect::<Vec<_>>().join(" "))
                }
            })
            .collect()
    };
    assert_eq!(
        names(&Selection { mask: DEFAULT, d2: false, lmb: ALL }),
        [
            "[merge prune lmb-guard-uses]",
            "lmb-loop-reads",
            "if changed: [merge prune lmb-guard-uses]",
            "lmb-flm3",
            "lmb-bounded-loops",
            "lmb-guard-selects",
            "if changed: [merge prune lmb-guard-uses]",
            "dead",
            "lmb-sink"
        ]
    );
    assert_eq!(
        names(&Selection { mask: DEFAULT, d2: false, lmb: GUARD_SELECTS }),
        ["[merge prune lmb-guard-uses]", "lmb-guard-selects", "if changed: [merge prune lmb-guard-uses]", "dead"]
    );
    // The guard passes alone still walk the blocks.
    assert_eq!(names(&Selection { mask: 0, d2: false, lmb: GUARD_SELECTS }), ["[merge lmb-guard-uses]", "lmb-guard-selects", "if changed: [merge lmb-guard-uses]"]);
    assert_eq!(names(&Selection { mask: DEFAULT, d2: false, lmb: SINK }), ["[merge prune]", "dead", "lmb-sink"]);
    assert_eq!(names(&Selection { mask: DEFAULT, d2: false, lmb: DOM_LOADS }), names(&Selection { mask: DEFAULT, d2: false, lmb: 0 }));
    // Reuse across blocks alone still walks the blocks.
    assert_eq!(names(&Selection { mask: 0, d2: false, lmb: DOM_LOADS }), ["[merge]"]);
    for mask in [DEFAULT | VODKA, EVERY] {
        assert!(Pipeline::build(&Selection { mask, d2: true, lmb: ALL }).gaps().is_empty());
        let with: Vec<_> = Pipeline::build(&Selection { mask, d2: true, lmb: ALL }).passes().iter().map(|p| p.name).collect();
        let without: Vec<_> = Pipeline::build(&Selection { mask, d2: true, lmb: 0 }).passes().iter().map(|p| p.name).collect();
        assert!(without.iter().all(|n| with.contains(n) && !n.starts_with("lmb-")));
        let ours: std::collections::BTreeSet<_> = with.iter().filter(|n| n.starts_with("lmb-")).collect();
        assert_eq!(ours.len(), 6);
    }
}

// ---- every pass over random programs ----

/// Each pass alone and all of them, with 1.4's passes and with every pass: the programs
/// store what they stored, and the module is written.
#[test]
fn the_passes_leave_what_random_programs_store() {
    let mut changed = [0usize; 5];
    for seed in 1..=300u64 {
        let plain = random_program(seed);
        let inputs: Vec<Vec<u32>> = (0..6u32)
            .map(|n| {
                (0..7u32)
                    .map(|i| match n {
                        0 => 0,
                        1 => i,
                        2 => u32::MAX - i,
                        _ => (seed as u32 ^ n).wrapping_mul(0x9E37_79B9).rotate_left(i * 5) ^ (i << 28),
                    })
                    .collect()
            })
            .collect();
        let expected: Vec<_> = inputs.iter().map(|i| run_program(&plain, i)).collect();
        for (n, lmb) in [DOM_LOADS, LOOP_READS, SINK, ALL, GUARD_SELECTS].into_iter().enumerate() {
            for mask in [0, DEFAULT, DEFAULT | VODKA, EVERY] {
                TEST_PASSES.set(Some(0));
                let mut base = random_program(seed);
                base.optimise_in(mask, true);
                TEST_PASSES.set(Some(lmb));
                let mut m = random_program(seed);
                m.optimise_in(mask, true);
                TEST_PASSES.set(None);
                for (i, want) in inputs.iter().zip(&expected) {
                    assert_eq!(&run_program(&m, i), want, "seed {seed}, lmb {lmb:#x}, passes {mask:#x}");
                }
                m.single_latches();
                assert!(m.write().starts_with(b"BC\xC0\xDE"));
                base.single_latches();
                changed[n] += usize::from(mask == DEFAULT && m.write() != base.write());
            }
        }
    }
    // (the random programs' reads have no annotated handle: [`DOM_LOADS`] has its own tests)
    assert_eq!(changed[0], 0);
    assert!(changed[1] > 20 && changed[2] > 20 && changed[3] > 20 && changed[4] > 20, "{changed:?}");
}

// ---- reads across blocks ----

/// `entry` branches to `then` and `other`, which meet in `join`.
struct Diamond {
    k: Kit,
    entry: usize,
    then: usize,
    other: usize,
    join: usize,
    x: V,
    y: V,
    c: V,
}

fn diamond() -> Diamond {
    let mut k = kit();
    let [entry, then, other, join] = std::array::from_fn(|_| k.m.new_block());
    let (x, y) = (k.input(entry, 0), k.input(entry, 1));
    let z = k.m.i32(0);
    let c = k.m.cmp(entry, pred::NE, x, z);
    k.m.terminate(entry, Term::CondBr(c, then, other));
    k.m.terminate(then, Term::Br(join));
    k.m.terminate(other, Term::Br(join));
    k.m.terminate(join, Term::Ret);
    Diamond { k, entry, then, other, join, x, y, c }
}

/// A read of a read-only view below the same read: one read, unless a write stands on a
/// path between them (in a block beside, or round a loop), the view is one the program
/// writes through, or the place differs.
#[test]
fn a_read_is_reused_below_its_block_while_no_write_lies_between() {
    for (uav, write, back_edge, other_place, same) in [
        (false, false, false, false, true),
        (false, true, false, false, false),
        (false, false, true, false, false),
        (true, false, false, false, false),
        (false, false, false, true, false),
    ] {
        let Diamond { mut k, entry, then, other, join, x, y, c } = diamond();
        let (h, first) = k.before_last(entry, 1, |k| {
            let h = k.handle(entry, x, if uav { 0x100b } else { 11 });
            (h, k.load(entry, h, x))
        });
        if write {
            k.store(other, x, y);
        }
        if back_edge {
            let tail = k.m.new_block();
            k.m.terminate(join, Term::CondBr(c, then, tail));
            k.m.terminate(tail, Term::Ret);
            // (the next time round passes this store before it reaches the join)
            k.store(then, y, x);
        }
        let second = k.load(join, h, if other_place { y } else { x });
        k.store(join, first, second);
        let mut off = k.m.clone();
        off.merge_regions(0, false);
        assert_eq!(stores(&off, join), [vec![first, second]], "not without the pass");
        k.m.merge_regions(0, true);
        assert_eq!(stores(&k.m, join), [vec![first, if same { first } else { second }]], "{:?}", (uav, write, back_edge, other_place));
    }
}

/// Within a region a store ends, a read after the store is not the read before it, and a
/// read in a block beside is not reused (neither is above the other).
#[test]
fn a_store_in_the_block_and_a_block_beside_keep_their_reads() {
    let Diamond { mut k, entry, then, other, join, x, y, .. } = diamond();
    let (h, before, after) = k.before_last(entry, 1, |k| {
        let h = k.handle(entry, x, 11);
        let before = k.load(entry, h, x);
        k.store(entry, x, y);
        (h, before, k.load(entry, h, x))
    });
    let beside_a = k.load(then, h, y);
    let beside_b = k.load(other, h, y);
    let below = k.load(join, h, x);
    k.store(join, before, after);
    k.store(join, beside_a, beside_b);
    k.store(join, below, below);
    k.m.merge_regions(0, true);
    assert_eq!(stores(&k.m, join)[0], [before, after]);
    assert_eq!(stores(&k.m, join)[1], [beside_a, beside_b]);
    // (the store stands between the first read and this one; the read after it is above)
    assert_eq!(stores(&k.m, join)[2], [after, after]);
}

// ---- loops ----

/// `pre` enters a loop of `hdr` (every entry runs it), `side` (some rounds do) and `latch`,
/// which leaves to `exit`. With `branching`, `pre` branches to the loop or past it.
struct Looped {
    k: Kit,
    pre: usize,
    hdr: usize,
    side: usize,
    latch: usize,
    exit: usize,
    base: V,
    iv: V,
}

fn looped(branching: bool) -> Looped {
    let mut k = kit();
    let [pre, hdr, side, latch, exit] = std::array::from_fn(|_| k.m.new_block());
    let base = k.input(pre, 0);
    let (z, one, ten) = (k.m.i32(0), k.m.i32(1), k.m.i32(10));
    if branching {
        let c = k.m.cmp(pre, pred::NE, base, z);
        k.m.terminate(pre, Term::CondBr(c, hdr, exit));
    } else {
        k.m.terminate(pre, Term::Br(hdr));
    }
    let iv = k.m.phi(hdr, k.i32t);
    let odd = k.m.bin(hdr, Bin::And, iv, one);
    let c = k.m.cmp(hdr, pred::NE, odd, z);
    k.m.terminate(hdr, Term::CondBr(c, side, latch));
    k.m.terminate(side, Term::Br(latch));
    let next = k.m.bin(latch, Bin::Add, iv, one);
    k.m.set_phi(iv, vec![(z, pre), (next, latch)]);
    let again = k.m.cmp(latch, pred::IULT, next, ten);
    k.m.terminate(latch, Term::CondBr(again, hdr, exit));
    k.m.terminate(exit, Term::Ret);
    Looped { k, pre, hdr, side, latch, exit, base, iv }
}

/// What must leave a loop and what must stay: arithmetic and constant-row constant buffer
/// reads from any block; handles and reads only from the blocks every entry runs, reads
/// only while the loop writes nothing; never a wave operation, a derivative, a division by
/// a value, a read whose place the loop makes, or a handle or read after a discard.
#[test]
fn a_loop_keeps_what_it_makes_and_what_might_not_run_or_might_change() {
    for (store_in_loop, discard_first) in [(false, false), (true, false), (false, true)] {
        let Looped { mut k, pre, hdr, side, latch, base, iv, .. } = looped(false);
        let (four, three) = (k.m.i32(4), k.m.i32(3));
        let (ro, rw, fbase) = k.before_last(pre, 0, |k| (k.handle(pre, base, 11), k.handle(pre, base, 0x100b), k.finput(pre, 1)));
        let [sum, read, written, varying, handle, first_lane, slope, quotient, halved] = k.before_last(hdr, 2, |k| {
            if discard_first {
                let (op, no) = (k.m.i32(82), k.m.bool(false));
                k.m.call(hdr, k.discard, vec![op, no]);
            }
            let sum = k.m.bin(hdr, Bin::Add, base, four);
            let read = k.load(hdr, ro, sum);
            let written = k.load(hdr, rw, sum);
            let varying = k.load(hdr, ro, iv);
            let handle = k.handle(hdr, sum, 11);
            let op = k.m.i32(118);
            let first_lane = k.m.call(hdr, k.wave, vec![op, base]);
            let ddx = k.m.i32(83);
            let slope = k.m.call(hdr, k.unary, vec![ddx, fbase]);
            let quotient = k.m.bin(hdr, Bin::UDiv, four, base);
            let halved = k.m.bin(hdr, Bin::UDiv, base, four);
            [sum, read, written, varying, handle, first_lane, slope, quotient, halved]
        });
        let row = k.cbuffer(side, ro, three);
        let row_of = k.cbuffer(side, ro, base);
        let aside = k.load(side, ro, base);
        let shifted = k.m.bin(side, Bin::Shl, base, three);
        if store_in_loop {
            k.before_last(latch, 2, |k| k.store(latch, base, sum));
        }
        let before = k.m.clone();
        assert!(k.m.hoist_loop_reads(false));
        let m = &k.m;
        // Arithmetic, a division by a constant and a constant row leave from anywhere.
        for v in [sum, halved, row, shifted] {
            assert_eq!(at(m, v), pre, "{v:?} {store_in_loop} {discard_first}");
        }
        // From the header: the read-only read while the loop is quiet and nothing may stop
        // the lane before it; a handle likewise.
        let sure = !discard_first;
        assert_eq!(at(m, read) == pre, sure && !store_in_loop);
        assert_eq!(at(m, handle) == pre, sure);
        // Never: through a writable view, at a place the loop makes, across lanes, a
        // division that may fault, and reads and constant rows by a value from a block some
        // rounds skip.
        for (v, b) in [(written, hdr), (varying, hdr), (first_lane, hdr), (slope, hdr), (quotient, hdr), (row_of, side), (aside, side)] {
            assert_eq!(at(m, v), b, "{v:?}");
        }
        // Each instruction is where it was or in the entering block, once.
        let count = |m: &Module| m.blocks.iter().map(|b| b.body.len()).sum::<usize>();
        assert_eq!(count(m), count(&before));
        m.well_formed().expect("well formed");
    }
}

/// A buffer the program cannot change (it stores to no buffer) is read once before a loop
/// that writes elsewhere, only with `FIXED` among the passes.
#[test]
fn a_fixed_buffer_read_leaves_a_loop_that_writes_elsewhere() {
    for fixed in [false, true] {
        let Looped { mut k, pre, hdr, latch, base, .. } = looped(false);
        let void = k.m.void();
        let ty = k.m.func_ty(void, vec![k.i32t, k.i32t]);
        let texture_store = k.m.function("dx.op.textureStore.i32", ty, Some(Attr::NoUnwind), false);
        let ro = k.handle(pre, base, 11);
        let read = k.before_last(hdr, 2, |k| k.load(hdr, ro, base));
        k.before_last(latch, 2, |k| k.m.call(latch, texture_store, vec![base, read]));
        k.m.hoist_loop_reads(fixed);
        assert_eq!(at(&k.m, read) == pre, fixed);
    }
}

/// A loop entered by one side of a branch gets a block of its own on that edge: what
/// leaves the loop does not run when the loop is passed.
#[test]
fn a_branching_entry_gets_a_block_on_its_edge() {
    let Looped { mut k, pre, hdr, exit, base, iv, .. } = looped(true);
    let four = k.m.i32(4);
    let sum = k.before_last(hdr, 2, |k| k.m.bin(hdr, Bin::Add, base, four));
    let blocks = k.m.blocks.len();
    assert!(k.m.hoist_loop_reads(false));
    let m = &k.m;
    let ph = at(m, sum);
    assert_eq!((ph, m.blocks.len()), (blocks, blocks + 1));
    assert!(matches!(m.blocks[ph].term, Some(Term::Br(to)) if to == hdr));
    assert!(matches!(m.blocks[pre].term, Some(Term::CondBr(_, t, f)) if t == ph && f == exit));
    let Op::Phi(incoming) = &m.insts[id(iv) as usize].op else { panic!() };
    assert!(incoming.iter().any(|&(_, from)| from == ph) && incoming.iter().all(|&(_, from)| from != pre));
    m.well_formed().expect("well formed");
    // A loop with nothing to move is left as it is.
    let mut plain = looped(true).k.m;
    assert!(!plain.hoist_loop_reads(false) && plain.blocks.len() == blocks);
}

// ---- sinking ----

/// A value only one side of a branch reads is computed there; one both sides read, a read
/// of memory, a handle, and what a derivative or a wave operation reads stay; one a join
/// takes from a side moves to that side.
#[test]
fn a_value_moves_to_the_side_that_reads_it_and_no_further() {
    let Diamond { mut k, entry, then, other, join, x, y, c } = diamond();
    let four = k.m.i32(4);
    let f32t = k.f32t;
    let [one_side, chained, both, joined, h, read, fx, sloped, waved] = k.before_last(entry, 1, |k| {
        let one_side = k.m.bin(entry, Bin::Add, x, four);
        let chained = k.m.bin(entry, Bin::Shl, one_side, four);
        let both = k.m.bin(entry, Bin::Xor, x, y);
        let joined = k.m.bin(entry, Bin::Sub, y, four);
        let h = k.handle(entry, x, 11);
        let read = k.load(entry, h, x);
        let fx = k.m.cast(entry, Cast::Bitcast, x, f32t);
        let sloped = k.m.cast(entry, Cast::Bitcast, y, f32t);
        let waved = k.m.bin(entry, Bin::Or, x, four);
        [one_side, chained, both, joined, h, read, fx, sloped, waved]
    });
    k.store(then, chained, both);
    k.store(then, read, x);
    let ddx = k.m.i32(83);
    let slope = k.m.call(then, k.unary, vec![ddx, sloped]);
    k.m.call(then, k.fstore, vec![slope, fx]);
    let op = k.m.i32(118);
    let first_lane = k.m.call(then, k.wave, vec![op, waved]);
    k.store(then, first_lane, x);
    k.store(other, both, y);
    let phi = k.m.phi(join, k.i32t);
    k.m.set_phi(phi, vec![(x, then), (joined, other)]);
    k.store(join, phi, phi);
    assert!(k.m.sink_to_readers());
    let m = &k.m;
    assert_eq!([at(m, one_side), at(m, chained), at(m, fx)], [then; 3]);
    assert_eq!(at(m, joined), other);
    for v in [both, h, read, sloped, waved, c] {
        assert_eq!(at(m, v), entry, "{v:?}");
    }
    // What moved stands before its readers, in the order it had.
    let place = |v: V| m.blocks[then].body.iter().position(|&i| i == id(v)).expect("in the block");
    assert!(place(one_side) < place(chained) && place(chained) < place(first_lane));
    m.well_formed().expect("well formed");
}

/// Nothing moves into a loop from before it: there it would be computed every time round.
#[test]
fn nothing_sinks_into_a_loop() {
    let Looped { mut k, pre, hdr, side, base, .. } = looped(false);
    let four = k.m.i32(4);
    let sum = k.m.bin(pre, Bin::Add, base, four);
    let in_loop = k.before_last(hdr, 2, |k| k.m.bin(hdr, Bin::Xor, base, four));
    k.store(side, sum, in_loop);
    k.m.sink_to_readers();
    assert_eq!(at(&k.m, sum), pre);
    // Within the loop it does move to the one side that reads it.
    assert_eq!(at(&k.m, in_loop), side);
    k.m.well_formed().expect("well formed");
}

// ---- bounded loops ----

/// The lowering's limit test in its three forms: the branch back's own condition
/// (`Direct`), and-ed into the loop's own test in the block that branches back (`Masked`),
/// or (`LARP_LOOP_EXIT`) and-ed into it in the block before one that only jumps back
/// (`Folded`).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Form {
    Direct,
    Masked,
    Folded,
}

/// A loop that counts from 0 by `step` while below `n` (what the program reads, and-ed
/// with `mask`) and stores each count, with a limit of `limit` rounds in `form`, named for
/// the pass if `marked`. Whether the test went, and the module.
fn strip(form: Form, mask: u32, step: u32, limit: u32, marked: bool) -> (bool, Module) {
    let mut k = kit();
    let [entry, head, latch, done, abort] = std::array::from_fn(|_| k.m.new_block());
    let (z, one, step, cap, mask) = (k.m.i32(0), k.m.i32(1), k.m.i32(step), k.m.i32(limit), k.m.i32(mask));
    let raw = k.input(entry, 0);
    let n = k.m.bin(entry, Bin::And, raw, mask);
    k.m.terminate(entry, Term::Br(head));
    let watchdog = k.m.phi(head, k.i32t);
    let count = k.m.phi(head, k.i32t);
    // (a side effect of the loop's own: it stays whatever becomes of the limit)
    k.store(head, count, n);
    let next = k.m.bin(head, Bin::Add, count, step);
    let more = k.m.cmp(head, pred::IULT, next, n);
    let (tick, safe, from) = match form {
        Form::Direct => {
            k.m.terminate(head, Term::CondBr(more, latch, done));
            let tick = k.m.bin(latch, Bin::Add, watchdog, one);
            let safe = k.m.cmp(latch, pred::IULT, tick, cap);
            k.m.terminate(latch, Term::CondBr(safe, head, abort));
            (tick, safe, latch)
        }
        Form::Masked | Form::Folded => {
            let tick = k.m.bin(head, Bin::Add, watchdog, one);
            let safe = k.m.cmp(head, pred::IULT, tick, cap);
            let both = k.m.bin(head, Bin::And, more, safe);
            if form == Form::Masked {
                k.m.terminate(head, Term::CondBr(both, head, done));
                k.m.terminate(latch, Term::Ret);
                (tick, safe, head)
            } else {
                k.m.terminate(head, Term::CondBr(both, latch, done));
                k.m.terminate(latch, Term::Br(head));
                (tick, safe, latch)
            }
        }
    };
    if marked {
        k.m.mark_loop_limit_guard(safe);
    }
    k.m.set_phi(count, vec![(z, entry), (next, from)]);
    k.m.set_phi(watchdog, vec![(z, entry), (tick, from)]);
    k.m.terminate(done, Term::Ret);
    k.m.terminate(abort, Term::Ret);
    let went = k.m.strip_bounded_loop_guards();
    (went, k.m)
}

/// The limit test goes only from a loop whose own test is proven to fail first: a count
/// by one against a value of at most 255 ends within 255 rounds, so a limit of 4,096 goes
/// and one of 128 stays; a count that does not move, a bound the program reads whole, and
/// a compare the lowering did not name keep theirs.
#[test]
fn a_loop_proven_to_end_within_its_limit_loses_the_test() {
    for form in [Form::Direct, Form::Masked, Form::Folded] {
        assert!(strip(form, 255, 1, 4096, true).0, "{form:?}");
        assert!(strip(form, 255, 3, 256, true).0, "{form:?}: 85 rounds at most");
        assert!(!strip(form, 255, 1, 128, true).0, "{form:?}: the limit may come first");
        assert!(!strip(form, 255, 0, 4096, true).0, "{form:?}: the count stands still");
        assert!(!strip(form, u32::MAX, 1, 4096, true).0, "{form:?}: no bound on what is read");
        assert!(!strip(form, 255, 1, 4096, false).0, "{form:?}: not a test the lowering named");
    }
}

/// With the test gone the loop runs as it did for every count the limit allowed, keeps
/// its store, and the clean-up takes the limit's counter.
#[test]
fn a_loop_without_its_limit_runs_as_before() {
    for form in [Form::Direct, Form::Masked, Form::Folded] {
        let (_, kept) = strip(form, 255, 1, 4096, false);
        let (went, mut m) = strip(form, 255, 1, 4096, true);
        assert!(went);
        m.well_formed().expect("well formed");
        for n in [0u32, 1, 2, 9, 255, 256, u32::MAX] {
            assert_eq!(run_program(&m, &[n]), run_program(&kept, &[n]), "{form:?} {n}");
        }
        let count = |m: &Module| m.reached().iter().enumerate().filter(|(_, r)| **r).map(|(b, _)| m.blocks[b].phis.len() + m.blocks[b].body.len()).sum::<usize>();
        let mut kept = kept;
        kept.optimise(DEFAULT);
        m.optimise(DEFAULT);
        // (the counter's join, its sum and its compare)
        assert!(count(&m) + 3 <= count(&kept), "{form:?}: {} of {}", count(&m), count(&kept));
    }
}

// ---- legacy multiplies ----

/// A guarded legacy product as the lowering leaves it for the pass, over the factors
/// `make` gives; whether the guard went.
fn guarded(make: impl Fn(&mut Kit, usize) -> (V, V)) -> bool {
    let mut k = kit();
    let b = k.m.new_block();
    let (x, y) = make(&mut k, b);
    let zero = k.m.f32(0);
    let product = k.m.bin(b, Bin::Mul, x, y);
    let xz = k.m.cmp(b, pred::OEQ, x, zero);
    let sel = k.m.select(b, xz, zero, product);
    k.m.mark_legacy_mul_guard(sel);
    k.m.call(b, k.fstore, vec![sel, sel]);
    k.m.terminate(b, Term::Ret);
    let went = k.m.simplify_legacy_mul_guards();
    assert_eq!(stores(&k.m, b), [vec![if went { product } else { sel }; 2]]);
    assert_eq!(k.m.blocks[b].body.contains(&id(sel)), !went);
    went
}

/// The guard goes where both factors are found finite, and stays over a factor that can
/// be an infinity or NaN: a quotient by a value that may be zero, a logarithm, an infinite
/// constant.
#[test]
fn a_guard_goes_over_finite_factors_and_stays_over_a_quotient() {
    assert!(guarded(|k, b| (k.finput(b, 0), k.finput(b, 1))), "what the program reads is taken as finite");
    assert!(guarded(|k, b| {
        let (x, y) = (k.finput(b, 0), k.finput(b, 1));
        let half = k.m.f32(0.5f32.to_bits());
        (k.m.bin(b, Bin::Add, x, y), k.m.bin(b, Bin::Mul, y, half))
    }));
    let quotient = |k: &mut Kit, b: usize| {
        let (x, y) = (k.finput(b, 0), k.finput(b, 1));
        (k.m.bin(b, Bin::SDiv, x, y), y)
    };
    assert!(!guarded(quotient), "a quotient by a value that may be zero");
    assert!(
        guarded(|k, b| {
            let (x, y) = (k.finput(b, 0), k.finput(b, 1));
            let two = k.m.f32(2f32.to_bits());
            (k.m.bin(b, Bin::SDiv, x, two), y)
        }),
        "a quotient by a constant"
    );
    assert!(
        !guarded(|k, b| {
            let (x, y) = (k.finput(b, 0), k.finput(b, 1));
            let op = k.m.i32(23);
            (k.m.call(b, k.unary, vec![op, x]), y)
        }),
        "a logarithm"
    );
    assert!(!guarded(|k, b| (k.finput(b, 0), k.m.f32(f32::INFINITY.to_bits()))), "an infinite constant");
    assert!(
        guarded(|k, b| {
            let (x, y) = (k.finput(b, 0), k.finput(b, 1));
            let q = k.m.bin(b, Bin::SDiv, x, y);
            let op = k.m.i32(7);
            (k.m.call(b, k.unary, vec![op, q]), y)
        }),
        "saturated: a number between 0 and 1"
    );
    // A named select that is not the lowering's form is left alone.
    let mut k = kit();
    let b = k.m.new_block();
    let (x, y) = (k.finput(b, 0), k.finput(b, 1));
    let c = k.m.cmp(b, pred::OEQ, x, y);
    let sel = k.m.select(b, c, x, y);
    k.m.mark_legacy_mul_guard(sel);
    k.m.call(b, k.fstore, vec![sel, sel]);
    k.m.terminate(b, Term::Ret);
    assert!(!k.m.simplify_legacy_mul_guards());
}

/// What the lowering asks before it emits a guard: plain over finite factors; over a
/// quotient the guard stays, on the other factor alone when that one is found finite.
#[test]
fn the_lowering_is_told_which_factor_to_test() {
    let mut k = kit();
    let b = k.m.new_block();
    let (x, y) = (k.finput(b, 0), k.finput(b, 1));
    let q = k.m.bin(b, Bin::SDiv, x, y);
    assert_eq!(k.m.flm3_plain(x, y), (true, true, true));
    assert_eq!(k.m.flm3_plain(q, y), (false, false, true));
    assert!(k.m.flm3_plain(q, q).0, "a square is plain whatever it is of");
}

// ---- the late sweep (`LARP_LEGACY_SWEEP`) ----

/// A module with one guard the lowering named (so the program was lowered with the pass) and a
/// guard of two tests over the factors `make` gives, made as `form` says; the sweep's answer,
/// the second guard's select and its compares, and what the store took.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SweepForm {
    /// `select(x == 0 || y == 0, +0, x * y)`, named.
    Named,
    /// The same, not named (a guard the passes made again).
    Unnamed,
    /// The compares written `0 == x`, the `or` the other way round, not named.
    Swapped,
    /// `select(x == 0 || y == 0, -0, x * y)`: not the guard's form.
    NegativeZero,
}

struct Swept {
    answer: (usize, usize),
    sel: V,
    product: V,
    xz: V,
    yz: V,
    stored: V,
    m: Module,
}

fn sweep(form: SweepForm, named_other: bool, make: impl Fn(&mut Kit, usize) -> (V, V)) -> Swept {
    let mut k = kit();
    let b = k.m.new_block();
    let zero = k.m.f32(0);
    if named_other {
        // (another legacy multiply of the program, named by the lowering, over two quotients:
        // it stays whatever the sweep does)
        let (r, s) = (k.finput(b, 4), k.finput(b, 5));
        let (p, q) = (k.m.bin(b, Bin::SDiv, r, s), k.m.bin(b, Bin::SDiv, s, r));
        let other = k.m.bin(b, Bin::Mul, p, q);
        let pz = k.m.cmp(b, pred::OEQ, p, zero);
        let named = k.m.select(b, pz, zero, other);
        k.m.mark_legacy_mul_guard(named);
        k.m.call(b, k.fstore, vec![named, named]);
    }
    let (x, y) = make(&mut k, b);
    let product = k.m.bin(b, Bin::Mul, x, y);
    let (xz, yz) = if form == SweepForm::Swapped {
        (k.m.cmp(b, pred::OEQ, zero, x), k.m.cmp(b, pred::OEQ, zero, y))
    } else {
        (k.m.cmp(b, pred::OEQ, x, zero), k.m.cmp(b, pred::OEQ, y, zero))
    };
    let either = if form == SweepForm::Swapped { k.m.bin(b, Bin::Or, yz, xz) } else { k.m.bin(b, Bin::Or, xz, yz) };
    let arm = if form == SweepForm::NegativeZero { k.m.f32((-0.0f32).to_bits()) } else { zero };
    let sel = k.m.select(b, either, arm, product);
    if form == SweepForm::Named {
        k.m.mark_legacy_mul_guard(sel);
    }
    k.m.call(b, k.fstore, vec![sel, sel]);
    k.m.terminate(b, Term::Ret);
    let answer = k.m.sweep_legacy_mul_guards();
    let last = stores(&k.m, b).last().cloned().expect("the store");
    Swept { answer, sel, product, xz, yz, stored: last[0], m: k.m }
}

/// The select's condition after the sweep.
fn condition(m: &Module, sel: V) -> V {
    match m.insts[id(sel) as usize].op {
        Op::Select(c, _, _) => c,
        ref op => panic!("{op:?}"),
    }
}

fn reads(k: &mut Kit, b: usize) -> (V, V) {
    (k.finput(b, 0), k.finput(b, 1))
}

fn read_and_quotient(k: &mut Kit, b: usize) -> (V, V) {
    let (x, y, z) = (k.finput(b, 0), k.finput(b, 1), k.finput(b, 2));
    (x, k.m.bin(b, Bin::SDiv, y, z))
}

fn quotient_and_read(k: &mut Kit, b: usize) -> (V, V) {
    let (x, y) = read_and_quotient(k, b);
    (y, x)
}

fn quotients(k: &mut Kit, b: usize) -> (V, V) {
    let (x, y, z) = (k.finput(b, 0), k.finput(b, 1), k.finput(b, 2));
    (k.m.bin(b, Bin::SDiv, x, z), k.m.bin(b, Bin::SDiv, y, z))
}

/// A guard over two reads is the product, named or not, its compares written either way;
/// over a read and a quotient it tests the read alone; over two quotients it stays.
#[test]
fn the_sweep_makes_guards_plain_or_narrows_them_to_the_finite_factor() {
    for form in [SweepForm::Named, SweepForm::Unnamed, SweepForm::Swapped] {
        let s = sweep(form, true, reads);
        assert_eq!(s.answer, (1, 0), "{form:?}");
        assert_eq!(s.stored, s.product, "{form:?}: the store takes the product");
        assert!(!s.m.blocks[0].body.contains(&id(s.sel)), "{form:?}");
        s.m.well_formed().expect("well formed");

        let s = sweep(form, true, read_and_quotient);
        assert_eq!(s.answer, (0, 1), "{form:?}");
        assert_eq!(s.stored, s.sel, "{form:?}: the guard stays");
        assert_eq!(condition(&s.m, s.sel), s.xz, "{form:?}: the read's test alone");

        let s = sweep(form, true, quotient_and_read);
        assert_eq!(s.answer, (0, 1), "{form:?}");
        assert_eq!(condition(&s.m, s.sel), s.yz, "{form:?}: the read's test alone");

        let s = sweep(form, true, quotients);
        assert_eq!(s.answer, (0, 0), "{form:?}");
        assert_ne!(condition(&s.m, s.sel), s.xz, "{form:?}");
        assert_ne!(condition(&s.m, s.sel), s.yz, "{form:?}");
    }
    // A finite constant that is not 0 beside a quotient: the product (the constant's test never
    // holds, and the quotient's infinity times it is the legacy product too).
    let s = sweep(SweepForm::Unnamed, true, |k, b| {
        let (_, q) = read_and_quotient(k, b);
        (k.m.f32(255f32.to_bits()), q)
    });
    assert_eq!(s.answer, (1, 0));
}

/// Nothing moves in a program the lowering did not translate with the pass (no guard named),
/// nor a select of another form.
#[test]
fn the_sweep_leaves_other_programs_and_other_selects() {
    let s = sweep(SweepForm::Unnamed, false, reads);
    assert_eq!(s.answer, (0, 0));
    assert_eq!(s.stored, s.sel);
    let s = sweep(SweepForm::NegativeZero, true, reads);
    assert_eq!(s.answer, (0, 0), "a select of -0 is not a guard");
    assert_eq!(s.stored, s.sel);
}

/// What the narrowed and the plain guards give, against the legacy product written out, over
/// zeros, infinities, NaNs and numbers: the same value wherever the factor found finite is a
/// number (the analysis' reading of what a program reads), the sign of a zero aside.
#[test]
fn a_narrowed_guard_gives_the_legacy_product() {
    let legacy = |x: f32, y: f32| if x == 0.0 || y == 0.0 { 0.0 } else { x * y };
    let narrowed = |finite: f32, other: f32| if finite == 0.0 { 0.0 } else { finite * other };
    let values = [0.0f32, -0.0, 1.0, -2.5, 1e-40, 3e38, f32::MAX, f32::INFINITY, f32::NEG_INFINITY, f32::NAN];
    for &a in values.iter().filter(|v| v.is_finite()) {
        for &b in &values {
            let (want, got) = (legacy(a, b), narrowed(a, b));
            assert!(want == got || want.is_nan() && got.is_nan(), "{a} x {b}: {want} against {got}");
            // (both factors finite: the plain product, a zero of either sign for a zero)
            if b.is_finite() {
                assert!(want == a * b, "{a} x {b}");
            }
        }
    }
}

// ---- selects under a guard ----

/// A register merged under a mask and read again under the same mask, in one block, as the
/// lowering leaves it: `r1 = select(c, a, old)`, `sum = r1 + 1`, `r2 = select(c, sum, r1)`.
/// With `also`, the sum is stored as well.
fn merged_twice(also: bool) -> (Kit, usize, [V; 6]) {
    let mut k = kit();
    let b = k.m.new_block();
    let (a, old, x) = (k.input(b, 0), k.input(b, 1), k.input(b, 2));
    let zero = k.m.i32(0);
    let c = k.m.cmp(b, pred::NE, x, zero);
    let r1 = k.m.select(b, c, a, old);
    let one = k.m.i32(1);
    let sum = k.m.bin(b, Bin::Add, r1, one);
    let r2 = k.m.select(b, c, sum, r1);
    k.store(b, zero, r2);
    if also {
        k.store(b, one, sum);
    }
    k.m.terminate(b, Term::Ret);
    (k, b, [a, old, c, r1, sum, r2])
}

/// Inside a block, a select arm that is a select on the same condition is its arm, and a
/// value read only as the arm of one side reads through the selects on that condition. A
/// value read elsewhere too keeps what it reads.
#[test]
fn a_select_read_under_its_own_condition_is_its_arm() {
    let (mut k, b, [a, old, c, r1, sum, r2]) = merged_twice(false);
    assert!(k.m.narrow_guarded_selects());
    let one = k.m.i32(1);
    assert!(matches!(k.m.insts[id(sum) as usize].op, Op::Bin(Bin::Add, x, y) if (x, y) == (a, one)), "the sum is read only where c holds");
    assert!(matches!(k.m.insts[id(r2) as usize].op, Op::Select(x, t, f) if (x, t, f) == (c, sum, old)));
    assert!(!k.m.narrow_guarded_selects(), "once");
    k.m.optimise(DEAD);
    assert!(!k.m.blocks[b].body.contains(&id(r1)), "nothing reads the first merge");

    // The sum is also stored: it is read where c does not hold, and keeps the merge.
    let (mut k, _, [_, old, c, r1, sum, r2]) = merged_twice(true);
    assert!(k.m.narrow_guarded_selects(), "the second merge's other arm still reads through");
    let one = k.m.i32(1);
    assert!(matches!(k.m.insts[id(sum) as usize].op, Op::Bin(Bin::Add, x, y) if (x, y) == (r1, one)));
    assert!(matches!(k.m.insts[id(r2) as usize].op, Op::Select(x, t, f) if (x, t, f) == (c, sum, old)));
}

/// Across blocks: `s = select(c, a, old)` above, `r = select(c, f(s), x)` below. With
/// `how` 0 `f` is an add; 1: `s` is stored too; 2: `f` is a wave read (other lanes' values).
fn merged_above(how: u32) -> (Kit, [V; 5]) {
    let mut k = kit();
    let (top, below) = (k.m.new_block(), k.m.new_block());
    let (a, old, x) = (k.input(top, 0), k.input(top, 1), k.input(top, 2));
    let zero = k.m.i32(0);
    let c = k.m.cmp(top, pred::NE, x, zero);
    let s = k.m.select(top, c, a, old);
    k.m.terminate(top, Term::Br(below));
    let one = k.m.i32(1);
    let made = if how == 2 {
        let op = k.m.i32(118);
        k.m.call(below, k.wave, vec![op, s])
    } else {
        k.m.bin(below, Bin::Add, s, one)
    };
    let r = k.m.select(below, c, made, x);
    k.store(below, zero, r);
    if how == 1 {
        k.store(below, one, s);
    }
    k.m.terminate(below, Term::Ret);
    (k, [a, c, s, made, r])
}

/// A select every reader takes under its own condition goes; one read elsewhere, or through
/// an operation that reads other lanes' values, stays. Both passes that work across blocks.
#[test]
fn a_select_goes_only_where_every_reader_is_under_its_condition() {
    let passes: [fn(&mut Module) -> bool; 2] = [Module::remove_guarded_selects, Module::simplify_guarded_uses];
    for pass in passes {
        let (mut k, [a, _, s, made, _]) = merged_above(0);
        assert!(pass(&mut k.m));
        let one = k.m.i32(1);
        assert!(matches!(k.m.insts[id(made) as usize].op, Op::Bin(Bin::Add, x, y) if (x, y) == (a, one)));
        assert!(!pass(&mut k.m), "once");
        assert!(k.m.blocks.iter().flat_map(|b| &b.body).all(|&i| !matches!(k.m.insts[i as usize].op, Op::Bin(_, x, _) if x == s)));
        // Stored too: the merge stays, and the store takes it.
        let (mut k, [_, _, s, ..]) = merged_above(1);
        pass(&mut k.m);
        assert!(k.m.blocks[0].body.contains(&id(s)));
        assert!(stores(&k.m, 1).iter().any(|args| args[1] == s));
        // Read by a wave operation: nothing changes.
        let (mut k, [_, _, s, made, _]) = merged_above(2);
        assert!(!pass(&mut k.m), "a wave read takes the other lanes' values");
        assert!(matches!(&k.m.insts[id(made) as usize].op, Op::Call(_, args) if args[1] == s));
    }
}

/// What is known where a value is read comes through an `and` of conditions and through
/// the other side of a select: under `c1 & c2` a select on `c1` is its first arm, under
/// neither of `c1 | c2` its second; and a derivative reads the neighbours, so nothing is
/// known of what it reads.
#[test]
fn facts_pass_through_ands_and_ors_and_stop_at_a_derivative() {
    let build = |or: bool, derivative: bool| {
        let mut k = kit();
        let (top, below) = (k.m.new_block(), k.m.new_block());
        let (a, old, x, y) = (k.finput(top, 0), k.finput(top, 1), k.input(top, 2), k.input(top, 3));
        let zero = k.m.i32(0);
        let (c1, c2) = (k.m.cmp(top, pred::NE, x, zero), k.m.cmp(top, pred::NE, y, zero));
        let s = k.m.select(top, c1, a, old);
        k.m.terminate(top, Term::Br(below));
        let both = k.m.bin(below, if or { Bin::Or } else { Bin::And }, c1, c2);
        let code = k.m.i32(if derivative { 83 } else { 6 });
        let made = k.m.call(below, k.unary, vec![code, s]);
        let other = k.finput(below, 4);
        let r = if or { k.m.select(below, both, other, made) } else { k.m.select(below, both, made, other) };
        k.m.call(below, k.fstore, vec![r, r]);
        k.m.terminate(below, Term::Ret);
        let changed = k.m.simplify_guarded_uses();
        let Op::Call(_, args) = &k.m.insts[id(made) as usize].op else { panic!() };
        (changed, args[1], [a, old, s])
    };
    let (changed, reads, [a, ..]) = build(false, false);
    assert!(changed && reads == a, "under c1 & c2 the select on c1 is its first arm");
    let (changed, reads, [_, old, _]) = build(true, false);
    assert!(changed && reads == old, "under neither of c1 | c2 it is its second");
    for or in [false, true] {
        let (changed, reads, [_, _, s]) = build(or, true);
        assert!(!changed && reads == s, "a derivative reads the neighbouring pixels' values");
    }
}

/// An integer division is not run on other operands than its own (a divisor that is zero
/// only where nothing reads the quotient stays one there).
#[test]
fn a_division_keeps_its_operands() {
    let mut k = kit();
    let b = k.m.new_block();
    let (a, old, x) = (k.input(b, 0), k.input(b, 1), k.input(b, 2));
    let zero = k.m.i32(0);
    let c = k.m.cmp(b, pred::NE, x, zero);
    let s = k.m.select(b, c, a, old);
    let q = k.m.bin(b, Bin::UDiv, x, s);
    let r = k.m.select(b, c, q, x);
    k.store(b, zero, r);
    k.m.terminate(b, Term::Ret);
    assert!(!k.m.narrow_guarded_selects() && !k.m.remove_guarded_selects() && !k.m.simplify_guarded_uses());
    assert!(matches!(k.m.insts[id(q) as usize].op, Op::Bin(Bin::UDiv, n, d) if (n, d) == (x, s)));
}

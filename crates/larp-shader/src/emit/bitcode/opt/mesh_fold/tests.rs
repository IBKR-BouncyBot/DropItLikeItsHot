//! The fold's tests over modules built by hand (after larp-more-better v0.4.1's own, see
//! [`super`]); the ones through the lowering are in `emit/buffer_tests.rs`.

use super::{Folded, Mode, TEST_MESH_FOLD};
use crate::emit::bitcode::opt::FOLD;
use crate::emit::bitcode::{Attr, Bin, Module, Op, Term, V, pred};
use crate::emit::container::SigElement;
use crate::emit::lower::TEST_HOST_WAVE32;
use crate::emit::shader::{Mesh, SLOT_SHIFTS, Shader};

/// The default is `dyn` on an NVIDIA card alone, by its vendor id (Intel's waves have 32
/// lanes too); `off` and `0` win everywhere; a form asked for is that form on any card.
#[test]
fn the_default_folds_on_nvidia_cards_alone_and_off_wins() {
    use super::effective;
    const NVIDIA: u32 = 0x10DE;
    const OTHERS: [u32; 3] = [0x8086, 0x1002, 0];
    assert_eq!(effective(None, NVIDIA), Some(Mode::Dyn));
    assert_eq!(effective(Some(" "), NVIDIA), Some(Mode::Dyn));
    for vendor in OTHERS {
        assert_eq!(effective(None, vendor), None, "{vendor:#x}");
    }
    for vendor in [NVIDIA, 0x8086, 0x1002, 0] {
        for off in ["off", "0", " OFF ", "false", "no", "nonsense"] {
            assert_eq!(effective(Some(off), vendor), None, "{off:?} on {vendor:#x}");
        }
        for (word, mode) in [("v1", Mode::V1), ("v2", Mode::V2), ("dyn", Mode::Dyn), ("1", Mode::Dyn), ("on", Mode::Dyn)] {
            assert_eq!(effective(Some(word), vendor), Some(mode), "{word} on {vendor:#x}");
        }
    }
}

/// [`Shader::fold_mesh`] with the switch at `mode` on a host of 32-lane waves (`wave32`):
/// what it said.
fn fold_on(s: &mut Shader, mode: Option<Mode>, wave32: bool, passes: u32) -> Option<Result<Folded, &'static str>> {
    let was = (TEST_MESH_FOLD.replace(Some(mode)), TEST_HOST_WAVE32.replace(Some(wave32)));
    let threads = s.threads;
    super::take_last();
    let folded = s.fold_mesh(passes);
    TEST_MESH_FOLD.set(was.0);
    TEST_HOST_WAVE32.set(was.1);
    let said = super::take_last();
    assert_eq!(folded, matches!(said, Some(Ok(_))));
    assert_eq!(s.threads != threads, folded);
    assert!(!folded || s.threads == Some([32, 1, 1]));
    said
}

fn fold(s: &mut Shader, mode: Mode) -> Result<Folded, &'static str> {
    fold_on(s, Some(mode), true, FOLD).expect("a mesh program the fold looks at")
}

fn position() -> SigElement {
    SigElement { name: "SV_Position".into(), index: 0, kind: 3, comp: 9, interp: 0, row: Some(0), col: 0, cols: 4, usage: 0xF, half: false }
}

fn mesh_shell(threads: u32) -> Shader {
    let mut s = Shader::new(false);
    s.threads = Some([threads, 1, 1]);
    s.mesh = Some(Mesh { max_vertices: threads, max_primitives: threads, topology: 2 });
    s.outputs.push(position());
    s
}

fn tid(s: &mut Shader) -> V {
    let (b, i32t) = (s.entry, s.t.i32);
    s.op(b, "flattenedThreadIdInGroup.i32", Attr::ReadNone, i32t, 96, &[])
}

fn counts(s: &mut Shader, b: usize, v: V, p: V) {
    let void = s.t.void;
    s.op(b, "setMeshOutputCounts", Attr::NoUnwind, void, 168, &[v, p]);
}

fn emit(s: &mut Shader, b: usize, index: V) {
    let (void, z) = (s.t.void, s.m.i32(0));
    s.op(b, "emitIndices", Attr::NoUnwind, void, 169, &[index, z, z, z]);
}

/// A mesh program of `threads` lanes: constant counts, then each lane emits its primitive.
/// `extra` adds what must refuse the fold.
fn plain_mesh(threads: u32, extra: &str) -> Shader {
    let mut s = mesh_shell(threads);
    if extra == "lds" {
        s.lds_dwords = 16;
        let _ = s.lds();
    }
    let (b, void, i32t) = (s.entry, s.t.void, s.t.i32);
    let tid = tid(&mut s);
    let n = if extra == "lane counts" { tid } else { s.m.i32(threads) };
    counts(&mut s, b, n, n);
    let z = s.m.i32(0);
    match extra {
        "barrier" => {
            let m9 = s.m.i32(9);
            s.op(b, "barrier", Attr::NoDuplicate, void, 80, &[m9]);
        }
        "quad" => {
            s.op(b, "quadReadLaneAt.i32", Attr::NoUnwind, i32t, 122, &[tid, z]);
        }
        "wave sum" => {
            s.op(b, "waveActiveOp.i32", Attr::NoUnwind, i32t, 119, &[z, z, z]);
        }
        "ray query" => {
            s.op(b, "allocateRayQuery", Attr::NoUnwind, i32t, 178, &[z]);
        }
        "thread id" => {
            s.op(b, "threadId.i32", Attr::ReadNone, i32t, 93, &[z]);
        }
        "uav store" => {
            let uav = s.root_uav_handle(0);
            let (undef, mask, align) = (s.m.undef(i32t), s.m.i8(1), s.m.i32(4));
            s.op(b, "rawBufferStore.i32", Attr::NoUnwind, void, 140, &[uav, z, undef, tid, undef, undef, undef, mask, align]);
        }
        "wave size" => s.wave_size = Some(64),
        _ => {}
    }
    emit(&mut s, b, tid);
    s.m.terminate(b, Term::Ret);
    s
}

/// Calls of dx.op `code` in the blocks reached: in block 0, in all.
fn calls(m: &Module, code: i64) -> (usize, usize) {
    let reached = m.reached();
    let (mut first, mut all) = (0, 0);
    for (b, blk) in m.blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
        for &i in &blk.body {
            if let Op::Call(_, args) = &m.insts[i as usize].op
                && args.first().and_then(|&a| m.int_value(a)) == Some(code)
            {
                all += 1;
                first += usize::from(b == 0);
            }
        }
    }
    (first, all)
}

fn inst_of(v: V) -> u32 {
    match v {
        V::Inst(i) => i,
        _ => panic!("not an instruction"),
    }
}

#[test]
fn the_switch_has_three_forms_and_is_off_unless_named() {
    for (value, mode) in [
        (None, None),
        (Some("0"), None),
        (Some("off"), None),
        (Some("yes"), None),
        (Some("1"), Some(Mode::Dyn)),
        (Some(" dyn "), Some(Mode::Dyn)),
        (Some("DYN"), Some(Mode::Dyn)),
        (Some("v1"), Some(Mode::V1)),
        (Some("v2"), Some(Mode::V2)),
    ] {
        // (a card that is not known: unset is off, `the_default_folds_on_nvidia_cards_alone_and_off_wins`)
        assert_eq!(super::effective(value, 0), mode, "{value:?}");
    }
    // and inside `without_fold` it reads as unset, then is back
    let was = TEST_MESH_FOLD.replace(Some(Some(Mode::Dyn)));
    assert_eq!(super::without_fold(super::mesh_fold), None);
    assert_eq!(super::mesh_fold(), Some(Mode::Dyn));
    TEST_MESH_FOLD.set(was);
}

#[test]
fn only_a_mesh_program_of_two_to_four_host_waves_is_looked_at() {
    // off, no clean-up passes, a host of 64-lane waves, 32 threads, lines: not looked at
    for (mode, wave32, passes, threads, topology) in [
        (None, true, FOLD, 128, 2),
        (Some(Mode::Dyn), true, 0, 128, 2),
        (Some(Mode::Dyn), false, FOLD, 128, 2),
        (Some(Mode::Dyn), true, FOLD, 32, 2),
        (Some(Mode::Dyn), true, FOLD, 160, 2),
        (Some(Mode::Dyn), true, FOLD, 128, 1),
    ] {
        let mut s = plain_mesh(threads, "");
        s.mesh.as_mut().unwrap().topology = topology;
        assert_eq!(fold_on(&mut s, mode, wave32, passes), None, "{mode:?} {wave32} {passes} {threads} {topology}");
        assert_eq!(s.threads, Some([threads, 1, 1]));
    }
}

#[test]
fn a_program_of_independent_lanes_folds_in_every_form() {
    for mode in [Mode::V1, Mode::V2, Mode::Dyn] {
        for threads in [64, 96, 128] {
            let mut s = plain_mesh(threads, "");
            let said = fold(&mut s, mode);
            // (`dyn`: constant counts of all the lanes are all the passes)
            assert_eq!(said, Ok(Folded { threads, plain: true, trips: mode == Mode::Dyn, hoisted: 0 }), "{mode:?} {threads}");
            assert!(s.m.well_formed().is_ok());
            // one count call and one lane read, both before the loop
            assert_eq!((calls(&s.m, 168), calls(&s.m, 96)), ((1, 1), (1, 1)), "{mode:?} {threads}");
            assert!(s.m.reached().iter().filter(|&&r| r).count() >= 4);
            assert!(!s.finish().is_empty());
        }
    }
}

#[test]
fn what_the_lanes_share_or_write_refuses_the_fold_and_leaves_the_module() {
    for extra in ["lds", "barrier", "quad", "wave sum", "ray query", "thread id", "uav store", "wave size", "lane counts"] {
        for mode in [Mode::V1, Mode::V2, Mode::Dyn] {
            let mut s = plain_mesh(128, extra);
            let before = (s.m.blocks.len(), s.m.insts.len(), s.m.funcs.len());
            assert!(fold(&mut s, mode).is_err(), "{extra} must not fold ({mode:?})");
            assert_eq!((s.m.blocks.len(), s.m.insts.len(), s.m.funcs.len()), before, "{extra} ({mode:?})");
        }
    }
}

/// `threadIdInGroup` x is the thread's index too; past the fold nothing calls it and its
/// declaration is gone (the validator refuses one nothing uses).
#[test]
fn a_program_reading_the_thread_x_folds_and_loses_the_declaration() {
    let mut s = mesh_shell(64);
    let (b, i32t) = (s.entry, s.t.i32);
    let z = s.m.i32(0);
    let x = s.op(b, "threadIdInGroup.i32", Attr::ReadNone, i32t, 95, &[z]);
    let n = s.m.i32(64);
    counts(&mut s, b, n, n);
    emit(&mut s, b, x);
    s.m.terminate(b, Term::Ret);
    assert!(fold(&mut s, Mode::V1).is_ok());
    assert!(s.m.funcs.iter().all(|f| f.name != "dx.op.threadIdInGroup.i32"));
    assert_eq!(calls(&s.m, 96), (1, 1));
}

/// A first-lane read is allowed, and `v1` leaves it a read of each pass.
#[test]
fn a_first_lane_read_stays_in_the_loop_without_the_hoist() {
    let mut s = mesh_shell(128);
    let (b, i32t) = (s.entry, s.t.i32);
    let tid = tid(&mut s);
    let n = s.m.i32(128);
    counts(&mut s, b, n, n);
    let k = s.m.i32(7);
    let first = s.op(b, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[k]);
    let index = s.m.bin(b, Bin::Add, tid, first);
    emit(&mut s, b, index);
    s.m.terminate(b, Term::Ret);
    assert!(matches!(fold(&mut s, Mode::V1), Ok(Folded { trips: false, hoisted: 0, .. })));
    assert_eq!(calls(&s.m, 118), (0, 1));
}

/// Whether a path from block `b` leads back to it.
fn in_cycle(m: &Module, b: usize) -> bool {
    let mut seen = vec![false; m.blocks.len()];
    let mut work = crate::emit::bitcode::successors(m.blocks[b].term).to_vec();
    while let Some(x) = work.pop() {
        if x == b {
            return true;
        }
        if !std::mem::replace(&mut seen[x], true) {
            work.extend_from_slice(&crate::emit::bitcode::successors(m.blocks[x].term));
        }
    }
    false
}

/// As `LARP_MESH_EXACT` leaves a program: a part every lane runs alike (a diamond), then the
/// first branch on the lane, and the counts, computed, called past it.
fn exact_mesh() -> Shader {
    let mut s = mesh_shell(128);
    let (b0, i32t) = (s.entry, s.t.i32);
    let tid = tid(&mut s);
    let z = s.m.i32(0);
    let gid = s.op(b0, "groupId.i32", Attr::ReadNone, i32t, 94, &[z]);
    let even = s.m.cmp(b0, pred::EQ, gid, z);
    let [b1, b2, cut, work, counts_blk] = std::array::from_fn(|_| s.m.new_block());
    s.m.terminate(b0, Term::CondBr(even, b1, b2));
    let (c32, c64) = (s.m.i32(32), s.m.i32(64));
    let v1 = s.m.bin(b1, Bin::Add, gid, c32);
    s.m.terminate(b1, Term::Br(cut));
    let v2 = s.m.bin(b2, Bin::Add, gid, c64);
    s.m.terminate(b2, Term::Br(cut));
    let raw = s.m.phi(cut, i32t);
    s.m.set_phi(raw, vec![(v1, b1), (v2, b2)]);
    let inside = s.m.cmp(cut, pred::IULT, tid, raw);
    s.m.terminate(cut, Term::CondBr(inside, work, counts_blk));
    let one = s.m.i32(1);
    let own = s.m.bin(work, Bin::Add, tid, one);
    s.m.terminate(work, Term::Br(counts_blk));
    let joined = s.m.phi(counts_blk, i32t);
    s.m.set_phi(joined, vec![(z, cut), (own, work)]);
    let c128 = s.m.i32(128);
    let below = s.m.cmp(counts_blk, pred::IULT, raw, c128);
    let n = s.m.select(counts_blk, below, raw, c128);
    counts(&mut s, counts_blk, n, n);
    emit(&mut s, counts_blk, tid);
    s.m.terminate(counts_blk, Term::Ret);
    s
}

#[test]
fn computed_counts_fold_with_dyn_alone_and_cap_the_trips() {
    for mode in [Mode::V1, Mode::V2] {
        let mut s = exact_mesh();
        assert!(fold(&mut s, mode).is_err(), "{mode:?}");
        assert_eq!(s.threads, Some([128, 1, 1]));
    }
    let mut s = exact_mesh();
    assert_eq!(fold(&mut s, Mode::Dyn), Ok(Folded { threads: 128, plain: false, trips: true, hoisted: 0 }));
    assert!(s.m.well_formed().is_ok(), "{:?}", s.m.well_formed().err());
    // the count call is not in the loop: nothing reaches its block again
    let reached = s.m.reached();
    let at = (0..s.m.blocks.len())
        .find(|&b| reached[b] && s.m.blocks[b].body.iter().any(|&i| matches!(&s.m.insts[i as usize].op, Op::Call(_, a) if a.first().and_then(|&a| s.m.int_value(a)) == Some(168))))
        .expect("the count call");
    assert!(!in_cycle(&s.m, at));
    assert!(!s.finish().is_empty());
}

/// An output written at an index that is not the thread's own (a second primitive a lane):
/// the loop keeps all its passes.
#[test]
fn an_index_that_is_not_the_threads_keeps_every_pass() {
    let mut s = mesh_shell(64);
    let b = s.entry;
    let tid = tid(&mut s);
    let n = s.m.i32(64);
    counts(&mut s, b, n, n);
    let past = s.m.bin(b, Bin::Add, tid, n);
    emit(&mut s, b, tid);
    emit(&mut s, b, past);
    s.m.terminate(b, Term::Ret);
    assert!(matches!(fold(&mut s, Mode::Dyn), Ok(Folded { trips: false, .. })));
}

struct Reads {
    s: Shader,
    shared: u32,
    guarded: u32,
    per_lane: u32,
    first_lane: u32,
}

fn row_read(s: &mut Shader, b: usize, at: V) -> V {
    let handle = s.root_srv_handle(SLOT_SHIFTS);
    let (none, mask, align) = (s.m.undef(s.t.i32), s.m.i8(1), s.m.i32(4));
    let ty = s.t.res_ret;
    s.op(b, "rawBufferLoad.f32", Attr::ReadOnly, ty, 139, &[handle, at, none, mask, align])
}

/// A read at a constant place every pass makes, one behind a lane's guard, one at the lane's
/// own place, and a first-lane read of a constant.
fn mesh_with_reads() -> Reads {
    let mut s = mesh_shell(128);
    let (b, i32t) = (s.entry, s.t.i32);
    let tid = tid(&mut s);
    let n = s.m.i32(128);
    counts(&mut s, b, n, n);
    let five = s.m.i32(5);
    let near = s.m.cmp(b, pred::IULT, tid, five);
    let (side, join) = (s.m.new_block(), s.m.new_block());
    s.m.terminate(b, Term::CondBr(near, side, join));
    let at_side = s.m.i32(32);
    let guarded = row_read(&mut s, side, at_side);
    s.m.extract(side, guarded, 0);
    s.m.terminate(side, Term::Br(join));
    let (sixteen, four) = (s.m.i32(16), s.m.i32(4));
    let place = s.m.bin(join, Bin::Shl, sixteen, four);
    let shared = row_read(&mut s, join, place);
    let per_lane = row_read(&mut s, join, tid);
    let k = s.m.i32(7);
    let first_lane = s.op(join, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[k]);
    let (x, y) = (s.m.extract(join, shared, 0), s.m.extract(join, per_lane, 0));
    s.m.bin(join, Bin::Add, x, y);
    emit(&mut s, join, tid);
    s.m.terminate(join, Term::Ret);
    Reads { s, shared: inst_of(shared), guarded: inst_of(guarded), per_lane: inst_of(per_lane), first_lane: inst_of(first_lane) }
}

#[test]
fn only_the_reads_every_pass_makes_alike_move_before_the_loop() {
    let before_loop = |s: &Shader, i: u32| s.m.blocks[0].body.contains(&i);
    let mut v1 = mesh_with_reads();
    assert!(matches!(fold(&mut v1.s, Mode::V1), Ok(Folded { hoisted: 0, .. })));
    for i in [v1.shared, v1.guarded, v1.per_lane, v1.first_lane] {
        assert!(!before_loop(&v1.s, i), "v1 leaves the reads in the loop");
    }
    for mode in [Mode::V2, Mode::Dyn] {
        let mut r = mesh_with_reads();
        assert!(matches!(fold(&mut r.s, mode), Ok(Folded { hoisted: 2, .. })), "{mode:?}");
        assert!(r.s.m.well_formed().is_ok());
        assert!(before_loop(&r.s, r.shared), "{mode:?}: the read at a constant place moves");
        assert!(before_loop(&r.s, r.first_lane), "{mode:?}: the first-lane read of a constant moves");
        assert!(!before_loop(&r.s, r.guarded), "{mode:?}: a read behind a lane's guard stays");
        assert!(!before_loop(&r.s, r.per_lane), "{mode:?}: a lane's own read stays");
        assert!(!r.s.finish().is_empty());
    }
}

/// A read below a lane's early return is not one every pass makes.
#[test]
fn a_read_below_an_early_return_stays_in_the_loop() {
    for mode in [Mode::V2, Mode::Dyn] {
        let mut s = mesh_shell(128);
        let b = s.entry;
        let tid = tid(&mut s);
        let n = s.m.i32(128);
        counts(&mut s, b, n, n);
        let limit = s.m.i32(100);
        let inside = s.m.cmp(b, pred::IULT, tid, limit);
        let (cont, done) = (s.m.new_block(), s.m.new_block());
        s.m.terminate(b, Term::CondBr(inside, cont, done));
        s.m.terminate(done, Term::Ret);
        let at = s.m.i32(256);
        let shared = row_read(&mut s, cont, at);
        s.m.extract(cont, shared, 0);
        emit(&mut s, cont, tid);
        s.m.terminate(cont, Term::Ret);
        assert!(matches!(fold(&mut s, mode), Ok(Folded { hoisted: 0, .. })), "{mode:?}");
        assert!(s.m.well_formed().is_ok());
        assert!(!s.m.blocks[0].body.contains(&inst_of(shared)));
    }
}

/// `dyn` stops moving reads at its budget of scalars; `v2` at the occupancy step.
#[test]
fn the_reads_moved_stay_within_the_budget() {
    let many = |mode: Mode| {
        let mut s = mesh_shell(128);
        let b = s.entry;
        let tid = tid(&mut s);
        let n = s.m.i32(128);
        counts(&mut s, b, n, n);
        let five = s.m.i32(5);
        let near = s.m.cmp(b, pred::IULT, tid, five);
        let (side, join) = (s.m.new_block(), s.m.new_block());
        s.m.terminate(b, Term::CondBr(near, side, join));
        s.m.terminate(side, Term::Br(join));
        // 40 reads of 5 scalars each, each read at once
        let mut sum = s.m.i32(0);
        for k in 0..40 {
            let at = s.m.i32(16 * k);
            let read = row_read(&mut s, join, at);
            let status = s.m.extract(join, read, 4);
            sum = s.m.bin(join, Bin::Add, sum, status);
        }
        let index = s.m.bin(join, Bin::Add, tid, sum);
        emit(&mut s, join, index);
        s.m.terminate(join, Term::Ret);
        fold(&mut s, mode).expect("folds").hoisted
    };
    // 24 scalars, 4 a read (a result of 5 fields counts as 4)
    assert_eq!(many(Mode::Dyn), 6);
    let v2 = many(Mode::V2);
    assert!((1..40).contains(&v2), "{v2}");
}

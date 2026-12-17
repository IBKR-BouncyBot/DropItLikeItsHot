//! `LARP_MESH_FOLD` (`dyn` by default on an NVIDIA card, off on any other): a mesh program of 64, 96 or 128 threads whose lanes
//! never interact is declared with 32 threads and loops 2 to 4 times over what was its body
//! (`flat = lane + iteration * 32`), on a host whose waves have 32 lanes.
//!
//! From larp-more-better v0.4.1 (github.com/larp-more-better/larp-more-better, GPL-3.0-or-later;
//! corresponding source branch `source-v0.4.1`, tag `v0.4.1-src`, commit 97d0b6f, engine
//! ba57a1d; the "Epoch-3" line of the LarpCeption authors): its
//! `crates/larp-shader/src/emit/bitcode/mesh_fold.rs` (`W14-MESH-WORKGROUP-FOLD`,
//! `LARP_E3_MESH_FOLD_DYN`), `emit/bitcode/opt/mesh_fold_v2.rs`, `opt/trial.rs`,
//! `opt/pressure.rs`, `opt/gfx_flow.rs` (the register peak) and `emit/shader.rs`
//! (`try_fold_mesh_wave32`), read from its source and ported by hand onto this module's
//! helpers. Its refusals carry a reason here, for the count `larp translate` prints.
//!
//! Self-contained (this file, `mesh_fold/hoist.rs`, the entry `Shader::fold_mesh` and the
//! switch below); its home after the crate split is `dilih-shader`.
//!
//! The forms ([`Mode`]):
//! - `v1`: the fold alone, of a program whose one `setMeshOutputCounts` is in the entry block
//!   with constant counts (so none `LARP_MESH_EXACT` gave its own counts).
//! - `v2`: `v1`, then the reads every iteration makes alike move before the loop while the
//!   register peak stays in its occupancy step ([`hoist`]).
//! - `dyn` (`1`): the fold of a program whose counts are computed too (`LARP_MESH_EXACT`): the
//!   part every lane runs alike before the first lane's own work stays before the loop with
//!   the count call, and where every output write's index is the thread's, the loop runs
//!   `(min(max(vertices, primitives), threads) + 31) >> 5` times (none for a culled
//!   meshlet). Then the shared reads move, under a budget of 24 scalars.
//!
//! What is checked before anything changes: no group memory, no stores, atomics, barriers or
//! discards, no write but the mesh outputs', no quad operation, no wave operation but
//! `waveReadLaneFirst`, no `threadId`, no `threadIdInGroup` but its x.

use std::collections::{HashMap, HashSet, VecDeque};

use super::*;

mod hoist;
#[cfg(test)]
mod tests;

/// `LARP_MESH_FOLD`'s forms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    V1,
    V2,
    Dyn,
}

impl Mode {
    /// The form's word, as the shader cache's key holds it (`1` and `on` are `dyn`).
    pub fn word(self) -> &'static str {
        match self {
            Mode::V1 => "v1",
            Mode::V2 => "v2",
            Mode::Dyn => "dyn",
        }
    }
}

/// NVIDIA's PCI vendor id.
const NVIDIA: u32 = 0x10DE;

/// The fold in force for what the environment says (`value`; `None`: unset) on a host GPU
/// of PCI vendor `vendor` (0: not known, as in a translation with no host device). A form
/// asked for (`v1`, `v2`, `dyn`, `1`, `on`) is that form on any card. Unset (or empty) is
/// `dyn` on an NVIDIA card alone, by its vendor id: the wave size does not say it (Intel's
/// cards run waves of 32 lanes too and must not fold by default). `off`, `0` and any other
/// word are off everywhere.
pub fn effective(value: Option<&str>, vendor: u32) -> Option<Mode> {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") => (vendor == NVIDIA).then_some(Mode::Dyn),
        Some("v1") => Some(Mode::V1),
        Some("v2") => Some(Mode::V2),
        Some("1" | "on" | "dyn") => Some(Mode::Dyn),
        Some(_) => None,
    }
}

thread_local! {
    /// Inside [`without_fold`] on this thread.
    static FOLD_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// What the last emission on this thread did with a mesh program the fold looks at.
    static LAST: std::cell::Cell<Option<Result<Folded, &'static str>>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
thread_local! {
    /// The switch on this thread, over the environment (tests).
    pub(crate) static TEST_MESH_FOLD: std::cell::Cell<Option<Option<Mode>>> = const { std::cell::Cell::new(None) };
}

/// `LARP_MESH_FOLD` as this host takes it ([`effective`]: `dyn` by default on an NVIDIA card,
/// off on any other; `off` or `0` off; `v1`, `v2`, `dyn` or `1` that form on any card). Part
/// of the translation: in [`crate::SWITCHES`], and the shader cache keys on this value, not
/// on the environment's. The environment is read once; the host's vendor at each call (it is
/// told when the host device is made, `crate::emit::set_host_vendor`).
pub fn mesh_fold() -> Option<Mode> {
    if FOLD_OFF.get() {
        return None;
    }
    #[cfg(test)]
    if let Some(mode) = TEST_MESH_FOLD.get() {
        return mode;
    }
    static ASKED: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    effective(ASKED.get_or_init(|| dilih_core::env::var("LARP_MESH_FOLD").ok()).as_deref(), crate::emit::host_vendor())
}

/// `f` with `LARP_MESH_FOLD` read as unset on this thread: a translation made inside is byte
/// for byte the one of a run without the switch (the plain twin of a folded program,
/// `LARP_MESH_FOLD_LIVE`).
pub fn without_fold<R>(f: impl FnOnce() -> R) -> R {
    let was = FOLD_OFF.replace(true);
    let r = f();
    FOLD_OFF.set(was);
    r
}

/// A folded mesh program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Folded {
    /// The threads it declared before (64, 96 or 128).
    pub threads: u32,
    /// `v1`'s form folds it too (its counts are constants in the entry block).
    pub plain: bool,
    /// The loop stops at the meshlet's own counts (`dyn`).
    pub trips: bool,
    /// Groups of shared reads moved before the loop (`v2`, `dyn`).
    pub hoisted: u32,
}

/// What the last emission on this thread did with its mesh program, taken: folded, or why
/// not. None for a program the fold does not look at (not a triangle mesh program of 64, 96
/// or 128 threads on a host of 32-lane waves, or the switch is off).
pub fn take_last() -> Option<Result<Folded, &'static str>> {
    LAST.take()
}

pub(in crate::emit) fn said(result: Result<Folded, &'static str>) {
    LAST.set(Some(result));
}

/// The loop a fold made: the block before it, its header and its latch.
pub(in crate::emit) struct Loop {
    pub preheader: usize,
    pub header: usize,
    pub latch: usize,
    pub trips: bool,
}

type Why = &'static str;

/// What both forms read of the module before they change it.
struct Scan {
    reached: Vec<bool>,
    effects: Vec<Effect>,
    /// The one `setMeshOutputCounts`: its block, itself, its two counts.
    counts: (usize, u32, V, V),
    /// The thread's index in the group (`threadIdInGroup` x, `flattenedThreadIdInGroup`).
    tid: HashSet<u32>,
    /// The mesh output writes but the count call, and the index each writes at.
    writes: HashSet<u32>,
    indices: Vec<V>,
    /// `waveReadLaneFirst` calls.
    waves: HashSet<u32>,
    /// Per instruction: its block.
    owner: Vec<usize>,
}

impl Module {
    /// The lanes never interact and the program writes nothing but its mesh outputs.
    fn fold_scan(&self, passes: u32) -> Result<Scan, Why> {
        if !(2..=4).contains(&passes) || self.blocks.is_empty() {
            return Err("not 64, 96 or 128 threads");
        }
        if self.globals.iter().any(|g| g.init.is_none()) {
            return Err("group memory");
        }
        if !self.blocks[0].phis.is_empty() {
            return Err("the entry block is a loop's");
        }
        let reached = self.reached();
        if (0..self.blocks.len()).any(|b| reached[b] && successors(self.blocks[b].term).contains(&0)) {
            return Err("the entry block is a loop's");
        }
        let effects = self.effects();
        let mut counts = None;
        let (mut tid, mut writes, mut waves) = (HashSet::new(), HashSet::new(), HashSet::new());
        let mut indices = Vec::new();
        let mut owner = vec![usize::MAX; self.insts.len()];
        let mut returns = false;
        for b in (0..self.blocks.len()).filter(|&b| reached[b]) {
            returns |= matches!(self.blocks[b].term, Some(Term::Ret));
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                owner[i as usize] = b;
                let (f, args) = match &self.insts[i as usize].op {
                    Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => return Err("a store or an atomic"),
                    Op::Call(f, args) => (f, args),
                    _ => continue,
                };
                let name = self.funcs[*f as usize].name.as_str();
                let short = name.strip_prefix("dx.op.").unwrap_or(name);
                let code = args.first().and_then(|&a| self.int_value(a));
                if code == Some(80) || short == "barrier" {
                    return Err("a barrier");
                }
                if short == "discard"
                    || ["bufferStore", "rawBufferStore", "textureStore", "atomic"].iter().any(|p| short.starts_with(p))
                {
                    return Err("a write that is no mesh output's");
                }
                if short.starts_with("quad") || (short.starts_with("wave") && code != Some(118)) {
                    return Err("a quad or cross-lane wave operation");
                }
                if code == Some(118) {
                    waves.insert(i);
                }
                if self.class(&effects, i) == Effect::Writes {
                    let output = short.starts_with("storeVertexOutput") || short.starts_with("storePrimitiveOutput");
                    if !(matches!(code, Some(168 | 169)) || output) {
                        return Err("a write that is no mesh output's");
                    }
                    if code != Some(168) {
                        writes.insert(i);
                        // (`emitIndices`: its primitive; an output store: its vertex or primitive)
                        let index = args.get(if code == Some(169) { 1 } else { 5 });
                        indices.push(*index.ok_or("a mesh output write without its index")?);
                    }
                }
                match code {
                    Some(93) => return Err("threadId"),
                    Some(95) if args.get(1).and_then(|&a| self.int_value(a)) != Some(0) => {
                        return Err("threadIdInGroup past x");
                    }
                    Some(95 | 96) => {
                        tid.insert(i);
                    }
                    Some(168) => {
                        if counts.is_some() || args.len() != 3 {
                            return Err("more than one count call");
                        }
                        counts = Some((b, i, args[1], args[2]));
                    }
                    _ => {}
                }
            }
        }
        let counts = counts.ok_or("no count call")?;
        if !returns || tid.is_empty() {
            return Err("no lane of its own (no thread index read)");
        }
        Ok(Scan { reached, effects, counts, tid, writes, indices, waves, owner })
    }

    /// Whether `v1`'s form folds the program `scan` is of.
    fn folds_plain(&self, scan: &Scan) -> Result<(), Why> {
        let (block, _, v, p) = scan.counts;
        if block != 0 || self.int_value(v).is_none() || self.int_value(p).is_none() {
            return Err("counts computed or past the entry block (dyn folds those)");
        }
        Ok(())
    }

    /// `dx.op.flattenedThreadIdInGroup` called at the end of `block`.
    fn fold_lane(&mut self, block: usize) -> V {
        let i32t = self.int(32);
        let fty = self.func_ty(i32t, vec![i32t]);
        self.ptr(fty);
        let f = self.function("dx.op.flattenedThreadIdInGroup.i32", fty, Some(Attr::ReadNone), false);
        let op96 = self.i32(96);
        self.call(block, f, vec![op96])
    }

    /// In the blocks of `body`: every return goes to `latch`, and every read of the thread's
    /// index reads `flat`. The blocks not reached are emptied.
    fn fold_rewire(&mut self, old_n: usize, scan: &Scan, body: impl Iterator<Item = usize>, latch: usize, flat: V) {
        for b in (0..old_n).filter(|&b| !scan.reached[b]) {
            self.blocks[b].phis.clear();
            self.blocks[b].body.clear();
            self.blocks[b].term = Some(Term::Ret);
        }
        for b in body {
            self.blocks[b].body.retain(|id| !scan.tid.contains(id));
            if matches!(self.blocks[b].term, Some(Term::Ret)) {
                self.blocks[b].term = Some(Term::Br(latch));
            }
            if let Some(Term::CondBr(ref mut c, _, _)) = self.blocks[b].term
                && let V::Inst(id) = *c
                && scan.tid.contains(&id)
            {
                *c = flat;
            }
            let ids: Vec<u32> = self.blocks[b].phis.iter().chain(&self.blocks[b].body).copied().collect();
            for id in ids {
                map_operands(&mut self.insts[id as usize].op, |v| match v {
                    V::Inst(orig) if scan.tid.contains(&orig) => flat,
                    _ => v,
                });
            }
        }
    }

    /// The header (`flat = lane + iteration * 32`, then `entry`), the latch (`trips` times
    /// round) and the exit of the loop entered from `preheader`: header, latch, exit, `flat`.
    fn fold_loop(&mut self, preheader: usize, entry: usize, lane: V, trips: V) -> (usize, usize, usize, V) {
        let i32t = self.int(32);
        let (header, latch, exit) = (self.new_block(), self.new_block(), self.new_block());
        let iter = self.phi(header, i32t);
        let five = self.i32(5);
        let base = self.bin(header, Bin::Shl, iter, five);
        let flat = self.bin(header, Bin::Add, lane, base);
        self.terminate(header, Term::Br(entry));
        let one = self.i32(1);
        let next = self.bin(latch, Bin::Add, iter, one);
        let cont = self.cmp(latch, pred::IULT, next, trips);
        self.terminate(latch, Term::CondBr(cont, header, exit));
        self.terminate(exit, Term::Ret);
        let zero = self.i32(0);
        self.set_phi(iter, vec![(zero, preheader), (next, latch)]);
        (header, latch, exit, flat)
    }

    /// The fold of a mesh program of `32 * passes` threads, in `mode`'s form: its loop, and
    /// whether `v1`'s form folds it too; or why not, the module untouched.
    pub(in crate::emit) fn fold_mesh(&mut self, passes: u32, mode: Mode) -> Result<(Loop, bool), Why> {
        let scan = self.fold_scan(passes)?;
        let plain = self.folds_plain(&scan);
        let mark = self.mark();
        let made = match mode {
            Mode::Dyn => self.fold_mesh_dyn(passes, &scan)?,
            Mode::V1 | Mode::V2 => {
                plain?;
                self.fold_mesh_plain(passes, &scan)
            }
        };
        if self.well_formed().is_err() {
            self.return_to(&mark);
            return Err("the fold left the module malformed");
        }
        Ok((made, plain.is_ok()))
    }

    /// `v1`: the entry block keeps the count call, the lane and what it computed from no
    /// lane; the rest of it and every other block is the loop's body.
    fn fold_mesh_plain(&mut self, passes: u32, scan: &Scan) -> Loop {
        let old_n = self.blocks.len();
        let counts = scan.counts.1;
        let old_body = std::mem::take(&mut self.blocks[0].body);
        let old_term = self.blocks[0].term.take();
        let old_entry = self.new_block();
        // (before the loop's own join names block 0)
        for b in (1..old_n).filter(|&b| scan.reached[b]) {
            for &pid in &self.blocks[b].phis {
                if let Op::Phi(inc) = &mut self.insts[pid as usize].op {
                    for (_, from) in inc.iter_mut().filter(|(_, from)| *from == 0) {
                        *from = old_entry;
                    }
                }
            }
        }
        self.blocks[0].body.push(counts);
        let lane = self.fold_lane(0);
        let mut hoisted: HashSet<u32> = HashSet::new();
        let mut kept = Vec::with_capacity(old_body.len());
        for id in old_body {
            if id == counts || scan.tid.contains(&id) {
                continue;
            }
            let mut steady = !scan.waves.contains(&id) && self.class(&scan.effects, id) == Effect::Pure;
            for_each_operand(&self.insts[id as usize].op, |v| {
                if let V::Inst(dep) = v {
                    steady &= hoisted.contains(&dep);
                }
            });
            if steady {
                self.blocks[0].body.push(id);
                hoisted.insert(id);
            } else {
                kept.push(id);
            }
        }
        self.blocks[old_entry].body = kept;
        self.blocks[old_entry].term = old_term;
        let trips = self.i32(passes);
        let (header, latch, _, flat) = self.fold_loop(0, old_entry, lane, trips);
        self.terminate(0, Term::Br(header));
        let body = (1..old_n).filter(|&b| scan.reached[b]).chain([old_entry]);
        self.fold_rewire(old_n, scan, body, latch, flat);
        Loop { preheader: 0, header, latch, trips: false }
    }

    /// `dyn`: the blocks from the entry that every lane runs alike (`U`, ending in the cut
    /// block) stay before the loop with the count call and what its counts are made of.
    fn fold_mesh_dyn(&mut self, passes: u32, scan: &Scan) -> Result<Loop, Why> {
        const SHAPE: Why = "no single block ends the part every lane runs alike";
        let old_n = self.blocks.len();
        let reached = &scan.reached;
        let (counts_blk, counts_inst, v_arg, p_arg) = scan.counts;
        let owner = &scan.owner;

        // 1. What depends on the thread's index.
        let mut tainted = vec![false; self.insts.len()];
        for &t in &scan.tid {
            tainted[t as usize] = true;
        }
        let reads_tainted = |m: &Self, tainted: &[bool], i: u32| {
            let mut reads = false;
            for_each_operand(&m.insts[i as usize].op, |v| {
                if let V::Inst(d) = v {
                    reads |= tainted[d as usize];
                }
            });
            reads
        };
        loop {
            let mut changed = false;
            for b in (0..old_n).filter(|&b| reached[b]) {
                for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                    if !tainted[i as usize] && reads_tainted(self, &tainted, i) {
                        tainted[i as usize] = true;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }

        // 2. U: from the entry until the count call's block, a mesh write or a branch on the
        // thread's index.
        let mut interior: HashSet<usize> = HashSet::new();
        let mut cuts: HashSet<usize> = HashSet::new();
        let mut visited: HashSet<usize> = HashSet::new();
        let mut bfs = VecDeque::from([0usize]);
        while let Some(b) = bfs.pop_front() {
            if !visited.insert(b) {
                continue;
            }
            if b == counts_blk || self.blocks[b].body.iter().any(|id| scan.writes.contains(id)) {
                cuts.insert(b);
                continue;
            }
            match self.blocks[b].term {
                Some(Term::Br(to)) => {
                    interior.insert(b);
                    bfs.push_back(to);
                }
                Some(Term::CondBr(c, t, f)) if !matches!(c, V::Inst(ci) if tainted[ci as usize]) => {
                    interior.insert(b);
                    bfs.extend([t, f]);
                }
                _ => {
                    cuts.insert(b);
                }
            }
        }
        let &[cut] = cuts.iter().copied().collect::<Vec<_>>().as_slice() else { return Err(SHAPE) };
        let mut u_all = interior.clone();
        u_all.insert(cut);
        if successors(self.blocks[cut].term).iter().any(|s| u_all.contains(s)) {
            return Err(SHAPE);
        }
        // U has no cycle.
        {
            let mut indeg: HashMap<usize, usize> = u_all.iter().map(|&b| (b, 0)).collect();
            for &b in &interior {
                for &s in successors(self.blocks[b].term).iter() {
                    *indeg.get_mut(&s).ok_or(SHAPE)? += 1;
                }
            }
            let mut queue: VecDeque<usize> = indeg.iter().filter_map(|(&b, &d)| (d == 0).then_some(b)).collect();
            let mut sorted = 0usize;
            while let Some(b) = queue.pop_front() {
                sorted += 1;
                if interior.contains(&b) {
                    for &s in successors(self.blocks[b].term).iter() {
                        let d = indeg.get_mut(&s).ok_or(SHAPE)?;
                        *d -= 1;
                        if *d == 0 {
                            queue.push_back(s);
                        }
                    }
                }
            }
            if sorted != u_all.len() {
                return Err(SHAPE);
            }
        }
        // Nothing enters U from outside, and nothing inside it but the entry and the cut
        // block touches the thread's index or a mesh output.
        for b in (0..old_n).filter(|&b| reached[b]) {
            if !u_all.contains(&b) {
                if successors(self.blocks[b].term).iter().any(|s| u_all.contains(s)) {
                    return Err(SHAPE);
                }
            } else if b != 0 && b != cut {
                for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                    if tainted[i as usize] || scan.writes.contains(&i) || reads_tainted(self, &tainted, i) {
                        return Err(SHAPE);
                    }
                }
            }
        }
        if counts_blk != cut && u_all.contains(&counts_blk) {
            return Err(SHAPE);
        }
        if self.blocks[cut].phis.iter().any(|&p| tainted[p as usize]) {
            return Err(SHAPE);
        }

        // 3. The counts: made of nothing a lane has of its own, and what of them lies past U
        // is pure and can move to the cut block.
        const COUNTS: Why = "the counts are a lane's own, or not reached by every lane";
        let tree = self.dominator_tree();
        if !tree.dominates(cut, counts_blk) {
            return Err(COUNTS);
        }
        // (a return that passes the count call by: it would not have been called)
        if counts_blk != cut {
            let mut seen = vec![false; old_n];
            let mut work = VecDeque::from([cut]);
            seen[cut] = true;
            while let Some(cur) = work.pop_front() {
                if cur == counts_blk {
                    continue;
                }
                let succs = successors(self.blocks[cur].term);
                if succs.is_empty() {
                    return Err(COUNTS);
                }
                for &s in succs.iter() {
                    if s < old_n && !std::mem::replace(&mut seen[s], true) {
                        work.push_back(s);
                    }
                }
            }
        }
        let mut slice: HashSet<u32> = HashSet::new();
        let mut work = vec![v_arg, p_arg];
        while let Some(v) = work.pop() {
            let V::Inst(i) = v else { continue };
            if !slice.insert(i) {
                continue;
            }
            let ob = owner[i as usize];
            if tainted[i as usize] || scan.writes.contains(&i) || ob == usize::MAX || !reached[ob] {
                return Err(COUNTS);
            }
            if !u_all.contains(&ob)
                && (matches!(self.insts[i as usize].op, Op::Phi(_))
                    || scan.waves.contains(&i)
                    || self.class(&scan.effects, i) != Effect::Pure)
            {
                return Err(COUNTS);
            }
            for_each_operand(&self.insts[i as usize].op, |v| work.push(v));
        }
        // The part past U, each after what it reads.
        let outside: HashSet<u32> = slice.iter().copied().filter(|&i| !u_all.contains(&owner[i as usize])).collect();
        let mut hoist_order: Vec<u32> = Vec::with_capacity(outside.len());
        {
            let mut seen: HashSet<u32> = HashSet::new();
            let mut stack: Vec<(u32, bool)> = outside.iter().map(|&i| (i, false)).collect();
            stack.sort_unstable();
            while let Some((i, post)) = stack.pop() {
                if post {
                    hoist_order.push(i);
                    continue;
                }
                if !seen.insert(i) {
                    continue;
                }
                stack.push((i, true));
                let mut deps = Vec::new();
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(d) = v
                        && outside.contains(&d)
                    {
                        deps.push(d);
                    }
                });
                deps.sort_unstable();
                stack.extend(deps.into_iter().filter(|d| !seen.contains(d)).map(|d| (d, false)));
            }
        }
        for &i in &hoist_order {
            let mut there = true;
            for_each_operand(&self.insts[i as usize].op, |v| {
                if let V::Inst(d) = v
                    && !outside.contains(&d)
                {
                    let ob = owner[d as usize];
                    there &= ob != usize::MAX && tree.dominates(ob, cut);
                }
            });
            if !there {
                return Err(COUNTS);
            }
        }

        // 4. The loop may stop at the counts where every output write's index is the thread's.
        let dynamic = !scan.indices.is_empty() && scan.indices.iter().all(|v| matches!(v, V::Inst(id) if scan.tid.contains(id)));
        let max_lanes = passes * 32;
        let constant = match (self.int_value(v_arg), self.int_value(p_arg)) {
            (Some(v), Some(p)) => Some(((v.max(p) as u32).min(max_lanes) + 31) >> 5),
            _ => None,
        };
        if dynamic && constant == Some(0) {
            return Err("constant counts of zero");
        }

        // 5. The entry and the cut block: what stays before the loop, what is the body's.
        let mut to_body: Vec<u32> = Vec::new();
        let mut moved = vec![false; self.insts.len()];
        let mut part = |m: &mut Self, b: usize, to_body: &mut Vec<u32>| -> Vec<u32> {
            let mut keep = Vec::new();
            for id in std::mem::take(&mut m.blocks[b].body) {
                if id == counts_inst || scan.tid.contains(&id) {
                    continue;
                }
                let own = tainted[id as usize]
                    || scan.writes.contains(&id)
                    || reads_tainted(m, &moved, id)
                    // (as `v1`: a first-lane read of the entry block stays a read of each pass)
                    || (cut == 0 && scan.waves.contains(&id) && !slice.contains(&id));
                if own {
                    to_body.push(id);
                    moved[id as usize] = true;
                } else {
                    keep.push(id);
                }
            }
            keep
        };
        if cut != 0 {
            let keep = part(self, 0, &mut to_body);
            self.blocks[0].body = keep;
        }
        let mut keep_cut = part(self, cut, &mut to_body);
        let cut_term = self.blocks[cut].term.take();
        if !outside.is_empty() || counts_blk != cut {
            for b in (0..old_n).filter(|&b| reached[b] && !u_all.contains(&b)) {
                self.blocks[b].body.retain(|id| *id != counts_inst && !outside.contains(id));
            }
        }
        keep_cut.extend(hoist_order);
        keep_cut.push(counts_inst);
        self.blocks[cut].body = keep_cut;

        // 6. The body's first block: the rest of the cut block.
        let body_entry = self.new_block();
        for b in (0..old_n).filter(|&b| reached[b] && !u_all.contains(&b)) {
            for &pid in &self.blocks[b].phis {
                if let Op::Phi(inc) = &mut self.insts[pid as usize].op {
                    for (_, from) in inc.iter_mut().filter(|(_, from)| *from == cut) {
                        *from = body_entry;
                    }
                }
            }
        }
        self.blocks[body_entry].body = to_body;
        self.blocks[body_entry].term = cut_term;

        // 7. The lane and the trips, in the cut block. With computed counts a block of its own
        // on the edge into the loop: a culled meshlet passes the reads moved there by.
        let lane = self.fold_lane(cut);
        let (trips, preheader) = match (dynamic, constant) {
            (false, _) => (self.i32(passes), cut),
            (true, Some(t)) => (self.i32(t), cut),
            (true, None) => {
                let v_gt_p = self.cmp(cut, pred::IUGT, v_arg, p_arg);
                let most = self.select(cut, v_gt_p, v_arg, p_arg);
                let cap = self.i32(max_lanes);
                let inside = self.cmp(cut, pred::IULT, most, cap);
                let clamped = self.select(cut, inside, most, cap);
                let k31 = self.i32(31);
                let up = self.bin(cut, Bin::Add, clamped, k31);
                let k5 = self.i32(5);
                (self.bin(cut, Bin::LShr, up, k5), self.new_block())
            }
        };
        let (header, latch, exit, flat) = self.fold_loop(preheader, body_entry, lane, trips);
        if preheader != cut {
            let zero = self.i32(0);
            let work = self.cmp(cut, pred::NE, trips, zero);
            self.terminate(cut, Term::CondBr(work, preheader, exit));
        }
        self.terminate(preheader, Term::Br(header));

        // 8. The body reads `flat` for the thread's index and returns to the latch.
        let body = (0..old_n).filter(|&b| reached[b] && !u_all.contains(&b)).chain([body_entry]);
        self.fold_rewire(old_n, scan, body, latch, flat);
        Ok(Loop { preheader, header, latch, trips: dynamic })
    }

    /// Folding and dead code over what the fold left (the constant trips' compare, the
    /// emptied blocks).
    pub(in crate::emit) fn fold_cleanup(&mut self, passes: u32) {
        let merge = passes & (FOLD | LOADS);
        if merge != 0 {
            for _ in 0..4 {
                let mut changed = self.merge_regions(merge, false);
                if passes & FOLD != 0 {
                    changed |= self.prune();
                }
                if !changed {
                    break;
                }
            }
        }
        // (a `threadIdInGroup` no call names any more: the validator refuses the declaration)
        if passes & DEAD != 0 {
            self.drop_dead();
        } else {
            self.drop_unused_functions();
        }
    }
}

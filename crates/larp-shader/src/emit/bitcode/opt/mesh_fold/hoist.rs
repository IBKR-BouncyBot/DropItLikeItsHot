//! `LARP_MESH_FOLD=v2` and `dyn`: the reads every iteration of a folded mesh program's loop
//! makes alike move before the loop. From larp-more-better v0.4.1 (see [`super`]): its
//! `opt/mesh_fold_v2.rs`, and of its register-occupancy model what the fold uses
//! (`opt/trial.rs`: a rewrite tried and taken back; `opt/pressure.rs`: a value's weight in
//! half registers; `opt/gfx_flow.rs`: the peak of the values live at once).
//!
//! `v2` takes the longest run of reads, in program order, that leaves the register peak in
//! its occupancy step ([`keeps_occupancy`]: free up to 64 registers, then in steps of 8; a
//! model of how many groups the card keeps resident, not a measurement of the driver).
//! `dyn` takes reads up to [`MAX_UNIFORM_SCALARS`] scalars kept live across the loop.

use std::collections::{HashMap, HashSet};

use super::super::*;
use super::Loop;
use crate::emit::bitcode::Block;

/// Half registers a 32-bit value takes.
const HALF_REG: usize = 2;
const REG_STEP: usize = 8;
const FREE_REGS: usize = 64;
const SPILL_REGS: usize = 168;
const MOST_TRIALS: usize = 64;
/// `dyn`: the scalars the reads moved before the loop may keep live across it.
const MAX_UNIFORM_SCALARS: usize = 24;

/// The reads that give every iteration the same result at the same operands.
const STEADY_READS: [&str; 7] = [
    "rawBufferLoad",
    "bufferLoad",
    "cbufferLoadLegacy",
    "createHandleFromHeap",
    "createHandleFromBinding",
    "annotateHandle",
    "waveReadLaneFirst",
];

/// A read and the arithmetic of its operands, each with its block, in program order.
type Hoist = Vec<(usize, u32)>;

/// Whether a register peak of `after` half registers keeps the occupancy `before` had.
fn keeps_occupancy(before: usize, after: usize) -> bool {
    let (before, after) = (before.div_ceil(HALF_REG), after.div_ceil(HALF_REG));
    if before >= SPILL_REGS {
        return after <= before;
    }
    after <= FREE_REGS || after.div_ceil(REG_STEP) <= before.div_ceil(REG_STEP)
}

/// The half registers a value of `ty` takes.
fn weight(m: &Module, ty: Ty) -> usize {
    match &m.types[ty.0 as usize] {
        TypeDef::Void | TypeDef::Int(1) | TypeDef::Func(..) => 0,
        TypeDef::Half | TypeDef::Int(2..=16) => 1,
        TypeDef::Double | TypeDef::Int(33..) | TypeDef::Ptr(..) => 4,
        TypeDef::Float | TypeDef::Int(..) => HALF_REG,
        TypeDef::Struct(Some(name), _) if name == "dx.types.Handle" => HALF_REG,
        TypeDef::Struct(_, fields) => fields.iter().map(|&t| weight(m, t)).sum(),
        TypeDef::Array(n, element) => *n as usize * weight(m, *element),
    }
}

/// The module as it was, for [`Module::return_to`].
pub(super) struct Mark {
    blocks: Vec<Block>,
    insts: Vec<Inst>,
    consts: usize,
    types: usize,
    funcs: usize,
}

/// The values live out of each block, as bit sets grouped by weight.
struct LiveOut {
    words: usize,
    bits: Vec<u64>,
    weight_of: Vec<isize>,
    place: Vec<u32>,
}

impl LiveOut {
    fn holds(&self, block: usize, value: u32) -> bool {
        let at = self.place[value as usize] as usize;
        at != u32::MAX as usize && self.bits[block * self.words + at / 64] >> (at % 64) & 1 == 1
    }

    fn weight(&self, block: usize) -> isize {
        self.bits[block * self.words..][..self.words]
            .iter()
            .zip(&self.weight_of)
            .map(|(bits, w)| bits.count_ones() as isize * w)
            .sum()
    }
}

impl Module {
    pub(super) fn mark(&self) -> Mark {
        Mark {
            blocks: self.blocks.clone(),
            insts: self.insts.clone(),
            consts: self.consts.len(),
            types: self.types.len(),
            funcs: self.funcs.len(),
        }
    }

    /// The module as at `mark`: its blocks and instructions, and no constant, type or
    /// function made since.
    pub(super) fn return_to(&mut self, mark: &Mark) {
        self.blocks.clone_from(&mark.blocks);
        self.insts.clone_from(&mark.insts);
        for constant in self.consts.drain(mark.consts..) {
            self.const_ids.remove(&constant);
        }
        for def in self.types.drain(mark.types..) {
            self.type_ids.remove(&def);
        }
        for f in self.funcs.drain(mark.funcs..) {
            self.func_ids.remove(&f.name);
        }
        for cached in [&mut self.ty_void, &mut self.ty_i1, &mut self.ty_i8, &mut self.ty_i32, &mut self.ty_f32] {
            *cached = cached.filter(|t| (t.0 as usize) < mark.types);
        }
    }

    fn live_out(&self, tree: &Tree, defs: &[usize], weights: &[isize]) -> LiveOut {
        let n = self.blocks.len();
        let mut place = vec![u32::MAX; self.insts.len()];
        let mut crossing = Vec::new();
        let mut arrive = vec![Vec::new(); n];
        let mut depart = vec![Vec::new(); n];
        for &b in &tree.order {
            let block = &self.blocks[b];
            let mut note = |v, at: usize, leaves: bool| {
                if let V::Inst(i) = v
                    && (leaves || defs[i as usize] != at)
                {
                    if std::mem::replace(&mut place[i as usize], 0) == u32::MAX {
                        crossing.push(i);
                    }
                    let side = if leaves { &mut depart } else { &mut arrive };
                    side[at].push(i);
                }
            };
            for &i in &block.body {
                for_each_operand(&self.insts[i as usize].op, |v| note(v, b, false));
            }
            if let Some(Term::CondBr(v, _, _)) = block.term {
                note(v, b, false);
            }
            for &i in &block.phis {
                if let Op::Phi(incoming) = &self.insts[i as usize].op {
                    for &(v, pred) in incoming {
                        if tree.idom[pred] != usize::MAX {
                            note(v, pred, true);
                        }
                    }
                }
            }
        }
        let weight_at = |i: u32| weights[self.insts[i as usize].ty.0 as usize];
        crossing.sort_unstable_by_key(|&i| (weight_at(i), i));
        let mut weight_of = Vec::new();
        let mut next = 0;
        let mut made = vec![Vec::new(); n];
        for &i in &crossing {
            if next % 64 == 0 || weight_of.last() != Some(&weight_at(i)) {
                next = 64 * weight_of.len();
                weight_of.push(weight_at(i));
            }
            place[i as usize] = next as u32;
            next += 1;
            if let Some(made) = made.get_mut(defs[i as usize]) {
                made.push(i);
            }
        }
        let words = weight_of.len();
        let mut bits = vec![0u64; n * words];
        let spot = |i: u32| (place[i as usize] as usize / 64, 1u64 << (place[i as usize] % 64));
        for &b in &tree.order {
            for &i in &depart[b] {
                let (word, bit) = spot(i);
                bits[b * words + word] |= bit;
            }
        }
        let mut pending = vec![false; n];
        for &b in &tree.order {
            pending[b] = true;
        }
        let mut entering = vec![0u64; words];
        while pending.contains(&true) {
            for &b in tree.order.iter().rev() {
                if !std::mem::take(&mut pending[b]) {
                    continue;
                }
                entering.copy_from_slice(&bits[b * words..][..words]);
                for &i in &made[b] {
                    let (word, bit) = spot(i);
                    entering[word] &= !bit;
                }
                for &i in &arrive[b] {
                    let (word, bit) = spot(i);
                    entering[word] |= bit;
                }
                for &p in &tree.preds[b] {
                    let mut grew = 0;
                    for (out, &new) in bits[p * words..][..words].iter_mut().zip(&entering) {
                        grew |= new & !*out;
                        *out |= new;
                    }
                    pending[p] |= grew != 0;
                }
            }
        }
        LiveOut { words, bits, weight_of, place }
    }

    /// The most half registers the values live at one point take together.
    fn register_peak(&self) -> usize {
        if self.blocks.is_empty() {
            return 0;
        }
        let tree = self.dominator_tree();
        let mut defs = vec![usize::MAX; self.insts.len()];
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                defs[i as usize] = b;
            }
        }
        let weights: Vec<isize> = (0..self.types.len()).map(|t| weight(self, Ty(t as u32)) as isize).collect();
        let live = self.live_out(&tree, &defs, &weights);
        let mut ends = vec![0; self.insts.len()];
        let mut touched = Vec::new();
        let mut delta = Vec::new();
        let mut peak = 0;
        for &b in &tree.order {
            let block = &self.blocks[b];
            let last = block.body.len() + 1;
            delta.clear();
            delta.resize(last + 1, 0isize);
            let mut note = |v, end: usize| {
                if let V::Inst(i) = v
                    && !live.holds(b, i)
                {
                    if ends[i as usize] == 0 {
                        touched.push(i);
                    }
                    ends[i as usize] = end.max(ends[i as usize]);
                }
            };
            if let Some(Term::CondBr(v, _, _)) = block.term {
                note(v, last);
            }
            for (at, &i) in block.body.iter().enumerate() {
                for_each_operand(&self.insts[i as usize].op, |v| note(v, at + 1));
            }
            let weight_at = |i: u32| weights[self.insts[i as usize].ty.0 as usize];
            let mut sum = live.weight(b);
            for (at, &i) in block.body.iter().enumerate() {
                let end = std::mem::take(&mut ends[i as usize]);
                if live.holds(b, i) {
                    sum -= weight_at(i);
                    delta[at + 1] += weight_at(i);
                } else if at + 1 < end {
                    delta[at + 1] += weight_at(i);
                    delta[end] -= weight_at(i);
                }
            }
            for i in touched.drain(..) {
                let end = std::mem::take(&mut ends[i as usize]);
                sum += weight_at(i) * isize::from(end != 0);
                delta[end] -= weight_at(i) * isize::from(end != 0);
            }
            for d in &delta[..last] {
                sum += d;
                peak = peak.max(sum as usize);
            }
        }
        peak
    }

    /// The longest prefix of the `offered` rewrites (found by halving, at most
    /// [`MOST_TRIALS`] trials) after which the register peak `fits`, applied.
    fn apply_fitting(&mut self, offered: usize, fits: impl Fn(usize) -> bool, apply: impl Fn(&mut Self, &[usize])) -> Vec<usize> {
        let mark = self.mark();
        let mut taken = Vec::new();
        // (a work list of ranges, halved as they are refused)
        #[allow(clippy::single_range_in_vec_init)]
        let mut waiting = vec![0..offered];
        let mut refused = Vec::new();
        for _ in 0..MOST_TRIALS {
            let Some(next) = waiting.pop().filter(|next| !next.is_empty()) else {
                break;
            };
            let mut tried = taken.clone();
            tried.extend(next.clone());
            let after = (tried != refused).then(|| {
                apply(self, &tried);
                self.register_peak()
            });
            if after.is_some_and(&fits) {
                taken = tried;
                if waiting.is_empty() {
                    return taken;
                }
            } else if next.len() > 1 {
                refused = tried;
                let half = next.start + next.len() / 2;
                waiting.push(half..next.end);
                waiting.push(next.start..half);
            } else {
                waiting.clear();
            }
            if after.is_some() {
                self.return_to(&mark);
            }
        }
        if !taken.is_empty() {
            apply(self, &taken);
        }
        taken
    }

    /// The blocks every pass from `from` to `until` runs once, in order.
    fn always_run_blocks(&self, from: usize, until: usize) -> Option<Vec<usize>> {
        let pd = self.post_dominators(&self.reached());
        let mut blocks = Vec::new();
        let mut b = from;
        loop {
            b = *pd.get(b)?;
            if b == until || b == self.blocks.len() {
                return Some(blocks);
            }
            if b > self.blocks.len() || blocks.len() >= self.blocks.len() {
                return None;
            }
            if !self.cycles_back(b, until) {
                blocks.push(b);
            }
        }
    }

    fn cycles_back(&self, from: usize, avoid: usize) -> bool {
        let mut seen = vec![false; self.blocks.len()];
        let mut work: Vec<usize> = successors(self.blocks[from].term).to_vec();
        while let Some(b) = work.pop() {
            if b == from {
                return true;
            }
            if b == avoid || std::mem::replace(&mut seen[b], true) {
                continue;
            }
            work.extend(successors(self.blocks[b].term).iter().copied());
        }
        false
    }

    fn operands_within(&self, i: u32, defined: &HashSet<u32>) -> bool {
        let mut within = true;
        for_each_operand(&self.insts[i as usize].op, |v| {
            if let V::Inst(d) = v {
                within &= defined.contains(&d);
            }
        });
        within
    }

    fn call_named(&self, i: u32, prefixes: &[&str]) -> bool {
        let Op::Call(f, _) = &self.insts[i as usize].op else { return false };
        let name = self.funcs[*f as usize].name.as_str();
        let short = name.strip_prefix("dx.op.").unwrap_or(name);
        prefixes.iter().any(|p| short.starts_with(p))
    }

    /// A join, or a call whose result is the lane's own.
    fn lane_dependent(&self, i: u32) -> bool {
        matches!(self.insts[i as usize].op, Op::Phi(_))
            || self.call_named(i, &["wave", "quad", "threadId", "flattenedThreadId"]) && !self.call_named(i, &["waveReadLaneFirst"])
    }

    /// The reads of `chain`'s blocks (every pass runs them) whose operands are made before
    /// the loop from no lane (`steady`) or by pure arithmetic of such in the chain: each with
    /// that arithmetic, in program order.
    fn steady_reads(&self, chain: &[usize], mut steady: HashSet<u32>) -> Vec<Hoist> {
        let effects = self.effects();
        let mut arithmetic: HashMap<u32, (usize, usize)> = HashMap::new();
        let mut hoists = Vec::new();
        let mut rank = 0;
        for &b in chain {
            for &i in &self.blocks[b].body {
                rank += 1;
                let mut invariant = true;
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(d) = v {
                        invariant &= steady.contains(&d) || arithmetic.contains_key(&d);
                    }
                });
                if !invariant {
                    continue;
                }
                if self.call_named(i, &STEADY_READS) {
                    let mut needed = Vec::new();
                    self.gather_arithmetic(i, &arithmetic, &mut needed);
                    needed.sort_unstable();
                    let mut hoist: Hoist = needed.into_iter().map(|(_, b, d)| (b, d)).collect();
                    hoist.push((b, i));
                    for &(_, d) in &hoist {
                        arithmetic.remove(&d);
                        steady.insert(d);
                    }
                    hoists.push(hoist);
                } else if self.class(&effects, i) == Effect::Pure && !self.lane_dependent(i) {
                    arithmetic.insert(i, (rank, b));
                }
            }
        }
        hoists
    }

    fn gather_arithmetic(&self, i: u32, arithmetic: &HashMap<u32, (usize, usize)>, into: &mut Vec<(usize, usize, u32)>) {
        let mut needed = Vec::new();
        for_each_operand(&self.insts[i as usize].op, |v| {
            if let V::Inst(d) = v
                && let Some(&(rank, b)) = arithmetic.get(&d)
            {
                needed.push((rank, b, d));
            }
        });
        for (rank, b, d) in needed {
            if into.iter().any(|&(_, _, x)| x == d) {
                continue;
            }
            into.push((rank, b, d));
            self.gather_arithmetic(d, arithmetic, into);
        }
    }

    fn hoist_to(&mut self, block: usize, hoist: &Hoist) {
        for &(b, i) in hoist {
            self.blocks[b].body.retain(|&x| x != i);
            self.blocks[block].body.push(i);
        }
    }

    /// `v2`: the shared reads of the loop `v1` made move to the entry block while the register
    /// peak keeps its occupancy. How many moved.
    pub(in crate::emit) fn hoist_folded_reads(&mut self, l: &Loop) -> usize {
        let Some(chain) = self.always_run_blocks(l.header, l.latch) else { return 0 };
        let mut steady = HashSet::new();
        for &i in &self.blocks[0].body {
            if !self.lane_dependent(i) && self.operands_within(i, &steady) {
                steady.insert(i);
            }
        }
        let hoists = self.steady_reads(&chain, steady);
        if hoists.is_empty() {
            return 0;
        }
        let before = self.register_peak();
        let fits = |after| keeps_occupancy(before, after);
        self.apply_fitting(hoists.len(), fits, |m, take| take.iter().for_each(|&n| m.hoist_to(0, &hoists[n]))).len()
    }

    /// `dyn`: the shared reads of the loop move to the block before it, in program order,
    /// while what they keep live across the loop stays within [`MAX_UNIFORM_SCALARS`]. How
    /// many moved.
    pub(in crate::emit) fn hoist_folded_reads_dyn(&mut self, l: &Loop) -> usize {
        if l.latch >= self.blocks.len() || l.latch == l.preheader {
            return 0;
        }
        let Some(chain) = self.always_run_blocks(l.header, l.latch) else { return 0 };
        let scalars = |m: &Self, id: u32| match &m.types[m.insts[id as usize].ty.0 as usize] {
            TypeDef::Struct(_, fields) => fields.len().clamp(1, 4),
            TypeDef::Int(64) | TypeDef::Double => 2,
            _ => 1,
        };
        let tree = self.dominator_tree();
        // Per instruction: its reads past the blocks before the loop.
        let mut loop_uses = vec![0u32; self.insts.len()];
        for (b, blk) in self.blocks.iter().enumerate() {
            if tree.dominates(b, l.preheader) {
                continue;
            }
            for &id in blk.phis.iter().chain(&blk.body) {
                for_each_operand(&self.insts[id as usize].op, |v| {
                    if let V::Inst(u) = v {
                        loop_uses[u as usize] += 1;
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(u), _, _)) = blk.term {
                loop_uses[u as usize] += 1;
            }
        }
        // What is made before the loop from no lane (the fold checked its joins).
        let mut steady = HashSet::new();
        for &b in tree.order.iter().filter(|&&b| tree.dominates(b, l.preheader)) {
            steady.extend(self.blocks[b].phis.iter().copied());
            for &i in &self.blocks[b].body {
                if !self.lane_dependent(i) && self.operands_within(i, &steady) {
                    steady.insert(i);
                }
            }
        }
        let mut used = 0usize;
        let mut moved = 0usize;
        for hoist in self.steady_reads(&chain, steady) {
            // The read, and what of its arithmetic the loop still reads besides.
            let mut inside: HashMap<u32, u32> = HashMap::new();
            for &(_, d) in &hoist {
                for_each_operand(&self.insts[d as usize].op, |v| {
                    if let V::Inst(u) = v {
                        *inside.entry(u).or_insert(0) += 1;
                    }
                });
            }
            let read = hoist.last().map(|h| h.1);
            let cost: usize = hoist
                .iter()
                .filter(|&&(_, d)| Some(d) == read || loop_uses[d as usize] > inside.get(&d).copied().unwrap_or(0))
                .map(|&(_, d)| scalars(self, d))
                .sum();
            if used + cost > MAX_UNIFORM_SCALARS {
                break;
            }
            self.hoist_to(l.preheader, &hoist);
            used += cost;
            moved += 1;
        }
        moved
    }
}

#[test]
fn occupancy_is_free_to_64_registers_then_in_steps_of_8() {
    let regs = |n: usize| n * HALF_REG;
    assert!(keeps_occupancy(regs(10), regs(64)));
    assert!(!keeps_occupancy(regs(10), regs(65)));
    assert!(keeps_occupancy(regs(65), regs(72)));
    assert!(!keeps_occupancy(regs(72), regs(73)));
    assert!(keeps_occupancy(regs(168), regs(168)));
    assert!(!keeps_occupancy(regs(168), regs(169)));
}

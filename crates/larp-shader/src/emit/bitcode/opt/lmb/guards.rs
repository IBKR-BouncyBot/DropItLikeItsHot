//! [`super::GUARD_SELECTS`] (`LARP_LMB_GUARD_SELECTS`): selects under a guard that nothing
//! reads on the other side. The lowering merges every register written under a lane mask
//! with `select(mask, new, old)`; where the merged value is read only where the mask (or
//! what it is made of) is known, the select is the arm that is read.
//!
//! Three passes of larp-more-better v0.4.1, ported by hand (two of them it has from vodka):
//! - [`Module::narrow_guarded_selects`] (its `narrow_guarded_selects`, `emit/bitcode/opt.rs`):
//!   inside one block, a select arm that is a select on the same condition is that select's
//!   arm, and a value every reader takes under one condition reads through such selects.
//! - [`Module::simplify_guarded_uses`] (its `emit/bitcode/opt/guarded_facts.rs`): across
//!   blocks, with what is known true and false wherever a value is read.
//! - [`Module::remove_guarded_selects`] (its `emit/bitcode/opt/vodka_passes.rs`): a select
//!   every reader takes under its own condition is the arm for that side.
//!
//! All three are exact: every value an instruction with an effect or a branch reads has the
//! bits it had. What changes is what an instruction holds where nothing reads it. So a fact
//! passes only through instructions that work on a thread's own values and cannot trap
//! ([`Module::lane_local`]): not through a derivative, a sample, a wave or quad operation
//! (they read the neighbours' values, where the fact need not hold), a read, or an integer
//! division.

use super::super::super::{Bin, Inst, Module, Op, Term, TypeDef, V, for_each_operand};
use super::super::{Effect, map_operands, resolve};
use super::dominates;

impl Module {
    /// Whether instruction `i` makes its value from its operands alone, thread by thread,
    /// and may run on any operands: facts about where it is read hold for what it reads.
    fn lane_local(&self, effects: &[Effect], i: u32) -> bool {
        let inst = &self.insts[i as usize];
        match &inst.op {
            Op::Bin(Bin::UDiv | Bin::SDiv | Bin::URem, ..) => !matches!(self.types[inst.ty.0 as usize], TypeDef::Int(_)),
            Op::Bin(..) | Op::Cast(..) | Op::Cmp(..) | Op::Extract(..) | Op::Select(..) => true,
            Op::Call(f, args) => {
                if effects[*f as usize] != Effect::Pure {
                    return false;
                }
                let name = self.funcs[*f as usize].name.as_str();
                let Some(name) = name.strip_prefix("dx.op.") else { return false };
                match name.split('.').next().unwrap_or(name) {
                    // (83 to 86: the derivatives, which read the neighbouring pixels)
                    "unary" => args.first().and_then(|&op| self.int_k(op)).is_some_and(|(_, code)| !matches!(code, 83..=86)),
                    "unaryBits" | "binary" | "binaryWithTwoOuts" | "tertiary" | "quaternary" | "isSpecialFloat" | "legacyF16ToF32"
                    | "legacyF32ToF16" | "bitcastI16toF16" | "bitcastF16toI16" | "makeDouble" | "splitDouble" | "dot2" | "dot3" | "dot4" => true,
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// Inside each block, from its end: a select arm that is a select on the same condition
    /// is that select's arm for the side; and a value all of whose readers are in its block
    /// and take it as the arm of one side of one condition (or are such values themselves)
    /// reads through selects on that condition. Returns whether anything changed.
    pub(in crate::emit::bitcode) fn narrow_guarded_selects(&mut self) -> bool {
        let effects = self.effects();
        let reached = self.reached();
        let mut uses = vec![0u32; self.insts.len()];
        for (b, blk) in self.blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for &id in blk.phis.iter().chain(&blk.body) {
                for_each_operand(&self.insts[id as usize].op, |v| {
                    if let V::Inst(u) = v {
                        uses[u as usize] += 1;
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(u), _, _)) = self.blocks[b].term {
                uses[u as usize] += 1;
            }
        }
        // An instruction nothing reads does not read: what it took counts no more. (One
        // with an effect, or of a kind not known to be without, still reads.)
        let mut dead = Vec::new();
        let mut dropped = vec![false; self.insts.len()];
        let drop_dead = |dead: &mut Vec<u32>, dropped: &mut [bool], uses: &mut [u32], m: &Module| {
            while let Some(d) = dead.pop() {
                if uses[d as usize] != 0 || dropped[d as usize] {
                    continue;
                }
                dropped[d as usize] = true;
                if m.class(&effects, d) != Effect::Pure {
                    continue;
                }
                for_each_operand(&m.insts[d as usize].op, |v| {
                    if let V::Inst(op) = v
                        && uses[op as usize] > 0
                    {
                        uses[op as usize] -= 1;
                        if uses[op as usize] == 0 && !dropped[op as usize] {
                            dead.push(op);
                        }
                    }
                });
            }
        };
        for (_, blk) in self.blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            dead.extend(blk.phis.iter().chain(&blk.body).filter(|&&id| uses[id as usize] == 0));
        }
        drop_dead(&mut dead, &mut dropped, &mut uses, self);

        /// How the readers seen so far take a value.
        #[derive(Clone, Copy)]
        enum Taken {
            Unseen,
            /// `hits` readers, all in `block`, all only where `cond` is `want`.
            Same { block: usize, cond: V, want: bool, hits: u32 },
            Otherwise,
        }
        let mut state = vec![Taken::Unseen; self.insts.len()];
        let note = |state: &mut [Taken], block: usize, v: V, cond: V, want: bool| {
            let V::Inst(u) = v else { return };
            match &mut state[u as usize] {
                s @ Taken::Unseen => *s = Taken::Same { block, cond, want, hits: 1 },
                Taken::Same { block: sb, cond: sc, want: sw, hits } if *sb == block && *sc == cond && *sw == want => *hits += 1,
                s => *s = Taken::Otherwise,
            }
        };
        // `v` where `cond` is `want`: through the selects on `cond`.
        let through = |insts: &[Inst], mut v: V, cond: V, want: bool| -> V {
            while let V::Inst(s) = v
                && let Op::Select(c, t, f) = insts[s as usize].op
                && c == cond
            {
                let next = if want { t } else { f };
                if next == v {
                    break;
                }
                v = next;
            }
            v
        };
        // The reader `id` reads `new` in place of `old`.
        let moved = |uses: &mut [u32], dead: &mut Vec<u32>, dropped: &[bool], old: V, new: V| {
            if let V::Inst(n) = new {
                uses[n as usize] += 1;
            }
            if let V::Inst(o) = old
                && uses[o as usize] > 0
            {
                uses[o as usize] -= 1;
                if uses[o as usize] == 0 && !dropped[o as usize] {
                    dead.push(o);
                }
            }
        };

        let mut changed = false;
        for b in (0..self.blocks.len()).rev().filter(|&b| reached[b]) {
            for at in (0..self.blocks[b].body.len()).rev() {
                let id = self.blocks[b].body[at];
                if uses[id as usize] == 0 {
                    continue;
                }
                let outer = match state[id as usize] {
                    Taken::Same { block, cond, want, hits } if block == b && hits == uses[id as usize] => Some((cond, want)),
                    _ => None,
                };
                if let Op::Select(cond, t, f) = self.insts[id as usize].op {
                    let mut new = [cond, through(&self.insts, t, cond, true), through(&self.insts, f, cond, false)];
                    if let Some((oc, ow)) = outer
                        && oc != cond
                    {
                        new = new.map(|v| through(&self.insts, v, oc, ow));
                    }
                    if new != [cond, t, f] {
                        for (old, new) in [cond, t, f].into_iter().zip(new).filter(|(o, n)| o != n) {
                            moved(&mut uses, &mut dead, &dropped, old, new);
                        }
                        drop_dead(&mut dead, &mut dropped, &mut uses, self);
                        self.insts[id as usize].op = Op::Select(new[0], new[1], new[2]);
                        changed = true;
                    }
                    if new[1] != new[2] {
                        note(&mut state, b, new[1], new[0], true);
                        note(&mut state, b, new[2], new[0], false);
                    }
                    if let V::Inst(c) = new[0] {
                        state[c as usize] = Taken::Otherwise;
                    }
                } else if let Some((cond, want)) = outer
                    && self.lane_local(&effects, id)
                {
                    let mut op = self.insts[id as usize].op.clone();
                    let mut swaps = Vec::new();
                    map_operands(&mut op, |v| {
                        let new = through(&self.insts, v, cond, want);
                        if new != v {
                            swaps.push((v, new));
                        }
                        new
                    });
                    if !swaps.is_empty() {
                        for (old, new) in swaps {
                            moved(&mut uses, &mut dead, &dropped, old, new);
                        }
                        drop_dead(&mut dead, &mut dropped, &mut uses, self);
                        self.insts[id as usize].op = op;
                        changed = true;
                    }
                    for_each_operand(&self.insts[id as usize].op, |v| note(&mut state, b, v, cond, want));
                }
            }
        }
        changed
    }

    /// A select every reader takes only where its own condition is one way is the arm of
    /// that side: the readers are arms of selects on the same condition, or values such
    /// arms are made of ([`Self::lane_local`]). Returns whether a select went.
    pub(in crate::emit::bitcode) fn remove_guarded_selects(&mut self) -> bool {
        /// Where a value is read.
        #[derive(Clone, Copy, PartialEq)]
        enum Demand {
            Unused,
            /// Only where this value is this.
            When(V, bool),
            Always,
        }
        fn record(demands: &mut [Demand], demand: Demand, operand: V) {
            if let V::Inst(i) = operand {
                let previous = &mut demands[i as usize];
                if *previous == Demand::Unused {
                    *previous = demand;
                } else if *previous != demand && demand != Demand::Unused {
                    *previous = Demand::Always;
                }
            }
        }
        if self.blocks.is_empty() {
            return false;
        }
        let tree = self.dominator_tree();
        let effects = self.effects();
        let mut demands = vec![Demand::Unused; self.insts.len()];
        let mut repl = vec![None; self.insts.len()];
        for &b in &tree.order {
            if let Some(Term::CondBr(c, ..)) = self.blocks[b].term {
                record(&mut demands, Demand::Always, c);
            }
            for &p in &self.blocks[b].phis {
                for_each_operand(&self.insts[p as usize].op, |v| record(&mut demands, Demand::Always, v));
            }
        }
        let mut changed = false;
        // (readers before what they read: a block's readers are in it or below it)
        for &b in tree.order.iter().rev() {
            for &i in self.blocks[b].body.iter().rev() {
                let demand = demands[i as usize];
                if demand == Demand::Unused && !self.has_effect(&effects, i) {
                    continue;
                }
                if let Op::Select(c, t, f) = self.insts[i as usize].op {
                    if let Demand::When(guard, holds) = demand
                        && guard == c
                    {
                        let chosen = if holds { t } else { f };
                        record(&mut demands, demand, chosen);
                        repl[i as usize] = Some(chosen);
                        changed = true;
                    } else {
                        record(&mut demands, Demand::Always, c);
                        record(&mut demands, Demand::When(c, true), t);
                        record(&mut demands, Demand::When(c, false), f);
                    }
                } else {
                    let operands = if self.lane_local(&effects, i) { demand } else { Demand::Always };
                    for_each_operand(&self.insts[i as usize].op, |v| record(&mut demands, operands, v));
                }
            }
        }
        if changed {
            for blk in &mut self.blocks {
                blk.body.retain(|&i| repl[i as usize].is_none());
                if let Some(Term::CondBr(c, t, f)) = blk.term {
                    blk.term = Some(Term::CondBr(resolve(&repl, c), t, f));
                }
            }
            let (blocks, insts) = (&self.blocks, &mut self.insts);
            for blk in blocks {
                for &i in blk.phis.iter().chain(&blk.body) {
                    map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
                }
            }
        }
        changed
    }
}

// ---- facts where a value is read ----

const MAX_SET: usize = 8;

/// A small sorted set of `i1` instructions; an insert into a full set is dropped (fewer
/// facts: still exact).
#[derive(Clone, Copy, PartialEq)]
struct Set {
    items: [u32; MAX_SET],
    len: u8,
}

impl Set {
    const EMPTY: Self = Self { items: [0; MAX_SET], len: 0 };

    fn as_slice(&self) -> &[u32] {
        &self.items[..self.len as usize]
    }

    fn contains(&self, id: u32) -> bool {
        self.as_slice().binary_search(&id).is_ok()
    }

    fn insert(&mut self, id: u32) {
        if let Err(pos) = self.as_slice().binary_search(&id)
            && (self.len as usize) < MAX_SET
        {
            let len = self.len as usize;
            self.items.copy_within(pos..len, pos + 1);
            self.items[pos] = id;
            self.len += 1;
        }
    }

    /// `c` itself (first: a set that fills keeps it), and the leaves of its tree of `bin`
    /// (`and` or `or`), at most 8 deep.
    fn atoms(insts: &[Inst], c: V, bin: Bin) -> Self {
        let mut out = Self::EMPTY;
        let mut stack = vec![(c, 8u8)];
        if let V::Inst(id) = c {
            out.insert(id);
        }
        while let Some((cur, depth)) = stack.pop() {
            let V::Inst(id) = cur else { continue };
            match insts[id as usize].op {
                Op::Bin(b, x, y) if b == bin && depth > 0 => stack.extend([(y, depth - 1), (x, depth - 1)]),
                _ => out.insert(id),
            }
        }
        out
    }

    fn filter(self, keep: impl Fn(u32) -> bool) -> Self {
        let mut out = Self::EMPTY;
        for &id in self.as_slice().iter().filter(|&&id| keep(id)) {
            out.items[out.len as usize] = id;
            out.len += 1;
        }
        out
    }

    fn union(mut self, other: Self) -> Self {
        for &id in other.as_slice() {
            self.insert(id);
        }
        self
    }
}

/// What is known wherever a value is read: these `i1` values are true, those false.
#[derive(Clone, Copy, PartialEq)]
struct Facts {
    t: Set,
    f: Set,
}

impl Facts {
    const NONE: Self = Self { t: Set::EMPTY, f: Set::EMPTY };

    fn known(&self) -> bool {
        self.t.len > 0 || self.f.len > 0
    }

    /// What both hold (`a` none: the value was not read before).
    fn join(a: Option<Self>, b: Self) -> Self {
        a.map_or(b, |a| Self { t: a.t.filter(|id| b.t.contains(id)), f: a.f.filter(|id| b.f.contains(id)) })
    }

    /// Where `c` is true besides.
    fn and_true(self, insts: &[Inst], c: V) -> Self {
        Self { t: self.t.union(Set::atoms(insts, c, Bin::And)), f: self.f }
    }

    /// Where `c` is false besides.
    fn and_false(self, insts: &[Inst], c: V) -> Self {
        Self { t: self.t, f: self.f.union(Set::atoms(insts, c, Bin::Or)) }
    }
}

fn implied_true(insts: &[Inst], v: V, known: &Set, depth: u8) -> bool {
    let V::Inst(id) = v else { return false };
    if known.contains(id) {
        return true;
    }
    if depth == 0 {
        return false;
    }
    match insts[id as usize].op {
        Op::Bin(Bin::And, a, b) => implied_true(insts, a, known, depth - 1) && implied_true(insts, b, known, depth - 1),
        Op::Bin(Bin::Or, a, b) => implied_true(insts, a, known, depth - 1) || implied_true(insts, b, known, depth - 1),
        _ => false,
    }
}

impl Module {
    fn is_i1(&self, i: u32) -> bool {
        matches!(self.types[self.insts[i as usize].ty.0 as usize], TypeDef::Int(1))
    }

    /// `v` is false: one of its `and` leaves is known false, all of its `or` leaves are, or
    /// it is `xor(x, true)` with `x` known true.
    fn implied_false(&self, v: V, d: &Facts, depth: u8) -> bool {
        let V::Inst(id) = v else { return false };
        if d.f.contains(id) {
            return true;
        }
        if depth == 0 {
            return false;
        }
        match self.insts[id as usize].op {
            Op::Bin(Bin::And, a, b) => self.implied_false(a, d, depth - 1) || self.implied_false(b, d, depth - 1),
            Op::Bin(Bin::Or, a, b) => self.implied_false(a, d, depth - 1) && self.implied_false(b, d, depth - 1),
            Op::Bin(Bin::Xor, a, b) if self.is_i1(id) => {
                let is_true = |x: V| self.int_k(x).is_some_and(|(bits, k)| bits == 1 && k & 1 != 0);
                (is_true(b) && implied_true(&self.insts, a, &d.t, depth - 1)) || (is_true(a) && implied_true(&self.insts, b, &d.t, depth - 1))
            }
            _ => false,
        }
    }

    fn implied(&self, c: V, d: &Facts) -> Option<bool> {
        if !d.known() {
            None
        } else if implied_true(&self.insts, c, &d.t, 8) {
            Some(true)
        } else if self.implied_false(c, d, 8) {
            Some(false)
        } else {
            None
        }
    }

    /// The operands of an `and` of `i1`s, the one made first in front.
    fn i1_and(&self, i: u32) -> Option<(V, V)> {
        match self.insts[i as usize].op {
            Op::Bin(Bin::And, a, b) if self.is_i1(i) => Some(if a <= b { (a, b) } else { (b, a) }),
            _ => None,
        }
    }

    /// Per value, what is known in every place it is read (two small sets of `i1` values:
    /// those true there, those false), to a fixed point; then each reader takes, through a
    /// select whose condition is known where the reader's value is read, the arm for that
    /// side, and a known `i1` as the constant.
    ///
    /// From what is known where a value is read, `d`: `select(c, t, f)` reads `c` under `d`,
    /// `t` under `d` and `c`, `f` under `d` and not `c` (only the arm `d` picks, where it
    /// says which way `c` goes); an `i1` `and(a, b)` reads `a` under `d` and `b` under `d`
    /// and `a` (with `a` false the `and` is false whatever `b` is); a phi reads every
    /// incoming value under the facts of `d` made above its block; a [`Self::lane_local`]
    /// instruction reads its operands under `d`; any other, and an instruction with an
    /// effect or a branch, under nothing known. Returns whether anything changed.
    pub(in crate::emit::bitcode) fn simplify_guarded_uses(&mut self) -> bool {
        if self.blocks.is_empty() || self.insts.is_empty() {
            return false;
        }
        let tree = self.dominator_tree();
        let effects = self.effects();
        let mut def_block = vec![usize::MAX; self.insts.len()];
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                def_block[i as usize] = b;
            }
        }
        // The facts made in a block strictly above `b`.
        let above = |d: Facts, b: usize| {
            let keep = |id: u32| {
                let made = def_block[id as usize];
                made != usize::MAX && made != b && dominates(&tree.idom, made, b)
            };
            Facts { t: d.t.filter(keep), f: d.f.filter(keep) }
        };

        let mut demand: Vec<Option<Facts>> = vec![None; self.insts.len()];
        let mut work: Vec<u32> = Vec::new();
        // (a value is queued whenever its facts shrink, which they do at most 16 times)
        let push = |demand: &mut [Option<Facts>], work: &mut Vec<u32>, v: V, d: Facts| {
            if let V::Inst(i) = v
                && def_block[i as usize] != usize::MAX
            {
                let merged = Facts::join(demand[i as usize], d);
                if Some(merged) != demand[i as usize] {
                    demand[i as usize] = Some(merged);
                    work.push(i);
                }
            }
        };
        for &b in &tree.order {
            for &i in &self.blocks[b].body {
                if self.has_effect(&effects, i) {
                    push(&mut demand, &mut work, V::Inst(i), Facts::NONE);
                }
            }
            if let Some(Term::CondBr(c, ..)) = self.blocks[b].term {
                push(&mut demand, &mut work, c, Facts::NONE);
            }
        }
        while let Some(i) = work.pop() {
            let Some(d) = demand[i as usize] else { continue };
            if let Some((first, second)) = self.i1_and(i) {
                push(&mut demand, &mut work, first, d);
                push(&mut demand, &mut work, second, d.and_true(&self.insts, first));
                continue;
            }
            match &self.insts[i as usize].op {
                &Op::Select(c, t, f) => {
                    if let Some(want) = self.implied(c, &d) {
                        push(&mut demand, &mut work, c, Facts::NONE);
                        push(&mut demand, &mut work, if want { t } else { f }, d);
                    } else {
                        push(&mut demand, &mut work, c, d);
                        push(&mut demand, &mut work, t, d.and_true(&self.insts, c));
                        push(&mut demand, &mut work, f, d.and_false(&self.insts, c));
                    }
                }
                Op::Phi(incoming) => {
                    let d = above(d, def_block[i as usize]);
                    for &(v, _) in incoming {
                        push(&mut demand, &mut work, v, d);
                    }
                }
                op => {
                    let d = if self.lane_local(&effects, i) { d } else { Facts::NONE };
                    for_each_operand(op, |v| push(&mut demand, &mut work, v, d));
                }
            }
        }

        let (true_k, false_k) = (self.bool(true), self.bool(false));
        // What a reader under `d` takes in place of `v`.
        let subst = |m: &Module, mut v: V, d: &Facts| -> V {
            if !d.known() {
                return v;
            }
            while let V::Inst(s) = v
                && let Op::Select(c, t, f) = m.insts[s as usize].op
                && let Some(want) = m.implied(c, d)
            {
                v = if want { t } else { f };
            }
            match m.implied(v, d) {
                Some(true) => true_k,
                Some(false) => false_k,
                None => v,
            }
        };
        let mut changed = false;
        for &b in &tree.order {
            for n in 0..self.blocks[b].phis.len() {
                let p = self.blocks[b].phis[n];
                let Some(d) = demand[p as usize].map(|d| above(d, b)).filter(Facts::known) else { continue };
                let Op::Phi(incoming) = &self.insts[p as usize].op else { continue };
                let new: Vec<(V, usize)> = incoming.iter().map(|&(v, from)| (subst(self, v, &d), from)).collect();
                if new != *incoming {
                    self.insts[p as usize].op = Op::Phi(new);
                    changed = true;
                }
            }
        }
        // Readers before what they read, so each reads a select's operands as they were.
        for &b in tree.order.iter().rev() {
            for n in (0..self.blocks[b].body.len()).rev() {
                let i = self.blocks[b].body[n];
                let Some(d) = demand[i as usize] else { continue };
                let mut op = self.insts[i as usize].op.clone();
                if let Some((first, _)) = self.i1_and(i) {
                    let with_first = d.and_true(&self.insts, first);
                    map_operands(&mut op, |v| subst(self, v, if v == first { &d } else { &with_first }));
                } else if let Op::Select(c, t, f) = op {
                    if self.implied(c, &d).is_some() {
                        // (every reader takes its arm itself)
                        continue;
                    }
                    op = Op::Select(subst(self, c, &d), subst(self, t, &d.and_true(&self.insts, c)), subst(self, f, &d.and_false(&self.insts, c)));
                } else if d.known() && self.lane_local(&effects, i) {
                    map_operands(&mut op, |v| subst(self, v, &d));
                } else {
                    continue;
                }
                if !same_op(&op, &self.insts[i as usize].op) {
                    self.insts[i as usize].op = op;
                    changed = true;
                }
            }
        }
        changed
    }
}

/// Whether two forms of one instruction read the same values.
fn same_op(a: &Op, b: &Op) -> bool {
    let (mut x, mut y) = (Vec::new(), Vec::new());
    for_each_operand(a, |v| x.push(v));
    for_each_operand(b, |v| y.push(v));
    x == y
}

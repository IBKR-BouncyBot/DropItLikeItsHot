//! `LARP_MERGE_TABLE_LOADS` (off by default; [`Module::merge_table_loads`]): reads of one
//! read-only raw buffer view at places a few bytes apart, one of them before the other on
//! every path and no write between them, are one read.
//!
//! The passes before it already join reads of consecutive dwords within one block
//! ([`super::WIDE`], the D2 descriptor pass). This one also takes reads in different blocks:
//! a read in a block that every way to a later read's block passes through (its dominator)
//! gives the later read's dwords, the first read widened to them where they lie past it
//! (at most 4 dwords from its start, a gap of unused dwords read with them), and a later read
//! of dwords the first one already has is that read's. Exact:
//!
//! - the same view (one handle value), the same terms of the byte address and constants
//!   apart, by the proof [`super::WIDE`] takes (`raw_load_terms_offset`: sums that cannot wrap,
//!   the host's 2 GiB clamp taken off and kept on the read);
//! - D3D12 bounds each 32-bit component of a raw read on its own, so a widened read gives
//!   each dword the value the read of that dword alone gave, past the view's end 0 as it was,
//!   and a raw read never faults;
//! - no store, atomic, barrier or other call with an effect on any way from the first read
//!   to the later one (the later one's block in a loop that does not pass the first one: none
//!   in that block at all). Another thread's store without a barrier may fall between any two
//!   reads or before both: the title's code cannot tell which (as [`super::LOADS`]);
//! - only reads whose values are taken by component (no status word, no join).
//!
//! It moves no read: the first read stays where it was, and the later one goes.

use super::super::{FxHashMap, Module, Op, Term, V, for_each_operand};
use super::Effect;

/// What [`Module::merge_table_loads`] did: reads that went, in the same block as the read
/// that gives their dwords, in a block below it, and of those, how many needed it widened.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TableLoads {
    pub same_block: u32,
    pub across_blocks: u32,
    pub widened: u32,
}

impl TableLoads {
    pub(crate) fn any(&self) -> bool {
        self.same_block + self.across_blocks != 0
    }
}

/// A read that can give later reads their dwords.
#[derive(Clone, Copy)]
struct Giver {
    inst: u32,
    block: usize,
    pos: usize,
    off: u32,
    /// Dwords it reads (1 to 4).
    width: u32,
}

impl Module {
    /// [`TableLoads`]: see the module's text. `dry`: counts what it would do, changes nothing.
    pub(in crate::emit::bitcode) fn merge_table_loads(&mut self, dry: bool) -> TableLoads {
        let mut done = TableLoads::default();
        if self.blocks.is_empty() {
            return done;
        }
        let reached = self.reached();
        let tree = self.dominator_tree();
        let effects = self.effects();
        let n_blocks = self.blocks.len();

        // Reads whose values are taken by component 0-3 alone.
        let mut by_component = vec![true; self.insts.len()];
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &i in blk.phis.iter().chain(&blk.body) {
                if let Op::Extract(V::Inst(_), 0..=3) = self.insts[i as usize].op {
                    continue;
                }
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(src) = v {
                        by_component[src as usize] = false;
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(c), _, _)) = blk.term {
                by_component[c as usize] = false;
            }
        }

        // Per block: the places of its instructions with an effect.
        let writes: Vec<Vec<usize>> = (0..n_blocks)
            .map(|b| {
                if !reached[b] {
                    return Vec::new();
                }
                self.blocks[b]
                    .body
                    .iter()
                    .enumerate()
                    .filter(|&(_, &i)| self.class(&effects, i) == Effect::Writes)
                    .map(|(p, _)| p)
                    .collect()
            })
            .collect();

        // Per (first block, later block): no write on the ways between them other than in
        // the first block's tail and the later block's head (the later block wholly, where
        // it is in a loop that does not pass the first one).
        // (At most `WALKS` pairs a program are looked at; past them a pair counts as not clear.)
        const WALKS: usize = 512;
        let mut clear_between: FxHashMap<(usize, usize), bool> = FxHashMap::default();
        let mut region_clear = |b1: usize, b2: usize| -> bool {
            if clear_between.len() >= WALKS && !clear_between.contains_key(&(b1, b2)) {
                return false;
            }
            *clear_between.entry((b1, b2)).or_insert_with(|| {
                // Forward from b1's successors, not into b1.
                let mut fwd = vec![false; n_blocks];
                let mut stack: Vec<usize> = super::super::successors(self.blocks[b1].term).to_vec();
                while let Some(x) = stack.pop() {
                    if x == b1 || fwd[x] {
                        continue;
                    }
                    fwd[x] = true;
                    stack.extend_from_slice(&super::super::successors(self.blocks[x].term));
                }
                // Backward from b2's predecessors, not into b1.
                let mut back = vec![false; n_blocks];
                let mut stack: Vec<usize> = tree.preds[b2].clone();
                while let Some(x) = stack.pop() {
                    if x == b1 || back[x] {
                        continue;
                    }
                    back[x] = true;
                    stack.extend_from_slice(&tree.preds[x]);
                }
                (0..n_blocks).all(|x| {
                    if !(fwd[x] && back[x]) {
                        return true;
                    }
                    // (b2 among them: a way from b2 back to b2 that does not pass b1)
                    writes[x].is_empty()
                })
            })
        };

        let mut givers: FxHashMap<(V, u32, Vec<V>, bool), Vec<Giver>> = FxHashMap::default();
        // A later read's instruction -> (the giver, the giver's component of its dword 0).
        let mut taken: FxHashMap<u32, (u32, u32)> = FxHashMap::default();
        // The givers' new widths.
        let mut widths: FxHashMap<u32, u32> = FxHashMap::default();
        for &b in &tree.order {
            for pos in 0..self.blocks[b].body.len() {
                let id = self.blocks[b].body[pos];
                let Some((f, args, _)) = self.raw_srv_load(id) else {
                    continue;
                };
                if !by_component[id as usize] {
                    continue;
                }
                let [_, handle, at, element, mask, align] = args[..] else {
                    continue;
                };
                if !self.undef_value(element) || !self.int_k(align).is_some_and(|(bits, k)| bits == 32 && k >= 4) {
                    continue;
                }
                let width = match self.int_k(mask) {
                    Some((8, 1)) => 1,
                    Some((8, 3)) => 2,
                    Some((8, 7)) => 3,
                    Some((8, 15)) => 4,
                    _ => continue,
                };
                let Some((terms, off, clamped)) = self.raw_load_terms_offset(at) else {
                    continue;
                };
                if !terms.is_empty() && off >= 0x1000_0000 {
                    continue;
                }
                let key = (handle, f, terms, clamped);
                let list = givers.entry(key).or_default();
                // The giver that needs the least widening; of those, the latest.
                let mut best: Option<(usize, u32)> = None;
                for (k, g) in list.iter().enumerate() {
                    let before = if g.block == b { g.pos < pos } else { tree.dominates(g.block, b) };
                    if !before || off < g.off || (off - g.off) % 4 != 0 {
                        continue;
                    }
                    let end = (off - g.off) / 4 + width;
                    if end > 4 {
                        continue;
                    }
                    let clear = if g.block == b {
                        !writes[b].iter().any(|&w| w > g.pos && w < pos)
                    } else {
                        !writes[g.block].iter().any(|&w| w > g.pos)
                            && !writes[b].iter().any(|&w| w < pos)
                            && region_clear(g.block, b)
                    };
                    if !clear {
                        continue;
                    }
                    let grows = end.saturating_sub(g.width);
                    if best.is_none_or(|(_, best_grows)| grows <= best_grows) {
                        best = Some((k, grows));
                    }
                }
                match best {
                    Some((k, grows)) => {
                        let g = &mut list[k];
                        let lane = (off - g.off) / 4;
                        g.width = g.width.max(lane + width);
                        taken.insert(id, (g.inst, lane));
                        if grows != 0 {
                            widths.insert(g.inst, g.width);
                            done.widened += 1;
                        }
                        if g.block == b {
                            done.same_block += 1;
                        } else {
                            done.across_blocks += 1;
                        }
                    }
                    None => list.push(Giver { inst: id, block: b, pos, off, width }),
                }
            }
        }
        if dry || taken.is_empty() {
            return done;
        }
        for (&inst, &width) in &widths {
            let mask = self.i8(((1u32 << width) - 1) as u8);
            if let Op::Call(_, args) = &mut self.insts[inst as usize].op {
                args[4] = mask;
            }
        }
        for inst in &mut self.insts {
            if let Op::Extract(V::Inst(src), k) = inst.op
                && let Some(&(giver, lane)) = taken.get(&src)
            {
                inst.op = Op::Extract(V::Inst(giver), lane + k);
            }
        }
        for blk in &mut self.blocks {
            blk.body.retain(|i| !taken.contains_key(i));
        }
        done
    }
}

#[cfg(test)]
#[path = "table_loads_tests.rs"]
mod tests;

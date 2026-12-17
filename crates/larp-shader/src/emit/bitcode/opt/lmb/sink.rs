//! [`super::SINK`]: from larp-more-better v0.4.1's `sink_to_lca`, `sink_to_lca_pass` and
//! `is_lca_sinkable_op` (`crates/larp-shader/src/emit/bitcode/opt.rs`, commit 97d0b6f; its
//! `LARP_SHADER_SINK_LCA`, without the tune table's modes).
//!
//! An instruction without an effect whose readers all stand in or below one block that its
//! own block dominates moves to the start of that block (the lowest block above every
//! reader; a join reads in the block its value comes from), so the paths that never read it
//! do not compute it. Never into a loop its block is not in. What moves: integer
//! arithmetic, casts, integer compares and selects, float arithmetic, compares and selects
//! of at most one computed operand (the move must not keep two values alive to free one),
//! constant buffer reads at a constant row and their components, integer min and max, bit
//! counts, float class tests, half conversions, and unary float functions but derivatives.
//! Handles, reads of memory, wave operations and everything with an effect stay.
//! Twice: what the first pass moved can free its operands.
//!
//! Not in the original: what a derivative, a sample that takes its level from the
//! neighbouring pixels, or a wave or quad operation reads stays where it is. Those read
//! the value other lanes hold, and below a branch the lanes that did not take it would no
//! longer compute it.

use super::*;

impl Module {
    fn constant_row_read(&self, id: u32) -> bool {
        matches!(&self.insts[id as usize].op, Op::Call(f, args)
            if self.funcs[*f as usize].name.starts_with("dx.op.cbufferLoadLegacy.") && args.get(2).is_some_and(|&row| self.int_k(row).is_some()))
    }

    /// Whether `id` reads its operands as other lanes hold them: a wave or quad operation,
    /// a derivative, a level query, or a sample without a given level or gradient.
    fn reads_other_lanes(&self, effects: &[Effect], id: u32) -> bool {
        let Op::Call(f, args) = &self.insts[id as usize].op else { return false };
        let name = self.funcs[*f as usize].name.as_str();
        let short = name.strip_prefix("dx.op.").unwrap_or(name);
        let code = args.first().and_then(|&a| self.int_k(a)).map(|(_, code)| code);
        effects[*f as usize] == Effect::Lanes
            || (short.starts_with("unary.") && matches!(code, Some(83..=86)))
            || short.starts_with("calculateLOD")
            || (short.starts_with("sample") && !["sampleLevel.", "sampleGrad.", "sampleCmpLevelZero.", "sampleCmpLevel."].iter().any(|p| short.starts_with(p)))
    }

    fn sinkable(&self, id: u32) -> bool {
        let inst = &self.insts[id as usize];
        if matches!(self.types[inst.ty.0 as usize], TypeDef::Void) {
            return false;
        }
        let made = |v: &V| matches!(v, V::Inst(_));
        let int = |ty| self.int_bits(ty).is_some();
        match &inst.op {
            Op::Bin(Bin::Add | Bin::Sub | Bin::Shl | Bin::LShr | Bin::AShr | Bin::And | Bin::Or | Bin::Xor, a, b) => int(inst.ty) || !made(a) || !made(b),
            Op::Bin(Bin::Mul, a, b) => !made(a) || !made(b),
            // (a float quotient)
            Op::Bin(Bin::SDiv, a, b) => !int(inst.ty) && (!made(a) || !made(b)),
            Op::Cast(..) => true,
            Op::Cmp(_, a, b) => int(self.type_of(*a)) || !made(a) || !made(b),
            Op::Select(_, t, f) => int(inst.ty) || (!made(t) && !made(f)),
            Op::Extract(V::Inst(read), _) => self.constant_row_read(*read),
            Op::Call(f, args) => {
                let name = self.funcs[*f as usize].name.as_str();
                let short = name.strip_prefix("dx.op.").unwrap_or(name);
                let code = args.first().and_then(|&a| self.int_k(a)).map(|(_, code)| code);
                if short.starts_with("cbufferLoadLegacy.") {
                    self.constant_row_read(id)
                } else if short == "binary.i32" {
                    args.len() == 3 && matches!(code, Some(37..=40))
                } else if short.starts_with("unary.") {
                    // (83 to 86: the derivatives, which read the neighbouring pixels)
                    !matches!(code, Some(83..=86))
                } else {
                    short.starts_with("unaryBits.") || short.starts_with("isSpecialFloat.") || matches!(short, "legacyF16ToF32" | "legacyF32ToF16")
                }
            }
            _ => false,
        }
    }

    /// [`super::SINK`] (the module's text). Returns whether anything moved.
    pub(in crate::emit::bitcode) fn sink_to_readers(&mut self) -> bool {
        if self.blocks.len() < 2 || self.insts.is_empty() {
            return false;
        }
        let tree = self.dominator_tree();
        if tree.order.len() < 2 {
            return false;
        }
        let n = self.blocks.len();
        // Per block: the headers of the loops it is in.
        let mut loops: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut seen = vec![false; n];
        for &b in &tree.order {
            for &header in successors(self.blocks[b].term).iter() {
                if !dominates(&tree.idom, header, b) {
                    continue;
                }
                seen.fill(false);
                seen[header] = true;
                loops[header].push(header);
                let mut stack = Vec::new();
                if b != header {
                    seen[b] = true;
                    loops[b].push(header);
                    stack.push(b);
                }
                while let Some(cur) = stack.pop() {
                    for &p in &tree.preds[cur] {
                        if !seen[p] {
                            seen[p] = true;
                            loops[p].push(header);
                            stack.push(p);
                        }
                    }
                }
            }
        }
        for l in &mut loops {
            l.sort_unstable();
            l.dedup();
        }
        let moved = self.sink_pass(&tree, &loops);
        if moved {
            self.sink_pass(&tree, &loops);
        }
        moved
    }

    fn sink_pass(&mut self, tree: &Tree, loops: &[Vec<usize>]) -> bool {
        let depth = &tree.depth;
        let above_both = |mut a: usize, mut b: usize| {
            while depth[a] > depth[b] {
                a = tree.idom[a];
            }
            while depth[b] > depth[a] {
                b = tree.idom[b];
            }
            while a != b {
                a = tree.idom[a];
                b = tree.idom[b];
            }
            a
        };
        let (n_insts, n_blocks) = (self.insts.len(), self.blocks.len());
        let effects = self.effects();
        let mut pinned = vec![false; n_insts];
        // Per instruction: its readers (`u32::MAX`: a join or a branch) and the block each reads in.
        let mut readers: Vec<Vec<(u32, usize)>> = vec![Vec::new(); n_insts];
        for &b in &tree.order {
            for &id in &self.blocks[b].phis {
                if let Op::Phi(incoming) = &self.insts[id as usize].op {
                    for &(v, from) in incoming {
                        if let V::Inst(read) = v {
                            readers[read as usize].push((u32::MAX, from));
                        }
                    }
                }
            }
            for &id in &self.blocks[b].body {
                let across = self.reads_other_lanes(&effects, id);
                for_each_operand(&self.insts[id as usize].op, |v| {
                    if let V::Inst(read) = v {
                        readers[read as usize].push((id, b));
                        pinned[read as usize] |= across;
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(c), ..)) = self.blocks[b].term {
                readers[c as usize].push((u32::MAX, b));
            }
        }
        let reached = |b: usize| b < n_blocks && tree.idom[b] != usize::MAX;
        let mut moved = vec![false; n_insts];
        let mut first: Vec<Vec<u32>> = vec![Vec::new(); n_blocks];
        let mut any = false;
        for &b in tree.order.iter().rev() {
            for &id in self.blocks[b].body.iter().rev() {
                if pinned[id as usize] || !self.sinkable(id) {
                    continue;
                }
                let sites = &readers[id as usize];
                let Some(&(_, at)) = sites.first() else { continue };
                if !sites.iter().all(|&(_, ub)| reached(ub)) {
                    continue;
                }
                let to = sites[1..].iter().fold(at, |to, &(_, ub)| above_both(to, ub));
                if to == b || !dominates(&tree.idom, b, to) || !loops[to].iter().all(|h| loops[b].binary_search(h).is_ok()) {
                    continue;
                }
                moved[id as usize] = true;
                first[to].push(id);
                any = true;
                // Its operands are now read in the block it went to.
                for_each_operand(&self.insts[id as usize].op, |v| {
                    if let V::Inst(read) = v {
                        for (reader, ub) in &mut readers[read as usize] {
                            if *reader == id {
                                *ub = to;
                            }
                        }
                    }
                });
            }
        }
        if !any {
            return false;
        }
        for &b in &tree.order {
            self.blocks[b].body.retain(|&id| !moved[id as usize]);
            if !first[b].is_empty() {
                // (gathered last reader first: reversed, each stands after what it reads)
                let mut body: Vec<u32> = first[b].iter().rev().copied().collect();
                body.append(&mut self.blocks[b].body);
                self.blocks[b].body = body;
            }
        }
        true
    }
}

//! [`super::LOOP_READS`]: loop-invariant code motion with reads, from larp-more-better
//! v0.4.1's `licm`, `can_hoist`, `operands_invariant` and `split_preheader`
//! (`crates/larp-shader/src/emit/bitcode/opt.rs`, commit 97d0b6f) at its shipped settings
//! (`LARP_LICM_CBUF=1`, no tune table, no pressure budget).
//!
//! In each loop with one block outside that enters it (inner loops first), an instruction
//! whose operands are all made before the loop moves to the block that enters it (a new
//! block on the entering edge, where that block branches):
//! - arithmetic, compares, selects, casts and calls without an effect that cannot fault
//!   (no division but by a constant that is not 0 or -1, no derivative), at most 32 a loop;
//! - a constant buffer read at a constant row;
//! - and, of the blocks every entry into the loop runs (the header and the blocks it falls
//!   straight into, up to a call with an unknown effect): handles whose index every lane
//!   holds alike, any other call without an effect but a derivative, reads of a buffer the
//!   program cannot change ([`super::super::FIXED`]'s), and, in a loop that holds no write
//!   at all, constant buffer reads and buffer and texture loads through read-only handles
//!   (not the memory window's).
//!
//! Narrower than the original where it moved code to where it had not run: handles and
//! reads move only from the blocks every entry runs (it also moved host table reads and,
//! at `LARP_LICM_CBUF=2`, handles from any block), and derivatives never move.

use super::*;

struct Loop {
    header: usize,
    in_loop: Vec<bool>,
    size: usize,
}

/// The most instructions that are neither calls nor loads moved out of one loop.
const MAX_CHEAP: usize = 32;

impl Module {
    /// The natural loops (a header and the blocks that reach a branch back to it without
    /// leaving through it), smallest first; not one whose header is the entry.
    fn lmb_loops(&self, tree: &Tree) -> Vec<Loop> {
        let mut latches: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for &b in &tree.order {
            for &s in successors(self.blocks[b].term).iter() {
                if dominates(&tree.idom, s, b) {
                    latches.entry(s).or_default().push(b);
                }
            }
        }
        let mut loops = Vec::with_capacity(latches.len());
        for (header, latches) in latches {
            if header == 0 {
                continue;
            }
            let mut in_loop = vec![false; self.blocks.len()];
            in_loop[header] = true;
            let mut work = Vec::new();
            for latch in latches {
                if !in_loop[latch] {
                    in_loop[latch] = true;
                    work.push(latch);
                }
            }
            while let Some(b) = work.pop() {
                for &p in &tree.preds[b] {
                    if !in_loop[p] {
                        in_loop[p] = true;
                        work.push(p);
                    }
                }
            }
            let size = in_loop.iter().filter(|&&x| x).count();
            loops.push(Loop { header, in_loop, size });
        }
        loops.sort_by_key(|l| (l.size, l.header));
        loops
    }

    /// Whether `h` is a handle the program cannot write through and that is not the memory
    /// window's (where the title's own stores land): an annotated SRV, CBV or sampler kind
    /// without the UAV, ROV or sampler-comparison bits, of a binding of class SRV or CBV.
    fn read_only_handle(&self, h: V) -> bool {
        let V::Inst(id) = h else { return false };
        let Op::Call(f, args) = &self.insts[id as usize].op else { return false };
        let field = |c: Option<&u32>| c.and_then(|&c| self.int_k(V::Const(c)));
        match self.funcs[*f as usize].name.as_str() {
            "dx.op.annotateHandle" => {
                let Some(&V::Const(props)) = args.get(2) else { return false };
                let Const::Aggregate(fields) = &self.consts[props as usize].1 else { return false };
                if !matches!(field(fields.first()), Some((32, k)) if k & 0x7000 == 0 && (1..=13).contains(&(k & 0xff))) {
                    return false;
                }
                match args.get(1) {
                    Some(&V::Inst(inner))
                        if matches!(&self.insts[inner as usize].op, Op::Call(g, _) if self.funcs[*g as usize].name == "dx.op.createHandleFromBinding") =>
                    {
                        self.read_only_handle(V::Inst(inner))
                    }
                    _ => true,
                }
            }
            "dx.op.createHandleFromBinding" => {
                let Some(&V::Const(bind)) = args.get(1) else { return false };
                let Const::Aggregate(fields) = &self.consts[bind as usize].1 else { return false };
                if !matches!(field(fields.get(3)), Some((_, 0 | 2))) {
                    return false;
                }
                let memory = u64::from(SLOT_MEMORY);
                !matches!(
                    (field(fields.first()), field(fields.get(1)), field(fields.get(2))),
                    (Some((_, lo)), Some((_, hi)), Some((_, space)))
                        if space == u64::from(ROOT_CBV_SPACE) && lo <= memory && memory <= hi
                )
            }
            _ => false,
        }
    }

    /// Whether instruction `i` of a loop may move before it (its operands aside):
    /// `guaranteed`, it stands in a block every entry into the loop runs; `quiet`, the loop
    /// holds no write.
    #[allow(clippy::too_many_arguments)]
    fn loop_movable(&self, effects: &[Effect], uniform: &[bool], fixed: Option<&(bool, FixedFuncs)>, i: u32, guaranteed: bool, quiet: bool) -> bool {
        let alike = |v: V| match v {
            V::Inst(u) => uniform[u as usize],
            _ => true,
        };
        match &self.insts[i as usize].op {
            Op::Bin(Bin::UDiv | Bin::URem, _, rhs) => self.int_k(*rhs).is_some_and(|(_, k)| k != 0),
            Op::Bin(Bin::SDiv, _, rhs) => self.int_k(*rhs).is_some_and(|(bits, k)| k != 0 && signed(bits, k) != -1),
            Op::Bin(..) | Op::Cast(..) | Op::Cmp(..) | Op::Select(..) | Op::Extract(..) | Op::Gep(..) => true,
            // (a constant table)
            Op::Load(_) => guaranteed && self.class(effects, i) == Effect::Pure,
            Op::Call(f, args) => {
                let name = self.funcs[*f as usize].name.as_str();
                let short = name.strip_prefix("dx.op.").unwrap_or(name);
                match self.class(effects, i) {
                    Effect::Reads => {
                        guaranteed
                            && (fixed.is_some_and(|(every, ff)| self.fixed_read(i, *every, ff))
                                || (quiet
                                    && ["rawBufferLoad", "bufferLoad", "textureLoad"].iter().any(|p| short.starts_with(p))
                                    && args.get(1).is_some_and(|&h| self.read_only_handle(h))))
                    }
                    Effect::Pure => {
                        // Derivatives read the neighbouring pixels: they stay where they are.
                        let code = args.first().and_then(|&op| self.int_k(op)).map(|(_, code)| code);
                        if short.starts_with("unary.") && matches!(code, Some(83..=86)) {
                            return false;
                        }
                        if matches!(short, "createHandleFromHeap" | "createHandleFromBinding") {
                            let index = if short == "createHandleFromHeap" { 1 } else { 2 };
                            let non_uniform = args.get(3).is_some_and(|&v| self.int_k(v) == Some((1, 1)));
                            return guaranteed && !non_uniform && args.get(index).is_some_and(|&v| alike(v));
                        }
                        if guaranteed {
                            return true;
                        }
                        let base = short.split('.').next().unwrap_or(short);
                        matches!(
                            base,
                            "unary" | "unaryBits" | "binary" | "binaryWithTwoOuts" | "tertiary" | "quaternary" | "isSpecialFloat"
                                | "legacyF16ToF32" | "legacyF32ToF16" | "makeDouble" | "splitDouble" | "dot2" | "dot3" | "dot4"
                        ) || (short.starts_with("cbufferLoadLegacy") && args.get(2).is_some_and(|&row| self.int_k(row).is_some()))
                    }
                    _ => false,
                }
            }
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) | Op::Phi(_) => false,
        }
    }

    /// A new block on the edge from `pred` (which branches two ways, one of them to
    /// `header`) to `header`; the tree's `idom`, `preds`, `children` and `order` and the
    /// loops' blocks follow.
    fn split_entry(&mut self, pred: usize, header: usize, tree: &mut Tree, loops: &mut [Loop], this: usize) -> usize {
        let ph = self.new_block();
        self.blocks[ph].term = Some(Term::Br(header));
        if let Some(Term::CondBr(c, t, f)) = self.blocks[pred].term {
            let to = |b| if b == header { ph } else { b };
            self.blocks[pred].term = Some(Term::CondBr(c, to(t), to(f)));
        }
        for n in 0..self.blocks[header].phis.len() {
            let p = self.blocks[header].phis[n];
            if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                for (_, from) in incoming {
                    if *from == pred {
                        *from = ph;
                    }
                }
            }
        }
        tree.idom.push(pred);
        tree.idom[header] = ph;
        tree.preds.push(vec![pred]);
        for p in &mut tree.preds[header] {
            if *p == pred {
                *p = ph;
            }
        }
        tree.children.push(vec![header]);
        for c in &mut tree.children[pred] {
            if *c == header {
                *c = ph;
            }
        }
        if let Some(pos) = tree.order.iter().position(|&b| b == header) {
            tree.order.insert(pos, ph);
        }
        for (k, lp) in loops.iter_mut().enumerate() {
            let outer = k != this && lp.in_loop[pred] && lp.in_loop[header];
            lp.in_loop.push(outer);
            lp.size += usize::from(outer);
        }
        ph
    }

    /// [`super::LOOP_READS`] (the module's text). `fixed`: [`super::super::FIXED`] is among
    /// the translation's passes. Returns whether anything moved.
    pub(in crate::emit::bitcode) fn hoist_loop_reads(&mut self, fixed: bool) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let mut tree = self.dominator_tree();
        let mut loops = self.lmb_loops(&tree);
        if loops.is_empty() {
            return false;
        }
        let effects = self.effects();
        let uniform = self.wave_uniform_set();
        let fixed = fixed.then(|| (!self.stores_to_buffers(), self.fixed_funcs()));
        let mut def_block = vec![usize::MAX; self.insts.len()];
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                def_block[i as usize] = b;
            }
        }
        let writes = |m: &Self, i: u32| match &m.insts[i as usize].op {
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => true,
            Op::Call(f, _) => effects[*f as usize] == Effect::Writes,
            _ => false,
        };
        let stops = |m: &Self, i: u32| matches!(&m.insts[i as usize].op, Op::Call(f, _) if effects[*f as usize] == Effect::Writes && unknown_write(&m.funcs[*f as usize].name));
        let mut any = false;
        for idx in 0..loops.len() {
            let header = loops[idx].header;
            let mut outside = tree.preds[header].iter().copied().filter(|&p| !loops[idx].in_loop[p]);
            let (Some(pred), None) = (outside.next(), outside.next()) else { continue };
            let mut preheader = match self.blocks[pred].term {
                Some(Term::Br(t)) if t == header => Some(pred),
                Some(Term::CondBr(_, t, f)) if (t == header) != (f == header) => None,
                _ => continue,
            };
            // The blocks every entry into the loop runs: the header, and on while a block
            // falls straight into the next.
            let mut guaranteed = vec![false; self.blocks.len()];
            let mut cur = header;
            while !guaranteed[cur] {
                guaranteed[cur] = true;
                if self.blocks[cur].body.iter().any(|&i| stops(self, i)) {
                    break;
                }
                match self.blocks[cur].term {
                    Some(Term::Br(next)) if loops[idx].in_loop[next] && next != header && tree.preds[next][..] == [cur] => cur = next,
                    _ => break,
                }
            }
            let blocks: Vec<usize> = tree.order.iter().copied().filter(|&b| loops[idx].in_loop[b]).collect();
            let quiet = !blocks.iter().any(|&b| self.blocks[b].body.iter().any(|&i| writes(self, i)));
            let mut cheap = 0usize;
            loop {
                let mut moved = false;
                for &b in &blocks {
                    let mut sure = guaranteed[b];
                    let body = std::mem::take(&mut self.blocks[b].body);
                    let mut kept = Vec::with_capacity(body.len());
                    for i in body {
                        // (what follows a call with an unknown effect may not run)
                        sure &= !stops(self, i);
                        let dear = matches!(self.insts[i as usize].op, Op::Call(..) | Op::Load(..));
                        let above = preheader.unwrap_or(pred);
                        let mut invariant = true;
                        for_each_operand(&self.insts[i as usize].op, |v| {
                            if let V::Inst(d) = v {
                                let at = def_block[d as usize];
                                invariant &= at != usize::MAX && !loops[idx].in_loop[at] && dominates(&tree.idom, at, above);
                            }
                        });
                        if !(invariant && (dear || cheap < MAX_CHEAP) && self.loop_movable(&effects, &uniform, fixed.as_ref(), i, sure, quiet)) {
                            kept.push(i);
                            continue;
                        }
                        cheap += usize::from(!dear);
                        let ph = match preheader {
                            Some(ph) => ph,
                            None => {
                                let ph = self.split_entry(pred, header, &mut tree, &mut loops, idx);
                                preheader = Some(ph);
                                ph
                            }
                        };
                        self.blocks[ph].body.push(i);
                        def_block[i as usize] = ph;
                        moved = true;
                    }
                    self.blocks[b].body = kept;
                }
                any |= moved;
                if !moved {
                    break;
                }
            }
        }
        any
    }
}

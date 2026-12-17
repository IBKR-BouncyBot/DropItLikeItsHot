//! [`Module::merge_table_loads`]: the reads it takes and leaves, and an interpreter over random
//! programs of reads, stores and branches (a store's place aliasing the read view's memory):
//! every component taken gives the same values in the same order with the pass as without.

use super::super::super::{Attr, Bin, Module, Op, Term, V, pred};

/// A module with `main`, a raw read-only view (`h`), a writable view of the same memory
/// (`uav`), the read, the store, an input word function and the host's 2 GiB clamp.
struct Kit {
    m: Module,
    h: V,
    uav: V,
    load: V,
    store: V,
    input: V,
    umin: V,
}

fn kit() -> (Kit, usize) {
    let mut m = Module::default();
    let i32t = m.int(32);
    let i8t = m.int(8);
    let i1t = m.int(1);
    let f32t = m.float();
    let void = m.void();
    let i8p = m.ptr(i8t);
    let handle_ty = m.named_struct("dx.types.Handle", vec![i8p]);
    let props_ty = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
    let res_ret = m.named_struct("dx.types.ResRet.f32", vec![f32t, f32t, f32t, f32t, i32t]);
    let ann_ty = m.func_ty(handle_ty, vec![i32t, handle_ty, props_ty]);
    m.ptr(ann_ty);
    let ann = m.function("dx.op.annotateHandle", ann_ty, Some(Attr::ReadNone), false);
    let load_ty = m.func_ty(res_ret, vec![i32t, handle_ty, i32t, i32t, i8t, i32t]);
    m.ptr(load_ty);
    let load = m.function("dx.op.rawBufferLoad.f32", load_ty, Some(Attr::ReadOnly), false);
    let store_ty = m.func_ty(void, vec![i32t, handle_ty, i32t, i32t, f32t, f32t, f32t, f32t, i8t, i32t]);
    m.ptr(store_ty);
    let store = m.function("dx.op.rawBufferStore.f32", store_ty, Some(Attr::NoUnwind), false);
    let in_ty = m.func_ty(i32t, vec![i32t, i32t]);
    m.ptr(in_ty);
    let input = m.function("dx.op.groupId.i32", in_ty, Some(Attr::ReadNone), false);
    let umin_ty = m.func_ty(i32t, vec![i32t, i32t, i32t]);
    m.ptr(umin_ty);
    let umin = m.function("dx.op.binary.i32", umin_ty, Some(Attr::ReadNone), false);
    let main_ty = m.func_ty(void, vec![]);
    m.ptr(main_ty);
    m.function("main", main_ty, None, true);
    let _ = i1t;
    let b = m.new_block();
    let (k216, k11, zero, uav_kind) = (m.i32(216), m.i32(11), m.i32(0), m.i32(11 | 0x1000));
    let undef_h = m.undef(handle_ty);
    let props = m.aggregate(props_ty, &[k11, zero]);
    let h = m.call(b, ann, vec![k216, undef_h, props]);
    let uav_props = m.aggregate(props_ty, &[uav_kind, zero]);
    let uav = m.call(b, ann, vec![k216, undef_h, uav_props]);
    (Kit { m, h, uav, load, store, input, umin }, b)
}

impl Kit {
    /// A read of `width` dwords at byte `at` (through the host's clamp with `clamp`): the read.
    fn read(&mut self, b: usize, at: V, width: u32, clamp: bool) -> V {
        let m = &mut self.m;
        let at = if clamp {
            let (k40, most) = (m.i32(40), m.i32(0x7fff_ffc0));
            m.call(b, self.umin, vec![k40, at, most])
        } else {
            at
        };
        let (k139, four) = (m.i32(139), m.i32(4));
        let i32t = m.int(32);
        let undef = m.undef(i32t);
        let mask = m.i8(((1u32 << width) - 1) as u8);
        m.call(b, self.load, vec![k139, self.h, at, undef, mask, four])
    }

    /// A store of `value`'s bits at byte `at` through the writable view.
    fn write(&mut self, b: usize, at: V, value: V) {
        let m = &mut self.m;
        let (k140, four, one) = (m.i32(140), m.i32(4), m.i8(1));
        let i32t = m.int(32);
        let f32t = m.float();
        let undef = m.undef(i32t);
        let fu = m.undef(f32t);
        let f = m.cast(b, super::super::super::Cast::Bitcast, value, f32t);
        m.call(b, self.store, vec![k140, self.uav, at, undef, f, fu, fu, fu, one, four]);
    }

    fn input(&mut self, b: usize, k: u32) -> V {
        let (k94, k) = (self.m.i32(94), self.m.i32(k));
        self.m.call(b, self.input, vec![k94, k])
    }

    fn loads(&self) -> usize {
        let reached = self.m.reached();
        (0..self.m.blocks.len())
            .filter(|&b| reached[b])
            .flat_map(|b| self.m.blocks[b].body.iter())
            .filter(|&&i| matches!(&self.m.insts[i as usize].op, Op::Call(f, _) if self.m.funcs[*f as usize].name == "dx.op.rawBufferLoad.f32"))
            .count()
    }
}

/// `entry` reads dword 0; both arms of a branch read dword 1 or 2; the join reads 0 again.
fn diamond(write_in: Option<usize>) -> (Kit, [V; 4]) {
    let (mut k, entry) = kit();
    let (left, right, join) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
    let (zero, four, eight) = (k.m.i32(0), k.m.i32(4), k.m.i32(8));
    let l0 = k.read(entry, zero, 1, true);
    let x0 = k.m.extract(entry, l0, 0);
    let c = k.input(entry, 0);
    let one = k.m.i32(1);
    let bit = k.m.bin(entry, Bin::And, c, one);
    let cond = k.m.cmp(entry, pred::NE, bit, zero);
    k.m.terminate(entry, Term::CondBr(cond, left, right));
    let arms = [(left, four), (right, eight)].map(|(b, at)| {
        if write_in == Some(b) {
            let w = k.input(b, 1);
            k.write(b, zero, w);
        }
        let l = k.read(b, at, 1, true);
        k.m.terminate(b, Term::Br(join));
        let x = k.m.extract(b, l, 0);
        let _ = x;
        l
    });
    let l3 = k.read(join, zero, 1, true);
    let x3 = k.m.extract(join, l3, 0);
    let s = k.m.bin(join, Bin::Add, x0, x3);
    k.write(join, eight, s);
    k.m.terminate(join, Term::Ret);
    (k, [l0, arms[0], arms[1], l3])
}

#[test]
fn reads_below_a_read_are_its_dwords() {
    let (mut k, _) = diamond(None);
    assert_eq!(k.loads(), 4);
    let did = k.m.merge_table_loads(false);
    // Both arms widen the entry's read (to 3 dwords), the join's read of dword 0 is its own.
    assert_eq!(did.across_blocks, 3);
    assert_eq!(did.same_block, 0);
    assert_eq!(k.loads(), 1);
    k.m.write();
}

#[test]
fn a_store_on_one_way_keeps_the_reads_after_it() {
    let (mut k, [_, _, _, _]) = diamond(Some(2));
    let did = k.m.merge_table_loads(false);
    // The left arm's read is taken; the right arm stores first, and the join is below it.
    assert_eq!(did.across_blocks, 1);
    assert_eq!(k.loads(), 3);
    k.m.write();
}

#[test]
fn a_dry_run_changes_nothing() {
    let (mut k, _) = diamond(None);
    let before = k.m.write();
    let did = k.m.merge_table_loads(true);
    assert_eq!(did.across_blocks, 3);
    assert_eq!(k.m.write(), before);
}

#[test]
fn a_loop_that_stores_keeps_its_read() {
    for store_in_loop in [false, true] {
        let (mut k, entry) = kit();
        let (head, exit) = (k.m.new_block(), k.m.new_block());
        let (zero, one, four, three) = (k.m.i32(0), k.m.i32(1), k.m.i32(4), k.m.i32(3));
        let l0 = k.read(entry, zero, 1, true);
        let _x0 = k.m.extract(entry, l0, 0);
        k.m.terminate(entry, Term::Br(head));
        let i32t = k.m.int(32);
        let iv = k.m.phi(head, i32t);
        let l1 = k.read(head, four, 1, true);
        let x1 = k.m.extract(head, l1, 0);
        if store_in_loop {
            k.write(head, four, iv);
        }
        let next = k.m.bin(head, Bin::Add, iv, one);
        let more = k.m.cmp(head, pred::IULT, next, three);
        k.m.terminate(head, Term::CondBr(more, head, exit));
        k.m.set_phi(iv, vec![(zero, entry), (next, head)]);
        k.write(exit, zero, x1);
        k.m.terminate(exit, Term::Ret);
        let did = k.m.merge_table_loads(false);
        assert_eq!(did.across_blocks, u32::from(!store_in_loop), "store in the loop: {store_in_loop}");
        k.m.write();
    }
}

#[test]
fn a_read_whose_value_is_not_taken_by_component_stays() {
    let (mut k, b) = kit();
    let (zero, four) = (k.m.i32(0), k.m.i32(4));
    let l0 = k.read(b, zero, 1, true);
    let l1 = k.read(b, four, 1, true);
    // the status word of the second
    let status = k.m.extract(b, l1, 4);
    let x0 = k.m.extract(b, l0, 0);
    let s = k.m.bin(b, Bin::Add, x0, status);
    k.write(b, zero, s);
    k.m.terminate(b, Term::Ret);
    assert_eq!(k.m.merge_table_loads(false), super::TableLoads::default());
}

#[test]
fn reads_too_far_apart_or_below_stay() {
    let (mut k, b) = kit();
    let (zero, k24, k12, k8) = (k.m.i32(0), k.m.i32(24), k.m.i32(12), k.m.i32(8));
    let l0 = k.read(b, k8, 2, true);
    // 24: 16 bytes on from the first's start, past its 4 dwords; 0: below it.
    let l1 = k.read(b, k24, 1, true);
    let l2 = k.read(b, zero, 1, true);
    // 12: the first's last dword, inside it.
    let l3 = k.read(b, k12, 1, true);
    let xs: Vec<V> = [l0, l1, l2, l3].iter().map(|&l| k.m.extract(b, l, 0)).collect();
    let mut s = xs[0];
    for &x in &xs[1..] {
        s = k.m.bin(b, Bin::Add, s, x);
    }
    k.write(b, zero, s);
    k.m.terminate(b, Term::Ret);
    let did = k.m.merge_table_loads(false);
    // l3 is l0's dword 1; l1 lies past l0's 4 dwords and l2 below it.
    assert_eq!(did.same_block, 1);
    assert_eq!(k.loads(), 3);
    k.m.write();
}

// ---- random programs ----

/// A small generator (xorshift), so each seed gives the same program.
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
}

/// A program of `seed`: blocks in a row, each a few reads (constant places, or an input's low
/// bits plus a constant) whose components are taken, and stores, branching forward on input
/// bits; one block a loop of three rounds.
fn random(seed: u32) -> Kit {
    let mut r = Rng(seed.wrapping_mul(0x9E37_79B9) | 1);
    let (mut k, entry) = kit();
    let n = 3 + r.below(5) as usize;
    let mut blocks = vec![entry];
    for _ in 1..n {
        blocks.push(k.m.new_block());
    }
    let exit = k.m.new_block();
    // (not the entry: nothing enters it but the start)
    let looped = 1 + r.below(n as u32 - 1) as usize;
    let i32t = k.m.int(32);
    // A value every block may read at: the input's bits 2-5 (0 to 60), so `+ k` cannot wrap.
    let low = k.input(entry, 2);
    let k60 = k.m.i32(60);
    let dynamic = k.m.bin(entry, Bin::And, low, k60);
    let mut counter = None;
    for (idx, &b) in blocks.iter().enumerate() {
        let iv = (idx == looped).then(|| k.m.phi(b, i32t));
        for _ in 0..1 + r.below(6) {
            if r.below(5) == 0 {
                let at = k.m.i32(4 * r.below(8));
                let v = k.input(b, 1 + r.below(2));
                k.write(b, at, v);
            } else {
                let off = k.m.i32(4 * r.below(6));
                let at = if r.below(3) == 0 { k.m.bin(b, Bin::Add, dynamic, off) } else { off };
                let width = 1 + r.below(3);
                let l = k.read(b, at, width, r.below(4) != 0);
                for c in 0..width {
                    if r.below(3) != 0 {
                        k.m.extract(b, l, c);
                    }
                }
            }
        }
        let next = if idx + 1 < n { blocks[idx + 1] } else { exit };
        let other = if idx + 2 < n { blocks[idx + 2 + r.below((n - idx - 2) as u32) as usize] } else { exit };
        let zero = k.m.i32(0);
        match iv {
            Some(iv) => {
                let (one, three) = (k.m.i32(1), k.m.i32(3));
                let after = k.m.bin(b, Bin::Add, iv, one);
                let more = k.m.cmp(b, pred::IULT, after, three);
                k.m.terminate(b, Term::CondBr(more, b, next));
                counter = Some((iv, after, b));
            }
            None if r.below(2) == 0 => {
                let w = k.input(b, 0);
                let bit = k.m.i32(1 << r.below(8));
                let t = k.m.bin(b, Bin::And, w, bit);
                let c = k.m.cmp(b, pred::NE, t, zero);
                k.m.terminate(b, Term::CondBr(c, next, other));
            }
            None => k.m.terminate(b, Term::Br(next)),
        }
    }
    k.m.terminate(exit, Term::Ret);
    // The loop's counter: 0 from each block that enters it, the sum round its back edge.
    let (iv, after, lb) = counter.expect("a loop");
    let zero = k.m.i32(0);
    let mut incoming: Vec<(V, usize)> = (0..k.m.blocks.len())
        .filter(|&p| p != lb && super::super::super::successors(k.m.blocks[p].term).contains(&lb))
        .map(|p| (zero, p))
        .collect();
    incoming.push((after, lb));
    k.m.set_phi(iv, incoming);
    k
}

/// Runs `k`'s program with `inputs`: each component taken, in order, as (its instruction, the
/// word). The memory both views see is 24 dwords; a read past it gives 0, a store past it does
/// nothing (by component).
fn run(k: &Kit, inputs: [u32; 3]) -> Vec<(u32, u32)> {
    let m = &k.m;
    let mut memory = [0u32; 24];
    for (i, w) in memory.iter_mut().enumerate() {
        *w = (i as u32).wrapping_mul(0x0101_0101) ^ inputs[2];
    }
    let mut vals: Vec<u64> = vec![0; m.insts.len()];
    // Each read made: its four words (a read's value is its index here).
    let mut reads: Vec<[u32; 4]> = Vec::new();
    let mut trace = Vec::new();
    let val = |vals: &[u64], v: V| -> u64 {
        match v {
            V::Inst(i) => vals[i as usize],
            _ => m.int_value(v).map_or(0, |x| u64::from(x as u32)),
        }
    };
    let (mut b, mut from) = (0usize, usize::MAX);
    for _ in 0..200 {
        let blk = &m.blocks[b];
        let joined: Vec<(u32, u64)> = blk
            .phis
            .iter()
            .map(|&p| {
                let Op::Phi(inc) = &m.insts[p as usize].op else { panic!("a join") };
                (p, val(&vals, inc.iter().find(|x| x.1 == from).expect("a value for the edge taken").0))
            })
            .collect();
        for (p, x) in joined {
            vals[p as usize] = x;
        }
        for &i in &blk.body {
            let r = match &m.insts[i as usize].op {
                Op::Bin(op, a, c) => {
                    let (a, c) = (val(&vals, *a) as u32, val(&vals, *c) as u32);
                    u64::from(match op {
                        Bin::Add => a.wrapping_add(c),
                        Bin::And => a & c,
                        _ => panic!("an operation the generator does not make"),
                    })
                }
                Op::Cmp(p, a, c) => {
                    let (a, c) = (val(&vals, *a) as u32, val(&vals, *c) as u32);
                    u64::from(match *p {
                        pred::NE => a != c,
                        pred::IULT => a < c,
                        _ => panic!("a compare the generator does not make"),
                    })
                }
                Op::Cast(_, a) => val(&vals, *a),
                Op::Extract(src, c) => {
                    let x = reads[val(&vals, *src) as usize][*c as usize];
                    trace.push((i, x));
                    u64::from(x)
                }
                Op::Call(f, args) => match m.funcs[*f as usize].name.as_str() {
                    "dx.op.annotateHandle" => 0,
                    "dx.op.groupId.i32" => u64::from(inputs[val(&vals, args[1]) as usize % 3]),
                    "dx.op.binary.i32" => val(&vals, args[1]).min(val(&vals, args[2])),
                    "dx.op.rawBufferLoad.f32" => {
                        let at = val(&vals, args[2]);
                        let mask = val(&vals, args[4]) as u32 & 0xF;
                        let mut words = [0u32; 4];
                        for (c, w) in words.iter_mut().enumerate() {
                            let a = at + 4 * c as u64;
                            if mask >> c & 1 != 0 && a / 4 < memory.len() as u64 {
                                *w = memory[(a / 4) as usize];
                            }
                        }
                        reads.push(words);
                        (reads.len() - 1) as u64
                    }
                    "dx.op.rawBufferStore.f32" => {
                        let a = val(&vals, args[2]);
                        if a / 4 < memory.len() as u64 {
                            memory[(a / 4) as usize] = val(&vals, args[4]) as u32;
                        }
                        0
                    }
                    name => panic!("a call the generator does not make: {name}"),
                },
                op => panic!("an instruction the generator does not make: {op:?}"),
            };
            vals[i as usize] = r;
        }
        match blk.term {
            Some(Term::Br(t)) => (from, b) = (b, t),
            Some(Term::CondBr(c, t, f)) => (from, b) = (b, if val(&vals, c) != 0 { t } else { f }),
            _ => return trace,
        }
    }
    panic!("a program that does not end");
}

#[test]
fn random_programs_read_the_same_with_the_pass() {
    let (mut same, mut across) = (0, 0);
    for seed in 1..=500u32 {
        let before = random(seed);
        let mut after = random(seed);
        let did = after.m.merge_table_loads(false);
        same += did.same_block;
        across += did.across_blocks;
        for inputs in [[0, 7, 1], [0xFF, 3, 0xDEAD], [0x55, 0xAAAA, 9], [0x1234_5678, 5, 0x77], [0xF0F0, 0, 0x3C]] {
            assert_eq!(run(&before, inputs), run(&after, inputs), "seed {seed} inputs {inputs:?}");
        }
        after.m.write();
    }
    // (the generator makes programs the pass changes, both ways)
    assert!(same > 100 && across > 100, "same block {same}, across blocks {across}");
}

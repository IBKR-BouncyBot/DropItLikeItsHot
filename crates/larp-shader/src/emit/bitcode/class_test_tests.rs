//! [`Module::class_test`] against the general class test of the lowering (`lower/valu.rs`,
//! `compare`, written out here as [`general`]): every one of the 1024 masks, f32 and f16, on
//! every span's ends and their neighbours, the signs, and a spread of other bit patterns, run
//! by a small interpreter of the instructions it makes.

use super::super::{Bin, Const, Module, Op, V, pred};
use super::Plan;

/// The lowering's general class test, as it computes it: the class number from the exponent,
/// mantissa, quiet and sign bits, then that bit of the mask.
fn general(x: u32, mask: u32, f16: bool) -> bool {
    let (exp_sh, sign_sh, exp_mask, mant_mask, quiet_bit) =
        if f16 { (10, 15, 0x1F, 0x03FF, 0x0200) } else { (23, 31, 0xFF, 0x7F_FFFF, 0x40_0000) };
    let e = (x >> exp_sh) & exp_mask;
    let m = x & mant_mask;
    let neg = x >> sign_sh != 0;
    let q = x & quiet_bit != 0;
    let mut t = if m == 0 { 6 } else { 7 };
    if e != 0 {
        t = 8;
    }
    if e == exp_mask {
        t = 9;
    }
    if neg {
        t = 11 - t;
    }
    if m != 0 && e == exp_mask {
        t = u32::from(q);
    }
    (mask >> t) & 1 != 0
}

/// The test made for `mask`, with the input as the i32 `undef` (no other `undef` is made).
fn made(mask: u32, f16: bool) -> (Module, usize, V, V) {
    let mut m = Module::default();
    let c = m.new_block();
    let i32t = m.int(32);
    let x = m.undef(i32t);
    let r = m.class_test(c, x, mask, f16);
    (m, c, x, r)
}

/// Runs block `c` of `m` with `x` as `input`: the value of `r`.
fn run(m: &Module, c: usize, x: V, r: V, input: u32) -> bool {
    let mut vals = vec![0u64; m.insts.len()];
    let val = |vals: &[u64], v: V| -> u64 {
        if v == x {
            return u64::from(input);
        }
        match v {
            V::Inst(i) => vals[i as usize],
            V::Const(k) => match m.consts[k as usize].1 {
                Const::Int(n) => match m.int_bits(m.consts[k as usize].0) {
                    Some(1) => (n & 1) as u64,
                    _ => u64::from(n as u32),
                },
                _ => panic!("a constant of another kind"),
            },
            _ => panic!("a value of another kind"),
        }
    };
    for &i in &m.blocks[c].body {
        let r = match m.insts[i as usize].op {
            Op::Bin(op, a, b) => {
                let (a, b) = (val(&vals, a), val(&vals, b));
                let one_bit = m.int_bits(m.insts[i as usize].ty) == Some(1);
                let r = match op {
                    Bin::And => a & b,
                    Bin::Or => a | b,
                    Bin::Xor => a ^ b,
                    Bin::Sub => u64::from((a as u32).wrapping_sub(b as u32)),
                    _ => panic!("an operation the test does not make: {op:?}"),
                };
                if one_bit { r & 1 } else { r }
            }
            Op::Cmp(p, a, b) => {
                let (a, b) = (val(&vals, a) as u32, val(&vals, b) as u32);
                u64::from(match p {
                    pred::EQ => a == b,
                    pred::NE => a != b,
                    pred::IUGT => a > b,
                    pred::IUGE => a >= b,
                    pred::IULT => a < b,
                    pred::IULE => a <= b,
                    _ => panic!("a compare the test does not make"),
                })
            }
            ref op => panic!("an instruction the test does not make: {op:?}"),
        };
        vals[i as usize] = r;
    }
    val(&vals, r) & 1 != 0
}

/// The bit patterns tried: each span's ends and their neighbours with either sign, and a spread.
fn inputs(f16: bool) -> Vec<u32> {
    let (sign, inf, quiet, normal, top) =
        if f16 { (0x8000u32, 0x7C00u32, 0x0200u32, 0x0400u32, 0xFFFFu32) } else { (0x8000_0000, 0x7F80_0000, 0x0040_0000, 0x0080_0000, u32::MAX) };
    let mut v = Vec::new();
    for edge in [0, 1, normal - 1, normal, inf - 1, inf, inf + 1, inf + quiet - 1, inf + quiet, sign - 1] {
        for d in [0u32, 1, 2, u32::MAX] {
            let e = edge.wrapping_add(d) & (sign - 1);
            v.push(e);
            v.push(e | sign);
        }
    }
    // A spread over all patterns (a fixed generator, so the test is the same every run).
    let mut s = 0x9E37_79B9u32;
    for _ in 0..4000 {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        v.push(s & top);
    }
    v
}

#[test]
fn every_mask_answers_as_the_general_test() {
    for f16 in [false, true] {
        let inputs = inputs(f16);
        for mask in 0..1024u32 {
            let (m, c, x, r) = made(mask, f16);
            for &input in &inputs {
                assert_eq!(run(&m, c, x, r, input), general(input, mask, f16), "mask {mask:#x} f16 {f16} input {input:#x}");
            }
            // Bits above 9 of the mask are not read, as by the general test.
            let (m2, c2, x2, r2) = made(mask | 0xFFFF_FC00, f16);
            assert_eq!(m2.blocks[c2].body.len(), m.blocks[c].body.len());
            for &input in inputs.iter().step_by(97) {
                assert_eq!(run(&m2, c2, x2, r2, input), general(input, mask, f16));
            }
        }
    }
}

/// f16 over every one of its 65,536 patterns, for a spread of masks and the common ones. (Every
/// compare made is of the bits with a span's end, so the answer is one value over each span:
/// the ends and their neighbours above cover every pattern; this checks that reading.)
#[test]
fn f16_every_pattern() {
    for mask in (0..1024u32).step_by(31).chain([0x003, 0x204, 0x207, 0x1F8, 0x060, 0x3FC, 0x001, 0x002, 0x090]) {
        let (m, c, x, r) = made(mask, true);
        for input in 0..=0xFFFFu32 {
            assert_eq!(run(&m, c, x, r, input), general(input, mask, true), "mask {mask:#x} input {input:#x}");
        }
    }
}

#[test]
fn the_common_masks_are_one_or_two_instructions() {
    let size = |mask, f16| made(mask, f16).0.blocks[0].body.len();
    for f16 in [false, true] {
        // NaN: |x| > infinity; infinity: |x| == infinity; NaN or infinity: |x| >= infinity;
        // a number: |x| < infinity; zero: |x| == 0; not a NaN: |x| <= infinity.
        for mask in [0x003, 0x204, 0x207, 0x1F8, 0x060, 0x3FC] {
            assert_eq!(size(mask, f16), 2, "mask {mask:#x} f16 {f16}");
        }
        // Signalling NaN alone; +infinity; -infinity: one compare of the bits as they are
        // (+inf, -inf), or the sign cleared and a span.
        assert_eq!(size(0x200, f16), 1);
        assert_eq!(size(0x004, f16), 1);
        assert!(size(0x001, f16) <= 3);
        // Every mask: fewer than the general test's 22 instructions.
        for mask in 0..1024 {
            assert!(size(mask, f16) < 22, "mask {mask:#x}: {}", size(mask, f16));
        }
    }
    assert_eq!(Plan::of(0, false), Plan::Const(false));
    assert_eq!(Plan::of(0x3FF, true), Plan::Const(true));
}

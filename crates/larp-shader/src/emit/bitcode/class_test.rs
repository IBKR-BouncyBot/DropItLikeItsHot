//! `LARP_NATIVE_CLASS_TESTS` (off by default; `emit::native_class_tests`): the console's float
//! class test (`v_cmp_class_f32`/`_f16`, `v_cmpx_class_*`) with a class mask that is a constant,
//! as the fewest integer compares of the float's bits that answer it ([`Module::class_test`]).
//!
//! The lowering's general form (`lower/valu.rs`, `compare`) takes the mask as a value: it works
//! out the input's class number (0-9) from its exponent, mantissa, quiet and sign bits and reads
//! that bit of the mask, some 25 instructions. With the mask known, the classes it names are a
//! set of the input's bit patterns, and each class is one span of them:
//!
//! | bits (f32, sign clear) | class | bit, positive / negative |
//! |---|---|---|
//! | `0` | zero | 6 / 5 |
//! | `1` to `0x7F_FFFF` | denormal | 7 / 4 |
//! | `0x80_0000` to `0x7F7F_FFFF` | normal | 8 / 3 |
//! | `0x7F80_0000` | infinity | 9 / 2 |
//! | `0x7F80_0001` to `0x7FBF_FFFF` | signalling NaN | 0 / 0 |
//! | `0x7FC0_0000` to `0x7FFF_FFFF` | quiet NaN | 1 / 1 |
//!
//! and the same with the sign bit set (f16: 10 mantissa bits, `0x7C00` infinity, `0x0200`
//! quiet). So the answer is "the bits lie in one of these spans" (or in none of them), tested on
//! the bits as they are or with the sign cleared where the mask names both signs alike: an
//! unsigned compare for a span that starts at 0 or ends at the top, a subtraction and an
//! unsigned compare for any other, joined by `or`. [`Plan::of`] takes the form with the fewest
//! instructions. NaN only (mask 3) is `|x| > infinity`, infinity `|x| == infinity`, a number
//! (`0x1F8`) `|x| < infinity`.
//!
//! Exact for every input: the test reads the same bits the general form reads (the source with
//! its `abs` and `neg` modifiers applied as before), and the spans are the general form's
//! classes, bit for bit (signalling and quiet NaNs, either zero, denormals). The host's float
//! denormal mode does not matter: nothing here is a float operation. The bits are compared as
//! integers, not with `isSpecialFloat` or `fcmp uno`, which a driver's fast math may fold (as
//! the lowering's own NaN tests, `is_nan_f32`).

use super::{Bin, Module, V, pred};

/// One span of bit patterns, both ends in it; `lo > hi`: the span that wraps from the top of
/// the 32 bits to 0 (f32 bits as they are only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub lo: u32,
    pub hi: u32,
}

/// How a class test with a known mask is made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Plan {
    /// Every class (or none): the answer.
    Const(bool),
    /// The bits (`magnitude`: with the sign bit cleared) lie in one of `spans`; `negate`: in
    /// none of them.
    Test { magnitude: bool, spans: Vec<Span>, negate: bool },
}

/// The bit layout of one float width: the largest bit pattern, the sign bit, the infinity's
/// bits, the quiet bit and the smallest normal's bits.
#[derive(Clone, Copy)]
struct Layout {
    top: u32,
    sign: u32,
    inf: u32,
    quiet: u32,
    normal: u32,
}

const F32: Layout = Layout { top: u32::MAX, sign: 0x8000_0000, inf: 0x7F80_0000, quiet: 0x0040_0000, normal: 0x0080_0000 };
const F16: Layout = Layout { top: 0xFFFF, sign: 0x8000, inf: 0x7C00, quiet: 0x0200, normal: 0x0400 };

impl Layout {
    /// The spans of a sign-cleared float, in order, with their class bits (positive,
    /// negative).
    fn spans(self) -> [(u32, u32, u32, u32); 6] {
        let most = self.sign - 1;
        [
            (0, 0, 6, 5),
            (1, self.normal - 1, 7, 4),
            (self.normal, self.inf - 1, 8, 3),
            (self.inf, self.inf, 9, 2),
            (self.inf + 1, self.inf + self.quiet - 1, 0, 0),
            (self.inf + self.quiet, most, 1, 1),
        ]
    }
}

/// The spans of `taken` (in order over `0..=top`), joined where they meet; with `wrap`, the
/// last and the first joined across the top.
fn join(taken: &[(u32, u32, bool)], wrap: bool) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let mut prev_taken = false;
    for &(lo, hi, yes) in taken {
        if yes {
            match out.last_mut() {
                Some(last) if prev_taken => last.hi = hi,
                _ => out.push(Span { lo, hi }),
            }
        }
        prev_taken = yes;
    }
    if wrap && out.len() > 1 && taken.first().is_some_and(|t| t.2) && taken.last().is_some_and(|t| t.2) {
        let first = out.remove(0);
        out.last_mut().expect("two spans").hi = first.hi;
    }
    out
}

impl Plan {
    /// The cheapest exact test of class mask `mask` (bits 0-9; others are not read) on f32 or
    /// f16 bits.
    pub(crate) fn of(mask: u32, f16: bool) -> Self {
        let mask = mask & 0x3FF;
        if mask == 0 || mask == 0x3FF {
            return Plan::Const(mask != 0);
        }
        let l = if f16 { F16 } else { F32 };
        let bit = |k: u32| mask >> k & 1 != 0;
        let spans = l.spans();
        // The bits as they are: the positive spans, then the negative ones.
        let raw: Vec<(u32, u32, bool)> = spans
            .iter()
            .map(|&(lo, hi, pos, _)| (lo, hi, bit(pos)))
            .chain(spans.iter().map(|&(lo, hi, _, neg)| (lo | l.sign, hi | l.sign, bit(neg))))
            .collect();
        let raw_not: Vec<(u32, u32, bool)> = raw.iter().map(|&(lo, hi, yes)| (lo, hi, !yes)).collect();
        // Only f32 bits wrap round (f16's are 16 bits in a 32-bit value).
        let wrap = !f16;
        let mut forms = vec![
            Plan::Test { magnitude: false, spans: join(&raw, wrap), negate: false },
            Plan::Test { magnitude: false, spans: join(&raw_not, wrap), negate: true },
        ];
        // With the sign cleared, where the mask names both signs of each class alike.
        if spans.iter().all(|&(_, _, pos, neg)| bit(pos) == bit(neg)) {
            let mag: Vec<(u32, u32, bool)> = spans.iter().map(|&(lo, hi, pos, _)| (lo, hi, bit(pos))).collect();
            let mag_not: Vec<(u32, u32, bool)> = mag.iter().map(|&(lo, hi, yes)| (lo, hi, !yes)).collect();
            forms.push(Plan::Test { magnitude: true, spans: join(&mag, false), negate: false });
            forms.push(Plan::Test { magnitude: true, spans: join(&mag_not, false), negate: true });
        }
        // (the first of the cheapest: the bits as they are before the sign cleared)
        let mut best = forms.swap_remove(0);
        let mut best_cost = best.cost(f16);
        for f in forms {
            let c = f.cost(f16);
            if c < best_cost {
                best = f;
                best_cost = c;
            }
        }
        best
    }

    /// The top of the bits a test compares: the sign cleared, or as they are.
    fn top(magnitude: bool, f16: bool) -> u32 {
        let l = if f16 { F16 } else { F32 };
        if magnitude { l.sign - 1 } else { l.top }
    }

    /// The instructions [`Module::class_test`] makes for it.
    pub(crate) fn cost(&self, f16: bool) -> u32 {
        let Plan::Test { magnitude, spans, negate } = self else {
            return 0;
        };
        let top = Self::top(*magnitude, f16);
        let one = |s: &Span| if s.lo == s.hi || (s.lo <= s.hi && (s.lo == 0 || s.hi == top)) { 1 } else { 2 };
        let n = spans.len() as u32;
        let tests: u32 = spans.iter().map(one).sum();
        u32::from(*magnitude) + tests + n.saturating_sub(1) + u32::from(*negate && n > 1)
    }
}

impl Module {
    /// Whether the float bits `x` (an i32; f16 bits in its low 16, the rest 0) are of a class
    /// that `mask` names, in block `c`: [`Plan::of`], as compares of the bits.
    pub(crate) fn class_test(&mut self, c: usize, x: V, mask: u32, f16: bool) -> V {
        let plan = Plan::of(mask, f16);
        let Plan::Test { magnitude, spans, negate } = plan else {
            let Plan::Const(answer) = plan else { unreachable!() };
            return self.bool(answer);
        };
        let top = Plan::top(magnitude, f16);
        let v = if magnitude {
            let k = self.i32(top);
            self.bin(c, Bin::And, x, k)
        } else {
            x
        };
        // One span not taken: its compare turned round, no `xor`.
        let turn = negate && spans.len() == 1;
        let mut acc: Option<V> = None;
        for s in &spans {
            let t = if s.lo == s.hi {
                let k = self.i32(s.lo);
                self.cmp(c, if turn { pred::NE } else { pred::EQ }, v, k)
            } else if s.lo == 0 && s.lo <= s.hi {
                let k = self.i32(s.hi);
                self.cmp(c, if turn { pred::IUGT } else { pred::IULE }, v, k)
            } else if s.hi == top && s.lo <= s.hi {
                let k = self.i32(s.lo);
                self.cmp(c, if turn { pred::IULT } else { pred::IUGE }, v, k)
            } else {
                let lo = self.i32(s.lo);
                let from = self.bin(c, Bin::Sub, v, lo);
                let width = self.i32(s.hi.wrapping_sub(s.lo));
                self.cmp(c, if turn { pred::IUGT } else { pred::IULE }, from, width)
            };
            acc = Some(match acc {
                None => t,
                Some(a) => self.bin(c, Bin::Or, a, t),
            });
        }
        let r = acc.expect("a mask of some classes has a span");
        if negate && !turn {
            let yes = self.bool(true);
            self.bin(c, Bin::Xor, r, yes)
        } else {
            r
        }
    }
}

#[cfg(test)]
#[path = "class_test_tests.rs"]
mod tests;

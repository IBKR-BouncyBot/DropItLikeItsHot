//! Translation levers from DropItLikeItsHot (GPL-3.0-or-later; CREDITS.md), each off
//! unless its `LARP_*` switch is `1`. Every switch is in [`crate::SWITCHES`], so the
//! shader cache keys on it.
//!
//! - `LARP_MINMAX_NONZERO`: `max`/`min` of floats without the two-zeros test where one
//!   operand is a constant that is no zero. Exact.
//! - `LARP_BFE_NATIVE`: `v_bfe_*`/`s_bfe_*` as DXIL `Ibfe`/`Ubfe`. Exact.
//! - `LARP_COLOUR_GUARD`: a pixel program's float colour export with NaN made 0 and a
//!   magnitude past 64512 (the largest 10-bit float) held to it. Changes the picture
//!   where a program exports a NaN or an overflow, and is wrong for a 32-bit float target
//!   (the translation does not know the format) that holds values past 64512 or NaN marks.
//! - `LARP_BARRIER_UAV`: a group barrier fences UAVs only where a device memory access (a
//!   write, or a read another thread may overwrite after the barrier) reaches it.
//!
//! From Darner (cafe's commits; GPL-3.0; CREDITS.md):
//!
//! - `LARP_LEGACY_NEUTRAL`: a legacy multiply (`v_mul_legacy_f32` and kin) by a finite
//!   constant other than 0 is a plain product; elsewhere one `min(|a|, |b|) == 0` test
//!   (Darner 6f070e3, `rdna::NEUTRAL`). A zero may be -0 where the console gives +0.
//! - `LARP_LEGACY_MUL=fast`: every legacy multiply as a plain product whose NaN result is 0
//!   (Darner #304, `rdna::NEUTRAL`, via larp-frontier v2026.12.08-exp1): one compare. The same
//!   as the rule where it matters (0 times an infinity or a NaN); differs for a NaN times a
//!   number that is not 0 (NaN on the console, 0 here) and the sign of a zero product.
//!   Taken before the two below.
//! - `LARP_LEGACY_FINITE`: constant buffer, texture and buffer reads, and float sums,
//!   products and selects of them, are taken as finite there: two such factors give a
//!   plain product, one such factor is tested alone (Darner de329bf,
//!   `DARNER_LEGACY_FINITE`; Darner turned it off by default after dark speckles on roads
//!   at sunset on an RTX 5090). Changes the picture where such a value is not finite.
//! - `LARP_MOVREL_WATERFALL`: waterfall loops over an M0 register index
//!   (`v_movrels`/`v_movreld`) proven like a descriptor's and run once for every lane
//!   (Darner de329bf, `DARNER_MOVREL_WATERFALL`). In `resource.rs`.
//! - `LARP_TILE_BALANCE_CAP` (off unless `1`, or a number of rounds): `CS_ShadowTileBalanceRTCost`'s loops stop
//!   after 1,024 rounds instead of the compute stage's 4,096 (Darner de329bf,
//!   `DARNER_SHADER_LOOP_LIMIT_OF`'s default). Off by default: on here (LA2, 2026-12-05) the
//!   sun shadow showed 16 x 16 tile staircases that grew over the run.

//!
//! From larpcity/larp's open pull requests (GPL-3.0-or-later; CREDITS.md), translation fixes
//! that change the picture only where the old translation was wrong, each on unless `0`:
//!
//! - `LARP_W32_DST_READS` (#2096 by egemego): on wave32 hosts, an instruction that also reads
//!   its destination (`v_fmac`/`v_mac`, `v_swap`, `v_dot*`), or a multi-dword scalar operand,
//!   VCCZ/EXECZ/SCC/LDS_DIRECT or an interpolation attribute, makes no wave-uniform value
//!   unless what it reads is; `v_div_fmas` none at all. DPP row and bank write masks test the
//!   console lane (0..63), so the upper half of a split wave64 reads row-mask bits 2..3.
//! - `LARP_ISA_EXACT` (#2095 by egemego): `abs`/`neg` on `v_mov_b32` and `v_cndmask_b32` are
//!   sign-bit moves on the bits (a host `fabs`/`fneg` may flush a denormal or quiet a
//!   signalling NaN), and `v_cvt_rpi_i32_f32` floors the exact `x + 0.5` (an f32 add first
//!   rounds 0.49999997 up to 1.0 and moves odd integers in [2^23, 2^24) by one).
//!
//! From larpcity/larp PR #272 (uwutaube; GPL-3.0-or-later; CREDITS.md), off unless `1`:
//!
//! - `LARP_DXIL_EXACT`: integer `max`/`min`/`min3`/`max3`/`med3` (32- and 16-bit) as DXIL
//!   `IMax`/`IMin`/`UMax`/`UMin` instead of a compare and a select; `v_mul_u32_u24` and
//!   `v_mad_u32_u24` take their 24-bit operands by one mask instead of two shifts; packed
//!   16-bit float halves are not masked to 16 bits again (the narrowing gives no more);
//!   with `LARP_F16_NATIVE=1` too, an f16 result that is already a half (`max`, `min`,
//!   `min3`, `max3`, `med3` and the roundings of halves, clamped or not, no output
//!   modifier) is narrowed without rounding (GIMZZY's exact `f16_short`). The same switch
//!   adds `bitcode::opt::EXACT`. Exact: the same bits for every input.
//!
//! From vodka (skuza-oss, a3afc7a; GPL-3.0-or-later; CREDITS.md), on since 1.4.1 unless `0`:
//!
//! - `LARP_FAST_FP`: vodka's `FAST_FP` (`LARP_SHADER_OPT` bit 512) and `FAST_MUL_LEGACY`
//!   (bit 256) lowering. LLVM `fast` on f32 adds, subtractions, products and quotients
//!   outside the strict cone (`bitcode::fastfp`: what position, depth, render-target and
//!   viewport index, clip and cull outputs, NaN/infinity tests and quotients read, and
//!   arithmetic on a possible infinity); a 16-bit narrowing as one `legacyF32ToF16` (the
//!   host rounds as it likes: NVIDIA toward zero); `max`/`min` without the two-zeros test;
//!   `med3` as a clamp by two finite constants (`saturate` for 0 and 1) or a median without
//!   the NaN test; sine and cosine of turns without the zero and exact half/quarter-turn
//!   tests; a legacy multiply as a plain product where the program has no class test and
//!   neither operand comes from a quotient, `log2`, `exp2`, `rsqrt` or an infinite constant
//!   (vodka's water foam fix), else as our other switches give it. The multiply and add of
//!   `LARP_FMA_SPLIT` keep no flags. Changes the picture where a NaN, an infinity, a zero's
//!   sign or a last bit matters. vodka's clean-up folds under fast math and its `FMad`
//!   contraction are not ported.
//!
//! From the bandaid larp fork (GPL-3.0; CREDITS.md), on unless `0`:
//!
//! - `LARP_FMA_SPLIT`: the console's fused f32 multiply-adds (`v_fma_f32`, `v_fmaak_f32`,
//!   `v_fmamk_f32`, `v_fmac_f32`) as a multiply then an add instead of DXIL `FMad`, which a
//!   driver may or may not fuse. A difference of two near-equal fused products (a normal
//!   rebuilt from a depth slope) came out wrong under `FMad` on NVIDIA: a tiled shadow pass
//!   (0xab5455fc6abb804f) shadowed sunlit faces in hard 16 x 16 blocks and an X-shaped cross;
//!   its twin with unfused `v_mad_f32` was fine. `v_mad_*`/`v_mac_*` are a multiply and an
//!   add already; f16, f64 and mixed-precision multiply-adds and `v_div_fmas_f32` keep
//!   `FMad`. `=0` gives the old `FMad` form.
//! - `LARP_FMA_SPLIT_ONLY` (ours; off): `1` splits them in that one tiled shadow pass alone
//!   ([`FMA_SPLIT_ONLY`]) and gives every other program `FMad`, whatever `LARP_FMA_SPLIT`
//!   says; a list of program hashes names the programs kept split instead.

use std::collections::HashSet;

use super::{Attr, Bin, Fields, Inst, Lower, Program, V, pred};
use crate::emit::bitcode::Module;

/// The on/off switch `$name` (`dilih_core::switch::on`: the standard words), read once.
macro_rules! once {
    ($name:literal) => {{
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| dilih_core::switch::on($name))
    }};
}

/// `LARP_ISA_EXACT` (on; `=0` turns it off): see the module comment (larpcity/larp #2095).
pub(super) fn isa_exact() -> bool {
    once!("LARP_ISA_EXACT")
}

/// `LARP_W32_DST_READS` (on; `=0` turns it off): see the module comment (larpcity/larp #2096).
pub(super) fn w32_dst_reads() -> bool {
    once!("LARP_W32_DST_READS")
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread: [`shifted_raw`] as if `LARP_SHIFTED_RAW` were on or off.
    pub(super) static TEST_SHIFTED_RAW: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// For tests on this thread: [`fma_split`] as if `LARP_FMA_SPLIT` turned it on
    /// (`Some(true)`) or off (`Some(false)`), whatever the environment says.
    static TEST_FMA_SPLIT: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// For tests on this thread: `f` with the translation switches the rework's second candidates
/// turned on by default as they were before, where the test has set none itself: no
/// `opt::lmb` pass and no `LARP_LMB_FLM3_CLASS`, no `LARP_SHIFTED_RAW`, and `LARP_FMA_SPLIT`
/// for every program (no `LARP_FMA_SPLIT_ONLY`). What each of them `=0` gives.
#[cfg(test)]
pub(super) fn before_candidates_2<R>(f: impl FnOnce() -> R) -> R {
    use crate::emit::bitcode::opt::lmb;
    let was = (lmb::TEST_PASSES.get(), lmb::TEST_FLM3_CLASS.get(), TEST_SHIFTED_RAW.get(), TEST_FMA_SPLIT.get());
    lmb::TEST_PASSES.set(was.0.or(Some(0)));
    lmb::TEST_FLM3_CLASS.set(was.1.or(Some(false)));
    TEST_SHIFTED_RAW.set(was.2.or(Some(false)));
    TEST_FMA_SPLIT.set(was.3.or(Some(true)));
    let r = f();
    lmb::TEST_PASSES.set(was.0);
    lmb::TEST_FLM3_CLASS.set(was.1);
    TEST_SHIFTED_RAW.set(was.2);
    TEST_FMA_SPLIT.set(was.3);
    r
}

/// `LARP_FMA_SPLIT` (on; `=0` turns it off): see the module comment (the bandaid larp fork).
/// With `LARP_FMA_SPLIT_ONLY` on (the default: [`FMA_SPLIT_ONLY`]'s program), on in the
/// programs that names and off in every other; with `LARP_FMA_SPLIT_ONLY=0` this switch says
/// for every program. For the program being emitted on this thread ([`fma_split_for`]).
fn fma_split() -> bool {
    fma_split_for(crate::emit::by_hash::current_hash())
}

/// [`fma_split`] for the program with hash `h` (the rules' key asks it for a program that is
/// not being emitted: `by_hash::native_fast_of`).
pub(crate) fn fma_split_for(h: u64) -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_FMA_SPLIT.get() {
        return on;
    }
    static ONLY: std::sync::OnceLock<Option<Vec<u64>>> = std::sync::OnceLock::new();
    match ONLY.get_or_init(|| split_only(dilih_core::env::var("LARP_FMA_SPLIT_ONLY").ok().as_deref())) {
        Some(kept) => kept.contains(&h),
        None => once!("LARP_FMA_SPLIT"),
    }
}

/// Runs `f` (on this thread) with [`fma_split_for`] answering `on` for every program, as a run
/// with `LARP_FMA_SPLIT_ONLY=0` and `LARP_FMA_SPLIT` at `on` (tests).
#[cfg(test)]
pub(crate) fn with_fma_split<R>(on: bool, f: impl FnOnce() -> R) -> R {
    let was = TEST_FMA_SPLIT.replace(Some(on));
    let r = f();
    TEST_FMA_SPLIT.set(was);
    r
}

/// The programs `LARP_FMA_SPLIT_ONLY` keeps split unset or `1`: the tiled shadow pass whose
/// sunlit faces `FMad` shadowed in hard 16 x 16 blocks on NVIDIA (the module comment).
const FMA_SPLIT_ONLY: [u64; 1] = [0xab54_55fc_6abb_804f];

/// `LARP_FMA_SPLIT_ONLY`'s value as the programs kept split: [`FMA_SPLIT_ONLY`] when unset
/// (on by default), for an on word or `default`; none (the switch is off, `LARP_FMA_SPLIT`
/// says for every program) for an empty value or an off word; else the hashes between commas
/// or spaces (16 hex digits, `0x` or not; `default` among them adds that list). A word that
/// is neither names nothing.
fn split_only(value: Option<&str>) -> Option<Vec<u64>> {
    let Some(value) = value.map(str::trim) else {
        return Some(FMA_SPLIT_ONLY.to_vec());
    };
    if split_only_off(value) {
        return None;
    }
    if split_only_on(value) {
        return Some(FMA_SPLIT_ONLY.to_vec());
    }
    let mut kept = Vec::new();
    for word in value.split([',', ' ']).map(str::trim).filter(|w| !w.is_empty()) {
        let hex = word.strip_prefix("0x").unwrap_or(word);
        match u64::from_str_radix(hex, 16) {
            _ if word == "default" => kept.extend(FMA_SPLIT_ONLY),
            Ok(hash) if hex.len() == 16 => kept.push(hash),
            _ => {}
        }
    }
    Some(kept)
}

/// A trimmed `LARP_FMA_SPLIT_ONLY` that turns the switch off.
fn split_only_off(value: &str) -> bool {
    matches!(value, "" | "0" | "off" | "false" | "no")
}

/// A trimmed `LARP_FMA_SPLIT_ONLY` that asks for [`FMA_SPLIT_ONLY`], as unset does.
fn split_only_on(value: &str) -> bool {
    matches!(value, "1" | "on" | "true" | "yes")
}

/// What the shader cache's key holds for `LARP_FMA_SPLIT_ONLY` set to `value` (`None`:
/// unset): nothing where it is off, `1` for the default list however it is asked for (unset
/// or an on word), else the trimmed value. So the default and `=1` share their translations,
/// and every run with the switch off has the key of a run before the switch had a default.
pub fn fma_split_only_key(value: Option<&str>) -> Option<String> {
    match value.map(str::trim) {
        None => Some("1".into()),
        Some(v) if split_only_off(v) => None,
        Some(v) if split_only_on(v) => Some("1".into()),
        Some(v) => Some(v.into()),
    }
}

/// `LARP_SHIFTED_RAW` (on; `=0` turns it off): the address of an access through a raw view
/// that begins early as `Lower::shifted_raw` makes it (larp-more-better v0.4.1's
/// `shifted_raw`).
pub(super) fn shifted_raw() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_SHIFTED_RAW.get() {
        return on;
    }
    once!("LARP_SHIFTED_RAW")
}

/// `LARP_FAST_FP` (on since 1.4.1; `=0` turns it off): see the module comment (vodka's `FAST_FP` and `FAST_MUL_LEGACY`).
pub(super) fn fast_fp() -> bool {
    crate::emit::fast_fp()
}

/// Whether the maximum or minimum of `a` and `b` needs no two-zeros test
/// (`LARP_MINMAX_NONZERO=1`): one of them is a constant whose magnitude bits are not
/// all zero (a denormal or NaN counts), so the two are never both zeros.
pub(super) fn minmax_skips(m: &Module, a: V, b: V) -> bool {
    once!("LARP_MINMAX_NONZERO") && never_both_zero(m.float_k(a), m.float_k(b))
}

fn never_both_zero(a: Option<f32>, b: Option<f32>) -> bool {
    let nonzero = |k: Option<f32>| k.is_some_and(|k| k.to_bits() & 0x7FFF_FFFF != 0);
    nonzero(a) || nonzero(b)
}

/// `LARP_DXIL_EXACT=1`: see the module comment (one switch with `bitcode::opt::EXACT`).
pub(super) fn dxil_exact_on() -> bool {
    crate::emit::dxil_exact_on()
}

pub(super) fn bfe_native_on() -> bool {
    once!("LARP_BFE_NATIVE")
}

fn colour_guard_on() -> bool {
    once!("LARP_COLOUR_GUARD")
}

fn barrier_uav_on() -> bool {
    once!("LARP_BARRIER_UAV")
}

/// `CS_ShadowTileBalanceRTCost` (title build 1.0.2.1), by its hash (`by_hash::hash`): it
/// walks an index range whose loop ran toward the compute stage's 4,096 rounds; at 1,024
/// (four times what Darner's boat scene needed; 256 drew the same) an RTX 2080 Ti's
/// replayed frame took 0.88 ms less, picture unchanged (cafe, 2026-12-02).
const TILE_BALANCE: u64 = 0x7b2c_3c1d_b229_8f44;

/// The loop limit of the program `hash` of its own (`LARP_TILE_BALANCE_CAP`, [`cap_rounds`];
/// `1`: tiles were left without their ray-traced shadow work, as 16 x 16 staircases).
pub(super) fn own_loop_limit(hash: u64) -> Option<u32> {
    static LIMIT: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    let limit = *LIMIT.get_or_init(|| cap_rounds(dilih_core::env::var("LARP_TILE_BALANCE_CAP").ok().as_deref()));
    // (a program's limit by its own bound, `by_hash/loop_limits.rs`: never the tile balance's)
    limit.filter(|_| hash == TILE_BALANCE).or_else(|| crate::emit::by_hash::loop_limit_of(hash))
}

/// `LARP_TILE_BALANCE_CAP`'s rounds: unset or `0` none (the compute stage's 4,096); `1`
/// cafe's 1,024; another number that many (above 4,096 to test whether the stage's own
/// limit cuts the walk short: its range grows over a run).
fn cap_rounds(value: Option<&str>) -> Option<u32> {
    match value?.trim().parse::<u32>().ok()? {
        0 => None,
        1 => Some(1024),
        n => Some(n),
    }
}

/// The zero test a legacy product keeps ([`Lower::legacy_mul_lever`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ZeroTest {
    /// None: the plain product.
    Plain,
    /// The first factor alone (the second is finite), or the second alone.
    A,
    B,
    /// `min(|a|, |b|) == 0`.
    Min,
    /// The lowering's own two tests.
    Both,
}

/// What [`ZeroTest`] a legacy product of `a` and `b` takes: `neutral`, `finite`: the
/// switches; `fa`, `fb`: the factors are taken as finite; `ka`, `kb`: their constants.
/// The product differs from the plain one only where one factor is 0 and the other an
/// infinity or NaN (and in the sign of a zero), so two finite factors or a finite constant
/// other than 0 need no test, and one finite factor is the one to test.
fn zero_test(neutral: bool, finite: bool, (fa, ka): (bool, Option<f32>), (fb, kb): (bool, Option<f32>)) -> ZeroTest {
    let nonzero = |k: Option<f32>| k.is_some_and(|k| k != 0.0 && k.is_finite());
    let (fa, fb) = (finite && fa, finite && fb);
    if fa && fb || neutral && (nonzero(ka) || nonzero(kb)) {
        ZeroTest::Plain
    } else if fa {
        ZeroTest::A
    } else if fb {
        ZeroTest::B
    } else if neutral {
        ZeroTest::Min
    } else {
        ZeroTest::Both
    }
}

/// The largest magnitude a guarded colour export keeps: the largest 10-bit float (the
/// blue of R11G11B10), below the largest 11-bit float (65024) and half (65504), so one
/// bound serves every float target. The console keeps an overflow at the format's
/// largest; the host makes it an infinity, which the title's temporal passes and
/// exposure turn into NaNs that spread.
const HDR_MAX: f32 = 64512.0;

/// What the guard makes of a colour's bits: NaN 0, a magnitude past [`HDR_MAX`] held to it.
fn guarded_bits(bits: u32) -> u32 {
    let abs = bits & 0x7FFF_FFFF;
    if abs > 0x7F80_0000 {
        0
    } else if abs > HDR_MAX.to_bits() {
        bits & 0x8000_0000 | HDR_MAX.to_bits()
    } else {
        bits
    }
}

impl Lower<'_> {
    /// A console fused f32 multiply-add `a * b + c` (`v_fma_f32`, `v_fmaak_f32`,
    /// `v_fmamk_f32`, `v_fmac_f32`): with [`fma_split`], a multiply then an add, each
    /// rounded (no fast-math flags, so the driver keeps them apart); without, `FMad`. A
    /// program `LARP_NATIVE_FAST` names (`by_hash::native_fast_of`) keeps `FMad` with the split on.
    pub(super) fn fused(&mut self, a: V, b: V, c: V) -> V {
        if !fma_split() || crate::emit::by_hash::native_fast_of(crate::emit::by_hash::current_hash()) {
            return self.fmad(a, b, c);
        }
        let blk = self.cur;
        let m = self.s.m.bin(blk, Bin::Mul, a, b);
        let r = self.s.m.bin(blk, Bin::Add, m, c);
        if fast_fp() {
            // (`LARP_FAST_FP`: the pair keeps no flags, or the driver may fuse it again.)
            self.s.m.keep_strict(m);
            self.s.m.keep_strict(r);
        }
        r
    }

    /// [`Lower::bfe`] with DXIL's bit field extract: `[iu]bfe` takes width and offset
    /// mod 32, gives 0 for width 0 and `src >> offset` (arithmetic for `Ibfe`) where the
    /// field runs to or past bit 31, which is the hardware's rule. Only widths from 32 on
    /// differ (here every bit from the offset): the select takes the shift there.
    pub(super) fn bfe_native(&mut self, a: V, off: V, width: V, signed: bool) -> V {
        let c = self.cur;
        let (k31, k32) = (self.s.m.i32(31), self.s.m.i32(32));
        let off = self.s.m.bin(c, Bin::And, off, k31);
        let i32t = self.s.t.i32;
        let op = if signed { 51 } else { 52 };
        let field = self.s.op(c, "tertiary.i32", Attr::ReadNone, i32t, op, &[width, off, a]);
        let shifted = self.s.m.bin(c, if signed { Bin::AShr } else { Bin::LShr }, a, off);
        let full = self.s.m.cmp(c, pred::IUGE, width, k32);
        self.s.m.select(c, full, shifted, field)
    }

    /// `LARP_COLOUR_GUARD=1`: a float colour export as [`guarded_bits`] makes it; done on
    /// the bits, so a host compiler that takes floats as never NaN cannot fold it away.
    pub(super) fn colour_guard(&mut self, f: V) -> V {
        if !colour_guard_on() {
            return f;
        }
        if let Some(k) = self.s.m.float_k(f) {
            return self.s.m.f32(guarded_bits(k.to_bits()));
        }
        let c = self.cur;
        let bits = self.as_int(f);
        let mag = self.s.m.i32(0x7FFF_FFFF);
        let abs = self.s.m.bin(c, Bin::And, bits, mag);
        let inf = self.s.m.i32(0x7F80_0000);
        let nan = self.s.m.cmp(c, pred::IUGT, abs, inf);
        // (Unsigned on the magnitude's bits: the order of non-negative floats; a NaN is
        // past it too, which the select after this one takes.)
        let bound = self.s.m.i32(HDR_MAX.to_bits());
        let over = self.s.m.cmp(c, pred::IUGT, abs, bound);
        let sign_bit = self.s.m.i32(0x8000_0000);
        let sign = self.s.m.bin(c, Bin::And, bits, sign_bit);
        let big = self.s.m.bin(c, Bin::Or, sign, bound);
        let zero = self.s.m.i32(0);
        let r = self.s.m.select(c, over, big, bits);
        let r = self.s.m.select(c, nan, zero, r);
        self.as_float(r)
    }

    /// `LARP_LEGACY_NEUTRAL=1` / `LARP_LEGACY_FINITE=1`: the legacy product (0 × anything
    /// = +0) of `a` and `b` with fewer tests ([`zero_test`]); `None`: the lowering's own
    /// form. A zero may come out as -0 where the console gives +0.
    pub(super) fn legacy_mul_lever(&mut self, a: V, b: V) -> Option<V> {
        if legacy_mul_fast() {
            let c = self.cur;
            let m = self.s.m.bin(c, Bin::Mul, a, b);
            let zero = self.s.m.f32(0);
            let nan = self.s.m.cmp(c, pred::UNO, m, m);
            return Some(self.s.m.select(c, nan, zero, m));
        }
        let (neutral, finite) = (once!("LARP_LEGACY_NEUTRAL"), once!("LARP_LEGACY_FINITE"));
        if !neutral && !finite {
            return None;
        }
        let m = &self.s.m;
        let side = |x: V| (finite && m.assumed_finite(x, 8), m.float_k(x));
        let test = zero_test(neutral, finite, side(a), side(b));
        let c = self.cur;
        let tested = match test {
            ZeroTest::Both => return None,
            ZeroTest::Plain => return Some(self.s.m.bin(c, Bin::Mul, a, b)),
            ZeroTest::A => a,
            ZeroTest::B => b,
            ZeroTest::Min => {
                // (DXIL FMin of a NaN and a number is the number: a NaN beside a 0 tests as 0.)
                let f32t = self.s.t.f32;
                let aa = self.s.op(c, "unary.f32", Attr::ReadNone, f32t, 6, &[a]);
                let ab = self.s.op(c, "unary.f32", Attr::ReadNone, f32t, 6, &[b]);
                self.s.op(c, "binary.f32", Attr::ReadNone, f32t, 36, &[aa, ab])
            }
        };
        let m = self.s.m.bin(c, Bin::Mul, a, b);
        let zero = self.s.m.f32(0);
        let z = self.s.m.cmp(c, pred::OEQ, tested, zero);
        Some(self.s.m.select(c, z, zero, m))
    }
}

/// `LARP_LEGACY_MUL=fast` (read once; in `crate::SWITCHES`).
fn legacy_mul_fast() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| dilih_core::env::var("LARP_LEGACY_MUL").is_ok_and(|v| v.trim().eq_ignore_ascii_case("fast")))
}

/// `LARP_BARRIER_UAV=1`: the `s_barrier`s of a program that writes UAVs (`writes`) that
/// keep the UAV fence, as `(block, instruction)`; `None`: every one (the switch off, or no
/// UAV writes: the old rule decides). On the console `s_barrier` follows the waits that
/// make earlier memory accesses complete, so every barrier of a writing program got the
/// fence (a stall on device memory). One that no device memory access reaches without a
/// fenced barrier between (a groupshared reduction after the loads) orders nothing in device
/// memory. A read counts as much as a write: without the fence a load still in flight at the
/// barrier may return what another thread stores after it (a scan that reads `buf[i - s]`,
/// meets, then writes `buf[i]`); the waits a device memory barrier puts before the
/// console's `s_barrier` rule that out.
/// Barriers of `no_barrier` blocks are not emitted and clear nothing.
pub(super) fn uav_fences(p: &Program, writes: bool, no_barrier: &HashSet<usize>) -> Option<HashSet<(usize, usize)>> {
    (barrier_uav_on() && writes).then(|| needed(p, |b, _| !no_barrier.contains(&b)))
}

/// Whether `inst` reads, writes or atomically changes device memory (any buffer, image,
/// scalar or global/flat memory instruction; samples too: an image may be a UAV's memory).
fn touches_memory(inst: &Inst) -> bool {
    matches!(inst.fields, Fields::Image { .. } | Fields::Buffer { .. } | Fields::Smem { .. } | Fields::Flat { .. })
}

/// The emitted barriers that a device memory access reaches along some path without an
/// emitted barrier between.
fn needed(p: &Program, emitted: impl Fn(usize, usize) -> bool) -> HashSet<(usize, usize)> {
    let barrier = |b: usize, i: usize, inst: &Inst| {
        matches!(inst.fields, Fields::Sopp { .. }) && inst.name() == "s_barrier" && emitted(b, i)
    };
    // Whether a block ends with an access not fenced since.
    let walk = |b: usize, mut dirty: bool, mut at: Option<&mut HashSet<(usize, usize)>>| {
        for (i, inst) in p.blocks[b].insts.iter().enumerate() {
            if touches_memory(inst) {
                dirty = true;
            } else if barrier(b, i, inst) {
                if dirty && let Some(set) = at.as_deref_mut() {
                    set.insert((b, i));
                }
                dirty = false;
            }
        }
        dirty
    };
    let n = p.blocks.len();
    let mut dirty_in = vec![false; n];
    let mut changed = true;
    while changed {
        changed = false;
        for b in 0..n {
            if walk(b, dirty_in[b], None) {
                for s in p.blocks[b].exit.successors() {
                    if s < n && !dirty_in[s] {
                        dirty_in[s] = true;
                        changed = true;
                    }
                }
            }
        }
    }
    let mut out = HashSet::new();
    for b in 0..n {
        walk(b, dirty_in[b], Some(&mut out));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir;

    #[test]
    fn only_a_constant_off_zero_spares_the_minmax_test() {
        assert!(never_both_zero(Some(1.0), None));
        assert!(never_both_zero(None, Some(-0.5)));
        assert!(never_both_zero(Some(f32::from_bits(1)), None), "a denormal is no zero");
        assert!(never_both_zero(Some(f32::NAN), None));
        assert!(!never_both_zero(Some(0.0), None));
        assert!(!never_both_zero(Some(-0.0), Some(0.0)));
        assert!(!never_both_zero(None, None));
    }

    /// Every [`ZeroTest`] gives the legacy product (up to the sign of a zero) wherever its
    /// assumptions hold: factors taken as finite are finite.
    #[test]
    fn the_legacy_product_keeps_its_zero() {
        let legacy = |a: f32, b: f32| if a == 0.0 || b == 0.0 { 0.0 } else { a * b };
        let made = |t: ZeroTest, a: f32, b: f32| match t {
            ZeroTest::Plain => a * b,
            ZeroTest::A => if a == 0.0 { 0.0 } else { a * b },
            ZeroTest::B => if b == 0.0 { 0.0 } else { a * b },
            ZeroTest::Min => if a.abs().min(b.abs()) == 0.0 { 0.0 } else { a * b },
            ZeroTest::Both => legacy(a, b),
        };
        let same = |x: f32, y: f32| x == y || x.is_nan() && y.is_nan();
        let values = [0.0, -0.0, 1.0, -2.5, 1e-40, 3e38, f32::INFINITY, f32::NEG_INFINITY, f32::NAN];
        for neutral in [false, true] {
            for finite in [false, true] {
                for (a, b) in values.iter().flat_map(|&a| values.iter().map(move |&b| (a, b))) {
                    for (fa, fb) in [(false, false), (true, false), (false, true), (true, true)] {
                        if fa && !a.is_finite() || fb && !b.is_finite() {
                            continue;
                        }
                        for (ka, kb) in [(None, None), (Some(a), None), (None, Some(b))] {
                            let t = zero_test(neutral, finite, (fa, ka), (fb, kb));
                            let r = made(t, a, b);
                            assert!(same(r, legacy(a, b)), "{t:?} {a} {b}: {r}");
                        }
                    }
                }
            }
        }
        assert_eq!(zero_test(false, false, (true, Some(2.0)), (true, None)), ZeroTest::Both, "both switches off");
        assert_eq!(zero_test(true, false, (true, None), (true, None)), ZeroTest::Min, "finite off");
        assert_eq!(zero_test(false, true, (false, Some(2.0)), (true, None)), ZeroTest::B, "neutral off");
    }

    /// The hardware's bit field extract, as [`Lower::bfe`] writes it.
    fn hardware(a: u32, off: u32, width: u32, signed: bool) -> u32 {
        let off = off & 31;
        let shifted = if signed { ((a as i32) >> off) as u32 } else { a >> off };
        if width >= 32 {
            return shifted;
        }
        let r = shifted & ((1u32 << width) - 1);
        if !signed || width == 0 {
            return r;
        }
        (((r << (32 - width)) as i32) >> (32 - width)) as u32
    }

    /// DXIL `[iu]bfe` (the D3D11 rule) with [`Lower::bfe_native`]'s select for widths
    /// from 32 on.
    fn native(a: u32, off: u32, width: u32, signed: bool) -> u32 {
        let off = off & 31;
        let shifted = if signed { ((a as i32) >> off) as u32 } else { a >> off };
        if width >= 32 {
            return shifted;
        }
        let w = width & 31;
        if w == 0 {
            0
        } else if w + off < 32 {
            let left = 32 - w - off;
            if signed {
                (((a << left) as i32) >> (32 - w)) as u32
            } else {
                (a << left) >> (32 - w)
            }
        } else {
            shifted
        }
    }

    #[test]
    fn native_bit_fields_match_the_hardware() {
        for a in [0u32, 1, 0x8000_0000, 0xFFFF_FFFF, 0x1234_5678, 0xDEAD_BEEF, 0x7FFF_FFFF] {
            for off in [0u32, 1, 7, 15, 16, 31, 32, 33, 63] {
                for width in [0u32, 1, 5, 16, 17, 31, 32, 33, 64, 127] {
                    for signed in [false, true] {
                        assert_eq!(
                            native(a, off, width, signed),
                            hardware(a, off, width, signed),
                            "{a:#x} off {off} width {width} signed {signed}"
                        );
                    }
                }
            }
        }
    }

    /// The skip leaves out only a select whose test is false: two operands are zeros by
    /// their magnitude bits only where neither is a constant the skip takes.
    #[test]
    fn the_minmax_skip_changes_no_result() {
        let values = [0.0f32, -0.0, f32::from_bits(1), f32::from_bits(0x8000_0001), 1.0, -1.0, f32::INFINITY, f32::NAN, -f32::NAN];
        for a in values {
            for b in values {
                let zeros = (a.to_bits() | b.to_bits()) & 0x7FFF_FFFF == 0;
                for (ka, kb) in [(Some(a), None), (None, Some(b)), (Some(a), Some(b))] {
                    assert!(!(never_both_zero(ka, kb) && zeros), "{a} {b}");
                }
            }
        }
    }

    #[test]
    fn a_colour_export_is_held_to_what_every_float_target_keeps() {
        let colour = |x: f32| f32::from_bits(guarded_bits(x.to_bits()));
        assert_eq!(colour(1.5), 1.5);
        assert_eq!(colour(-2.0), -2.0);
        assert_eq!(colour(HDR_MAX), HDR_MAX);
        assert_eq!(colour(65500.0), HDR_MAX);
        assert_eq!(colour(f32::INFINITY), HDR_MAX);
        assert_eq!(colour(f32::NEG_INFINITY), -HDR_MAX);
        assert_eq!(colour(-1e30), -HDR_MAX);
        assert_eq!(guarded_bits(f32::NAN.to_bits()), 0);
        assert_eq!(guarded_bits(0xFFC0_0001), 0);
        assert_eq!(guarded_bits(0x8000_0000), 0x8000_0000, "-0 stays");
        assert_eq!(guarded_bits(1), 1, "denormals stay");
        // The largest 10-bit float, under the largest 11-bit float and half.
        assert_eq!(2f32.powi(15) * (1.0 + 31.0 / 32.0), HDR_MAX);
        assert!(HDR_MAX < 2f32.powi(15) * (1.0 + 63.0 / 64.0));
    }

    const S_BARRIER: u32 = 0xBF8A_0000;
    const S_ENDPGM: u32 = 0xBF81_0000;
    // `buffer_store_dword v0, off, s[0:3], 0`
    const STORE: [u32; 2] = [0xE070_0000, 0x8000_0000];
    // `buffer_load_dword v0, off, s[0:3], 0`
    const LOAD: [u32; 2] = [0xE030_0000, 0x8000_0000];

    fn build(words: &[u32]) -> Program {
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        ir::build(&bytes, false, 4).expect("ir::build")
    }

    fn barriers(p: &Program) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for (b, blk) in p.blocks.iter().enumerate() {
            for (i, inst) in blk.insts.iter().enumerate() {
                if inst.name() == "s_barrier" {
                    out.push((b, i));
                }
            }
        }
        out
    }

    #[test]
    fn uav_fence_only_after_a_write() {
        let mut w = vec![S_BARRIER];
        w.extend(STORE);
        w.extend([S_BARRIER, S_BARRIER, S_ENDPGM]);
        let p = build(&w);
        let at = barriers(&p);
        let set = needed(&p, |_, _| true);
        assert_eq!(at.len(), 3);
        assert!(!set.contains(&at[0]));
        assert!(set.contains(&at[1]));
        assert!(!set.contains(&at[2]));
    }

    /// A scan in device memory: read `buf[i - s]`, meet, write `buf[i]`. Without the fence the
    /// read may still be in flight when another thread's write lands.
    #[test]
    fn a_read_another_thread_overwrites_keeps_its_fence() {
        let mut w = LOAD.to_vec();
        w.push(S_BARRIER);
        w.extend(STORE);
        w.extend([S_BARRIER, S_BARRIER, S_ENDPGM]);
        let p = build(&w);
        let at = barriers(&p);
        let set = needed(&p, |_, _| true);
        assert_eq!(at.len(), 3);
        assert!(set.contains(&at[0]), "the read before the write");
        assert!(set.contains(&at[1]));
        assert!(!set.contains(&at[2]), "nothing in between");
    }

    #[test]
    fn a_loop_carries_the_write_back_to_its_barrier() {
        // `s_mov_b32 s0, 0`, then a loop: barrier, store, branch back.
        let mut w = vec![0xBE80_0380, S_BARRIER];
        w.extend(STORE);
        w.extend([0xBF85_0000 | (-4i16 as u16 as u32), S_ENDPGM]);
        let p = build(&w);
        let at = barriers(&p);
        assert!(needed(&p, |_, _| true).contains(&at[0]), "the back edge must fence");
    }

    #[test]
    fn a_barrier_left_out_clears_nothing() {
        let mut w = STORE.to_vec();
        w.extend([S_BARRIER, S_BARRIER, S_ENDPGM]);
        let p = build(&w);
        let at = barriers(&p);
        let first = at[0];
        let set = needed(&p, |b, i| (b, i) != first);
        assert!(set.contains(&at[1]));
        assert!(!set.contains(&first));
    }

    /// Every DXBC container in the file `LARP_BOOK` names (a local shader book; nothing of
    /// it is kept) translated as on a 32-lane host and checked by `dxil.dll`: counts per
    /// outcome. Run once with the `LARP_*` switches unset and once with them `1`; the
    /// validated counts must match.
    #[test]
    #[ignore = "needs LARP_BOOK and dxil.dll"]
    fn the_book_validates_with_the_levers() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let path = dilih_core::env::var_os("LARP_BOOK").expect("LARP_BOOK");
        let data = std::fs::read(path).expect("the book");
        let mut seen = HashSet::new();
        let containers: Vec<&[u8]> = (0..data.len().saturating_sub(4))
            .filter(|&at| &data[at..at + 4] == b"DXBC")
            .filter_map(|at| {
                let size = crate::Container::parse(&data[at..]).ok()?.size;
                Some(&data[at..at + size])
            })
            .filter(|c| seen.insert(*c))
            .collect();
        crate::emit::set_host_max_wave(32);
        let dll = crate::emit::validator::Validator::default_path();
        let [next, translated, valid, invalid] = std::array::from_fn::<_, 4, _>(|_| AtomicUsize::new(0));
        // (offset in the book, digest of the translation), for `LARP_BOOK_DIGESTS`
        let digests = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    let mut v = crate::emit::validator::Validator::load(dll.as_deref()).expect("dxil.dll");
                    while let Some(c) = containers.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let Ok(mut shader) = crate::emit::translate(c) else { continue };
                        translated.fetch_add(1, Ordering::Relaxed);
                        let mut h = std::hash::DefaultHasher::new();
                        std::hash::Hash::hash(&shader.dxil, &mut h);
                        digests.lock().unwrap().push((c.as_ptr() as usize - data.as_ptr() as usize, std::hash::Hasher::finish(&h)));
                        match v.validate(&mut shader.dxil) {
                            Ok(()) => valid.fetch_add(1, Ordering::Relaxed),
                            Err(_) => invalid.fetch_add(1, Ordering::Relaxed),
                        };
                    }
                });
            }
        });
        // Digests to compare two runs by: the programs a switch changes.
        if let Some(out) = dilih_core::env::var_os("LARP_BOOK_DIGESTS") {
            let mut d = digests.into_inner().unwrap();
            d.sort_unstable();
            let text: String = d.iter().map(|(at, h)| format!("{at} {h:016x}\n")).collect();
            std::fs::write(out, text).expect("digests");
        }
        let switches: Vec<String> = crate::SWITCHES
            .iter()
            .filter_map(|n| dilih_core::env::var(n).ok().map(|v| format!("{n}={v}")))
            .collect();
        println!(
            "book: {} containers, {} translated, {} validated, {} invalid; switches {switches:?}",
            containers.len(),
            translated.into_inner(),
            valid.into_inner(),
            invalid.into_inner()
        );
    }

    #[test]
    fn off_or_no_writes_leaves_it_to_the_old_rule() {
        let p = build(&[S_BARRIER, S_ENDPGM]);
        assert!(uav_fences(&p, false, &HashSet::new()).is_none());
    }

    #[test]
    fn the_tile_balance_cap_reads_rounds() {
        assert_eq!(cap_rounds(None), None);
        assert_eq!(cap_rounds(Some("0")), None);
        assert_eq!(cap_rounds(Some("1")), Some(1024));
        assert_eq!(cap_rounds(Some("65536")), Some(65536));
        assert_eq!(cap_rounds(Some("x")), None);
    }

    /// The `FMad`s (`dx.op.tertiary.f32`) and the DXIL of a compute program that loads its
    /// four root constants into v1..v4, runs `body` and stores v1, lowered with
    /// `LARP_FMA_SPLIT` on (`split`) or off.
    fn fmads_of(body: &[u32], split: bool) -> (usize, Vec<u8>) {
        use crate::native::{ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource};
        use crate::{io, resource, structure};
        let mut words = vec![
            0xBE85_0380, // s_mov_b32 s5, 0
            0xF408_0202, // s_load_dwordx4 s[8:11], s[4:5], 0
            0xFA00_0000,
            0x7E02_0200, // v_mov_b32 v1, s0
            0x7E04_0201, // v_mov_b32 v2, s1
            0x7E06_0202, // v_mov_b32 v3, s2
            0x7E08_0203, // v_mov_b32 v4, s3
        ];
        words.extend_from_slice(body);
        words.extend([0xE070_0000, 0x8002_0100, S_ENDPGM]); // buffer_store_dword v1, off, s[8:11], 0
        let row = |root, sgprs, user_data, slot| RootParam { root, table_offset_dwords: 0, sgprs, base_register: 0, user_data, slot };
        let native = NativeProgram {
            stage: HwStage::Cs,
            wave64: false,
            vgprs: 8,
            layout: vec![row(RootType::Constants, 4, 0, 0), row(RootType::Table, 1, 4, 1)],
            used: vec![UsedResource {
                kind: ResourceType::Uav,
                root: RootType::Table,
                table_offset_dwords: 0,
                lower_bound: 0,
                stride: 0,
                dwords: 4,
                user_data: 4,
                slot: 1,
            }],
            io: StageIo::Cs(ComputeIo { rsrc2: 5 << 1, threads: [1, 1, 1] }),
            code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
            postfx: Vec::new(),
        };
        let p = ir::build(&native.code, false, native.vgprs).expect("ir::build");
        let st = structure::structure(&p).expect("structure");
        let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
        let io = io::raise(&p, &native).expect("io::raise");
        let parts = super::super::Parts {
            native: &native,
            p: &p,
            st: &st,
            io: &io,
            res: &res,
            inputs: Vec::new(),
            outputs: Vec::new(),
            prims: Vec::new(),
            mesh_stride: 0,
        };
        // `LARP_FAST_FP` off (on by default since 1.4.1): it gives `v_mad_f32`'s multiply and
        // add `fast` flags, which the split's pair keeps off.
        let was = TEST_FMA_SPLIT.replace(Some(split));
        let was_fast = crate::emit::TEST_FAST_FP.replace(Some(false));
        let (lowered, ops) = crate::emit::shader::recording(|| super::super::lower(&parts).expect("lower"));
        crate::emit::TEST_FAST_FP.set(was_fast);
        TEST_FMA_SPLIT.set(was);
        (ops.iter().filter(|op| *op == "tertiary.f32").count(), lowered.dxil)
    }

    /// `LARP_FMA_SPLIT_ONLY`: unset or an on word is the one program of the squares; an off
    /// word or the empty value turns it off; a list is its hashes, and a list of none of them
    /// splits nothing. The cache's key holds one text for each of those.
    #[test]
    fn the_split_only_list_reads_hashes() {
        for off in [Some(""), Some("0"), Some(" off ")] {
            assert_eq!(split_only(off), None, "{off:?}");
            assert_eq!(fma_split_only_key(off), None, "{off:?}");
        }
        assert_eq!(split_only(None), Some(FMA_SPLIT_ONLY.to_vec()));
        for on in [None, Some("1"), Some(" on ")] {
            assert_eq!(fma_split_only_key(on).as_deref(), Some("1"), "{on:?}");
        }
        assert_eq!(fma_split_only_key(Some(" c7feccae4e01e454 ")).as_deref(), Some("c7feccae4e01e454"));
        assert_eq!(split_only(Some("1")), Some(vec![0xab54_55fc_6abb_804f]));
        assert_eq!(split_only(Some("on")), Some(FMA_SPLIT_ONLY.to_vec()));
        assert_eq!(
            split_only(Some("c7feccae4e01e454, 0xBC6CA78D5425C179 default")),
            Some(vec![0xc7fe_ccae_4e01_e454, 0xbc6c_a78d_5425_c179, 0xab54_55fc_6abb_804f])
        );
        assert_eq!(split_only(Some("none")), Some(vec![]));
        assert_eq!(split_only(Some("ab5455fc")), Some(vec![]), "a short hash names nothing");
    }

    #[test]
    fn fused_multiply_adds_split_into_a_multiply_and_an_add() {
        let fma = [0xD54B_0001, 0x040E_0501]; // v_fma_f32 v1, v1, v2, v3
        let fmac = [0x5602_0702]; // v_fmac_f32 v1, v2, v3
        for body in [&fma[..], &fmac[..]] {
            let (on, on_dxil) = fmads_of(body, true);
            let (off, off_dxil) = fmads_of(body, false);
            assert_eq!((on, off), (0, 1), "{body:x?}: FMads with the split on and off");
            assert_ne!(on_dxil, off_dxil, "{body:x?}");
        }
        // `v_mad_f32` was a multiply and an add before: the switch leaves it alone.
        let mad = [0xD541_0001, 0x040E_0501]; // v_mad_f32 v1, v1, v2, v3
        let (on, on_dxil) = fmads_of(&mad, true);
        let (off, off_dxil) = fmads_of(&mad, false);
        assert_eq!((on, off), (0, 0));
        assert_eq!(on_dxil, off_dxil);
        // Split, `v_fma_f32` is exactly that multiply and add.
        assert_eq!(fmads_of(&fma, true).1, on_dxil);
    }

    /// `LARP_NATIVE_FAST`: a program of `by_hash/native_fast.rs` keeps `FMad` with the split on,
    /// byte for byte the split-off translation; with the switch off, or for any other program,
    /// or with its rules left out (`LARP_NATIVE_RULES`), the translation is the split one, byte
    /// for byte.
    #[test]
    fn native_fast_keeps_the_listed_programs_multiply_adds_fused() {
        use crate::emit::by_hash::{NativeRules, enter_hash, with_native_fast, with_native_rules};
        const LISTED: u64 = 0x1250_dc06_56b3_c091; // RTShadowTrace32TemporalHQ_Tiled
        const OTHER: u64 = 0x0a5d_4f90_47b3_dce4; // CS_IrradianceCache_IntegrateIrradianceSH
        let fma = [0xD54B_0001, 0x040E_0501]; // v_fma_f32 v1, v1, v2, v3
        let fmac = [0x5602_0702]; // v_fmac_f32 v1, v2, v3
        let mad = [0xD541_0001, 0x040E_0501]; // v_mad_f32 v1, v1, v2, v3
        for body in [&fma[..], &fmac[..], &mad[..]] {
            let split = fmads_of(body, true);
            let unsplit = fmads_of(body, false);
            let of = |h: u64, on: bool| {
                let _h = enter_hash(h);
                with_native_fast(on, || fmads_of(body, true))
            };
            assert_eq!(of(LISTED, true), unsplit, "{body:x?}: listed, on");
            assert_eq!(of(LISTED, false), split, "{body:x?}: listed, off");
            assert_eq!(of(OTHER, true), split, "{body:x?}: not listed");
            assert_eq!(of(0, true), split, "{body:x?}: no program");
            with_native_rules(NativeRules::None, || assert_eq!(of(LISTED, true), split, "{body:x?}: rules left out"));
            // With the split off nothing differs.
            let _h = enter_hash(LISTED);
            assert_eq!(with_native_fast(true, || fmads_of(body, false)), unsplit, "{body:x?}: split off");
        }
        let _h = enter_hash(LISTED);
        assert_eq!(with_native_fast(true, || fmads_of(&fma, true)).0, 1);
    }
}

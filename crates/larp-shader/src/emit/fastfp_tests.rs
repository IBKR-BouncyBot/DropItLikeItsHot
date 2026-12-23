//! `LARP_FAST_FP` (`levers::fast_fp`, `bitcode::fastfp`): each lowering with the switch on,
//! and the translation with it off the same, byte for byte, as 1.4.1's. A module of its own,
//! built only for tests and left out of `crate::sources` (tests/sources.rs): it changes no
//! kept translation's key.

use super::{Lowered, Parts, lower};
use crate::emit::TEST_FAST_FP;
use crate::native::{ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource};
use crate::{io, ir, resource, structure};

const S_ENDPGM: u32 = 0xBF81_0000;
/// Operands: VGPR `n` is `256 + n`; inline constants 0, 0.5, 1.0, 2.0.
const V1: u16 = 257;
const V2: u16 = 258;
const V3: u16 = 259;
const K0: u16 = 128;
const KHALF: u16 = 240;
const K1: u16 = 242;
const K2: u16 = 244;

/// VOP1 `op vdst, src0`.
const fn vop1(op: u16, vdst: u8, src0: u16) -> u32 {
    0x7E00_0000 | (vdst as u32) << 17 | (op as u32) << 9 | (src0 as u32 & 0x1FF)
}

/// VOP2 `op vdst, src0, vsrc1` (`vsrc1` a VGPR number).
const fn vop2(op: u16, vdst: u8, src0: u16, vsrc1: u8) -> u32 {
    (op as u32) << 25 | (vdst as u32) << 17 | (vsrc1 as u32) << 9 | (src0 as u32 & 0x1FF)
}

/// VOP3 `op vdst, src0, src1, src2`.
const fn vop3(op: u16, vdst: u8, s0: u16, s1: u16, s2: u16) -> [u32; 2] {
    [0xD400_0000 | (op as u32) << 16 | vdst as u32, (s0 as u32 & 0x1FF) | (s1 as u32 & 0x1FF) << 9 | (s2 as u32 & 0x1FF) << 18]
}

/// VOPC `op vcc, src0, vsrc1`.
const fn vopc(op: u16, src0: u16, vsrc1: u8) -> u32 {
    0x7C00_0000 | (op as u32) << 17 | (vsrc1 as u32) << 9 | (src0 as u32 & 0x1FF)
}

const ADD: u16 = 0x003;
const SUB: u16 = 0x004;
const MUL_LEGACY: u16 = 0x007;
const MUL: u16 = 0x008;
const MIN: u16 = 0x00F;
const MAX: u16 = 0x010;
const FMAC: u16 = 0x02B;
const PKRTZ: u16 = 0x02F;
const CVT_F16: u16 = 0x00A;
const LOG: u16 = 0x027;
const RCP: u16 = 0x02A;
const SIN: u16 = 0x035;
const COS: u16 = 0x036;
const CMP_CLASS: u16 = 0x088;
const MAD: u16 = 0x141;
const FMA: u16 = 0x14B;
const MED3: u16 = 0x157;

/// The compute program [`lowered`] lowers: its four root constants in v1..v4, `body`, v1 stored.
pub(super) fn native(body: &[u32]) -> NativeProgram {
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
    NativeProgram {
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
    }
}

/// The DXIL and the `dx.op`s of a compute program that loads its four root constants into
/// v1..v4, runs `body` and stores v1, with `LARP_FAST_FP` on (`fast`) or off. The switches
/// turned on by default after it are off unless the test sets one
/// (`levers::before_candidates_2`): these tests are about this switch.
fn lowered(body: &[u32], fast: bool) -> (Vec<u8>, Vec<String>) {
    super::levers::before_candidates_2(|| lowered_now(body, fast))
}

/// [`lowered`] with every other switch as the run has it.
fn lowered_now(body: &[u32], fast: bool) -> (Vec<u8>, Vec<String>) {
    let native = native(body);
    let p = ir::build(&native.code, false, native.vgprs).expect("ir::build");
    let st = structure::structure(&p).expect("structure");
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
    let io = io::raise(&p, &native).expect("io::raise");
    let parts = Parts {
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
    // The clean-up passes of 1.4 (`LARP_VODKA_PASSES=0`; vodka's are on by default since
    // 1.4.1), so that off is 1.4.1's translation and on differs by this switch alone.
    let was = TEST_FAST_FP.replace(Some(fast));
    let was_passes = crate::emit::TEST_SHADER_OPT.replace(Some(crate::emit::bitcode::opt::DEFAULT));
    let (out, ops): (Lowered, _) = crate::emit::shader::recording(|| lower(&parts).expect("lower"));
    crate::emit::TEST_SHADER_OPT.set(was_passes);
    TEST_FAST_FP.set(was);
    (out.dxil, ops)
}

fn count(ops: &[String], name: &str) -> usize {
    ops.iter().filter(|o| *o == name).count()
}

/// The programs [`OFF_1_4_1`] was taken of: one of each lowering the switch changes, then
/// `RANDOM` random sequences of float operations.
pub(super) fn programs() -> Vec<Vec<u32>> {
    let mut out: Vec<Vec<u32>> = vec![
        vec![vop2(ADD, 1, V1, 2)],
        vec![vop2(SUB, 1, V1, 2), vop2(MUL, 1, V1, 3)],
        vec![vop2(MAX, 1, V1, 2)],
        vec![vop2(MIN, 1, K1, 2)],
        vop3(MED3, 1, V1, K0, K1).to_vec(),
        vop3(MED3, 1, KHALF, V1, K2).to_vec(),
        vop3(MED3, 1, V1, V2, V3).to_vec(),
        vec![vop1(SIN, 1, V1)],
        vec![vop1(COS, 1, V1)],
        vec![vop1(CVT_F16, 1, V1)],
        vec![vop2(PKRTZ, 1, V1, 2)],
        vec![vop2(MUL_LEGACY, 1, V1, 2)],
        vec![vop1(RCP, 2, V2), vop2(MUL_LEGACY, 1, V1, 2)],
        vec![vop1(LOG, 2, V2), vop2(MUL_LEGACY, 1, V1, 2)],
        vec![vopc(CMP_CLASS, V1, 2), vop2(MUL_LEGACY, 1, V1, 2)],
        vop3(FMA, 1, V1, V2, V3).to_vec(),
        vec![vop2(FMAC, 1, V2, 3)],
        vop3(MAD, 1, V1, V2, V3).to_vec(),
    ];
    // xorshift64*, seeded: the same programs every run.
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = |n: u64| {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        state.wrapping_mul(0x2545_F491_4F6C_DD1D) % n
    };
    for _ in 0..RANDOM {
        let mut body = Vec::new();
        for _ in 0..1 + next(10) {
            let reg = |r: u64| (r % 4 + 1) as u8;
            let d = reg(next(4));
            let src = |r: u64| -> u16 { [V1, V2, V3, 260, K0, KHALF, K1, K2][r as usize] };
            let (a, b, c) = (src(next(8)), reg(next(4)), src(next(4)));
            match next(14) {
                0 => body.push(vop2(ADD, d, a, b)),
                1 => body.push(vop2(SUB, d, a, b)),
                2 => body.push(vop2(MUL, d, a, b)),
                3 => body.push(vop2(MUL_LEGACY, d, a, b)),
                4 => body.push(vop2(MIN, d, a, b)),
                5 => body.push(vop2(MAX, d, a, b)),
                6 => body.extend(vop3(MED3, d, a, 256 + u16::from(b), c)),
                7 => body.extend(vop3(FMA, d, a, 256 + u16::from(b), c)),
                8 => body.extend(vop3(MAD, d, a, 256 + u16::from(b), c)),
                9 => body.push(vop2(FMAC, d, a, b)),
                10 => body.push(vop1(RCP, d, a)),
                11 => body.push(vop1(if next(2) == 0 { SIN } else { COS }, d, a)),
                12 => body.push(vop1(CVT_F16, d, a)),
                _ => body.push(vop1(LOG, d, a)),
            }
        }
        out.push(body);
    }
    out
}

const RANDOM: usize = 64;

/// FNV-1a, 64 bits: a digest that stays the same from one Rust release to the next.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3))
}

/// [`programs`]' DXIL digests ([`fnv`], in decimal) as 1.4.1 (origin/rel/1.4.1, 2193745bf) translates
/// them: the switch off must give these. (A later change to the translator that changes
/// these programs on purpose takes its own digests here.)
const OFF_1_4_1: &[u64] = &[
    7534500912163887321, 8539640880985054085, 8330357662227963451, 12309190077053011375,
    17309194020346251042, 17311086873124368389, 11309617963798696192, 8841811931114670773,
    17199672702814525800, 11576969410553535611, 380129095843236184, 17329267918261834469,
    11230153453945513844, 7396407640166410055, 9423116628456287522, 197938037734028972,
    5641856703887910574, 197938037734028972, 15051289251077634292, 10072471019607888279,
    8984771686104764149, 8370383205535542861, 7604922090017937303, 10523099243787768651,
    7795397032132282694, 3677320442900373715, 7782164396211565969, 17739619605169442892,
    1074857475685167180, 11388904149831021476, 14425714621022528809, 8616842279477996359,
    5794685497446643972, 325465588187348676, 3513120128329056493, 7132609912205325552,
    15797159939902808457, 18420265457496925996, 10637200932308659015, 11775932204008627866,
    2726235877976160603, 16167692341096817242, 3481909366263293304, 1798305141147587329,
    11900524704499161308, 11991854743153288361, 13480816100868594385, 8422366657351252933,
    14795552583834055417, 2778541207150770246, 12708200544067458799, 8442752539899735827,
    6384550077013441686, 7717324036849347032, 8801779169801741566, 14259296206023758513,
    13339758438616047419, 419244088388731821, 11137446520599268298, 7885987120030277879,
    2082155376365292707, 17241295375067916401, 12426202170816115190, 2295069970619568625,
    13474593887755213846, 3449543779249652781, 234683468012862682, 17274034090542456927,
    8982629779384723327, 14052627038536509251, 653554439071863757, 7420575193593144560,
    2398346957369591196, 15656919266340067806, 3569984102334794322, 16190607597346245268,
    11865737597302125128, 6085783879361598091, 9238206274162205839, 2776333735913618990,
    1951546781500751409, 12276896062798180633,
];

#[test]
fn off_translates_as_1_4_1() {
    let digests: Vec<u64> = programs().iter().map(|b| fnv(&lowered(b, false).0)).collect();
    if std::env::var_os("FASTFP_TESTS_PRINT").is_some() {
        println!("{}", digests.iter().map(|d| format!("{d},")).collect::<Vec<_>>().join("\n"));
    }
    assert_eq!(digests, OFF_1_4_1);
}

#[test]
fn every_program_translates_with_it_on() {
    for body in programs() {
        let (off, _) = lowered(&body, false);
        let (on, _) = lowered(&body, true);
        assert!(!on.is_empty() && !off.is_empty());
    }
}

#[test]
fn plain_arithmetic_takes_the_fast_flags() {
    let body = [vop2(ADD, 1, V1, 2)];
    assert_ne!(lowered(&body, true).0, lowered(&body, false).0);
    // `v_mad_f32`'s multiply and add, unfused on the console: fast, as in vodka.
    let mad = vop3(MAD, 1, V1, V2, V3);
    assert_ne!(lowered(&mad, true).0, lowered(&mad, false).0);
}

#[test]
fn the_fma_split_keeps_no_flags() {
    for body in [vop3(FMA, 1, V1, V2, V3).to_vec(), vec![vop2(FMAC, 1, V2, 3)]] {
        let (on, on_ops) = lowered(&body, true);
        let (off, _) = lowered(&body, false);
        assert_eq!(count(&on_ops, "tertiary.f32"), 0, "{body:x?}");
        assert_eq!(on, off, "{body:x?}: the split multiply and add took flags");
    }
}

#[test]
fn max_and_min_skip_the_two_zeros_test() {
    for body in [[vop2(MAX, 1, V1, 2)], [vop2(MIN, 1, V1, 2)]] {
        let (on, on_ops) = lowered(&body, true);
        let (off, off_ops) = lowered(&body, false);
        assert_eq!((count(&on_ops, "binary.f32"), count(&off_ops, "binary.f32")), (1, 1));
        assert!(on.len() < off.len(), "{body:x?}: {} vs {}", on.len(), off.len());
    }
}

#[test]
fn narrowing_to_16_bits_is_one_legacy_conversion() {
    let (_, on) = lowered(&[vop1(CVT_F16, 1, V1)], true);
    let (_, off) = lowered(&[vop1(CVT_F16, 1, V1)], false);
    assert_eq!((count(&on, "legacyF32ToF16"), count(&off, "legacyF32ToF16")), (1, 0));
    let (_, on) = lowered(&[vop2(PKRTZ, 1, V1, 2)], true);
    assert_eq!(count(&on, "legacyF32ToF16"), 2);
}

#[test]
fn med3_is_a_clamp_or_a_median_without_the_nan_test() {
    // med3(x, 0, 1): saturate.
    let (_, on) = lowered(&vop3(MED3, 1, V1, K0, K1), true);
    assert_eq!((count(&on, "unary.f32"), count(&on, "binary.f32")), (1, 0));
    // med3(0.5, x, 2): max then min.
    let (_, on) = lowered(&vop3(MED3, 1, KHALF, V1, K2), true);
    assert_eq!((count(&on, "unary.f32"), count(&on, "binary.f32")), (0, 2));
    // Three variables: min, max, min, max; the exact form takes a fifth for NaN.
    let (on, on_ops) = lowered(&vop3(MED3, 1, V1, V2, V3), true);
    let (off, off_ops) = lowered(&vop3(MED3, 1, V1, V2, V3), false);
    assert_eq!((count(&on_ops, "binary.f32"), count(&off_ops, "binary.f32")), (4, 5));
    assert!(on.len() < off.len());
}

#[test]
fn sine_and_cosine_skip_the_exact_tests() {
    for op in [SIN, COS] {
        let (_, on) = lowered(&[vop1(op, 1, V1)], true);
        let (_, off) = lowered(&[vop1(op, 1, V1)], false);
        // round_ne and the function; the exact form takes `fabs` for the half/quarter turn.
        assert_eq!((count(&on, "unary.f32"), count(&off, "unary.f32")), (2, 3));
    }
}

#[test]
fn legacy_multiply_is_a_plain_product_unless_guarded() {
    let plain = |legacy: &[u32], mul: &[u32]| lowered(legacy, true).0 == lowered(mul, true).0;
    assert!(plain(&[vop2(MUL_LEGACY, 1, V1, 2)], &[vop2(MUL, 1, V1, 2)]));
    // A reciprocal or a logarithm as a factor may be an infinity: the legacy rule stays
    // (vodka's water foam fix).
    for first in [vop1(RCP, 2, V2), vop1(LOG, 2, V2)] {
        assert!(!plain(&[first, vop2(MUL_LEGACY, 1, V1, 2)], &[first, vop2(MUL, 1, V1, 2)]));
    }
    // So in a program that tests a float's class.
    let class = vopc(CMP_CLASS, V1, 2);
    assert!(!plain(&[class, vop2(MUL_LEGACY, 1, V1, 2)], &[class, vop2(MUL, 1, V1, 2)]));
}

/// `LARP_DENOISER_EXACT_MUL` (on by default): in the denoisers larp-more-better keeps on its
/// exact multiply (here `CS_Disocclusion`, `CS_UpdateHistory` and the sun shadow mask's
/// `CS_DenoiseShadowMaskLDSPacked`) a legacy multiply of two values the program reads keeps the
/// console's guard under `LARP_FAST_FP`; `=0` gives them the plain product as before, and any
/// other program has the plain product either way. Off, the translation is the one from before
/// the switch, and the rules digest of every program is too.
#[test]
fn denoisers_keep_the_consoles_legacy_multiply() {
    use crate::emit::by_hash::{TEST_DENOISER_EXACT_MUL, denoiser_exact_mul_of, enter_hash};
    const OTHER: u64 = 0x0123_4567_89ab_cdef;
    let sound = [0x488b_12f5_81b3_7bfc, 0x6fad_2980_c277_4c90, 0x0ea6_fac3_8d09_6770];
    let with = |hash: u64, on: bool, fast: bool, body: &[u32]| {
        let _hash = enter_hash(hash);
        let was = TEST_DENOISER_EXACT_MUL.replace(Some(on));
        let dxil = lowered(body, fast).0;
        TEST_DENOISER_EXACT_MUL.set(was);
        dxil
    };
    let (legacy, mul) = ([vop2(MUL_LEGACY, 1, V1, 2)], [vop2(MUL, 1, V1, 2)]);
    for h in sound {
        assert_ne!(with(h, true, true, &legacy), with(h, true, true, &mul), "{h:016x}: guarded");
        assert_eq!(with(h, false, true, &legacy), with(h, false, true, &mul), "{h:016x}: =0, the plain product");
        assert_eq!(with(h, false, true, &legacy), with(0, true, true, &legacy), "{h:016x}: =0, as before the switch");
        // Without `LARP_FAST_FP` the multiply is the guarded one anyway; the switch changes nothing.
        assert_eq!(with(h, true, false, &legacy), with(h, false, false, &legacy), "{h:016x}: fast fp off");
        let only = |on: bool, fast: bool| {
            let was = (TEST_DENOISER_EXACT_MUL.replace(Some(on)), crate::emit::TEST_FAST_FP.replace(Some(fast)));
            let r = denoiser_exact_mul_of(h);
            TEST_DENOISER_EXACT_MUL.set(was.0);
            crate::emit::TEST_FAST_FP.set(was.1);
            r
        };
        assert_eq!((only(true, true), only(false, true), only(true, false)), (true, false, false), "{h:016x}: keyed only when it acts");
    }
    assert_eq!(with(OTHER, true, true, &legacy), with(OTHER, true, true, &mul), "another program: the plain product");
    assert_eq!(with(OTHER, true, true, &legacy), with(OTHER, false, true, &legacy), "another program: the switch changes nothing");
    let was = (TEST_DENOISER_EXACT_MUL.replace(Some(true)), crate::emit::TEST_FAST_FP.replace(Some(true)));
    assert!(!denoiser_exact_mul_of(OTHER) && !denoiser_exact_mul_of(0));
    TEST_DENOISER_EXACT_MUL.set(was.0);
    crate::emit::TEST_FAST_FP.set(was.1);
}

/// `LARP_LMB_FLM3` in a program that tests a float's class: held back (the translation of a
/// run without the pass) with `LARP_LMB_FLM3_CLASS=0`; on (the default), it makes the legacy product of
/// two values the program reads the plain product; a factor that may be an infinity keeps
/// its guard with it too.
#[test]
fn flm3_reaches_a_program_with_a_class_test_only_when_asked() {
    use crate::emit::bitcode::opt::lmb;
    let with = |passes: u8, class: bool, body: &[u32]| {
        lmb::TEST_PASSES.set(Some(passes));
        lmb::TEST_FLM3_CLASS.set(Some(class));
        let dxil = lowered(body, true).0;
        lmb::TEST_FLM3_CLASS.set(None);
        lmb::TEST_PASSES.set(None);
        dxil
    };
    let class = vopc(CMP_CLASS, V1, 2);
    let (legacy, mul) = ([class, vop2(MUL_LEGACY, 1, V1, 2)], [class, vop2(MUL, 1, V1, 2)]);
    let off = with(0, false, &legacy);
    assert_eq!(with(lmb::FLM3, false, &legacy), off, "held back without the switch");
    assert_eq!(with(0, true, &legacy), off, "the switch alone does nothing");
    let on = with(lmb::FLM3, true, &legacy);
    assert_ne!(on, off);
    assert_eq!(on, with(lmb::FLM3, true, &mul), "the plain product");
    // A logarithm may be an infinity: guarded as before, on the one factor that may be.
    let log = [class, vop1(LOG, 2, V2), vop2(MUL_LEGACY, 1, V1, 2)];
    assert_ne!(with(lmb::FLM3, true, &log), with(lmb::FLM3, true, &[class, vop1(LOG, 2, V2), vop2(MUL, 1, V1, 2)]));
    // A plain twin (`LARP_LMB_PASSES_LIVE`) is the translation without either.
    lmb::TEST_PASSES.set(Some(lmb::FLM3));
    lmb::TEST_FLM3_CLASS.set(Some(true));
    let twin = lmb::without(|| lowered(&legacy, true).0);
    lmb::TEST_FLM3_CLASS.set(None);
    lmb::TEST_PASSES.set(None);
    assert_eq!(twin, off);
}

/// `LARP_SHIFTED_RAW` (on by default): three dword reads of one record through a raw view
/// that begins early share one bounded base (two `UMin`s for the three, where each had its
/// own), and the translation with the switch off is the one from before it.
#[test]
fn shifted_raw_bounds_a_records_base_once() {
    // buffer_load_dword v5/v6/v7, v2, s[8:11], 0 offen offset:0/4/8; v1 = v5 + v6 + v7
    let body = [
        0xE030_1000, 0x8002_0502, 0xE030_1004, 0x8002_0602, 0xE030_1008, 0x8002_0702,
        vop2(ADD, 1, 256 + 5, 6), vop2(ADD, 1, V1, 7),
    ];
    let with = |on: bool| {
        let was = super::levers::TEST_SHIFTED_RAW.replace(Some(on));
        let r = lowered(&body, true);
        super::levers::TEST_SHIFTED_RAW.set(was);
        r
    };
    let (off, off_ops) = with(false);
    let (on, on_ops) = with(true);
    assert_eq!(lowered(&body, true).0, off, "off is the translation as it was");
    assert_ne!(on, off);
    // (the run's environment leaves the switch unset; no pass of `opt::lmb` reaches these reads)
    let unset = {
        use crate::emit::bitcode::opt::lmb;
        let was = lmb::TEST_PASSES.replace(Some(0));
        let r = lowered_now(&body, true).0;
        lmb::TEST_PASSES.set(was);
        r
    };
    assert_eq!(unset, on, "on by default");
    assert_eq!(count(&off_ops, "rawBufferLoad.f32"), count(&on_ops, "rawBufferLoad.f32"));
    assert_eq!(count(&off_ops, "binary.i32"), count(&on_ops, "binary.i32") + 1, "one bound per read, against two for the record");
}

/// `LARP_NATIVE_CLASS_TESTS` (`bitcode/class_test.rs`): a class test of a constant mask (v2 set
/// from a literal) is the spans' compares with the switch on, the general test with it off (the
/// same bytes as with the switch never read), and validates either way. A mask held in a
/// register the code loads (v2 from a root constant) keeps the general test.
#[test]
fn class_tests_of_a_known_mask_are_spans() {
    const MOV: u16 = 0x001;
    const CNDMASK: u16 = 0x001;
    let with = |on: Option<bool>, body: &[u32]| {
        let was = crate::emit::TEST_CLASS_TESTS.replace(on);
        let out = lowered(body, false);
        crate::emit::TEST_CLASS_TESTS.set(was);
        out
    };
    let validate = |dxil: &[u8]| {
        if let Ok(mut v) = crate::emit::validator::Validator::load(crate::emit::validator::Validator::default_path().as_deref()) {
            let mut copy = dxil.to_vec();
            v.validate(&mut copy).expect("DXIL validation failed");
        }
    };
    for mask in [0x003u32, 0x204, 0x207, 0x1F8, 0x060, 0x001, 0x200, 0x2AA, 0x3FF, 0] {
        // v_mov_b32 v2, mask; v_cmp_class_f32 vcc, v1, v2; v_cndmask_b32 v1, 0, v3, vcc
        let body = [vop1(MOV, 2, 255), mask, vopc(CMP_CLASS, V1, 2), vop2(CNDMASK, 1, K0, 3)];
        let (unset, _) = with(None, &body);
        let (off, _) = with(Some(false), &body);
        let (on, _) = with(Some(true), &body);
        assert_eq!(off, unset, "mask {mask:#x}");
        assert_ne!(on, off, "mask {mask:#x}");
        assert!(on.len() < off.len(), "mask {mask:#x}: {} -> {} bytes", off.len(), on.len());
        validate(&on);
        validate(&off);
    }
    let loaded = [vopc(CMP_CLASS, V1, 2), vop2(CNDMASK, 1, K0, 3)];
    assert_eq!(with(Some(true), &loaded).0, with(Some(false), &loaded).0);
}

/// `LARP_FLM3_FAST` (on by default): a legacy multiply of a reciprocal and a sum over it
/// (neither found finite by `LARP_LMB_FLM3`'s analysis, the sum finite by `LARP_FAST_FP`'s
/// three-step reading) tests the sum alone, also in a program that tests a float class
/// elsewhere; where its product is what the class test reads, it keeps both tests. Off: the
/// two tests of before.
#[test]
fn flm3_fast_tests_one_factor_outside_the_class_cone() {
    use crate::emit::bitcode::opt::lmb;
    let with = |fast: bool, body: &[u32]| {
        lmb::TEST_PASSES.set(Some(lmb::FLM3));
        lmb::TEST_FLM3_CLASS.set(Some(true));
        crate::emit::TEST_FLM3_FAST.set(Some(fast));
        let dxil = lowered(body, true).0;
        crate::emit::TEST_FLM3_FAST.set(None);
        lmb::TEST_FLM3_CLASS.set(None);
        lmb::TEST_PASSES.set(None);
        dxil
    };
    let mul = [vop1(RCP, 2, V2), vop2(ADD, 3, V3, 2), vop2(MUL_LEGACY, 1, V3, 2)];
    let (off, on) = (with(false, &mul), with(true, &mul));
    assert_ne!(on, off);
    assert!(on.len() < off.len(), "{} -> {} bytes", off.len(), on.len());
    // A class test of a root constant before it: the product is outside its cone.
    let class = vopc(CMP_CLASS, V1, 4);
    let before = [class, vop1(RCP, 2, V2), vop2(ADD, 3, V3, 2), vop2(MUL_LEGACY, 1, V3, 2)];
    assert!(with(true, &before).len() < with(false, &before).len());
    // The product's own class tested: kept as it was.
    let after = [vop1(RCP, 2, V2), vop2(ADD, 3, V3, 2), vop2(MUL_LEGACY, 1, V3, 2), vopc(CMP_CLASS, V1, 4)];
    assert_eq!(with(true, &after), with(false, &after));
}

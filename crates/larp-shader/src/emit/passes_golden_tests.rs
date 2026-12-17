//! The clean-up passes' selection and order (`bitcode::passes`), held to the bytes the
//! translator wrote before the pass manager (recorded at e291eddff, with `optimise_full`'s
//! own code): the repository's translation corpus under a matrix of switch combinations, one
//! digest per row. A module of its own, built only for tests and left out of `crate::sources`
//! (tests/sources.rs): it changes no kept translation's key.
//!
//! The switches are named by what they give the translation here: `LARP_SHADER_OPT`,
//! `LARP_DXIL_OPT`, `LARP_VODKA_PASSES`, `LARP_DXIL_EXACT`, `LARP_HEAP_INDEX_GUARD` and
//! `by_hash`'s holds are a set of pass bits (`TEST_SHADER_OPT`), `LARP_SHADER_D2` the D2
//! passes' test bits, the others their own test values. A row that changes on purpose takes
//! its new digest from `PASSES_GOLDEN_PRINT=1 cargo test -p larp-shader --lib passes_golden
//! -- --nocapture`.
//!
//! The matrix is held twice. [`GOLDEN_BEFORE`] is the record of e291eddff, untouched: every
//! row with the translation switches that the rework's second candidates turned on by default
//! turned off again (`levers::before_candidates_2`: `LARP_LMB_FLM3=0 LARP_LMB_FLM3_CLASS=0
//! LARP_LMB_GUARD_SELECTS=0 LARP_SHIFTED_RAW=0 LARP_FMA_SPLIT_ONLY=0`), so each `=0` still
//! gives the bytes from before. [`GOLDEN`] is every row with those switches as a run has them
//! unset (on), recorded when they became the default: every row's bytes changed with that,
//! since each row's corpus has a legacy multiply, a guarded select, a shifted raw view or a
//! fused multiply-add in it.

use dilih_abi::binding::WordRead;

use super::super::binding::TEST_TABLE_WORDS;
use super::super::bitcode::opt::{
    ALL, APART, D2_TEST, DEAD, DEFAULT, DXIL_OPT, EXACT, FOLD, OptContext, TABLE_LOADS, VODKA, every_pass_shader, random_program,
    tests::build_random_module,
};
use super::super::{TEST_CLASS_TESTS, TEST_FAST_FP, TEST_SHADER_OPT, TEST_SMEM_VEC};
use super::user_zero_tests::lower_native;
use super::{binding_tests, fastfp_tests};

/// One combination of switches.
#[derive(Clone)]
struct Row {
    name: String,
    /// The pass bits, the D2 passes' test bits among them.
    passes: u32,
    fast_fp: Option<bool>,
    words: Option<WordRead>,
    smem_vec: Option<bool>,
    class_tests: Option<bool>,
}

fn row(name: &str, passes: u32) -> Row {
    Row { name: name.into(), passes, fast_fp: None, words: None, smem_vec: None, class_tests: None }
}

/// What the switches unset give: 1.4's passes, vodka's and D2.
const UNSET: u32 = DEFAULT | VODKA | D2_TEST;

fn rows() -> Vec<Row> {
    let vodka = DEFAULT | VODKA;
    let mut rows = vec![
        row("defaults", UNSET),
        row("LARP_SHADER_D2=0", vodka),
        row("LARP_VODKA_PASSES=0", DEFAULT | D2_TEST),
        row("LARP_VODKA_PASSES=0 LARP_SHADER_D2=0", DEFAULT),
        row("LARP_DXIL_OPT=1", UNSET | DXIL_OPT),
        row("LARP_DXIL_OPT=1 LARP_SHADER_D2=0", vodka | DXIL_OPT),
        row("LARP_DXIL_OPT=1 LARP_VODKA_PASSES=0", DEFAULT | DXIL_OPT | D2_TEST),
        row("LARP_DXIL_EXACT=1", UNSET | EXACT),
        row("LARP_HEAP_INDEX_GUARD=1", UNSET | APART),
        row("LARP_SHADER_OPT=0", VODKA | D2_TEST),
        row("LARP_SHADER_OPT=0 LARP_VODKA_PASSES=0", D2_TEST),
        row("LARP_SHADER_OPT=0 LARP_VODKA_PASSES=0 LARP_SHADER_D2=0", 0),
        row("LARP_SHADER_OPT=1 LARP_VODKA_PASSES=0", DEAD | D2_TEST),
        row("LARP_SHADER_OPT=2 LARP_VODKA_PASSES=0", FOLD | D2_TEST),
        row("a program held to 43 (by_hash)", (vodka & 43) | D2_TEST),
        row("every pass", ALL | D2_TEST),
        row("every pass LARP_SHADER_D2=0", ALL),
        Row { fast_fp: Some(false), ..row("LARP_FAST_FP=0", UNSET) },
        Row { fast_fp: Some(false), ..row("LARP_FAST_FP=0 LARP_VODKA_PASSES=0 LARP_SHADER_D2=0", DEFAULT) },
        Row { words: Some(WordRead::Guarded), ..row("LARP_TABLE_WORDS=cs", UNSET) },
        Row { words: Some(WordRead::Free), ..row("LARP_TABLE_WORDS=cs-free", UNSET) },
        Row { words: Some(WordRead::Guarded), ..row("LARP_TABLE_WORDS=cs LARP_SHADER_D2=0", vodka) },
        Row { smem_vec: Some(false), ..row("LARP_SMEM_VEC=0", UNSET) },
        Row { smem_vec: Some(false), fast_fp: Some(false), ..row("LARP_SMEM_VEC=0 LARP_FAST_FP=0 LARP_DXIL_OPT=1", UNSET | DXIL_OPT) },
        row("LARP_MERGE_TABLE_LOADS=1", UNSET | TABLE_LOADS),
        Row { class_tests: Some(true), ..row("LARP_NATIVE_CLASS_TESTS=1", UNSET) },
    ];
    // Each pass alone, and every pass but one (with and without D2): the order's every gate.
    for bit in (0..32).map(|b| 1u32 << b).filter(|b| ALL & b != 0) {
        rows.push(row(&format!("pass {bit:#x} alone"), bit));
        rows.push(row(&format!("pass {bit:#x} alone, D2"), bit | D2_TEST));
        rows.push(row(&format!("every pass but {bit:#x}"), (ALL & !bit) | D2_TEST));
        rows.push(row(&format!("the defaults but {bit:#x}"), UNSET & !bit));
    }
    rows
}

/// The digest of everything the corpus translates to under `row`.
fn digest(row: &Row) -> String {
    let mut hash = blake3::Hasher::new();
    let mut take = |bytes: &[u8]| {
        hash.update(&(bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    let was = (
        TEST_SHADER_OPT.replace(Some(row.passes)),
        TEST_FAST_FP.replace(row.fast_fp),
        TEST_SMEM_VEC.replace(row.smem_vec),
        TEST_CLASS_TESTS.replace(row.class_tests),
    );
    TEST_TABLE_WORDS.set(row.words.map(Some));
    // Whole translations: the lowering's programs of the binding, user data and float tests,
    // and the shader that every one of vodka's passes changes.
    for (_, program) in binding_tests::corpus() {
        take(&program().dxil);
    }
    for body in fastfp_tests::programs() {
        take(&lower_native(&fastfp_tests::native(&body), Vec::new()).dxil);
    }
    take(&every_pass_shader().finish());
    TEST_TABLE_WORDS.set(None);
    TEST_SHADER_OPT.set(was.0);
    TEST_FAST_FP.set(was.1);
    TEST_SMEM_VEC.set(was.2);
    TEST_CLASS_TESTS.set(was.3);
    // Modules through the passes alone: the two random generators, as a program of any kind
    // and as a compute program of 32-lane waves (what `SCAN` and the D2 passes ask about).
    let compute = OptContext {
        is_compute: true,
        is_mesh: false,
        threads: Some([64, 1, 1]),
        wave_size: Some(32),
        host_wave: 32,
        title_lds_dwords: 64,
        total_lds_dwords: 128,
    };
    for (wave32, ctx) in [(false, OptContext::default()), (true, compute)] {
        let modules = (0..50).map(build_random_module).chain((1..=50).map(random_program));
        for mut m in modules {
            m.optimise_full(row.passes, wave32, &ctx);
            m.single_latches();
            take(&m.write());
        }
    }
    hash.finalize().to_hex()[..32].to_string()
}

/// The rows whose digest is not `golden`'s.
fn wrong<'a>(rows: &'a [Row], got: &[String], golden: &[(&str, &str)]) -> Vec<&'a str> {
    assert_eq!(rows.len(), golden.len(), "rows and digests differ in number");
    rows.iter().zip(got).zip(golden).filter(|((r, g), (name, was))| r.name != *name || g != was).map(|((r, _), _)| r.name.as_str()).collect()
}

/// With the switches unset, as a run translates.
#[test]
fn passes_golden_matrix_is_byte_identical() {
    let rows = rows();
    let got: Vec<String> = rows.iter().map(digest).collect();
    if std::env::var_os("PASSES_GOLDEN_PRINT").is_some() {
        for (row, digest) in rows.iter().zip(&got) {
            println!("    (\"{}\", \"{digest}\"),", row.name);
        }
    }
    let wrong = wrong(&rows, &got, GOLDEN);
    assert!(wrong.is_empty(), "{} of {} rows translate to other bytes: {wrong:?}", wrong.len(), rows.len());
}

/// With the switches on by default since the rework's second candidates off: the record from
/// before the pass manager, row for row.
#[test]
fn passes_golden_matrix_is_the_earlier_one_with_the_later_defaults_off() {
    let rows = rows();
    let got: Vec<String> = rows.iter().map(|row| super::levers::before_candidates_2(|| digest(row))).collect();
    let wrong = wrong(&rows, &got, GOLDEN_BEFORE);
    assert!(wrong.is_empty(), "{} of {} rows translate to other bytes: {wrong:?}", wrong.len(), rows.len());
    let moved = GOLDEN.iter().zip(GOLDEN_BEFORE).filter(|(now, before)| now.1 != before.1).count();
    assert_eq!(moved, GOLDEN.len(), "rows the defaults changed");
}

/// With the passes of `opt::lmb` (all of them; two are on by default) the corpus still
/// translates, to other bytes; a plain twin's translation (`lmb::without`,
/// `LARP_LMB_PASSES_LIVE`) is the one with no such pass, whatever the switches ask: with the
/// other later defaults off too, the golden one from before.
#[test]
fn the_lmb_passes_change_the_corpus_and_a_twin_is_the_golden_translation() {
    use super::super::bitcode::opt::lmb;
    let row = &rows()[0];
    lmb::TEST_PASSES.set(Some(lmb::ALL));
    let with = digest(row);
    let twin = lmb::without(|| digest(row));
    for (_, _, bit) in lmb::PASSES {
        lmb::TEST_PASSES.set(Some(bit));
        digest(row);
    }
    lmb::TEST_PASSES.set(Some(0));
    lmb::TEST_FLM3_CLASS.set(Some(false));
    let none = digest(row);
    lmb::TEST_FLM3_CLASS.set(None);
    lmb::TEST_PASSES.set(None);
    assert_ne!(with, GOLDEN[0].1);
    assert_eq!(twin, none);
    assert_ne!(twin, GOLDEN[0].1);
    // (unset: the twin of a run with the defaults)
    assert_eq!(lmb::without(|| digest(row)), none);
    assert_eq!(super::levers::before_candidates_2(|| lmb::without(|| digest(row))), GOLDEN_BEFORE[0].1);
}

/// The rows do not all give one translation: the matrix tells the switches apart.
#[test]
fn passes_golden_rows_differ() {
    for golden in [GOLDEN, GOLDEN_BEFORE] {
        let distinct: std::collections::HashSet<&str> = golden.iter().map(|(_, d)| *d).collect();
        assert!(distinct.len() > golden.len() / 2, "{} distinct digests of {}", distinct.len(), golden.len());
    }
}

/// [`rows`]' digests at e291eddff: with the later defaults off (the module comment).
#[rustfmt::skip]
const GOLDEN_BEFORE: &[(&str, &str)] = &[
    ("defaults", "6cf2c429b7ce93b1c67cb6051e68c95c"),
    ("LARP_SHADER_D2=0", "b8bfab304eec5cb15a760a1443da59e8"),
    ("LARP_VODKA_PASSES=0", "775ed90bb56664c92fff93eb3fd6d8f7"),
    ("LARP_VODKA_PASSES=0 LARP_SHADER_D2=0", "5a07083cc37db9e23c709e1c0c878177"),
    ("LARP_DXIL_OPT=1", "e10b060625d2c32ac6afcb2b92f381d6"),
    ("LARP_DXIL_OPT=1 LARP_SHADER_D2=0", "2c7a8228955a9238530d712420c81e96"),
    ("LARP_DXIL_OPT=1 LARP_VODKA_PASSES=0", "9e969c0016e46a980b1213dc94039790"),
    ("LARP_DXIL_EXACT=1", "b7c6d51e4c9ba84e1745a2d001a34884"),
    ("LARP_HEAP_INDEX_GUARD=1", "6cf2c429b7ce93b1c67cb6051e68c95c"),
    ("LARP_SHADER_OPT=0", "bf4e8a8885c7fe5d94cdaaa05cc710dc"),
    ("LARP_SHADER_OPT=0 LARP_VODKA_PASSES=0", "228b42288d9bd7cff3c5d2b6c35b34e1"),
    ("LARP_SHADER_OPT=0 LARP_VODKA_PASSES=0 LARP_SHADER_D2=0", "440cb777bc2d017e31e56fae82636776"),
    ("LARP_SHADER_OPT=1 LARP_VODKA_PASSES=0", "236a66c12570b45cdd4bfa50783241ca"),
    ("LARP_SHADER_OPT=2 LARP_VODKA_PASSES=0", "130eba9b376b3274244198f381f64b93"),
    ("a program held to 43 (by_hash)", "c40e585e2d097c973cbb747c6e53b531"),
    ("every pass", "6096cf71d409d25e0d8688bf934c1520"),
    ("every pass LARP_SHADER_D2=0", "e9d514bbc95dea04332b2981e2a8f38c"),
    ("LARP_FAST_FP=0", "49c474a92c676c9a3f30dfd1cb8f12e8"),
    ("LARP_FAST_FP=0 LARP_VODKA_PASSES=0 LARP_SHADER_D2=0", "177cb8e401dc5718f6076ac0fb3cfae8"),
    ("LARP_TABLE_WORDS=cs", "b7345f8073449a2896208db708332403"),
    ("LARP_TABLE_WORDS=cs-free", "e438bd86b69e640639355ce1b24c5cc6"),
    ("LARP_TABLE_WORDS=cs LARP_SHADER_D2=0", "32554f1b481269bddd1fed1afd659096"),
    ("LARP_SMEM_VEC=0", "6cf2c429b7ce93b1c67cb6051e68c95c"),
    ("LARP_SMEM_VEC=0 LARP_FAST_FP=0 LARP_DXIL_OPT=1", "9b8703e0bfb1ec26b7d0636711827a4b"),
    ("LARP_MERGE_TABLE_LOADS=1", "6cf2c429b7ce93b1c67cb6051e68c95c"),
    ("LARP_NATIVE_CLASS_TESTS=1", "6cf2c429b7ce93b1c67cb6051e68c95c"),
    ("pass 0x1 alone", "3719b3396cd6f4f642a1e6c432b30354"),
    ("pass 0x1 alone, D2", "236a66c12570b45cdd4bfa50783241ca"),
    ("every pass but 0x1", "b2ebcec472cbd326b1247bfb1a3c9741"),
    ("the defaults but 0x1", "9269ef31b6affa2a2e82945a565d8cfb"),
    ("pass 0x2 alone", "7c612812501462e2813792aafb0c6812"),
    ("pass 0x2 alone, D2", "130eba9b376b3274244198f381f64b93"),
    ("every pass but 0x2", "eb10eaf5550452eeb6d14d6eae102f13"),
    ("the defaults but 0x2", "4d870ffd7eb40de905378a019552e373"),
    ("pass 0x4 alone", "39f912b5f88d53032a6603e51f4479fe"),
    ("pass 0x4 alone, D2", "4a4e46e3e79cd4be166a534fa1014886"),
    ("every pass but 0x4", "9c7ce93fc2456f86c7a26166ef8bdf2b"),
    ("the defaults but 0x4", "99439a1e3b91910442b1e97d973b26a4"),
    ("pass 0x8 alone", "a6e45efb903dd7c32f18a5145c0ea2dd"),
    ("pass 0x8 alone, D2", "ebd3b082b34b7642c0aba74e5ae425ff"),
    ("every pass but 0x8", "546906e95bdd0d145e2f6433769759d7"),
    ("the defaults but 0x8", "cd57a7bbf595b6423fb9a491886f997b"),
    ("pass 0x10 alone", "1c1fb009577e92fcf864b036aec4d6b9"),
    ("pass 0x10 alone, D2", "0debba201d2f490ae52a2b4bb34c7d8b"),
    ("every pass but 0x10", "178de90a956462b8834bee791222bde1"),
    ("the defaults but 0x10", "99f6367ca4c4bddaa2f560b105d4f508"),
    ("pass 0x20 alone", "440cb777bc2d017e31e56fae82636776"),
    ("pass 0x20 alone, D2", "228b42288d9bd7cff3c5d2b6c35b34e1"),
    ("every pass but 0x20", "6096cf71d409d25e0d8688bf934c1520"),
    ("the defaults but 0x20", "6cf2c429b7ce93b1c67cb6051e68c95c"),
    ("pass 0x40 alone", "c9deb36a2873fb3781232385c7564b03"),
    ("pass 0x40 alone, D2", "999783e5e78fd2f97d71a52c8596a424"),
    ("every pass but 0x40", "551008b382e04313d677fcbe6125c2b1"),
    ("the defaults but 0x40", "aa0f1b270db4004e635ff60ab8821bde"),
    ("pass 0x100 alone", "4266be0d6ef1d4e5c7ad7ab91180d511"),
    ("pass 0x100 alone, D2", "92564dedaf25c11f857766cbbc9c8c78"),
    ("every pass but 0x100", "a6f90c748c69ce05827ebdbdc677cef5"),
    ("the defaults but 0x100", "6cf2c429b7ce93b1c67cb6051e68c95c"),
    ("pass 0x200 alone", "440cb777bc2d017e31e56fae82636776"),
    ("pass 0x200 alone, D2", "5afb1bf80b38b1eb2c8fbe62601414b0"),
    ("every pass but 0x200", "c778031876cc9c87cdae64e46db82fb5"),
    ("the defaults but 0x200", "6cf2c429b7ce93b1c67cb6051e68c95c"),
    ("pass 0x400 alone", "440cb777bc2d017e31e56fae82636776"),
    ("pass 0x400 alone, D2", "5afb1bf80b38b1eb2c8fbe62601414b0"),
    ("every pass but 0x400", "e10b060625d2c32ac6afcb2b92f381d6"),
    ("the defaults but 0x400", "6cf2c429b7ce93b1c67cb6051e68c95c"),
    ("pass 0x800 alone", "440cb777bc2d017e31e56fae82636776"),
    ("pass 0x800 alone, D2", "5afb1bf80b38b1eb2c8fbe62601414b0"),
    ("every pass but 0x800", "6096cf71d409d25e0d8688bf934c1520"),
    ("the defaults but 0x800", "6cf2c429b7ce93b1c67cb6051e68c95c"),
    ("pass 0x1000 alone", "909bb651f766db59d3a354b7b46443f9"),
    ("pass 0x1000 alone, D2", "0f5325a3261a79a6794e4ccdfa52a7f0"),
    ("every pass but 0x1000", "1358d4dd203354fc56213787d57e77e2"),
    ("the defaults but 0x1000", "0858016a3255e90a30e63f5eb7cc6eff"),
    ("pass 0x2000 alone", "383a0cb94168bdc3a9869837ecb4f83f"),
    ("pass 0x2000 alone, D2", "9d831a0f4187796477c321ed26f63385"),
    ("every pass but 0x2000", "7127da158f6ffd3ca203efadac3c44fa"),
    ("the defaults but 0x2000", "b56efd58317abc8df682cefb7acf60d5"),
    ("pass 0x4000 alone", "544b1f218792f7ebbb35a3c466de211c"),
    ("pass 0x4000 alone, D2", "7e30605c0a57a370c427d5af05acf68b"),
    ("every pass but 0x4000", "25a83bcadda509e155ea2a9005d9a749"),
    ("the defaults but 0x4000", "2460a1619f6e985f19aefc1f62013906"),
    ("pass 0x8000 alone", "3a78f5d074e121fbc699bd65942796f9"),
    ("pass 0x8000 alone, D2", "846e4a6110a8b01f5b913ed6a4154266"),
    ("every pass but 0x8000", "210f56a553929adc2f82f5550bebf9b8"),
    ("the defaults but 0x8000", "f65796660936378e060721a29c79b805"),
    ("pass 0x10000 alone", "dbf998808414ecdfe7b8934d7b6e5543"),
    ("pass 0x10000 alone, D2", "9d831a0f4187796477c321ed26f63385"),
    ("every pass but 0x10000", "6096cf71d409d25e0d8688bf934c1520"),
    ("the defaults but 0x10000", "6cf2c429b7ce93b1c67cb6051e68c95c"),
    ("pass 0x20000 alone", "7eb82020459f862b701cc33b8a044f4e"),
    ("pass 0x20000 alone, D2", "518acbbb22d967ae4e7fb8c3d9a77cac"),
    ("every pass but 0x20000", "2dd4f947499f07541be14a970b1d284d"),
    ("the defaults but 0x20000", "51f237da1ebc385b50648bc2c04a3293"),
    ("pass 0x40000 alone", "e95e7095a3b46ecb6da6321c1946a311"),
    ("pass 0x40000 alone, D2", "9d831a0f4187796477c321ed26f63385"),
    ("every pass but 0x40000", "03339ddf0a960c1cc9a92015cbe8d6ff"),
    ("the defaults but 0x40000", "0853c233b7b7a6798f8d3be0716f1dd3"),
    ("pass 0x80000 alone", "652f1f5ee81299d192b7b66db7de344d"),
    ("pass 0x80000 alone, D2", "9d831a0f4187796477c321ed26f63385"),
    ("every pass but 0x80000", "6096cf71d409d25e0d8688bf934c1520"),
    ("the defaults but 0x80000", "6cf2c429b7ce93b1c67cb6051e68c95c"),
    ("pass 0x100000 alone", "652f1f5ee81299d192b7b66db7de344d"),
    ("pass 0x100000 alone, D2", "9d831a0f4187796477c321ed26f63385"),
    ("every pass but 0x100000", "6096cf71d409d25e0d8688bf934c1520"),
    ("the defaults but 0x100000", "6cf2c429b7ce93b1c67cb6051e68c95c"),
    ("pass 0x200000 alone", "e95e7095a3b46ecb6da6321c1946a311"),
    ("pass 0x200000 alone, D2", "9d831a0f4187796477c321ed26f63385"),
    ("every pass but 0x200000", "6096cf71d409d25e0d8688bf934c1520"),
    ("the defaults but 0x200000", "6cf2c429b7ce93b1c67cb6051e68c95c"),
    ("pass 0x400000 alone", "bcafd4c680bb3355cf53a7c6748f29a4"),
    ("pass 0x400000 alone, D2", "9d831a0f4187796477c321ed26f63385"),
    ("every pass but 0x400000", "6096cf71d409d25e0d8688bf934c1520"),
    ("the defaults but 0x400000", "6cf2c429b7ce93b1c67cb6051e68c95c"),
];

/// [`rows`]' digests with the switches unset, recorded with the rework's second candidates'
/// defaults (the module comment).
#[rustfmt::skip]
const GOLDEN: &[(&str, &str)] = &[
    ("defaults", "443356681c08d85fd53f5b8ca9b46813"),
    ("LARP_SHADER_D2=0", "f3b71bc9c8ddad9baf3d4989a75e9a35"),
    ("LARP_VODKA_PASSES=0", "d3f6372269c9ceef30cfa5cc15ec7b52"),
    ("LARP_VODKA_PASSES=0 LARP_SHADER_D2=0", "e0af82bb30405169359462a971a7e3d1"),
    ("LARP_DXIL_OPT=1", "6d13b20913e86d669bad47d90d85d6f7"),
    ("LARP_DXIL_OPT=1 LARP_SHADER_D2=0", "0cb3f7fc64efca52a99700001dd8e046"),
    ("LARP_DXIL_OPT=1 LARP_VODKA_PASSES=0", "4d343b045e0593cb2c2829ea632815cf"),
    ("LARP_DXIL_EXACT=1", "936d838b1a1e92c4dad6c0197cfba2bc"),
    ("LARP_HEAP_INDEX_GUARD=1", "443356681c08d85fd53f5b8ca9b46813"),
    ("LARP_SHADER_OPT=0", "62b3f95aff227b5fe5c4197929cd6da4"),
    ("LARP_SHADER_OPT=0 LARP_VODKA_PASSES=0", "b9a5b834834c764cce1b517879e26f64"),
    ("LARP_SHADER_OPT=0 LARP_VODKA_PASSES=0 LARP_SHADER_D2=0", "56a9d39a16fc044910118ac6f385a46c"),
    ("LARP_SHADER_OPT=1 LARP_VODKA_PASSES=0", "306039eaff2b7634bcf3e481e2cc5735"),
    ("LARP_SHADER_OPT=2 LARP_VODKA_PASSES=0", "bf3aef325114c2d029d8ef1ffdcdeb06"),
    ("a program held to 43 (by_hash)", "23fcd7485580af68ffc76224e3365563"),
    ("every pass", "bb51133963500d4ba4f33ea3351e093b"),
    ("every pass LARP_SHADER_D2=0", "d8c0878bc82994e786086b475caf51a8"),
    ("LARP_FAST_FP=0", "c4f71244dbe34532beb85b11a41e4a8e"),
    ("LARP_FAST_FP=0 LARP_VODKA_PASSES=0 LARP_SHADER_D2=0", "e6939e1ee26e2bedc80cb707fb1040e5"),
    ("LARP_TABLE_WORDS=cs", "a50ffb2ed03af3b25e735f0b3b43d776"),
    ("LARP_TABLE_WORDS=cs-free", "4a1610f5e21d65b4b6a849d119a62f61"),
    ("LARP_TABLE_WORDS=cs LARP_SHADER_D2=0", "e7e58423fc28d8508546c3ef08858149"),
    ("LARP_SMEM_VEC=0", "443356681c08d85fd53f5b8ca9b46813"),
    ("LARP_SMEM_VEC=0 LARP_FAST_FP=0 LARP_DXIL_OPT=1", "e33e7ec464efb215eff312beaa7606a0"),
    ("LARP_MERGE_TABLE_LOADS=1", "443356681c08d85fd53f5b8ca9b46813"),
    ("LARP_NATIVE_CLASS_TESTS=1", "443356681c08d85fd53f5b8ca9b46813"),
    ("pass 0x1 alone", "e0f6ee4bf11e0e6813fdb1610840ac50"),
    ("pass 0x1 alone, D2", "306039eaff2b7634bcf3e481e2cc5735"),
    ("every pass but 0x1", "462a21c93892eb4ee7f88d8e3d7a2b8e"),
    ("the defaults but 0x1", "55f1bbcecf45f60cd544b03e2e8eae1d"),
    ("pass 0x2 alone", "3a9f9023d0421032d257c810b96c90c4"),
    ("pass 0x2 alone, D2", "bf3aef325114c2d029d8ef1ffdcdeb06"),
    ("every pass but 0x2", "a70deeca0814d7ed83b882fa0fd69063"),
    ("the defaults but 0x2", "dfd760590a748780e64195bd4ca19410"),
    ("pass 0x4 alone", "b5bab88b6adc3d4d96ecc1925d5e8275"),
    ("pass 0x4 alone, D2", "b43d82f5da8ca7d85c86ab09f3efa5d8"),
    ("every pass but 0x4", "8f2f4a5425a787ade17cd7ab6372c5f4"),
    ("the defaults but 0x4", "622b5f841d9fc851eb89b54329ca8f84"),
    ("pass 0x8 alone", "0ed85f1ca97955872d0a3785ea6d2ab9"),
    ("pass 0x8 alone, D2", "f7112c1ca13d1771c88e801bfbf1a48d"),
    ("every pass but 0x8", "5be44a5091df001a543de0f056b0f035"),
    ("the defaults but 0x8", "1218497bce9cfc0b17341d113dd26a72"),
    ("pass 0x10 alone", "ed9bf9b99f2b048c0e49111a944b2d7e"),
    ("pass 0x10 alone, D2", "0b4105f9ca2ca2669a670b75876c6e3b"),
    ("every pass but 0x10", "d6ae7e8914a406d38019c64578e089c6"),
    ("the defaults but 0x10", "7f1a3c00fd48a521f13181444b8be2da"),
    ("pass 0x20 alone", "56a9d39a16fc044910118ac6f385a46c"),
    ("pass 0x20 alone, D2", "b9a5b834834c764cce1b517879e26f64"),
    ("every pass but 0x20", "bb51133963500d4ba4f33ea3351e093b"),
    ("the defaults but 0x20", "443356681c08d85fd53f5b8ca9b46813"),
    ("pass 0x40 alone", "54fa827de8aacfd15f76e6df1d0cfd00"),
    ("pass 0x40 alone, D2", "6eb9a6b30de57f09ab6d502e66b1070d"),
    ("every pass but 0x40", "6e895009598efb2370e76357e72c21dd"),
    ("the defaults but 0x40", "a9363dd57ad51449de2f81c5a6dc7c49"),
    ("pass 0x100 alone", "48f6b3b2e793b64705c53a00f04ed61f"),
    ("pass 0x100 alone, D2", "42f8a73002acda003d0adbdfdf2a6b00"),
    ("every pass but 0x100", "490eb3d3d2289420072aa7e94701eba4"),
    ("the defaults but 0x100", "443356681c08d85fd53f5b8ca9b46813"),
    ("pass 0x200 alone", "7b8bc18b76b1c437cfbaff28bbb141bd"),
    ("pass 0x200 alone, D2", "da23c1239d012292fe26d03abd3b6e95"),
    ("every pass but 0x200", "202ac26cb82a5aa37152a0cd5a292ade"),
    ("the defaults but 0x200", "443356681c08d85fd53f5b8ca9b46813"),
    ("pass 0x400 alone", "7b8bc18b76b1c437cfbaff28bbb141bd"),
    ("pass 0x400 alone, D2", "da23c1239d012292fe26d03abd3b6e95"),
    ("every pass but 0x400", "6d13b20913e86d669bad47d90d85d6f7"),
    ("the defaults but 0x400", "443356681c08d85fd53f5b8ca9b46813"),
    ("pass 0x800 alone", "7b8bc18b76b1c437cfbaff28bbb141bd"),
    ("pass 0x800 alone, D2", "da23c1239d012292fe26d03abd3b6e95"),
    ("every pass but 0x800", "bb51133963500d4ba4f33ea3351e093b"),
    ("the defaults but 0x800", "443356681c08d85fd53f5b8ca9b46813"),
    ("pass 0x1000 alone", "adbe44b6436387c80b1b05459080191b"),
    ("pass 0x1000 alone, D2", "da161bc0ce5127e073f9d07b556d2714"),
    ("every pass but 0x1000", "a1f714dd162f70ed0936c05b95e0149f"),
    ("the defaults but 0x1000", "e1bb724b0455152aa24410c420910300"),
    ("pass 0x2000 alone", "e127e83da69f858a545ff445e67e019c"),
    ("pass 0x2000 alone, D2", "0e99d396071114c976c43bcf3cc136dd"),
    ("every pass but 0x2000", "e8f04825ab3ecc53fff560f6a0e2e132"),
    ("the defaults but 0x2000", "f244802b70f2b852b39065039da2c591"),
    ("pass 0x4000 alone", "c776d645cea822398402da66e7c7c55c"),
    ("pass 0x4000 alone, D2", "fa4fc30140f9b4ac8f5a9a7b6fb060a2"),
    ("every pass but 0x4000", "6e540c64a47dd5ef8e0efacf86cb0d35"),
    ("the defaults but 0x4000", "cb5ceddb28e5d23ed9a6674c30a6c136"),
    ("pass 0x8000 alone", "08e56fa31811f1fda0068e87ce473ab2"),
    ("pass 0x8000 alone, D2", "5d5b6144904ea45c6a43025c58a6eeff"),
    ("every pass but 0x8000", "5040ac9e810bdd3f677b5bb631f21e04"),
    ("the defaults but 0x8000", "3962015d92ad49371dbdaa725894dab1"),
    ("pass 0x10000 alone", "895fdf5295c2f2d2a1b6a87bfae658d7"),
    ("pass 0x10000 alone, D2", "0e99d396071114c976c43bcf3cc136dd"),
    ("every pass but 0x10000", "bb51133963500d4ba4f33ea3351e093b"),
    ("the defaults but 0x10000", "443356681c08d85fd53f5b8ca9b46813"),
    ("pass 0x20000 alone", "130b50064d65171a9fc11831ff7d5f5b"),
    ("pass 0x20000 alone, D2", "bcfcc71e408f323261d2e9368bcf8342"),
    ("every pass but 0x20000", "ef45365811d03df1625e336d51ed48ba"),
    ("the defaults but 0x20000", "05ea45d2db0a83e7045948ec9a358d12"),
    ("pass 0x40000 alone", "46e872c18d6bfd67ac6098226b5365d9"),
    ("pass 0x40000 alone, D2", "0e99d396071114c976c43bcf3cc136dd"),
    ("every pass but 0x40000", "b4f26eea5bb8adbbd0d927403977beb0"),
    ("the defaults but 0x40000", "ab722a90a73fa182985b703bbde7a576"),
    ("pass 0x80000 alone", "46e872c18d6bfd67ac6098226b5365d9"),
    ("pass 0x80000 alone, D2", "0e99d396071114c976c43bcf3cc136dd"),
    ("every pass but 0x80000", "bb51133963500d4ba4f33ea3351e093b"),
    ("the defaults but 0x80000", "443356681c08d85fd53f5b8ca9b46813"),
    ("pass 0x100000 alone", "46e872c18d6bfd67ac6098226b5365d9"),
    ("pass 0x100000 alone, D2", "0e99d396071114c976c43bcf3cc136dd"),
    ("every pass but 0x100000", "bb51133963500d4ba4f33ea3351e093b"),
    ("the defaults but 0x100000", "443356681c08d85fd53f5b8ca9b46813"),
    ("pass 0x200000 alone", "46e872c18d6bfd67ac6098226b5365d9"),
    ("pass 0x200000 alone, D2", "0e99d396071114c976c43bcf3cc136dd"),
    ("every pass but 0x200000", "bb51133963500d4ba4f33ea3351e093b"),
    ("the defaults but 0x200000", "443356681c08d85fd53f5b8ca9b46813"),
    ("pass 0x400000 alone", "980df555213441a9f225b2c2b775e487"),
    ("pass 0x400000 alone, D2", "0e99d396071114c976c43bcf3cc136dd"),
    ("every pass but 0x400000", "bb51133963500d4ba4f33ea3351e093b"),
    ("the defaults but 0x400000", "443356681c08d85fd53f5b8ca9b46813"),
];

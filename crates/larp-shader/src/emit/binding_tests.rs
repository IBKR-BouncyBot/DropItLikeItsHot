//! The binding plan as the lowering reads it (`super::super::binding`, `lower/words.rs`):
//! `LARP_BINDING_PLAN` changes no byte, `LARP_TABLE_WORDS` gives compute programs their words.
//! A module of its own: `lower.rs` is near the repository's size limit. (Every other lowering
//! test checks the plan too: under test, each descriptor load asserts that the plan and the
//! layout name the same source.)

use dilih_abi::binding::{Access, Source, TableRow, ViewKind, WordPlace, WordRead};

use super::super::binding::{self, SLOT_WORD_COUNTS, TEST_PLAN_READ, TEST_TABLE_WORDS, TEST_WORDS_VERIFY, USER_TABLE_WORD};
use super::super::{HostShader, SLOT_TABLES};
use super::user_zero_tests::{S_ENDPGM, buffer_store_dword, lower_cs, lower_native, lower_user_data_ps, s_mov_b32, vop1};
use super::{Lowered, TEST_USER_ZERO};
use crate::native::{ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource};

/// SMEM `s_load_dwordx4 s[dst:dst+3], s[base:base+1], byte` (soffset = null).
const fn s_load_dwordx4_at(dst: u8, base: u8, byte: u32) -> [u32; 2] {
    [0x3D << 26 | 0x02 << 18 | (dst as u32) << 6 | (base as u32 >> 1), 125 << 25 | byte]
}

/// A compute program that stores its first root constant through the raw buffers at `entries`
/// of its table (root parameter 1, row in user data 4), with `extra` more root parameters.
fn cs(entries: &[u32], extra: &[RootParam]) -> NativeProgram {
    let mut words = vec![s_mov_b32(5, 0x80), vop1(0x001, 1, 0)];
    for (k, &entry) in entries.iter().enumerate() {
        let at = 8 + 4 * k as u8;
        words.extend_from_slice(&s_load_dwordx4_at(at, 4, 32 * entry));
        words.extend_from_slice(&buffer_store_dword(1, at, 0));
    }
    words.push(S_ENDPGM);
    program(&words, entries, extra)
}

/// SMEM `op s[dst..], s[base..], byte` (soffset = null): 8 `s_buffer_load_dword`, 9 `_dwordx2`.
const fn smem_at(op: u32, dst: u8, base: u8, byte: u32) -> [u32; 2] {
    [0x3D << 26 | op << 18 | (dst as u32) << 6 | (base as u32 >> 1), 125 << 25 | byte]
}

/// The compute program of `words` whose table (root parameter 1, row in user data 4) holds
/// unordered views at `entries`, with `extra` more root parameters.
fn program(words: &[u32], entries: &[u32], extra: &[RootParam]) -> NativeProgram {
    let used = entries
        .iter()
        .map(|&entry| UsedResource {
            kind: ResourceType::Uav,
            root: RootType::Table,
            table_offset_dwords: 8 * entry,
            lower_bound: 0,
            stride: 0,
            dwords: 4,
            user_data: 4,
            slot: 1,
        })
        .collect();
    let mut layout = vec![
        RootParam { root: RootType::Constants, table_offset_dwords: 0, sgprs: 4, base_register: 0, user_data: 0, slot: 0 },
        RootParam { root: RootType::Table, table_offset_dwords: 0, sgprs: 1, base_register: 0, user_data: 4, slot: 1 },
    ];
    layout.extend_from_slice(extra);
    NativeProgram {
        stage: HwStage::Cs,
        wave64: false,
        vgprs: 8,
        layout,
        used,
        io: StageIo::Cs(ComputeIo { rsrc2: 5 << 1, threads: [1, 1, 1] }),
        code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        postfx: Vec::new(),
    }
}

/// `f` with `LARP_TABLE_WORDS` of the form `read`, `-verify` or not.
fn with_words<R>(read: WordRead, verify: bool, f: impl FnOnce() -> R) -> R {
    TEST_WORDS_VERIFY.set(verify);
    let r = with(false, Some(read), f);
    TEST_WORDS_VERIFY.set(false);
    r
}

const FORMS: [(WordRead, bool); 4] =
    [(WordRead::Guarded, false), (WordRead::Free, false), (WordRead::Guarded, true), (WordRead::Free, true)];

/// `f` with the two switches as given.
fn with<R>(plan_read: bool, words: Option<WordRead>, f: impl FnOnce() -> R) -> R {
    TEST_PLAN_READ.set(Some(plan_read));
    TEST_TABLE_WORDS.set(Some(words));
    let r = f();
    TEST_PLAN_READ.set(None);
    TEST_TABLE_WORDS.set(None);
    r
}

/// The programs the byte comparisons run over.
pub(super) fn corpus() -> Vec<(&'static str, Box<dyn Fn() -> Lowered>)> {
    let cs_of = |entries: &'static [u32]| -> Box<dyn Fn() -> Lowered> {
        Box::new(move || lower_native(&cs(entries, &[]), Vec::new()))
    };
    vec![
        ("cs, a table and constants", Box::new(lower_cs)),
        ("cs, entry 0", cs_of(&[0])),
        ("cs, entries 0 and 2", cs_of(&[0, 2])),
        ("cs, entries 3, 1, 1", cs_of(&[3, 1, 1])),
        ("cs, six entries", cs_of(&[0, 1, 2, 3, 4, 5])),
        (
            "cs, rows with the zero",
            Box::new(|| {
                TEST_USER_ZERO.set(Some(true));
                let l = lower_native(&cs(&[0, 2], &[]), Vec::new());
                TEST_USER_ZERO.set(None);
                l
            }),
        ),
        ("ps, NVIDIA", Box::new(|| lower_user_data_ps(true))),
        ("ps", Box::new(|| lower_user_data_ps(false))),
    ]
}

/// What decides a program's root signature: the user-data dwords and the root views.
fn root_shape(l: &Lowered) -> (u32, Vec<u8>, Vec<u8>, Vec<u8>) {
    (super::words::root_layout(l).user_dwords, l.root_cbvs.clone(), l.root_srvs.clone(), l.root_uavs.clone())
}

fn word_records(l: &Lowered) -> Vec<(u32, u8, u32)> {
    let tag = RootType::Other(USER_TABLE_WORD);
    l.user_data.iter().filter(|u| u.root == tag).map(|u| (u.index, u.slot, u.dword)).collect()
}

#[test]
fn the_plan_names_each_table_access_before_lowering() {
    let l = with(false, None, || lower_native(&cs(&[0, 2], &[]), Vec::new()));
    let fixed = |inst: u32, entry| Access {
        block: 0,
        inst,
        first: 0,
        kind: ViewKind::View,
        source: Source::Fixed { table: 1, entry, word: None },
    };
    assert_eq!(l.plan.accesses, [fixed(2, 0), fixed(4, 2)]);
    assert!(l.plan.words.words.is_empty() && l.plan.tables.is_empty() && !l.plan.zero_row);
    assert_eq!(l.plan.root.user_dwords, 8);
    assert_eq!(l.plan.root.root_views as usize, l.root_cbvs.len() + l.root_srvs.len() + l.root_uavs.len());
}

#[test]
fn bytes_do_not_change_when_the_lowering_reads_the_plan() {
    for (name, lower) in corpus() {
        let old = with(false, None, &lower);
        let planned = with(true, None, &lower);
        assert!(old.dxil == planned.dxil, "{name}: the DXIL differs with LARP_BINDING_PLAN=1");
        assert_eq!(old.user_data, planned.user_data, "{name}");
        assert_eq!(root_shape(&old), root_shape(&planned), "{name}");
        assert_eq!(old.plan, planned.plan, "{name}");
    }
}

/// `LARP_TABLE_WORDS_LIVE`: with the words on, each program is translated twice, and the
/// second, inside [`binding::without_words`], is byte for byte the run's without the switch.
#[test]
fn the_plain_twin_is_the_translation_without_the_switch() {
    for (read, verify) in FORMS {
        for (name, lower) in corpus() {
            let off = with(false, None, &lower);
            let (on, twin) = with_words(read, verify, || (lower(), binding::without_words(&lower)));
            assert!(twin.dxil == off.dxil, "{name}: the twin's DXIL is not the plain translation's");
            assert_eq!(twin.user_data, off.user_data, "{name}");
            assert_eq!(root_shape(&twin), root_shape(&off), "{name}");
            assert_eq!(twin.plan, off.plan, "{name}");
            assert!(word_records(&twin).is_empty(), "{name}");
            // and the one with words is another program wherever it has words
            assert_eq!(on.dxil != twin.dxil, !word_records(&on).is_empty(), "{name}");
        }
    }
    // (the corpus has programs with words, so both translations were made)
    let l = with_words(WordRead::Free, false, || lower_native(&cs(&[0, 2], &[]), Vec::new()));
    assert!(!word_records(&l).is_empty());
    // the switch is back in force after the twin
    let again = with_words(WordRead::Free, false, || {
        binding::without_words(|| ());
        lower_native(&cs(&[0, 2], &[]), Vec::new())
    });
    assert!(again.dxil == l.dxil);
}

#[test]
fn compute_programs_get_words_after_the_layouts_dwords() {
    let lower = || lower_native(&cs(&[3, 1, 1], &[]), Vec::new());
    let off = with(false, None, lower);
    for read in [WordRead::Guarded, WordRead::Free] {
        let on = with(false, Some(read), lower);
        // entries 3 and 1 (read twice: one word), in dwords 5 and 6, after s0..s4
        assert_eq!(on.plan.words.words, [WordPlace { user: 5, table: 1, entry: 3 }, WordPlace { user: 6, table: 1, entry: 1 }]);
        assert_eq!(on.plan.tables, [TableRow { table: 1, user: 4 }]);
        assert_eq!(on.plan.word_read, read);
        assert_eq!(word_records(&on), [(5, 1, 3), (6, 1, 1)]);
        assert!(on.dxil != off.dxil, "{read:?}: the words change the code");
        // the lists stay declared (the host makes them for a stage that declares them)
        assert!(on.root_srvs.contains(&SLOT_TABLES), "{read:?}: {:?}", on.root_srvs);
        // every word is read from the user data: rows 0 (the constant) and 1 (dwords 4 to 7)
        assert!(on.user_rows.iter().all(|&(row, zero)| row <= 1 && zero.is_none()), "{:?}", on.user_rows);
        assert!(on.user_rows.iter().filter(|r| r.0 == 1).count() >= 2, "{:?}", on.user_rows);
        // and the host reads the same plan out of the translation it keeps
        let kept = HostShader {
            stage: HwStage::Cs,
            dxil: Vec::new(),
            user_data: on.user_data.clone(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: on.root_cbvs.clone(),
            root_srvs: on.root_srvs.clone(),
            root_uavs: on.root_uavs.clone(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0; 2],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
            const_roots: Vec::new(),
            table_roots: Vec::new(),
        };
        let host = with(false, Some(read), || kept.binding_plan());
        assert!(host.accesses.is_empty());
        assert_eq!((&host.words, &host.tables, host.root, host.word_read), (&on.plan.words, &on.plan.tables, on.plan.root, read));
    }
    let guarded = with(false, Some(WordRead::Guarded), lower);
    let free = with(false, Some(WordRead::Free), lower);
    assert!(guarded.dxil != free.dxil);
}

#[test]
fn a_word_is_read_at_the_row_plus_zero_where_user_data_is() {
    TEST_USER_ZERO.set(Some(true));
    let l = with(false, Some(WordRead::Free), || lower_native(&cs(&[0, 2], &[]), Vec::new()));
    TEST_USER_ZERO.set(None);
    assert!(l.plan.zero_row);
    assert_eq!(l.plan.words.words.len(), 2);
    // one load at a constant row (the zero's own); every other row adds the zero
    let plain = l.user_rows.iter().filter(|r| r.1.is_none()).count();
    assert_eq!(plain, 1, "{:?}", l.user_rows);
    assert!(l.user_rows.len() >= 3, "{:?}", l.user_rows);
}

#[test]
fn other_stages_and_plain_programs_keep_their_bytes_with_the_words_on() {
    for nvidia in [false, true] {
        let off = with(false, None, || lower_user_data_ps(nvidia));
        let on = with(false, Some(WordRead::Guarded), || lower_user_data_ps(nvidia));
        assert!(off.dxil == on.dxil && off.user_data == on.user_data);
    }
}

#[test]
fn words_make_no_root_signature_the_plan_does_not_name() {
    // One root signature a program, with the words or without; with them it differs from the
    // plain one in the user-data dwords alone, and those are the plan's.
    let shapes = |words| -> Vec<_> { corpus().iter().map(|(_, lower)| with(false, words, lower)).collect() };
    let off = shapes(None);
    for read in [WordRead::Guarded, WordRead::Free] {
        let on = shapes(Some(read));
        let mut grown = 0;
        for (plain, with_words) in off.iter().zip(&on) {
            let (a, b) = (root_shape(plain), root_shape(with_words));
            assert_eq!((&a.1, &a.2, &a.3), (&b.1, &b.2, &b.3), "the root views are the same");
            assert_eq!(b.0, with_words.plan.root.user_dwords);
            assert!(with_words.plan.root.fits());
            if with_words.plan.words.words.is_empty() {
                assert_eq!(a, b, "a program without words keeps its root signature");
            } else {
                assert!(b.0 >= a.0);
                grown += usize::from(b.0 > a.0);
            }
        }
        let count = |ls: &[Lowered]| ls.iter().map(root_shape).collect::<std::collections::BTreeSet<_>>().len();
        assert!(count(&on) <= count(&off) + grown, "{read:?}: {} root signatures, {} without words", count(&on), count(&off));
    }
}

#[test]
fn a_root_signature_out_of_room_gets_no_word_block() {
    // Constants up to user-data dword 51: with the root views (two dwords each) and the
    // reserve, no word fits in the 64 dwords.
    let far = RootParam { root: RootType::Constants, table_offset_dwords: 0, sgprs: 4, base_register: 0, user_data: 48, slot: 2 };
    let lower = || lower_native(&cs(&[0, 2], &[far]), Vec::new());
    let off = with(false, None, lower);
    let before = binding::translation_counts();
    let on = with(false, Some(WordRead::Guarded), lower);
    let after = binding::translation_counts();
    assert!(on.plan.words.words.is_empty() && word_records(&on).is_empty());
    assert!(on.dxil == off.dxil, "cut to no words, the program is the plain one");
    assert!(after.excluded[binding::Excluded::RootBudget as usize] > before.excluded[binding::Excluded::RootBudget as usize]);
    // with room, the same program has its two words
    let roomy = with(false, Some(WordRead::Guarded), || lower_native(&cs(&[0, 2], &[]), Vec::new()));
    assert_eq!(roomy.plan.words.words.len(), 2);
}

/// The first failure of the game test (2026-12-13): the guarded read tested the word where a
/// descriptor was loaded and split the block there, while the instruction being lowered went
/// on putting its own instructions into the first half (`smem`, a scalar load from a buffer or
/// constants view of a table: its loads read the handle made behind the split). They read a
/// value of a later block, and the writer refused the program ("forward reference outside a
/// phi", `bitcode.rs`): every real compute program with such a load, which is most. These
/// programs are that case, and did not lower with the guard until the words were read and
/// joined once, where the program begins.
#[test]
fn a_guarded_word_is_joined_before_every_use_of_it() {
    for (op, kind) in [(8, ResourceType::Srv), (9, ResourceType::Srv), (8, ResourceType::Cbv)] {
        // s12.. = the first dwords of the view at entry 0; v0 = s12, stored through entry 1
        let mut words = vec![s_mov_b32(5, 0x80), vop1(0x001, 1, 0)];
        words.extend_from_slice(&s_load_dwordx4_at(8, 4, 0));
        words.extend_from_slice(&smem_at(op, 12, 8, 0));
        words.push(vop1(0x001, 0, 12));
        words.extend_from_slice(&s_load_dwordx4_at(16, 4, 32));
        words.extend_from_slice(&buffer_store_dword(0, 16, 0));
        words.push(S_ENDPGM);
        let mut native = program(&words, &[0, 1], &[]);
        native.used[0].kind = kind;
        let lower = || lower_native(&native, Vec::new());
        let off = with(false, None, lower);
        for (read, verify) in FORMS {
            // (writing the DXIL is the check: the writer asserts that every use follows its
            // value)
            let on = with_words(read, verify, lower);
            assert_eq!(on.plan.words.words.len(), 2, "{op} {kind:?} {read:?} {verify}");
            assert!(on.dxil != off.dxil);
        }
    }
}

/// The second failure: a program with words must differ from its plain form in its words
/// alone, or what is written against the plain form (a replacement, the host's own dwords)
/// reads other places; and the host must be able to resolve every word, which it does from
/// the table's row dword. Checked for every form over the corpus: no other user-data dword
/// moves, every word's table keeps its row record, the records the host keeps give back the
/// plan, each word is loaded from its own dword, and the verify forms alone add the counters.
#[test]
fn the_words_are_the_only_dwords_that_differ_from_the_plain_form() {
    let entries: [&[u32]; 3] = [&[0, 2], &[3, 1, 1], &[0, 1, 2, 3, 4, 5]];
    for entries in entries {
        let lower = || lower_native(&cs(entries, &[]), Vec::new());
        let off = with(false, None, lower);
        for (read, verify) in FORMS {
            let on = with_words(read, verify, lower);
            let what = format!("{entries:?} {read:?} verify {verify}");
            let (words, rows) = (&on.plan.words.words, &on.plan.tables);
            assert!(!words.is_empty(), "{what}");
            let others: Vec<_> = on.user_data.iter().filter(|u| u.root != RootType::Other(USER_TABLE_WORD)).copied().collect();
            assert_eq!(others, off.user_data, "{what}: another dword moved");
            assert_eq!(binding::of_records(&on.user_data), (words.clone(), rows.clone()), "{what}");
            let first = off.user_data.iter().map(|u| u.index + 1).max().unwrap();
            for (k, w) in words.iter().enumerate() {
                assert_eq!(w.user, first + k as u32, "{what}: words follow the plain form's dwords");
                assert!(rows.iter().any(|r| r.table == w.table), "{what}: no row for {w:?}");
                assert!(on.user_rows.iter().any(|r| r.0 == i64::from(w.user / 4)), "{what}: {w:?} is not loaded");
            }
            assert!(rows.iter().all(|r| on.user_data.iter().any(|u| u.index == r.user && u.root == RootType::Table && u.slot == r.table)));
            let mut uavs = off.root_uavs.clone();
            if verify {
                uavs.push(SLOT_WORD_COUNTS);
            }
            assert_eq!((&on.root_cbvs, &on.root_srvs, &on.root_uavs), (&off.root_cbvs, &off.root_srvs, &uavs), "{what}");
        }
    }
}

/// A load takes its word only where its address is the table's row plus the entry's place:
/// every load here is, so the unguarded form reads no list at all, and the guarded and the
/// verify forms read each word's list in one place.
#[test]
fn a_proven_load_reads_no_list() {
    // (the raw loads of every lowering made: with words the plain form is lowered first)
    let raw_loads = |words: Option<(WordRead, bool)>| {
        let lower = || lower_native(&cs(&[3, 1, 1], &[]), Vec::new());
        let (_, ops) = crate::emit::shader::recording(|| match words {
            Some((read, verify)) => with_words(read, verify, lower),
            None => with(false, None, lower),
        });
        ops.iter().filter(|op| op.starts_with("rawBufferLoad")).count()
    };
    // Plain, each of the three stores reads its list word twice (for the handle and for the
    // view's shift) and the shift.
    let plain = raw_loads(None);
    assert_eq!(plain, 9);
    // With words unguarded: the three shifts alone. Guarded or verifying: and the lists of
    // the two words, once.
    assert_eq!(raw_loads(Some((WordRead::Free, false))) - plain, 3);
    for form in [(WordRead::Guarded, false), (WordRead::Guarded, true), (WordRead::Free, true)] {
        assert_eq!(raw_loads(Some(form)) - plain, 3 + 2, "{form:?}");
    }
}

#[test]
fn lane_pairs_get_no_words_where_the_form_adds_a_branch() {
    let lower = || lower_native(&cs(&[0, 2], &[]), Vec::new());
    for (read, verify) in FORMS {
        let on = with_words(read, verify, lower);
        assert_eq!(on.plan.words.words.len(), 2);
    }
    // (the plan alone: these one-thread programs are not lowered as lane pairs)
    let native = cs(&[0, 2], &[]);
    let p = crate::ir::build(&native.code, native.wave64, native.vgprs).unwrap();
    let st = crate::structure::structure(&p).unwrap();
    let res = crate::resource::track(&p, &native.layout, native.stage, Some(&st)).unwrap();
    let io = crate::io::raise(&p, &native).unwrap();
    let parts = super::Parts { native: &native, p: &p, st: &st, io: &io, res: &res, inputs: Vec::new(), outputs: Vec::new(), prims: Vec::new(), mesh_stride: 0 };
    for (read, verify) in FORMS {
        let (plan, notes) = with_words(read, verify, || binding::plan(&parts, false, Some((read, 8)), 32, true));
        let left_out = read == WordRead::Guarded || verify;
        assert_eq!(plan.words.words.is_empty(), left_out, "{read:?} {verify}");
        assert_eq!(notes.excluded == Some(binding::Excluded::LanePairs), left_out);
    }
}

/// `LARP_CS_CONST_ROOTS`: `f` with the switch as given.
fn with_const_roots<R>(on: bool, f: impl FnOnce() -> R) -> R {
    super::super::TEST_CONST_ROOTS.set(Some(on));
    let r = f();
    super::super::TEST_CONST_ROOTS.set(None);
    r
}

/// A compute program that reads, from the constant view at entry `k` of its table for each k
/// in `loads`, the dwords of `s_buffer_load_dword*` `op` (8 one, 9 two, 10 four) at byte
/// `byte` (`soffset`: 125 none, else that SGPR added), and stores the first one through the
/// unordered view at the entry after the last.
fn const_reader(loads: &[(u32, u32, u32, u32)], kind: ResourceType) -> NativeProgram {
    let views = loads.iter().map(|l| l.0).max().map_or(0, |m| m + 1);
    let mut words = vec![s_mov_b32(5, 0x80)];
    for (n, &(entry, op, byte, soffset)) in loads.iter().enumerate() {
        let at = 20 + 4 * n as u8;
        words.extend_from_slice(&s_load_dwordx4_at(at, 4, 32 * entry));
        let mut load = smem_at(op, 12, at, byte);
        load[1] = soffset << 25 | byte;
        words.extend_from_slice(&load);
    }
    words.push(vop1(0x001, 0, 12));
    words.extend_from_slice(&s_load_dwordx4_at(16, 4, 32 * views));
    words.extend_from_slice(&buffer_store_dword(0, 16, 0));
    words.push(S_ENDPGM);
    let entries: Vec<u32> = (0..=views).collect();
    let mut native = program(&words, &entries, &[]);
    for u in native.used.iter_mut().take(views as usize) {
        u.kind = kind;
    }
    native
}

/// The DXIL of `l` passes the validator, where the validator is there.
fn validated(l: &Lowered) {
    if let Ok(mut v) = super::super::validator::Validator::load(super::super::validator::Validator::default_path().as_deref()) {
        let mut copy = l.dxil.clone();
        v.validate(&mut copy).expect("DXIL validation failed");
    }
}

#[test]
fn a_constant_view_read_at_fixed_places_is_read_through_a_root_constant_buffer() {
    use super::super::{ConstRoot, USER_CONST_ROOT};
    let native = const_reader(&[(0, 10, 16, 125), (0, 8, 4, 125)], ResourceType::Cbv);
    let off = with_const_roots(false, || lower_native(&native, Vec::new()));
    assert!(off.const_roots.is_empty());
    assert!(!off.user_data.iter().any(|u| u.root == RootType::Other(USER_CONST_ROOT)));
    let on = with_const_roots(true, || lower_native(&native, Vec::new()));
    validated(&on);
    // the view at entry 0 of table 1, read to byte 32 (the dwordx4 at 16)
    assert_eq!(on.const_roots, vec![ConstRoot { table: 1, entry: 0, reg: 0, max_bytes: 32 }]);
    let words: Vec<_> = on.user_data.iter().filter(|u| u.root == RootType::Other(USER_CONST_ROOT)).collect();
    assert_eq!(words.len(), 1);
    assert_eq!(words[0].slot, 0);
    // every other user-data dword is where it was, and the root views are the plain form's
    let others: Vec<_> = on.user_data.iter().filter(|u| u.root != RootType::Other(USER_CONST_ROOT)).copied().collect();
    assert_eq!(others, off.user_data);
    assert_eq!((&on.root_cbvs, &on.root_srvs, &on.root_uavs), (&off.root_cbvs, &off.root_srvs, &off.root_uavs));
    assert!(on.dxil != off.dxil);
    // (the switch off is the plain form, byte for byte)
    let again = with_const_roots(false, || lower_native(&native, Vec::new()));
    assert!(again.dxil == off.dxil);
}

#[test]
fn only_constant_views_read_at_fixed_offsets_take_a_root_constant_buffer() {
    // a raw (shader resource) view: none
    let srv = with_const_roots(true, || lower_native(&const_reader(&[(0, 8, 16, 125)], ResourceType::Srv), Vec::new()));
    assert!(srv.const_roots.is_empty());
    // a constant view read only at an offset the code computes (soffset s5): none
    let computed = with_const_roots(true, || lower_native(&const_reader(&[(0, 8, 16, 5)], ResourceType::Cbv), Vec::new()));
    assert!(computed.const_roots.is_empty());
    // in a pixel program: none (compute only)
    assert!(with_const_roots(true, || lower_user_data_ps(true)).const_roots.is_empty());
}

#[test]
fn at_most_six_views_take_root_constant_buffers_those_read_most_first() {
    use super::super::CONST_ROOTS_MAX;
    // views 0..7, view 7 read three times, view 6 twice, the others once
    let mut loads: Vec<(u32, u32, u32, u32)> = (0..8).map(|e| (e, 8, 4 * e, 125)).collect();
    loads.extend([(7, 8, 0, 125), (7, 9, 8, 125), (6, 8, 0, 125)]);
    let native = const_reader(&loads, ResourceType::Cbv);
    let on = with_const_roots(true, || lower_native(&native, Vec::new()));
    validated(&on);
    assert_eq!(on.const_roots.len(), CONST_ROOTS_MAX);
    assert_eq!((on.const_roots[0].entry, on.const_roots[1].entry), (7, 6));
    assert!(on.const_roots.iter().enumerate().all(|(k, r)| r.reg == k as u8 && r.table == 1));
    // (view 7's loads reach byte 28 + 4 and byte 8 + 8)
    assert_eq!(on.const_roots[0].max_bytes, 32);
    let words = on.user_data.iter().filter(|u| u.root == RootType::Other(super::super::USER_CONST_ROOT)).count();
    assert_eq!(words, CONST_ROOTS_MAX);
    assert!(super::words::root_layout(&on).cost() + 2 * CONST_ROOTS_MAX as u32 + dilih_abi::binding::RootLayout::RESERVE_DWORDS <= 64);
}

/// `LARP_CS_TABLE_ROOTS` / `LARP_GFX_TABLE_ROOTS`: `f` with the switches as given.
fn with_table_roots<R>(on: bool, f: impl FnOnce() -> R) -> R {
    super::super::TEST_TABLE_ROOTS.set(Some(on));
    let r = f();
    super::super::TEST_TABLE_ROOTS.set(None);
    r
}

#[test]
fn a_tables_words_at_fixed_entries_are_read_through_a_root_constant_buffer() {
    use super::super::USER_TABLE_ROOT;
    for entries in [&[0u32, 2][..], &[3, 1, 1], &[0, 1, 2, 3, 4, 5]] {
        let native = cs(entries, &[]);
        let off = with_table_roots(false, || lower_native(&native, Vec::new()));
        assert!(off.table_roots.is_empty());
        let on = with_table_roots(true, || lower_native(&native, Vec::new()));
        validated(&on);
        assert_eq!(on.table_roots, vec![1], "{entries:?}");
        let words: Vec<_> = on.user_data.iter().filter(|u| u.root == RootType::Other(USER_TABLE_ROOT)).collect();
        assert_eq!(words.len(), 1, "{entries:?}");
        assert_eq!(words[0].slot, 1);
        // the stage still declares its lists (the host makes them, and finds the table's there)
        assert!(on.root_srvs.contains(&SLOT_TABLES));
        let others: Vec<_> = on.user_data.iter().filter(|u| u.root != RootType::Other(USER_TABLE_ROOT)).copied().collect();
        assert_eq!(others, off.user_data, "{entries:?}");
        assert!(on.dxil != off.dxil);
        assert!(with_table_roots(false, || lower_native(&native, Vec::new())).dxil == off.dxil);
    }
}

/// The translation a refused pipeline is made again from (`translate_untabled`): with the
/// switches on, no table read through a root constant buffer, and the bytes of the switches off.
#[test]
fn without_table_roots_a_program_translates_as_with_the_switches_off() {
    for entries in [&[0u32, 2][..], &[3, 1, 1], &[0, 1, 2, 3, 4, 5]] {
        let native = cs(entries, &[]);
        let off = with_table_roots(false, || lower_native(&native, Vec::new()));
        let untabled = with_table_roots(true, || super::without_table_roots(|| lower_native(&native, Vec::new())));
        validated(&untabled);
        assert!(untabled.table_roots.is_empty(), "{entries:?}");
        assert!(untabled.dxil == off.dxil, "{entries:?}");
        assert_eq!(untabled.user_data, off.user_data, "{entries:?}");
        // (and the hold ends with the call)
        assert_eq!(with_table_roots(true, || lower_native(&native, Vec::new())).table_roots, vec![1]);
    }
}

#[test]
fn table_and_constant_roots_go_together_within_the_budget() {
    let native = const_reader(&[(0, 10, 16, 125), (1, 8, 0, 125)], ResourceType::Cbv);
    let both = with_table_roots(true, || with_const_roots(true, || lower_native(&native, Vec::new())));
    validated(&both);
    assert_eq!(both.const_roots.len(), 2);
    assert_eq!(both.table_roots, vec![1]);
    let cost = super::words::root_layout(&both).cost() + 2 * 3;
    assert!(cost + dilih_abi::binding::RootLayout::RESERVE_DWORDS <= 64);
}

/// `LARP_PACKED_SHIFT`: `f` with the switch as given.
fn with_packed_shift<R>(on: bool, f: impl FnOnce() -> R) -> R {
    super::super::TEST_PACKED_SHIFT.set(Some(on));
    let r = f();
    super::super::TEST_PACKED_SHIFT.set(None);
    r
}

#[test]
fn a_packed_word_takes_the_shift_from_its_bits_and_reads_no_table_of_shifts() {
    use super::super::shader::SLOT_SHIFTS;
    for entries in [&[0u32][..], &[3, 1, 1], &[0, 1, 2, 3]] {
        let native = cs(entries, &[]);
        let off = with_packed_shift(false, || lower_native(&native, Vec::new()));
        // (each raw store through a table's view reads its slot's shift from the host's table)
        assert!(off.root_srvs.contains(&SLOT_SHIFTS), "{entries:?}: {:?}", off.root_srvs);
        let on = with_packed_shift(true, || lower_native(&native, Vec::new()));
        validated(&on);
        assert!(!on.root_srvs.contains(&SLOT_SHIFTS), "{entries:?}: {:?}", on.root_srvs);
        assert!(on.root_srvs.contains(&SLOT_TABLES));
        assert_eq!(on.user_data, off.user_data, "{entries:?}: the same dwords");
        // and through the tables' root constant buffers too
        let both = with_table_roots(true, || with_packed_shift(true, || lower_native(&native, Vec::new())));
        validated(&both);
        assert!(!both.root_srvs.contains(&SLOT_SHIFTS), "{entries:?}: {:?}", both.root_srvs);
        // off again: the bytes of before
        assert!(with_packed_shift(false, || lower_native(&native, Vec::new())).dxil == off.dxil);
    }
}

#[test]
fn a_word_packs_its_shift_only_where_it_names_a_slot() {
    use super::super::shader::{CONSTANTS_IN_HEAP, PACKED_SHIFT_BITS, SHIFT_STRUCTURE, pack_shift};
    // the slot, and the shift over 4 in bits 29 and 30, which the program reads as (word >> 27) & 12
    for (slot, shift) in [(0u32, 0u32), (7, 4), (1 << 20, 8), ((1 << 29) - 1, 12)] {
        let w = pack_shift(slot, shift);
        assert_eq!(w & !PACKED_SHIFT_BITS, slot);
        assert_eq!((w >> 27) & 12, shift);
    }
    // bytes in the heap view, a structure's slot, and a slot past 2^29: as they were
    assert_eq!(pack_shift(CONSTANTS_IN_HEAP | 0x123, 8), CONSTANTS_IN_HEAP | 0x123);
    assert_eq!(pack_shift(5, SHIFT_STRUCTURE), 5);
    assert_eq!(pack_shift(1 << 29, 4), 1 << 29);
    assert_eq!(pack_shift(5, 6), 5);
}

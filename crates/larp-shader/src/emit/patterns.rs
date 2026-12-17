//! Pattern rules of single programs (`by_hash/patterns.rs`, `docs/dev/NATIVE-RULES.md`): a fix
//! that is one guard on every instruction of a kind in one program, where an operation on a
//! place ([`super::ops`]) would need the offset of each. An entry names a program by its hash
//! and the patterns it takes; which instructions a pattern fits is found here, in the program's
//! IR ([`plan`]), and the guard is made by the lowering in its own code (`lower/guards.rs`):
//! no offset, no console word and no text of the program is in the table.
//!
//! A pattern goes for the instructions of its kind in the named program alone, and a program no
//! entry names is lowered as before, instruction for instruction ([`form`] gives none).
//! `LARP_NATIVE_RULES` gates the entries like every table, and [`feed`] puts the ones that are
//! on into the program's cache key.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use crate::gfx10::{Fields, Operand};
use crate::ir::{Inst, Program, Reg, Value};

use super::by_hash::{self, Feed};

/// The patterns of one program.
pub(crate) struct Entry {
    /// The hash the program is known by.
    pub hash: u64,
    pub patterns: &'static [Pattern],
}

/// One pattern: every instruction of the program that fits it gets its guard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pattern {
    /// Every `v_sqrt_f32` whose source can be negative ([`never_negative`] does not show it 0
    /// or more) takes the root of a guarded source.
    Roots(Root),
    /// Every `v_rsq_f32` gives 0 unless its source is a number above 0 and its result one.
    InverseRoots,
    /// Every `v_rcp_f32` gives 0 unless its source and its result are numbers (a source of 0
    /// has an infinite result). Not `v_rcp_iflag_f32`, the unsigned division's estimate.
    Reciprocals,
    /// Every `v_log_f32` of a sum `plus + c` (`v_add_f32` with the literal `plus`, the bits of
    /// a float): `c` is 0 where it is no number, and the logarithm is `least` (bits of a float)
    /// where the sum is not a number above 0. A logarithm of anything else is left.
    LogsOfSums { plus: u32, least: u32 },
    /// Every `ds_swizzle_b32` within quads: a lane whose source lane is outside EXEC reads its
    /// own register (the console reads 0 there, the translation what the lane holds).
    QuadsOwn,
    /// Every float sum over the wave: a lane whose term is no number adds 0. A sum the
    /// compiler expanded in a whole-wave section (`super::wave`, lowered as one wave
    /// operation) takes the guard on its lanes' terms; a sum of DPP `v_add_f32` outside such
    /// a section ([`sum_start`]) on its first add's.
    SumsOfNumbers,
    /// Every `image_store` to the image whose descriptor is at byte `table` of its descriptor
    /// table: a channel that is no number is stored as `otherwise` (bits of a float).
    StoresOfNumbers { table: u32, otherwise: u32 },
}

/// The guards of [`Pattern::Roots`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Root {
    /// The root of the greater of the source and 0: 0 for a source below 0 or no number.
    Held,
    /// 0 unless the source is a number above 0 (an infinite source gives 0 too).
    Safe,
}

/// What the lowering does at one instruction of the program being lowered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form {
    Root(Root),
    InverseRoot,
    Reciprocal,
    /// `v_add_f32`: source `term` (0 or 1), the one that is not the literal, is 0 where no number.
    Addend { term: u8 },
    /// `v_log_f32`: `least` (bits) where the source is not a number above 0.
    Log { least: u32 },
    QuadOwn,
    /// The first `v_add_f32` of a sum over the wave: both its terms are 0 where no number.
    SumStart,
}

/// The bits of positive infinity: a float is a number (not a NaN, not infinite) where its
/// bits without the sign are below them. The guards test bits (`lower/guards.rs`).
pub(crate) const INFINITE: u32 = 0x7F80_0000;

/// Whether the float with these bits is a number, as the guards test it.
#[cfg(test)]
pub(crate) fn is_number(bits: u32) -> bool {
    bits & 0x7FFF_FFFF < INFINITE
}

/// Whether the float with these bits is a number above 0, as the guards test it.
#[cfg(test)]
pub(crate) fn is_number_above_zero(bits: u32) -> bool {
    bits.wrapping_sub(1) < INFINITE - 1
}

/// The table.
const TABLE: &[Entry] = include!("by_hash/patterns.rs");

thread_local! {
    /// The patterns [`of`] gives every program on this thread ([`with`]).
    static TEST: std::cell::Cell<Option<&'static [Pattern]>> = const { std::cell::Cell::new(None) };
    /// The plan of the program being lowered on this thread ([`enter`]).
    static CURRENT: std::cell::RefCell<Option<Rc<Plan>>> = const { std::cell::RefCell::new(None) };
    /// The offsets of the instructions the lowering made a guard at since [`enter`] ([`made`]).
    static MADE: std::cell::RefCell<BTreeSet<usize>> = const { std::cell::RefCell::new(BTreeSet::new()) };
    /// The sections whose sums' terms the lowering guarded since [`enter`] ([`made_sum`]).
    static MADE_SUMS: std::cell::RefCell<BTreeSet<usize>> = const { std::cell::RefCell::new(BTreeSet::new()) };
}

/// Runs `f` with `patterns` as the patterns of every program entered on this thread (tests).
#[cfg(test)]
pub(crate) fn with<R>(patterns: &'static [Pattern], f: impl FnOnce() -> R) -> R {
    let before = TEST.replace(Some(patterns));
    let result = f();
    TEST.set(before);
    result
}

/// The patterns of the program with hash `h` that are on.
pub(crate) fn of(h: u64) -> &'static [Pattern] {
    if let Some(patterns) = TEST.get() {
        return patterns;
    }
    match TABLE.iter().find(|e| e.hash == h) {
        Some(e) if by_hash::native(h) => e.patterns,
        _ => &[],
    }
}

/// What [`super::by_hash::rules_for_program`] digests of the patterns of the program with hash
/// `h` (tag "PATTERNS"): the entry's values, whatever they fit in the code (that is the code's,
/// which the key holds already).
pub(super) fn feed(h: u64, f: &mut Feed) -> bool {
    let patterns = of(h);
    if patterns.is_empty() {
        return false;
    }
    f.u64(0x5041_5454_4552_4e53);
    f.list(patterns, |f, p| match *p {
        Pattern::Roots(Root::Held) => f.u64(0),
        Pattern::Roots(Root::Safe) => f.u64(1),
        Pattern::InverseRoots => f.u64(2),
        Pattern::Reciprocals => f.u64(3),
        Pattern::LogsOfSums { plus, least } => {
            f.u64(4);
            f.u32(plus);
            f.u32(least);
        }
        Pattern::QuadsOwn => f.u64(5),
        Pattern::SumsOfNumbers => f.u64(6),
        Pattern::StoresOfNumbers { table, otherwise } => {
            f.u64(7);
            f.u32(table);
            f.u32(otherwise);
        }
    });
    true
}

/// What the patterns of a program fit in its code: the guard of each instruction, by the
/// instruction's offset (copies of a block share their instructions' offsets, and their
/// guards), and the stores' rule, which goes by the image.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Plan {
    at: HashMap<usize, (&'static str, Form)>,
    /// The whole-wave sections that leave a float sum over the wave, by the offset of the
    /// instruction that starts each (another form of the program, its IR built again, has
    /// other values but the same offsets), for [`Pattern::SumsOfNumbers`].
    sums: BTreeSet<usize>,
    /// (byte of the descriptor table, bits stored for a channel that is no number)
    stores: Vec<(u32, u32)>,
    /// Instructions of a pattern's kind the pattern leaves: roots of a source shown 0 or more,
    /// logarithms of no such sum.
    left: usize,
    /// How many instructions of each kind a pattern looks at the program has, by name (a
    /// DPP instruction as `name/dpp`), for the note.
    kinds: BTreeMap<String, usize>,
}

impl Plan {
    fn nothing(&self) -> bool {
        self.at.is_empty() && self.stores.is_empty() && self.sums.is_empty()
    }

    /// How many instructions take `form` (any root for a root, any addend for an addend).
    pub(crate) fn count(&self, form: Form) -> usize {
        self.at.values().filter(|e| std::mem::discriminant(&e.1) == std::mem::discriminant(&form)).count()
    }

    /// See [`Plan::left`].
    #[cfg(test)]
    pub(crate) fn left(&self) -> usize {
        self.left
    }
}

/// A float constant operand that is 0 or more: the inline integers 0 to 64 (as floats: 0 and
/// denormals), the inline floats above 0, or a literal with a number's bits and no sign.
fn positive_constant(op: &Operand) -> bool {
    match *op {
        Operand::Const(c) => (128..=192).contains(&c) || matches!(c, 240 | 242 | 244 | 246 | 248),
        Operand::Literal(bits) => bits <= 0x7F80_0000,
        _ => false,
    }
}

/// The plain VALU fields of `inst`: no SDWA selection and no DPP.
fn plain(inst: &Inst) -> Option<&crate::gfx10::Valu> {
    match &inst.fields {
        Fields::Valu(v) if v.sdwa.is_none() && v.dpp.is_none() => Some(v),
        _ => None,
    }
}

/// The instruction that writes the register source `k` of `inst` reads.
fn made_by<'a>(inst: &Inst, k: usize, defs: &HashMap<Value, &'a Inst>) -> Option<&'a Inst> {
    let Fields::Valu(v) = &inst.fields else { return None };
    let &Operand::Vector { reg, .. } = v.src.get(k)? else { return None };
    defs.get(&inst.read(Reg::V(reg))?).copied()
}

/// Whether the source of the root `inst` is shown 0 or more (or no number, which no root
/// makes): it is read through the absolute-value modifier, or it is the greater of a constant
/// that is 0 or more and anything (`v_max_f32`, which gives the constant for a NaN).
// shortcut: the source is taken as its last write made it. A lane the write's EXEC left out
// holds an older value there, which is not looked at: the compiler masks a write with the
// EXEC its readers run under.
fn never_negative(inst: &Inst, defs: &HashMap<Value, &Inst>) -> bool {
    let Fields::Valu(v) = &inst.fields else { return false };
    if v.neg & 1 != 0 {
        return false;
    }
    if v.abs & 1 != 0 {
        return true;
    }
    made_by(inst, 0, defs).is_some_and(|d| {
        d.name() == "v_max_f32"
            && plain(d).is_some_and(|m| m.src.iter().enumerate().any(|(k, s)| (m.neg | m.abs) >> k & 1 == 0 && positive_constant(s)))
    })
}

/// Whether `inst` is a `v_add_f32` through DPP that starts a sum over the wave: the compiler
/// folds a wave's values with adds that each read their first source from another lane (row
/// and quad patterns, then across rows), each add taking the sum the add before left. The
/// first of them is the one whose DPP source no DPP instruction made: its sources are the
/// lanes' own terms.
fn sum_start(inst: &Inst, defs: &HashMap<Value, &Inst>) -> bool {
    let Fields::Valu(v) = &inst.fields else { return false };
    inst.name() == "v_add_f32"
        && v.sdwa.is_none()
        && v.dpp.is_some()
        && matches!(v.src.first(), Some(Operand::Vector { .. }))
        && made_by(inst, 0, defs).is_none_or(|d| !matches!(&d.fields, Fields::Valu(m) if m.dpp.is_some()))
}

/// Whether a `ds_swizzle_b32` of this offset reads within each quad (as `lower::quad_swizzle`).
fn quad_swizzle(offset: u32) -> bool {
    offset & 0x8000 != 0 || offset & 0x1C == 0x1C && offset & 0x380 == 0 && offset >> 10 & 0x1F < 4
}

/// What `patterns` fit in `p`.
pub(crate) fn plan(patterns: &[Pattern], p: &Program) -> Plan {
    let mut plan = Plan::default();
    if patterns.is_empty() {
        return plan;
    }
    let insts = || p.blocks.iter().flat_map(|b| b.insts.iter()).filter(|i| super::sites::Synthetic::of(&i.machine).is_none());
    let defs: HashMap<Value, &Inst> = insts().flat_map(|i| i.writes.iter().map(move |w| (w.1, i))).collect();
    // the instructions inside whole-wave sections, which the lowering does not lower one by
    // one, and the terms of the float sums the sections leave
    let mut inside: BTreeSet<usize> = BTreeSet::new();
    if patterns.contains(&Pattern::SumsOfNumbers) {
        use super::wave::{Op, Shape};
        for (b, block) in p.blocks.iter().enumerate() {
            for (start, section) in super::wave::sections(p, b) {
                inside.extend(block.insts[start + 1..section.end].iter().map(|i| i.machine.offset));
                if section.shapes.values().any(|shape| matches!(shape, Shape::Active(Op::AddF, ..) | Shape::Prefix(Op::AddF, ..))) {
                    plan.sums.insert(block.insts[start].machine.offset);
                }
            }
        }
    }
    for inst in insts() {
        let name = inst.name();
        let dpp = matches!(&inst.fields, Fields::Valu(v) if v.dpp.is_some());
        if dpp || matches!(name, "v_sqrt_f32" | "v_rsq_f32" | "v_rcp_f32" | "v_log_f32" | "ds_swizzle_b32" | "image_store") {
            *plan.kinds.entry(format!("{name}{}", if dpp { "/dpp" } else { "" })).or_default() += 1;
        }
    }
    for pattern in patterns {
        if let Pattern::StoresOfNumbers { table, otherwise } = *pattern {
            plan.stores.push((table, otherwise));
            continue;
        }
        for inst in insts() {
            let name = inst.name();
            let form = match (*pattern, name) {
                (Pattern::Roots(root), "v_sqrt_f32") if plain(inst).is_some() => {
                    if never_negative(inst, &defs) {
                        plan.left += 1;
                        continue;
                    }
                    Form::Root(root)
                }
                (Pattern::InverseRoots, "v_rsq_f32") if plain(inst).is_some() => Form::InverseRoot,
                (Pattern::Reciprocals, "v_rcp_f32") if plain(inst).is_some() => Form::Reciprocal,
                (Pattern::LogsOfSums { plus, least }, "v_log_f32") => {
                    // the sum: `v_add_f32` of the literal and one other source, read as it is
                    let sum = plain(inst).filter(|v| (v.neg | v.abs) & 1 == 0).and_then(|_| made_by(inst, 0, &defs)).and_then(|d| {
                        let m = plain(d).filter(|m| d.name() == "v_add_f32" && m.src.len() == 2 && !m.clamp && m.omod == 0)?;
                        let literal = m.src.iter().position(|s| *s == Operand::Literal(plus))?;
                        ((m.neg | m.abs) >> literal & 1 == 0).then_some((d, 1 - literal as u8))
                    });
                    let Some((add, term)) = sum else {
                        plan.left += 1;
                        continue;
                    };
                    plan.at.insert(add.machine.offset, ("v_add_f32", Form::Addend { term }));
                    Form::Log { least }
                }
                (Pattern::QuadsOwn, "ds_swizzle_b32") => match &inst.fields {
                    Fields::Ds { offset0, offset1, gds: false, .. } if quad_swizzle(u32::from(*offset0) | u32::from(*offset1) << 8) => Form::QuadOwn,
                    _ => continue,
                },
                (Pattern::SumsOfNumbers, "v_add_f32") if !inside.contains(&inst.machine.offset) && sum_start(inst, &defs) => Form::SumStart,
                _ => continue,
            };
            plan.at.insert(inst.machine.offset, (name, form));
        }
    }
    plan
}

/// Restores the plan that held before [`enter`] when dropped, and says once for a program
/// with a plan at how many of its instructions the lowering made a guard ([`made`]: over
/// every form of the program it tried).
pub(crate) struct Entered {
    before: Option<Rc<Plan>>,
    made_before: BTreeSet<usize>,
    sums_before: BTreeSet<usize>,
    hash: u64,
}

impl Drop for Entered {
    fn drop(&mut self) {
        let plan = CURRENT.replace(self.before.take());
        let made = MADE.replace(std::mem::take(&mut self.made_before));
        let sums = MADE_SUMS.replace(std::mem::take(&mut self.sums_before));
        static SAID: std::sync::Mutex<BTreeSet<u64>> = std::sync::Mutex::new(BTreeSet::new());
        if let Some(plan) = plan
            && SAID.lock().is_ok_and(|mut said| said.insert(self.hash))
        {
            eprintln!(
                "NATIVE-PATTERNS {:016x}: the lowering made guards at {} of the {} instructions planned and on the sums' terms of {} of the {} whole-wave sections planned",
                self.hash,
                made.len(),
                plan.at.len(),
                sums.len(),
                plan.sums.len()
            );
        }
    }
}

/// Notes that the lowering made the guard of `inst`.
pub(crate) fn made(inst: &Inst) {
    MADE.with_borrow_mut(|made| {
        made.insert(inst.machine.offset);
    });
}

/// Notes that the lowering guarded the terms of a sum over the wave that the whole-wave
/// section starting at offset `section` leaves.
pub(crate) fn made_sum(section: usize) {
    MADE_SUMS.with_borrow_mut(|made| {
        made.insert(section);
    });
}

/// Whether the current plan guards the terms of the float sums over the wave that the
/// whole-wave section starting at offset `section` leaves.
pub(crate) fn sum_term(section: usize) -> bool {
    CURRENT.with_borrow(|plan| plan.as_ref().is_some_and(|p| p.sums.contains(&section)))
}

/// Makes the plan of the program with hash `hash` and IR `p` the current one on this thread
/// until the result is dropped: the lowering reads it for every form of the program it tries.
pub(crate) fn enter(hash: u64, p: &Program) -> Entered {
    let patterns = of(hash);
    let plan = plan(patterns, p);
    if !patterns.is_empty() {
        note(hash, &plan);
    }
    Entered { before: CURRENT.replace((!plan.nothing()).then(|| Rc::new(plan))), made_before: MADE.take(), sums_before: MADE_SUMS.take(), hash }
}

/// The guard the current plan has for `inst`, if any.
pub(crate) fn form(inst: &Inst) -> Option<Form> {
    CURRENT.with_borrow(|plan| {
        let &(name, form) = plan.as_ref()?.at.get(&inst.machine.offset)?;
        (name == inst.name() && super::sites::Synthetic::of(&inst.machine).is_none()).then_some(form)
    })
}

/// Whether the current plan has a rule for any image's stores.
pub(crate) fn stores() -> bool {
    CURRENT.with_borrow(|plan| plan.as_ref().is_some_and(|p| !p.stores.is_empty()))
}

/// What the current plan stores for a channel that is no number in the image whose descriptor
/// is at byte `table` of its descriptor table, if it has a rule for it.
pub(crate) fn store(table: u32) -> Option<u32> {
    CURRENT.with_borrow(|plan| plan.as_ref()?.stores.iter().find(|s| s.0 == table).map(|s| s.1))
}

/// Notes that the store at `offset` of the program with hash `hash` took its rule: one line
/// the first time (the plan cannot count stores, which go by their image's descriptor).
pub(crate) fn stored(hash: u64, offset: usize, table: u32) {
    static SAID: std::sync::Mutex<BTreeSet<(u64, usize)>> = std::sync::Mutex::new(BTreeSet::new());
    if SAID.lock().is_ok_and(|mut said| said.insert((hash, offset))) {
        eprintln!("NATIVE-PATTERNS {hash:016x}: the store at {offset:#x} to the image at table byte {table:#x} stores numbers only");
    }
}

/// One line about what the patterns of a program fit, the first time it is planned (this crate
/// has no log).
fn note(hash: u64, plan: &Plan) {
    static SAID: std::sync::Mutex<BTreeSet<u64>> = std::sync::Mutex::new(BTreeSet::new());
    if !SAID.lock().is_ok_and(|mut said| said.insert(hash)) {
        return;
    }
    let n = |form| plan.count(form);
    eprintln!(
        "NATIVE-PATTERNS {hash:016x}: {} guards ({} roots, {} inverse roots, {} reciprocals, {} logarithms of {} sums, {} quad reads, {} sum starts), \
         {} of their kind left as they were, {} whole-wave sections with float sums over the wave, {} images with stores of numbers only",
        plan.at.len(),
        n(Form::Root(Root::Held)),
        n(Form::InverseRoot),
        n(Form::Reciprocal),
        n(Form::Log { least: 0 }),
        n(Form::Addend { term: 0 }),
        n(Form::QuadOwn),
        n(Form::SumStart),
        plan.left,
        plan.sums.len(),
        plan.stores.len(),
    );
    let kinds: Vec<String> = plan.kinds.iter().map(|(name, n)| format!("{n} {name}")).collect();
    eprintln!("NATIVE-PATTERNS {hash:016x}: the program has {}", if kinds.is_empty() { "none of their kinds".to_owned() } else { kinds.join(", ") });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ir;

    /// A program of our own words, then `s_endpgm`.
    fn program(words: &[u32]) -> Program {
        let bytes: Vec<u8> = words.iter().chain(&[0xBF81_0000]).flat_map(|w| w.to_le_bytes()).collect();
        ir::build(&bytes, true, 16).expect("ir::build")
    }

    fn texts(p: &Program) -> Vec<String> {
        p.blocks.iter().flat_map(|b| b.insts.iter()).map(|i| i.machine.text(p.wave64)).collect()
    }

    /// The forms of `plan` by the index of their instruction in `p`.
    fn forms(plan: &Plan, p: &Program) -> Vec<Option<Form>> {
        p.blocks.iter().flat_map(|b| b.insts.iter()).map(|i| plan.at.get(&i.machine.offset).filter(|e| e.0 == i.name()).map(|e| e.1)).collect()
    }

    /// `v_sqrt_f32 v2, v1`; `v_max_f32 v3, lit(1e-4), v1`, `v_sqrt_f32 v4, v3`;
    /// `v_sqrt_f32 v5, |v1|` (long form); `v_max_f32 v6, -1.0, v1`, `v_sqrt_f32 v7, v6`;
    /// `v_rsq_f32 v8, v1`; `v_rcp_f32 v9, v1`; `v_rcp_iflag_f32 v10, v1`.
    const ROOTS: [u32; 11] = [
        0x7E04_6701, 0x2006_02FF, 0x38D1_B717, 0x7E08_6703, 0xD5B3_0105, 0x0000_0101, 0x200C_02F3, 0x7E0E_6706, 0x7E10_5D01, 0x7E12_5501,
        0x7E14_5701,
    ];

    #[test]
    fn the_roots_program_is_what_its_comment_says() {
        assert_eq!(
            texts(&program(&ROOTS)),
            [
                "v_sqrt_f32 v2, v1",
                "v_max_f32 v3, lit(0x38d1b717), v1",
                "v_sqrt_f32 v4, v3",
                "v_sqrt_f32 v5, abs(v1)",
                "v_max_f32 v6, -1.0, v1",
                "v_sqrt_f32 v7, v6",
                "v_rsq_f32 v8, v1",
                "v_rcp_f32 v9, v1",
                "v_rcp_iflag_f32 v10, v1",
                "s_endpgm",
            ]
        );
    }

    /// A root pattern takes the roots whose source can be negative and leaves the root of an
    /// absolute value and of a value held above 0; the other patterns take every instruction
    /// of their kind, and no other.
    #[test]
    fn roots_and_reciprocals_by_their_kind() {
        let p = program(&ROOTS);
        for root in [Root::Held, Root::Safe] {
            let plan = plan(&[Pattern::Roots(root)], &p);
            let r = Some(Form::Root(root));
            assert_eq!(forms(&plan, &p), [r, None, None, None, None, r, None, None, None, None]);
            assert_eq!((plan.count(Form::Root(Root::Held)), plan.left()), (2, 2));
        }
        let plan = plan(&[Pattern::InverseRoots, Pattern::Reciprocals], &p);
        let mut want = vec![None; 10];
        want[6] = Some(Form::InverseRoot);
        want[7] = Some(Form::Reciprocal);
        assert_eq!(forms(&plan, &p), want);
        assert!(super::plan(&[], &p).nothing());
        assert!(super::plan(&[Pattern::QuadsOwn, Pattern::SumsOfNumbers, Pattern::LogsOfSums { plus: 0x38D1_B717, least: 0 }], &p).nothing());
    }

    /// `v_add_f32 v2, lit(K), v1`, `v_log_f32 v3, v2`; `v_log_f32 v4, v1`;
    /// `v_add_f32 v5, lit(K + 1), v1`, `v_log_f32 v6, v5`; `v_add_f32 v7, v1, v1`.
    const K: u32 = 0x3B4B_7E21;
    const LOGS: [u32; 8] = [0x0604_02FF, K, 0x7E06_4F02, 0x7E08_4F01, 0x060A_02FF, K + 1, 0x7E0C_4F05, 0x060E_0301];

    #[test]
    fn a_logarithm_of_the_named_sum_alone() {
        let p = program(&LOGS);
        assert_eq!(
            texts(&p)[..6],
            ["v_add_f32 v2, lit(0x3b4b7e21), v1", "v_log_f32 v3, v2", "v_log_f32 v4, v1", "v_add_f32 v5, lit(0x3b4b7e22), v1", "v_log_f32 v6, v5", "v_add_f32 v7, v1, v1"]
        );
        let plan = plan(&[Pattern::LogsOfSums { plus: K, least: 0xC2FC_0000 }], &p);
        let mut want = vec![None; 7];
        want[0] = Some(Form::Addend { term: 1 });
        want[1] = Some(Form::Log { least: 0xC2FC_0000 });
        assert_eq!(forms(&plan, &p), want);
        assert_eq!(plan.left(), 2);
    }

    /// `ds_swizzle_b32 v2, v1` with the quad selectors 1, 0, 3, 2 (offset 0x80b1), and with
    /// the masks of a read 16 lanes away (and 0x1f, xor 0x10: offset 0x401f).
    #[test]
    fn a_swizzle_within_quads_alone() {
        let p = program(&[0xD8D4_80B1, 0x0200_0001, 0xD8D4_401F, 0x0300_0001]);
        assert!(texts(&p)[..2].iter().all(|t| t.starts_with("ds_swizzle_b32")), "{:?}", texts(&p));
        let plan = plan(&[Pattern::QuadsOwn], &p);
        assert_eq!(forms(&plan, &p), [Some(Form::QuadOwn), None, None]);
    }

    /// `v_add_f32 v2, v1, v1` through DPP with the quad pattern 1, 0, 3, 2, then
    /// `v_add_f32 v2, v2, v2` with 2, 3, 0, 1: the first starts a sum, the second goes on
    /// with it; a plain add starts none.
    #[test]
    fn the_first_add_of_a_sum_over_the_wave() {
        let p = program(&[0x0604_02FA, 0xFF00_B101, 0x0604_04FA, 0xFF00_4E02, 0x0606_0301]);
        assert_eq!(texts(&p).len(), 4, "{:?}", texts(&p));
        let plan = plan(&[Pattern::SumsOfNumbers], &p);
        assert_eq!(forms(&plan, &p), [Some(Form::SumStart), None, None, None]);
    }

    /// A wave's float sum as the compiler expands it, in a whole-wave section:
    /// `s_or_saveexec_b32 s20, -1`; `v_cndmask_b32 v2, 0, v1, s20` (0 in the lanes that were
    /// not in EXEC); `v_add_f32` through DPP of v2 with the quad patterns 1, 0, 3, 2 and
    /// 2, 3, 0, 1, the half-row and the row mirror; `v_permlanex16_b32 v3, v2, -1, -1`;
    /// `v_add_f32 v2, v2, v3`; `s_mov_b32 exec_lo, s20`; `v_mov_b32 v1, v2`.
    pub(crate) const SECTION_SUM: [u32; 16] = [
        0xBE94_3DC1, 0xD501_0002, 0x0052_0280, 0x0604_04FA, 0xFF00_B102, 0x0604_04FA, 0xFF00_4E02, 0x0604_04FA, 0xFF01_4102,
        0x0604_04FA, 0xFF01_4002, 0xD778_0003, 0x0305_8302, 0x0604_0702, 0xBEFE_0314, 0x7E02_0302,
    ];

    /// A sum in a whole-wave section: its terms are planned (the sum the section leaves), and
    /// none of its DPP adds, which the lowering does not lower one by one.
    #[test]
    fn a_sum_in_a_whole_wave_section_by_its_terms() {
        // (a wave of 32: the section's steps sum 32 lanes)
        let bytes: Vec<u8> = SECTION_SUM.iter().chain(&[0xBF81_0000]).flat_map(|w| w.to_le_bytes()).collect();
        let p = ir::build(&bytes, false, 16).expect("ir::build");
        let t = texts(&p);
        assert!(t[1].starts_with("v_cndmask_b32") && t[6].starts_with("v_permlanex16_b32") && t[9].starts_with("v_mov_b32"), "{t:?}");
        let plan = plan(&[Pattern::SumsOfNumbers], &p);
        assert_eq!(plan.sums.len(), 1, "{t:?}");
        assert_eq!(plan.count(Form::SumStart), 0);
        assert!(super::plan(&[Pattern::Roots(Root::Held)], &p).nothing());
    }

    /// The table: each program once, each entry with patterns, no pattern twice, and at most
    /// one rule for an image.
    #[test]
    fn the_table_is_well_formed() {
        for (i, e) in TABLE.iter().enumerate() {
            assert!(!e.patterns.is_empty(), "entry {i}");
            assert!(TABLE[..i].iter().all(|o| o.hash != e.hash), "entry {i} is listed twice");
            for (k, p) in e.patterns.iter().enumerate() {
                let same = |o: &Pattern| match (p, o) {
                    (Pattern::StoresOfNumbers { table: a, .. }, Pattern::StoresOfNumbers { table: b, .. }) => a == b,
                    (Pattern::Roots(_), Pattern::Roots(_)) | (Pattern::LogsOfSums { .. }, Pattern::LogsOfSums { .. }) => true,
                    _ => p == o,
                };
                assert!(!e.patterns[..k].iter().any(same), "entry {i}: pattern {k} is there twice");
                match *p {
                    Pattern::LogsOfSums { plus, least } => assert!(f32::from_bits(plus).is_finite() && f32::from_bits(least).is_finite(), "entry {i}"),
                    Pattern::StoresOfNumbers { table, otherwise } => assert!(table.is_multiple_of(4) && f32::from_bits(otherwise).is_finite(), "entry {i}"),
                    _ => {}
                }
            }
        }
    }

    /// `LARP_NATIVE_RULES=none` and a list without the program: no pattern, and the digest of
    /// a program no table names.
    #[test]
    fn no_pattern_without_native_rules() {
        let h = TABLE[0].hash;
        assert!(!of(h).is_empty());
        assert!(of(h ^ 1).is_empty());
        for rules in [by_hash::NativeRules::None, by_hash::NativeRules::Only(vec!["ffff".into()])] {
            assert!(by_hash::with_native_rules(rules, || of(h).is_empty()));
        }
        let prefix = format!("{h:016x}")[..6].to_owned();
        assert!(by_hash::with_native_rules(by_hash::NativeRules::Only(vec![prefix]), || !of(h).is_empty()));
    }

    /// A program is planned by its own entry: the plan of another program's hash is empty.
    #[test]
    fn a_plan_is_entered_for_its_program_alone() {
        let p = program(&ROOTS);
        let root = crate::ir::Inst::clone(&p.blocks[0].insts[0]);
        let named = TABLE.iter().find(|e| e.patterns.contains(&Pattern::Roots(Root::Held))).expect("a program with roots").hash;
        assert_eq!(form(&root), None);
        {
            let _plan = enter(named, &p);
            assert_eq!(form(&root), Some(Form::Root(Root::Held)));
            {
                let _other = enter(named ^ 1, &p);
                assert_eq!(form(&root), None);
            }
            assert_eq!(form(&root), Some(Form::Root(Root::Held)));
        }
        assert_eq!(form(&root), None);
    }
}

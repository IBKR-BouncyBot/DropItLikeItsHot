//! Operations on single places of single programs (`by_hash/ops.rs`, `docs/dev/NATIVE-RULES.md`):
//! what a fix needs that is more code than the program has room for, so that no stretch of its
//! console code can be swapped for it ([`super::by_hash::Code`]). An operation names a place by
//! the offset of one instruction and says in a few numbers what is done there; the instructions
//! it plants are ours, encoded here, and go into the program's IR after it is decoded
//! ([`applied`], from `crate::spill::build`, which every translation builds its IR with).
//!
//! Every operation checks its place first ([`Op::edit`]): the instruction at the offset must be
//! the one the operation is for, with the registers it names. If one operation of an entry does
//! not fit, none of the entry's is applied and the program stays as it was, with one line
//! ([`note`]); and a program that does not translate with its operations is translated once
//! more without them (`translate_for_host`, [`without`]). A wrong offset then costs a fix, not a
//! program.
//!
//! The key of an entry is the length and FNV-1a of the program's code as stored, as a
//! [`super::by_hash::Code`] rule's, so that containers that differ only around the code share
//! it; `LARP_NATIVE_RULES` goes by the hash of the program being translated on the thread.

use crate::gfx10::{self, Instruction};
use crate::ir::{self, Block, Inst, Program, Reg};

use super::by_hash::{self, Feed};

/// The operations of one program under one switch.
pub(crate) struct Entry {
    /// The key: the length in bytes and the FNV-1a (64-bit) of the program's GFX10 code as stored.
    pub len: usize,
    pub fnv: u64,
    pub when: When,
    pub ops: &'static [Op],
}

/// What turns an entry on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum When {
    Always,
    /// `LARP_SHADOW_ATLAS_LAYOUT` (on unless `=0`).
    AtlasLayout,
    /// `LARP_LAMP_SHADOW_FIX` (on unless `=0`) with the atlas layout on.
    LampShadowFix,
}

impl When {
    fn on(self) -> bool {
        match self {
            When::Always => true,
            When::AtlasLayout => by_hash::shadow_atlas_layout(),
            When::LampShadowFix => by_hash::lamp_shadow_fix(),
        }
    }

    fn tag(self) -> u64 {
        match self {
            When::Always => 0,
            When::AtlasLayout => 1,
            When::LampShadowFix => 2,
        }
    }
}

/// One operation: `at` is the offset of an instruction of the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    /// A value is kept from what the code after it cannot take.
    Guard { at: usize, form: Guard },
    /// After the `v_add_f32` at `at`, which writes `reg`, `reg` is multiplied by the float
    /// with the bits `by`, in the lanes the add ran in (a sum made a mean).
    Times { at: usize, reg: u8, by: u32 },
    /// The `v_med3_i32 dst, x, 0, 7` at `at` (an index held to 0..7) holds `x` to
    /// `of & low ..= of | high` instead (0..7 narrowed to the part `of` is in).
    Within { at: usize, of: u8, low: u8, high: u8 },
}

/// The forms of [`Op::Guard`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Guard {
    /// The `v_cmp_lt_f32` at `at`, whose true side rejects (`limit < |difference|`: no
    /// match), also rejects where the compare is unordered: it becomes `v_cmp_nge_f32` of
    /// the same operands. A NaN (from a depth that is not finite) then matches nothing.
    NanFails,
    /// After the `v_cvt_u32_f32` at `at`, which writes `reg`, `reg` is at most `most`
    /// (unsigned; 0 to 64): a value that must fit a bit field.
    MostU { reg: u8, most: u8 },
    /// The `v_sqrt_f32` at `at` takes the root of its source held to 0 or more (a copy of it
    /// in a spare register; the source keeps its value): a value a hair below 0 gives 0, not
    /// a NaN.
    #[cfg_attr(not(test), expect(dead_code, reason = "no entry yet: the roots' places are not located (NATIVE-RULES.md)"))]
    RootOfPositive,
}

/// The table.
const TABLE: &[Entry] = include!("by_hash/ops.rs");

thread_local! {
    /// [`without`] on this thread.
    static OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` (translations on this thread) with no operation applied: the second try of a
/// program that does not translate with its operations.
pub(super) fn without<R>(f: impl FnOnce() -> R) -> R {
    let before = OFF.replace(true);
    let result = f();
    OFF.set(before);
    result
}

/// The entries for a program's code as stored that are on, in the table's order.
fn entries(code: &[u8]) -> Vec<&'static Entry> {
    let len = code.len();
    if OFF.get() || !TABLE.iter().any(|e| e.len == len) || !by_hash::native(by_hash::current_hash()) {
        return Vec::new();
    }
    let fnv = by_hash::code_key(code);
    TABLE.iter().filter(|e| e.len == len && e.fnv == fnv && e.when.on()).collect()
}

/// The offsets of every operation the table has for the program with this key, whatever its
/// switch (for the tables' tests).
#[cfg(test)]
pub(crate) fn places(len: usize, fnv: u64) -> Vec<usize> {
    TABLE.iter().filter(|e| e.len == len && e.fnv == fnv).flat_map(|e| e.ops.iter().map(Op::at)).collect()
}

/// Whether any operation is on for the program with this code as stored.
pub(super) fn any(code: &[u8]) -> bool {
    !entries(code).is_empty()
}

/// `p`, the IR of the program with the code `code` as stored, with its operations.
pub(crate) fn applied(code: &[u8], mut p: Program) -> Program {
    for entry in entries(code) {
        match planted(entry.ops, &p) {
            Ok(q) => {
                note(entry, &format!("{} operations at their places ({:?})", entry.ops.len(), entry.when));
                p = q;
            }
            Err(why) => note(entry, &format!("left as it was ({:?}): {why}", entry.when)),
        }
    }
    p
}

/// What [`super::by_hash::rules_for_program`] digests of the operations of a program (tag
/// `0x4f50_53`, "OPS"): every entry that is on, whether or not its places fit (that is the
/// code's, which the key holds already).
pub(super) fn feed(code: &[u8], f: &mut Feed) -> bool {
    let entries = entries(code);
    for entry in &entries {
        f.u64(0x004f_5053);
        f.u64(entry.when.tag());
        f.list(entry.ops, |f, op| match *op {
            Op::Guard { at, form: Guard::NanFails } => {
                f.u64(0);
                f.usize(at);
            }
            Op::Guard { at, form: Guard::MostU { reg, most } } => {
                f.u64(1);
                f.usize(at);
                f.u8(reg);
                f.u8(most);
            }
            Op::Guard { at, form: Guard::RootOfPositive } => {
                f.u64(4);
                f.usize(at);
            }
            Op::Times { at, reg, by } => {
                f.u64(2);
                f.usize(at);
                f.u8(reg);
                f.u32(by);
            }
            Op::Within { at, of, low, high } => {
                f.u64(3);
                f.usize(at);
                f.u8(of);
                f.u8(low);
                f.u8(high);
            }
        });
    }
    !entries.is_empty()
}

/// One line about the program being translated on this thread (this crate has no log): its
/// hash where a translation entered it (0 from a tool that builds the IR alone), and the key
/// of its code.
fn note(entry: &Entry, what: &str) {
    eprintln!("NATIVE-OPS {:016x} (code {:016x}): {what}", by_hash::current_hash(), entry.fnv);
}

/// What an operation makes of the instruction at its place: the instructions before it, the
/// instruction itself or what takes its place, and the instructions after it.
struct Edit {
    before: Vec<Vec<u32>>,
    own: Option<Vec<u32>>,
    after: Vec<Vec<u32>>,
}

/// `v<n>` as a source operand.
fn v(n: u8) -> u32 {
    256 + u32::from(n)
}

impl Op {
    fn at(&self) -> usize {
        match *self {
            Op::Guard { at, .. } | Op::Times { at, .. } | Op::Within { at, .. } => at,
        }
    }

    /// The edit of `inst`, the instruction at the operation's offset, or why it is not the
    /// instruction the operation is for. `spare` is the first of two VGPRs the program does
    /// not use.
    fn edit(&self, inst: &Inst, spare: Option<u8>) -> Result<Edit, String> {
        let words = &inst.machine.words;
        let name = inst.name();
        let expect = |want: &str| if name == want { Ok(()) } else { Err(format!("{want} expected at {:#x}, {name} found", self.at())) };
        let writes = |reg: u8| {
            if inst.writes.iter().any(|w| w.0 == Reg::V(reg)) { Ok(()) } else { Err(format!("the instruction at {:#x} does not write v{reg}", self.at())) }
        };
        let none = || Edit { before: Vec::new(), own: None, after: Vec::new() };
        match *self {
            Op::Guard { form: Guard::NanFails, .. } => {
                expect("v_cmp_lt_f32")?;
                if inst.machine.encoding != gfx10::Encoding::Vop3 {
                    return Err(format!("the compare at {:#x} is not in its long form", self.at()));
                }
                // (the opcode, bits 16 to 25 of a VOP3 instruction: 0x001 less than, 0x009 not greater or equal)
                let mut own = words.clone();
                own[0] = (own[0] & !0x03FF_0000) | (0x009 << 16);
                Ok(Edit { own: Some(own), ..none() })
            }
            Op::Guard { form: Guard::MostU { reg, most }, .. } => {
                expect("v_cvt_u32_f32")?;
                writes(reg)?;
                if most > 64 {
                    return Err(format!("{most} is no inline constant"));
                }
                // v_min_u32 v<reg>, <most>, v<reg>
                let min = (0x13 << 25) | (u32::from(reg) << 17) | (u32::from(reg) << 9) | (128 + u32::from(most));
                Ok(Edit { after: vec![vec![min]], ..none() })
            }
            Op::Guard { form: Guard::RootOfPositive, .. } => {
                expect("v_sqrt_f32")?;
                // (a VOP1 instruction in its short form: the source in bits 0 to 8, a VGPR)
                if words.len() != 1 || inst.machine.encoding != gfx10::Encoding::Vop1 || words[0] & 0x1FF < 256 {
                    return Err(format!("the root at {:#x} is not of a register in its short form", self.at()));
                }
                let spare = spare.ok_or("no spare VGPR")?;
                // v_max_f32 v<spare>, 0, v<source>
                let max = (0x10 << 25) | (u32::from(spare) << 17) | ((words[0] & 0xFF) << 9) | 128;
                let own = vec![(words[0] & !0x1FF) | v(spare)];
                Ok(Edit { before: vec![vec![max]], own: Some(own), after: Vec::new() })
            }
            Op::Times { reg, by, .. } => {
                expect("v_add_f32")?;
                writes(reg)?;
                // v_mul_f32 v<reg>, <literal>, v<reg>
                let mul = (0x08 << 25) | (u32::from(reg) << 17) | (u32::from(reg) << 9) | 255;
                Ok(Edit { after: vec![vec![mul, by]], ..none() })
            }
            Op::Within { of, low, high, .. } => {
                expect("v_med3_i32")?;
                // (v_med3_i32 dst, x, 0, 7: the second word holds the three sources, 9 bits each)
                if words.len() != 2 || (words[1] >> 9) & 0x1FF != 128 || (words[1] >> 18) & 0x1FF != 128 + 7 {
                    return Err(format!("the median at {:#x} does not hold its value to 0..7", self.at()));
                }
                if low > 7 || high > 7 {
                    return Err("bounds outside 0..7".into());
                }
                let spare = spare.ok_or("no spare VGPR")?;
                // v_and_b32 v<spare>, <low>, v<of>; v_or_b32 v<spare + 1>, <high>, v<of>
                let and = (0x1B << 25) | (u32::from(spare) << 17) | (u32::from(of) << 9) | (128 + u32::from(low));
                let or = (0x1C << 25) | (u32::from(spare + 1) << 17) | (u32::from(of) << 9) | (128 + u32::from(high));
                let own = vec![words[0], (words[1] & 0x1FF) | (v(spare) << 9) | (v(spare + 1) << 18)];
                Ok(Edit { before: vec![vec![and], vec![or]], own: Some(own), after: Vec::new() })
            }
        }
    }
}

/// The instruction our `words` are, as the IR has it, at `offset`.
fn encoded(words: &[u32], offset: usize, wave64: bool, vgprs: u16) -> Result<Inst, String> {
    // (decoded as code is, before an `s_endpgm` so that the decoder ends there)
    let bytes: Vec<u8> = words.iter().chain(&[0xBF81_0000]).flat_map(|w| w.to_le_bytes()).collect();
    let mut list = gfx10::decode(&bytes).map_err(|e| format!("an instruction of the operation does not decode: {e:?}"))?;
    if list.len() != 2 || list[0].words.len() != words.len() {
        return Err("an instruction of the operation decodes as more than one".into());
    }
    let machine = Instruction { offset, ..list.swap_remove(0) };
    ir::inst_of(machine, wave64, vgprs)
        .map_err(|e| format!("an instruction of the operation has no IR form: {e:?}"))?
        .ok_or_else(|| "an instruction of the operation is dropped by the IR".to_owned())
}

/// The highest VGPR `p` names.
fn highest_vgpr(p: &Program) -> Option<u8> {
    let regs = p.blocks.iter().flat_map(|b| b.insts.iter()).flat_map(|i| i.reads.iter().chain(&i.writes));
    regs.filter_map(|(r, _)| if let Reg::V(v) = r { Some(*v) } else { None }).max()
}

/// `p` with `ops`, in SSA form anew, or why one of them does not fit (then nothing is done).
pub(crate) fn planted(ops: &[Op], p: &Program) -> Result<Program, String> {
    // Two VGPRs above every one the program names, for the operations that need them.
    let first = p.vgprs.max(highest_vgpr(p).map_or(0, |v| u16::from(v) + 1));
    let spare = (first + 1 < 256).then_some(first as u8);
    // Each operation's instruction, in every block that holds it (copies of a block share
    // their instructions' offsets), and what it becomes.
    let mut edits: Vec<(usize, Vec<Inst>)> = Vec::new();
    for op in ops {
        let at = op.at();
        if edits.iter().any(|e| e.0 == at) {
            return Err(format!("two operations at {at:#x}"));
        }
        let mut found = p.blocks.iter().flat_map(|b| b.insts.iter()).filter(|i| i.machine.offset == at && super::sites::Synthetic::of(&i.machine).is_none());
        let inst = found.next().ok_or_else(|| format!("no instruction at {at:#x}"))?;
        if found.any(|other| other.machine != inst.machine) {
            return Err(format!("two instructions at {at:#x}"));
        }
        let edit = op.edit(inst, spare)?;
        let make = |words: &Vec<u32>| encoded(words, at, p.wave64, p.vgprs);
        let mut insts = edit.before.iter().map(make).collect::<Result<Vec<Inst>, String>>()?;
        insts.push(match &edit.own {
            Some(words) => {
                let own = make(words)?;
                if own.machine.words.len() != inst.machine.words.len() {
                    return Err(format!("the instruction at {at:#x} would change its length"));
                }
                own
            }
            None => inst.clone(),
        });
        for words in &edit.after {
            insts.push(make(words)?);
        }
        edits.push((at, insts));
    }
    ir::rebuilt(p, |blocks: &mut Vec<Block>| {
        for block in blocks.iter_mut() {
            let old = std::mem::take(&mut block.insts);
            for inst in old {
                match edits.iter().find(|e| e.0 == inst.machine.offset && super::sites::Synthetic::of(&inst.machine).is_none()) {
                    Some((_, insts)) => block.insts.extend(insts.iter().cloned()),
                    None => block.insts.push(inst),
                }
            }
        }
        Ok(())
    })
    .map_err(|e| format!("the program with its operations has no IR form: {e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program of our own words, then `s_endpgm`.
    fn program(words: &[u32]) -> Program {
        let bytes: Vec<u8> = words.iter().chain(&[0xBF81_0000]).flat_map(|w| w.to_le_bytes()).collect();
        ir::build(&bytes, true, 16).expect("ir::build")
    }

    fn texts(p: &Program) -> Vec<String> {
        p.blocks.iter().flat_map(|b| b.insts.iter()).map(|i| i.machine.text(p.wave64)).collect()
    }

    /// `v_cmp_lt_f32 s[0:1], v1, abs(v2)` in its long form, `v_cvt_u32_f32 v3, v3`,
    /// `v_add_f32 v5, v4, v3`, `v_med3_i32 v7, v6, 0, 7`.
    const CODE: [u32; 6] = [0xD401_0200, 0x0002_0501, 0x7E06_0F03, 0x060A_0704, 0xD558_0007, 0x021D_0106];
    const AT: [usize; 4] = [0, 8, 12, 16];

    #[test]
    fn the_test_program_is_what_its_comment_says() {
        assert_eq!(
            texts(&program(&CODE)),
            ["v_cmp_lt_f32 s[0:1], v1, abs(v2)", "v_cvt_u32_f32 v3, v3", "v_add_f32 v5, v4, v3", "v_med3_i32 v7, v6, 0, 7", "s_endpgm"]
        );
    }

    #[test]
    fn each_operation_applies_at_its_place() {
        let p = program(&CODE);
        let ops = [
            Op::Guard { at: AT[0], form: Guard::NanFails },
            Op::Guard { at: AT[1], form: Guard::MostU { reg: 3, most: 63 } },
            Op::Times { at: AT[2], reg: 5, by: (1.0f32 / 9.0).to_bits() },
            Op::Within { at: AT[3], of: 0, low: 4, high: 3 },
        ];
        let q = planted(&ops, &p).expect("every place fits");
        assert_eq!(
            texts(&q),
            [
                "v_cmp_nge_f32 s[0:1], v1, abs(v2)",
                "v_cvt_u32_f32 v3, v3",
                "v_min_u32 v3, 63, v3",
                "v_add_f32 v5, v4, v3",
                "v_mul_f32 v5, lit(0x3de38e39), v5",
                "v_and_b32 v16, 4, v0",
                "v_or_b32 v17, 3, v0",
                "v_med3_i32 v7, v6, v16, v17",
                "s_endpgm",
            ]
        );
        // The planted instructions stand at their operation's offset, and the values are
        // named anew: the multiply reads what the add writes.
        let insts: Vec<&Inst> = q.blocks.iter().flat_map(|b| b.insts.iter()).collect();
        assert_eq!(insts[4].machine.offset, AT[2]);
        assert_eq!(insts[4].read(Reg::V(5)), insts[3].write(Reg::V(5)));
        assert_ne!(insts[4].write(Reg::V(5)), insts[3].write(Reg::V(5)));
        // Each operation alone does what it does among the others.
        for (op, line) in ops.iter().zip([0, 2, 4, 7]) {
            let alone = texts(&planted(&[*op], &p).unwrap());
            let all = texts(&q);
            assert!(alone.contains(&all[line]), "{op:?}: {alone:?}");
        }
    }

    #[test]
    fn an_operation_that_does_not_fit_leaves_the_program() {
        let p = program(&CODE);
        let fits = Op::Guard { at: AT[1], form: Guard::MostU { reg: 3, most: 63 } };
        for (misfit, why) in [
            // not the instruction the operation is for
            (Op::Guard { at: AT[1], form: Guard::NanFails }, "v_cmp_lt_f32 expected at 0x8"),
            (Op::Guard { at: AT[0], form: Guard::MostU { reg: 3, most: 63 } }, "v_cvt_u32_f32 expected at 0x0"),
            (Op::Times { at: AT[3], reg: 5, by: 0 }, "v_add_f32 expected at 0x10"),
            (Op::Within { at: AT[2], of: 0, low: 4, high: 3 }, "v_med3_i32 expected at 0xc"),
            // not the register it names
            (Op::Guard { at: AT[1], form: Guard::MostU { reg: 4, most: 63 } }, "does not write v4"),
            (Op::Times { at: AT[2], reg: 3, by: 0 }, "does not write v3"),
            // no instruction starts there
            (Op::Times { at: 4, reg: 5, by: 0 }, "no instruction at 0x4"),
            (Op::Times { at: 400, reg: 5, by: 0 }, "no instruction at 0x190"),
            // values that have no form
            (Op::Guard { at: AT[1], form: Guard::MostU { reg: 3, most: 65 } }, "no inline constant"),
            (Op::Within { at: AT[3], of: 0, low: 8, high: 3 }, "bounds outside"),
        ] {
            // alone, and after one that fits (elsewhere): nothing of the entry is applied
            let other = if misfit.at() == fits.at() { Op::Times { at: AT[2], reg: 5, by: 0 } } else { fits };
            for ops in [vec![misfit], vec![other, misfit]] {
                let refused = planted(&ops, &p).expect_err("a misfit");
                assert!(refused.contains(why), "{misfit:?}: {refused}");
            }
        }
        assert_eq!(planted(&[fits, fits], &p).unwrap_err(), "two operations at 0x8");
        // A median with other bounds than 0 and 7 is not the one the operation narrows.
        let mut other = CODE;
        other[5] = 0x0219_0106; // v_med3_i32 v7, v6, 0, 6
        let refused = planted(&[Op::Within { at: AT[3], of: 0, low: 4, high: 3 }], &program(&other)).unwrap_err();
        assert!(refused.contains("does not hold its value to 0..7"), "{refused}");
        // A compare in its short form has no room for the other opcode's operands as written.
        let short = program(&[0x7C02_0501]); // v_cmp_lt_f32 vcc, v1, v2
        assert!(planted(&[Op::Guard { at: 0, form: Guard::NanFails }], &short).unwrap_err().contains("long form"));
    }

    /// `v_sqrt_f32 v2, v1`: the root is of a copy held to 0 or more, and the source keeps its
    /// value; a root in another form, or another instruction, is left.
    #[test]
    fn the_root_of_a_value_held_positive() {
        let p = program(&[0x7E04_6701]);
        assert_eq!(texts(&p), ["v_sqrt_f32 v2, v1", "s_endpgm"]);
        let q = planted(&[Op::Guard { at: 0, form: Guard::RootOfPositive }], &p).expect("fits");
        assert_eq!(texts(&q), ["v_max_f32 v16, 0, v1", "v_sqrt_f32 v2, v16", "s_endpgm"]);
        let insts: Vec<&Inst> = q.blocks.iter().flat_map(|b| b.insts.iter()).collect();
        assert_eq!(insts[1].read(Reg::V(16)), insts[0].write(Reg::V(16)));
        assert!(insts[0].writes.iter().all(|w| w.0 != Reg::V(1)));
        let other = program(&CODE);
        assert!(planted(&[Op::Guard { at: AT[1], form: Guard::RootOfPositive }], &other).unwrap_err().contains("v_sqrt_f32 expected"));
        // v_sqrt_f32 v2, 1.0 (a constant source)
        let constant = program(&[0x7E04_66F2]);
        assert!(planted(&[Op::Guard { at: 0, form: Guard::RootOfPositive }], &constant).unwrap_err().contains("not of a register"));
    }

    /// The table: every entry's key is one program's, no two entries of one program and
    /// switch, no two operations of a program at one offset, and each offset a place an
    /// instruction can start at.
    #[test]
    fn the_table_is_well_formed() {
        for (i, e) in TABLE.iter().enumerate() {
            assert!(!e.ops.is_empty() && e.len.is_multiple_of(4), "entry {i}");
            for other in &TABLE[..i] {
                assert!(other.len != e.len || other.fnv != e.fnv || other.when != e.when, "entry {i} is listed twice");
            }
            let same: Vec<usize> = TABLE.iter().filter(|o| o.len == e.len && o.fnv == e.fnv).flat_map(|o| o.ops.iter().map(Op::at)).collect();
            for at in &same {
                assert!(at.is_multiple_of(4) && *at < e.len, "entry {i}: {at:#x}");
                assert_eq!(same.iter().filter(|o| *o == at).count(), 1, "entry {i}: two operations at {at:#x}");
            }
        }
    }

    /// `LARP_NATIVE_RULES=none`, a list without the program, and [`without`]: no entry.
    #[test]
    fn no_operation_without_native_rules() {
        let e = &TABLE[0];
        // (a stand-in with the entry's length: the key is looked up only past the gates)
        let code = vec![0u8; e.len];
        for rules in [by_hash::NativeRules::None, by_hash::NativeRules::Only(vec!["ffff".into()])] {
            let _hash = by_hash::enter_hash(0x1234_5678_9abc_def0);
            assert!(by_hash::with_native_rules(rules, || entries(&code).is_empty() && !any(&code)));
        }
        assert!(without(|| entries(&code).is_empty()));
        assert!(!OFF.get());
    }
}

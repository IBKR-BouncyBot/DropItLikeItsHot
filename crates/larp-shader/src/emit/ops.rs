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
//!
//! Five kinds can work on the program's own words before it is decoded ([`in_code`], from
//! `NativeProgram::patched_code`): [`Op::Set`] and [`Op::SetEach`] change source operands of an
//! instruction, [`Op::Offset`] the byte offset of an LDS access, [`Op::Drop`] makes one `s_nop`
//! and [`Op::Put`] puts our words of the same length in its place. What the decoding itself makes
//! of the code (a scalar parked in a VGPR lane becomes a scalar move, `ir::build`) then sees the
//! changed code. An entry all of whose operations are of these five works on the words; an entry
//! with any other works on the IR, these five included (the same words, in the IR). The others
//! work on the IR only: [`Op::Plant`] and [`Op::PlantIn`] put our instructions after one,
//! [`Op::Replace`] puts them in its place (any number, none included), [`Op::Swap`] exchanges the
//! two values of a shift-and-combine and [`Op::AtLeast`] makes a compare a loop's new exit test.
//! The instruction each of these is for is named by [`Is`]: its name, what it writes and what it
//! reads.

use crate::gfx10::{self, Encoding, Fields, Instruction, Operand};
use crate::ir::{self, Block, Inst, Program, Reg};

use super::by_hash::{self, Feed};

/// The operations of one program under one switch.
#[derive(Clone, Copy)]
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
    /// On a host of 32-lane waves only (`super::host_uses_wave32`): a fix for what only a
    /// console wave split in two gets wrong.
    Wave32,
    /// `LARP_GI_ULTRA_REFLECT_FIX` (on unless `=0`): reflections traced at the screen's
    /// resolution (global illumination Ultra).
    GiUltraReflect,
    /// `LARP_FOG_TILE_CLAMP` (on unless `=0`): the fog reconstruction's tile classifier keeps
    /// the lanes past its tile grid out of its work lists (`by_hash/fixes.rs`).
    FogTileClamp,
}

impl When {
    fn on(self) -> bool {
        match self {
            When::Always => true,
            When::AtlasLayout => by_hash::shadow_atlas_layout(),
            When::LampShadowFix => by_hash::lamp_shadow_fix(),
            When::Wave32 => super::host_uses_wave32(),
            When::GiUltraReflect => by_hash::gi_ultra_reflect_fix(),
            When::FogTileClamp => by_hash::fog_tile_clamp(),
        }
    }

    fn tag(self) -> u64 {
        match self {
            When::Always => 0,
            When::AtlasLayout => 1,
            When::LampShadowFix => 2,
            When::Wave32 => 3,
            When::GiUltraReflect => 4,
            When::FogTileClamp => 5,
        }
    }
}

/// One operand, as [`Is`] names what an instruction must write and read, and as [`Op::Set`]
/// names the source it changes and what it becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arg {
    /// The scalar register `s<n>` (a range's first; 106 is VCC, 126 EXEC).
    S(u8),
    /// The vector register `v<n>` (a range's first).
    V(u8),
    /// An inline constant or another source without a register, by its operand code: 128 + n
    /// for the integer n in 0..=64, 192 + n for -n (n 1..=16), 240.. the float constants, and
    /// the hardware's own values (239 the exiting wave id of a primitive-ordered section).
    K(u8),
    /// Whatever is there, or nothing (a destination only).
    Any,
}

impl Arg {
    fn fits(self, op: Option<&Operand>) -> bool {
        match (self, op) {
            (Arg::Any, _) => true,
            (Arg::S(n), Some(&Operand::Scalar { code, .. })) => code == n,
            (Arg::V(n), Some(&Operand::Vector { reg, .. })) => reg == n,
            (Arg::K(c), Some(&Operand::Const(k))) => k == c,
            _ => false,
        }
    }

    /// The operand's code in a source field (a VGPR is 256 + its number); none for a literal
    /// (255, a word more) and [`Arg::Any`].
    fn code(self) -> Option<u32> {
        match self {
            Arg::S(n) => Some(u32::from(n)),
            Arg::V(n) => Some(256 + u32::from(n)),
            Arg::K(c) if c != 255 => Some(u32::from(c)),
            _ => None,
        }
    }

    fn feed(self, f: &mut Feed) {
        match self {
            Arg::S(n) => f.u64(0x100 | u64::from(n)),
            Arg::V(n) => f.u64(0x200 | u64::from(n)),
            Arg::K(c) => f.u64(0x300 | u64::from(c)),
            Arg::Any => f.u64(0x400),
        }
    }
}

/// The instruction an operation is for: its name, the register it writes (its destination; not
/// a carry or SCC) and registers or constants it reads, each a source of its own in any order.
/// The name may be several, `|` between them, and one ending in `*` stands for every name that
/// begins with what is before it (where the spec says what an instruction does, not which form
/// the compiler chose for it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Is {
    pub name: &'static str,
    pub dst: Arg,
    pub src: &'static [Arg],
}

impl Is {
    /// Whether `name` is one of the names this one stands for.
    fn named(&self, name: &str) -> bool {
        self.name.split('|').any(|n| n.strip_suffix('*').map_or(n == name, |head| name.starts_with(head)))
    }

    /// Whether `machine`, with the fields `fields`, is this instruction, or why it is not.
    fn check(&self, machine: &Instruction, fields: &Fields) -> Result<(), String> {
        let at = machine.offset;
        let name = machine.name().unwrap_or("");
        if !self.named(name) {
            return Err(format!("{} expected at {at:#x}, {name} found", self.name));
        }
        let (dst, src) = operands(fields);
        if !self.dst.fits(dst.as_ref()) {
            return Err(format!("the instruction at {at:#x} does not write {:?}", self.dst));
        }
        let mut taken = vec![false; src.len()];
        for want in self.src {
            let Some(i) = (0..src.len()).find(|&i| !taken[i] && want.fits(Some(&src[i]))) else {
                return Err(format!("the instruction at {at:#x} does not read {want:?}"));
            };
            taken[i] = true;
        }
        Ok(())
    }

    fn feed(&self, f: &mut Feed) {
        f.list(self.name.as_bytes(), |f, &b| f.u8(b));
        self.dst.feed(f);
        f.list(self.src, |f, a| a.feed(f));
    }
}

/// The destination and the sources of an ALU instruction, in operand order (a VOP2
/// `v_cndmask_b32` and a carry-in read VCC last); none of another kind.
pub(crate) fn operands(fields: &Fields) -> (Option<Operand>, Vec<Operand>) {
    match fields {
        Fields::Valu(v) => (v.dst, v.src.clone()),
        Fields::Sop { dst, src, .. } => (*dst, src.clone()),
        _ => (None, Vec::new()),
    }
}

/// Whether `inst` ends a block or the program (a branch, the program's end, an indirect jump):
/// no operation leaves it out or plants after it.
fn flows(inst: &Instruction) -> bool {
    let name = inst.name().unwrap_or("");
    matches!(name, "s_branch" | "s_setpc_b64" | "s_call_b64" | "s_code_end")
        || name.starts_with("s_cbranch")
        || name.starts_with("s_endpgm")
}

/// `s_nop 0`.
const S_NOP: u32 = 0xBF80_0000;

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
    /// Before decoding (or in the IR, see the module notes): the source `from` of the
    /// instruction at `at` (an `is`) becomes `to`, in the instruction's own field (the
    /// instruction keeps its kind and its length). `from` must be one source only.
    Set { at: usize, is: Is, from: Arg, to: Arg },
    /// As [`Op::Set`], for every source of the instruction that is `from` (one or more): a
    /// shift-and-combine whose shift and whose other operand are the same constant.
    SetEach { at: usize, is: Is, from: Arg, to: Arg },
    /// As [`Op::Set`], for the byte offset of the LDS access at `at` (an `is` of one address,
    /// not a pair): `from` becomes `to`.
    Offset { at: usize, is: Is, from: u16, to: u16 },
    /// Before decoding (or in the IR): the instruction at `at` (an `is`, which neither branches
    /// nor ends the program) becomes `s_nop`.
    #[cfg_attr(not(test), expect(dead_code, reason = "no entry yet: the code swaps of `s_nop` alone (`by_hash/own_code.rs`) need no place check"))]
    Drop { at: usize, is: Is },
    /// Before decoding (or in the IR): the instruction at `at` (an `is`, which neither branches
    /// nor ends the program) becomes our straight-line `words`, as many words as it has (a wait
    /// the translation has no use for, made a value the operations after it read).
    Put { at: usize, is: Is, words: &'static [u32] },
    /// In the IR: our instructions `words` right after the instruction at `at` (an `is`, which
    /// neither branches nor ends the program), at its offset.
    #[cfg_attr(not(test), expect(dead_code, reason = "no entry yet (`super::ordered_entry` plants at the start through `at_entry`)"))]
    Plant { at: usize, is: Is, words: &'static [u32] },
    /// In the IR: as [`Op::Plant`], after the one instruction that is `is` among those that
    /// start in `from..to` (a place a spec gives as a stretch). None, or two, do not fit.
    PlantIn { from: usize, to: usize, is: Is, words: &'static [u32] },
    /// In the IR: our instructions `words`, any number (none: the instruction is left out), in
    /// place of the instruction at `at` (an `is`, which neither branches nor ends the program).
    Replace { at: usize, is: Is, words: &'static [u32] },
    /// In the IR: the three-source instruction at `at` (an `is` in its long form, without
    /// modifiers), whose second source is `from` (`a << from | b`, a value packed above
    /// another), takes its first and third sources the other way round and `to` second
    /// (`b << to | a`).
    Swap { at: usize, is: Is, from: Arg, to: Arg },
    /// In the IR: the compare at `at` (an `is` of 32-bit integers, of one register and one
    /// constant: a loop's exit test) becomes "the register is `k` or more" (unsigned), into
    /// the same destination (SCC, VCC, an SGPR pair or EXEC as the compare had it).
    AtLeast { at: usize, is: Is, k: u32 },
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

/// The table: the entries of `by_hash/ops.rs`, then those of `by_hash/fixes.rs`, then those of
/// `by_hash/reflections.rs`.
const TABLE: &[Entry] = &{
    const A: &[Entry] = include!("by_hash/ops.rs");
    const B: &[Entry] = include!("by_hash/fixes.rs");
    const C: &[Entry] = include!("by_hash/reflections.rs");
    let mut all = [Entry::EMPTY; A.len() + B.len() + C.len()];
    let mut i = 0;
    while i < all.len() {
        all[i] = if i < A.len() {
            A[i]
        } else if i < A.len() + B.len() {
            B[i - A.len()]
        } else {
            C[i - A.len() - B.len()]
        };
        i += 1;
    }
    all
};

impl Entry {
    /// (a placeholder while [`TABLE`] is put together)
    const EMPTY: Entry = Entry { len: 0, fnv: 0, when: When::Always, ops: &[] };
}

thread_local! {
    /// [`without`] on this thread.
    static OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether [`without`] holds on this thread (`super::ordered_entry` goes by it too).
pub(super) fn off() -> bool {
    OFF.get()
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

/// Whether the table has an entry for the program with this key under the switch `when` (for
/// the tables' tests).
#[cfg(test)]
pub(crate) fn has_entry(len: usize, fnv: u64, when: When) -> bool {
    TABLE.iter().any(|e| e.len == len && e.fnv == fnv && e.when == when)
}

/// Whether any operation is on for the program with this code as stored.
pub(super) fn any(code: &[u8]) -> bool {
    !entries(code).is_empty()
}

/// `code`, the code of the program whose code as stored is `stored` as the code swaps left it,
/// with the operations of its entries that work on its words ([`Op::on_words`]).
pub(crate) fn in_code(stored: &[u8], code: &mut [u8], wave64: bool) {
    for entry in entries(stored).into_iter().filter(|e| e.ops.iter().all(Op::on_words)) {
        match rewritten(entry.ops, code, wave64) {
            Ok(words) => {
                for (at, words) in words {
                    for (k, w) in words.iter().enumerate() {
                        code[at + 4 * k..at + 4 * k + 4].copy_from_slice(&w.to_le_bytes());
                    }
                }
                note(entry, &format!("{} operations on the code at their places ({:?})", entry.ops.len(), entry.when));
            }
            Err(why) => note(entry, &format!("left as it was ({:?}): {why}", entry.when)),
        }
    }
}

/// The words each of `ops` (all [`Op::on_words`]) gives the instruction at its offset in
/// `code`, or why one of them does not fit (then nothing is done).
pub(crate) fn rewritten(ops: &[Op], code: &[u8], wave64: bool) -> Result<Vec<(usize, Vec<u32>)>, String> {
    let list = gfx10::decode(code).map_err(|e| format!("the code does not decode: {e:?}"))?;
    let mut out: Vec<(usize, Vec<u32>)> = Vec::new();
    for op in ops {
        let at = op.at();
        if out.iter().any(|e| e.0 == at) {
            return Err(format!("two operations at {at:#x}"));
        }
        let inst = list.binary_search_by_key(&at, |i| i.offset).map(|k| &list[k]).map_err(|_| format!("no instruction at {at:#x}"))?;
        out.push((at, on_word(op, inst, wave64)?));
    }
    Ok(out)
}

/// The words an operation that can work on the words ([`Op::on_words`]) gives `inst`, the
/// instruction at its offset, as many as it has; or why it is not the instruction the
/// operation is for.
fn on_word(op: &Op, inst: &Instruction, wave64: bool) -> Result<Vec<u32>, String> {
    let at = inst.offset;
    let fields = inst.fields(wave64);
    let ours = |is: &Is| -> Result<(), String> {
        is.check(inst, &fields)?;
        if flows(inst) {
            return Err(format!("the instruction at {at:#x} branches or ends the program"));
        }
        Ok(())
    };
    match *op {
        Op::Set { is, from, to, .. } => {
            is.check(inst, &fields)?;
            with_source(inst, wave64, from, to)
        }
        Op::SetEach { is, from, to, .. } => {
            is.check(inst, &fields)?;
            with_each_source(inst, wave64, from, to)
        }
        Op::Offset { is, from, to, .. } => {
            is.check(inst, &fields)?;
            with_offset(inst, wave64, from, to)
        }
        Op::Drop { is, .. } => {
            ours(&is)?;
            Ok(vec![S_NOP; inst.words.len()])
        }
        Op::Put { is, words, .. } => {
            ours(&is)?;
            split(words)?;
            if words.len() != inst.words.len() {
                return Err(format!("{} words in place of the {} of the instruction at {at:#x}", words.len(), inst.words.len()));
            }
            Ok(words.to_vec())
        }
        _ => Err(format!("the operation at {at:#x} is one on the IR")),
    }
}

/// The words of `inst` with every source that is `from` made `to`: as [`with_source`], for
/// one or more of them.
pub(crate) fn with_each_source(inst: &Instruction, wave64: bool, from: Arg, to: Arg) -> Result<Vec<u32>, String> {
    let at = inst.offset;
    let (_, src) = operands(&inst.fields(wave64));
    let each: Vec<usize> = (0..src.len()).filter(|&i| from.fits(Some(&src[i]))).collect();
    if each.is_empty() {
        return Err(format!("the instruction at {at:#x} does not read {from:?}"));
    }
    let mut made = inst.clone();
    for i in each {
        let words = with_source_at(&made, wave64, i, to)?;
        made = one(&words, at)?;
    }
    Ok(made.words)
}

/// The words of `inst`, an LDS access of one address, with its byte offset `from` made `to`
/// (the 16 bits of the first word's offset fields).
pub(crate) fn with_offset(inst: &Instruction, wave64: bool, from: u16, to: u16) -> Result<Vec<u32>, String> {
    let at = inst.offset;
    let name = inst.name().unwrap_or("");
    let Fields::Ds { offset0, offset1, .. } = inst.fields(wave64) else {
        return Err(format!("the instruction at {at:#x} is no LDS access"));
    };
    if name.starts_with("ds_read2") || name.starts_with("ds_write2") || name.contains("st64") {
        return Err(format!("the LDS access at {at:#x} has two addresses"));
    }
    let offset = u16::from(offset0) | (u16::from(offset1) << 8);
    if offset != from {
        return Err(format!("the LDS access at {at:#x} has the offset {offset}, not {from}"));
    }
    let mut words = inst.words.clone();
    words[0] = (words[0] & !0xFFFF) | u32::from(to);
    let made = one(&words, at).map_err(|e| format!("at {at:#x}: {e}"))?;
    if made.name() != inst.name() {
        return Err(format!("the LDS access at {at:#x} does not take the offset {to}"));
    }
    Ok(words)
}

/// The words of `inst` with its source `from` made `to`, in the field it has in the
/// instruction's own encoding; the result decodes as the same instruction, as long, with `to`
/// in that place. `from` must be one of its sources only.
pub(crate) fn with_source(inst: &Instruction, wave64: bool, from: Arg, to: Arg) -> Result<Vec<u32>, String> {
    let at = inst.offset;
    let fields = inst.fields(wave64);
    let (_, src) = operands(&fields);
    let mut found = (0..src.len()).filter(|&i| from.fits(Some(&src[i])));
    let i = found.next().ok_or_else(|| format!("the instruction at {at:#x} does not read {from:?}"))?;
    if found.next().is_some() {
        return Err(format!("the instruction at {at:#x} reads {from:?} more than once"));
    }
    with_source_at(inst, wave64, i, to)
}

/// The words of `inst` with its source `i` (in operand order) made `to`: as [`with_source`].
pub(crate) fn with_source_at(inst: &Instruction, wave64: bool, i: usize, to: Arg) -> Result<Vec<u32>, String> {
    let at = inst.offset;
    let fields = inst.fields(wave64);
    let code = to.code().ok_or_else(|| format!("{to:?} has no operand code"))?;
    let plain = match &fields {
        Fields::Valu(v) => v.sdwa.is_none() && v.dpp.is_none(),
        _ => true,
    };
    let mut words = inst.words.clone();
    let shift = match (inst.encoding, i) {
        (Encoding::Vop3 | Encoding::Vop3p, 0..=2) => {
            let s = 9 * i as u32;
            words[1] = (words[1] & !(0x1FF << s)) | (code << s);
            None
        }
        (Encoding::Vop1 | Encoding::Vop2 | Encoding::Vopc, 0) if plain && words.len() == 1 => Some((0, 0x1FF, code)),
        (Encoding::Vop2 | Encoding::Vopc, 1) if plain && code >= 256 => Some((9, 0xFF, code - 256)),
        (Encoding::Sop1 | Encoding::Sop2 | Encoding::Sopc, 0 | 1) if code < 256 => Some((8 * i as u32, 0xFF, code)),
        _ => return Err(format!("source {i} of the instruction at {at:#x} has no field {to:?} fits")),
    };
    if let Some((s, mask, value)) = shift {
        words[0] = (words[0] & !(mask << s)) | (value << s);
    }
    let made = one(&words, at).map_err(|e| format!("at {at:#x}: {e}"))?;
    let (_, made_src) = operands(&made.fields(wave64));
    if made.name() != inst.name() || made.words.len() != words.len() || !to.fits(made_src.get(i)) {
        return Err(format!("the instruction at {at:#x} does not take {to:?} for its source {i}"));
    }
    Ok(words)
}

/// The one instruction `words` are, at `offset`.
fn one(words: &[u32], offset: usize) -> Result<Instruction, String> {
    // (decoded as code is, before an `s_endpgm` so that the decoder ends there)
    let bytes: Vec<u8> = words.iter().chain(&[0xBF81_0000]).flat_map(|w| w.to_le_bytes()).collect();
    let mut list = gfx10::decode(&bytes).map_err(|e| format!("the words do not decode: {e:?}"))?;
    if list.len() != 2 || list[0].words.len() != words.len() {
        return Err("the words decode as more than one instruction".into());
    }
    Ok(Instruction { offset, ..list.swap_remove(0) })
}

/// `words` split into instructions, in order: straight-line code of ours, none of which branches
/// or ends the program.
fn split(words: &[u32]) -> Result<Vec<Vec<u32>>, String> {
    let bytes: Vec<u8> = words.iter().chain(&[0xBF81_0000]).flat_map(|w| w.to_le_bytes()).collect();
    let list = gfx10::decode(&bytes).map_err(|e| format!("the operation's words are not straight-line code: {e:?}"))?;
    let mut at = 0;
    let mut out = Vec::new();
    for inst in &list[..list.len() - 1] {
        if inst.offset != at || flows(inst) {
            return Err("the operation's words are not straight-line code".into());
        }
        at += 4 * inst.words.len();
        out.push(inst.words.clone());
    }
    if at != 4 * words.len() || list.last().is_none_or(|end| end.offset != at) {
        return Err("the operation's words are not straight-line code".into());
    }
    Ok(out)
}

/// `p`, the IR of the program with the code `code` as stored, with its operations on the IR
/// (those on its words are [`in_code`]'s).
pub(crate) fn applied(code: &[u8], mut p: Program) -> Program {
    for entry in entries(code).into_iter().filter(|e| !e.ops.iter().all(Op::on_words)) {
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
            Op::Set { at, is, from, to } => {
                f.u64(5);
                f.usize(at);
                is.feed(f);
                from.feed(f);
                to.feed(f);
            }
            Op::Drop { at, is } => {
                f.u64(6);
                f.usize(at);
                is.feed(f);
            }
            Op::Plant { at, is, words } => {
                f.u64(7);
                f.usize(at);
                is.feed(f);
                f.list(words, |f, &w| f.u32(w));
            }
            Op::Replace { at, is, words } => {
                f.u64(8);
                f.usize(at);
                is.feed(f);
                f.list(words, |f, &w| f.u32(w));
            }
            Op::SetEach { at, is, from, to } => {
                f.u64(9);
                f.usize(at);
                is.feed(f);
                from.feed(f);
                to.feed(f);
            }
            Op::Offset { at, is, from, to } => {
                f.u64(10);
                f.usize(at);
                is.feed(f);
                f.u32(u32::from(from));
                f.u32(u32::from(to));
            }
            Op::Put { at, is, words } => {
                f.u64(11);
                f.usize(at);
                is.feed(f);
                f.list(words, |f, &w| f.u32(w));
            }
            Op::PlantIn { from, to, is, words } => {
                f.u64(12);
                f.usize(from);
                f.usize(to);
                is.feed(f);
                f.list(words, |f, &w| f.u32(w));
            }
            Op::Swap { at, is, from, to } => {
                f.u64(13);
                f.usize(at);
                is.feed(f);
                from.feed(f);
                to.feed(f);
            }
            Op::AtLeast { at, is, k } => {
                f.u64(14);
                f.usize(at);
                is.feed(f);
                f.u32(k);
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
    own: Own,
    after: Vec<Vec<u32>>,
}

/// What becomes of the instruction an operation is at.
enum Own {
    Kept,
    /// Words of the same length in its place.
    Words(Vec<u32>),
    /// Left out.
    Gone,
}

/// `v<n>` as a source operand.
fn v(n: u8) -> u32 {
    256 + u32::from(n)
}

impl Op {
    fn at(&self) -> usize {
        match *self {
            Op::Guard { at, .. }
            | Op::Times { at, .. }
            | Op::Within { at, .. }
            | Op::Set { at, .. }
            | Op::SetEach { at, .. }
            | Op::Offset { at, .. }
            | Op::Drop { at, .. }
            | Op::Put { at, .. }
            | Op::Plant { at, .. }
            | Op::PlantIn { from: at, .. }
            | Op::Replace { at, .. }
            | Op::Swap { at, .. }
            | Op::AtLeast { at, .. } => at,
        }
    }

    /// Whether the operation can work on the program's words before it is decoded
    /// ([`in_code`]); an entry all of whose operations can does, any other works on the IR
    /// ([`applied`]).
    fn on_words(&self) -> bool {
        matches!(self, Op::Set { .. } | Op::SetEach { .. } | Op::Offset { .. } | Op::Drop { .. } | Op::Put { .. })
    }

    /// The offset of the instruction the operation is for in `p`: its own, or for
    /// [`Op::PlantIn`] the one instruction of its stretch that is its `is`.
    fn place(&self, p: &Program) -> Result<usize, String> {
        let Op::PlantIn { from, to, is, .. } = *self else {
            return Ok(self.at());
        };
        let mut hits: Vec<usize> = p
            .blocks
            .iter()
            .flat_map(|b| b.insts.iter())
            .filter(|i| (from..to).contains(&i.machine.offset) && super::sites::Synthetic::of(&i.machine).is_none())
            .filter(|i| is.check(&i.machine, &i.fields).is_ok())
            .map(|i| i.machine.offset)
            .collect();
        hits.sort_unstable();
        hits.dedup();
        match hits[..] {
            [only] => Ok(only),
            [] => Err(format!("no {} writing {:?} in {from:#x}..{to:#x}", is.name, is.dst)),
            _ => Err(format!("{} instructions {} writing {:?} in {from:#x}..{to:#x}", hits.len(), is.name, is.dst)),
        }
    }

    /// The edit of `inst`, the instruction at the operation's offset, or why it is not the
    /// instruction the operation is for. `spare` is the first of two VGPRs the program does
    /// not use.
    fn edit(&self, inst: &Inst, spare: Option<u8>, wave64: bool) -> Result<Edit, String> {
        let words = &inst.machine.words;
        let name = inst.name();
        let expect = |want: &str| if name == want { Ok(()) } else { Err(format!("{want} expected at {:#x}, {name} found", self.at())) };
        let writes = |reg: u8| {
            if inst.writes.iter().any(|w| w.0 == Reg::V(reg)) { Ok(()) } else { Err(format!("the instruction at {:#x} does not write v{reg}", self.at())) }
        };
        let none = || Edit { before: Vec::new(), own: Own::Kept, after: Vec::new() };
        let ours = |is: Is| -> Result<(), String> {
            is.check(&inst.machine, &inst.fields)?;
            if flows(&inst.machine) {
                return Err(format!("the instruction at {:#x} branches or ends the program", self.at()));
            }
            Ok(())
        };
        match *self {
            Op::Guard { form: Guard::NanFails, .. } => {
                expect("v_cmp_lt_f32")?;
                if inst.machine.encoding != gfx10::Encoding::Vop3 {
                    return Err(format!("the compare at {:#x} is not in its long form", self.at()));
                }
                // (the opcode, bits 16 to 25 of a VOP3 instruction: 0x001 less than, 0x009 not greater or equal)
                let mut own = words.clone();
                own[0] = (own[0] & !0x03FF_0000) | (0x009 << 16);
                Ok(Edit { own: Own::Words(own), ..none() })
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
                Ok(Edit { before: vec![vec![max]], own: Own::Words(own), after: Vec::new() })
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
                Ok(Edit { before: vec![vec![and], vec![or]], own: Own::Words(own), after: Vec::new() })
            }
            Op::Plant { is, words, .. } | Op::PlantIn { is, words, .. } => {
                ours(is)?;
                Ok(Edit { after: split(words)?, ..none() })
            }
            Op::Replace { is, words, .. } => {
                ours(is)?;
                Ok(Edit { before: split(words)?, own: Own::Gone, after: Vec::new() })
            }
            Op::Swap { is, from, to, .. } => {
                ours(is)?;
                swapped(inst, from, to).map(|own| Edit { own: Own::Words(own), ..none() })
            }
            Op::AtLeast { is, k, .. } => {
                ours(is)?;
                let words = at_least(&inst.machine, &inst.fields, k)?;
                Ok(Edit { before: split(&words)?, own: Own::Gone, after: Vec::new() })
            }
            // (the operations that can work on the words, in an entry that works on the IR)
            Op::Drop { .. } => on_word(self, &inst.machine, wave64).map(|_| Edit { own: Own::Gone, ..none() }),
            Op::Put { .. } => {
                let words = on_word(self, &inst.machine, wave64)?;
                Ok(Edit { before: split(&words)?, own: Own::Gone, after: Vec::new() })
            }
            Op::Set { .. } | Op::SetEach { .. } | Op::Offset { .. } => {
                on_word(self, &inst.machine, wave64).map(|own| Edit { own: Own::Words(own), ..none() })
            }
        }
    }
}

/// The words of `inst` (a three-source instruction in its long form whose second source is
/// `from`, without modifiers) with its first and third sources exchanged and `to` second.
fn swapped(inst: &Inst, from: Arg, to: Arg) -> Result<Vec<u32>, String> {
    let at = inst.machine.offset;
    let Fields::Valu(v) = &inst.fields else {
        return Err(format!("the instruction at {at:#x} is no vector ALU instruction"));
    };
    if inst.machine.encoding != Encoding::Vop3 || v.src.len() != 3 {
        return Err(format!("the instruction at {at:#x} is not of three sources in its long form"));
    }
    if v.neg != 0 || v.abs != 0 || v.opsel != 0 || v.clamp || v.omod != 0 {
        return Err(format!("the instruction at {at:#x} has modifiers"));
    }
    if !from.fits(v.src.get(1)) {
        return Err(format!("the instruction at {at:#x} does not take {from:?} second"));
    }
    let to = to.code().ok_or_else(|| format!("{to:?} has no operand code"))?;
    // (the second word: the three sources, 9 bits each from bit 0, then the output modifier
    // and the negations, none here)
    let mut words = inst.machine.words.clone();
    let w = words[1];
    words[1] = (w & !0x07FF_FFFF) | ((w >> 18) & 0x1FF) | (to << 9) | ((w & 0x1FF) << 18);
    Ok(words)
}

/// Our words for "the register `inst` compares is `k` or more" (unsigned), into the
/// destination `inst` writes: `inst` a compare of 32-bit integers of one register and one
/// constant, in any of its four forms (`s_cmpk_*`, `s_cmp_*`, `v_cmp(x)_*` short or long).
fn at_least(inst: &Instruction, fields: &Fields, k: u32) -> Result<Vec<u32>, String> {
    let at = inst.offset;
    let name = inst.name().unwrap_or("");
    if !(name.ends_with("_u32") || name.ends_with("_i32")) || !(name.starts_with("s_cmp") || name.starts_with("v_cmp")) {
        return Err(format!("the instruction at {at:#x} is no compare of 32-bit integers"));
    }
    let (_, src) = operands(fields);
    let register = |o: &Operand| match *o {
        Operand::Scalar { code, dwords: 1 } => Some(u32::from(code)),
        Operand::Vector { reg, dwords: 1 } => Some(256 + u32::from(reg)),
        _ => None,
    };
    let constant = |o: &Operand| matches!(o, Operand::Const(c) if (128..=208).contains(c)) || matches!(o, Operand::Literal(_));
    let reg = match src.as_slice() {
        [only] if inst.encoding == Encoding::Sopk => register(only),
        [a, b] if constant(b) => register(a),
        [a, b] if constant(a) => register(b),
        _ => None,
    };
    let reg = reg.ok_or_else(|| format!("the compare at {at:#x} is not of one register and one constant"))?;
    if let Fields::Valu(v) = fields
        && (v.neg != 0 || v.abs != 0 || v.sdwa.is_some() || v.dpp.is_some())
    {
        return Err(format!("the compare at {at:#x} has modifiers"));
    }
    // `k` as a source: an inline constant up to 64, else a literal after the instruction
    let (code, literal) = if k <= 64 { (128 + k, None) } else { (255, Some(k)) };
    let w0 = inst.words[0];
    let x = name.starts_with("v_cmpx_");
    let mut words = match inst.encoding {
        Encoding::Sopk => {
            let k = u16::try_from(k).map_err(|_| format!("{k} does not fit the compare at {at:#x}"))?;
            // s_cmpk_ge_u32 (opcode 0x0c, bits 23 to 27) of the same register
            return Ok(vec![(w0 & !(0x1F << 23) & !0xFFFF) | (0x0C << 23) | u32::from(k)]);
        }
        // s_cmp_ge_u32 reg, k
        Encoding::Sopc if reg < 128 => vec![0xBF00_0000 | (0x09 << 16) | (code << 8) | reg],
        // v_cmp(x)_le_u32 vcc, k, reg (k <= reg): the short form has room for a constant first
        // only, and the register second must be a VGPR
        Encoding::Vopc if reg >= 256 && inst.words.len() == 1 + usize::from(w0 & 0x1FF == 255) => {
            let op = if x { 0xD3 } else { 0xC3 };
            vec![(0x3E << 25) | (op << 17) | ((reg - 256) << 9) | code]
        }
        // v_cmp(x)_ge_u32 dst, reg, k in the long form (the destination in bits 0 to 7)
        Encoding::Vop3 => {
            let op = if x { 0xD6 } else { 0xC6 };
            vec![0xD400_0000 | (op << 16) | (w0 & 0xFF), reg | (code << 9)]
        }
        _ => return Err(format!("the compare at {at:#x} has no form of ours")),
    };
    words.extend(literal);
    Ok(words)
}

/// The instruction our `words` are, as the IR has it, at `offset`.
fn encoded(words: &[u32], offset: usize, wave64: bool, vgprs: u16) -> Result<Inst, String> {
    let machine = one(words, offset).map_err(|e| format!("an instruction of the operation: {e}"))?;
    ir::inst_of(machine, wave64, vgprs)
        .map_err(|e| format!("an instruction of the operation has no IR form: {e:?}"))?
        .ok_or_else(|| "an instruction of the operation is dropped by the IR".to_owned())
}

/// Whether `words` are one wait (`s_waitcnt*`): planted for the hardware, whose scalar loads
/// are not ready without one; the IR drops the program's own waits, its loads having none.
fn waits(words: &[u32]) -> bool {
    one(words, 0).is_ok_and(|i| i.name().is_some_and(|n| n.starts_with("s_waitcnt")))
}

/// Our instructions `list` as the IR has them, at `offset`: [`encoded`] of each, the waits left
/// out as the IR leaves out the program's own ([`waits`]).
fn encoded_each(list: &[Vec<u32>], offset: usize, wave64: bool, vgprs: u16) -> Result<Vec<Inst>, String> {
    list.iter().filter(|w| !waits(w)).map(|w| encoded(w, offset, wave64, vgprs)).collect()
}

/// `p` with our instructions `words` before its first one, at the entry block's offset, in SSA
/// form anew (`super::ordered_entry`: a value the hardware would have loaded at the start).
pub(crate) fn at_entry(p: &Program, words: &[u32]) -> Result<Program, String> {
    let at = p.blocks.first().ok_or("no block")?.offset;
    let insts = split(words)?.iter().map(|w| encoded(w, at, p.wave64, p.vgprs)).collect::<Result<Vec<Inst>, String>>()?;
    ir::rebuilt(p, |blocks: &mut Vec<Block>| {
        blocks[0].insts.splice(0..0, insts);
        Ok(())
    })
    .map_err(|e| format!("the program with the instructions at its start has no IR form: {e:?}"))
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
        let at = op.place(p)?;
        if edits.iter().any(|e| e.0 == at) {
            return Err(format!("two operations at {at:#x}"));
        }
        let mut found = p.blocks.iter().flat_map(|b| b.insts.iter()).filter(|i| i.machine.offset == at && super::sites::Synthetic::of(&i.machine).is_none());
        let inst = found.next().ok_or_else(|| format!("no instruction at {at:#x}"))?;
        if found.any(|other| other.machine != inst.machine) {
            return Err(format!("two instructions at {at:#x}"));
        }
        let edit = op.edit(inst, spare, p.wave64)?;
        let make = |words: &Vec<u32>| encoded(words, at, p.wave64, p.vgprs);
        let mut insts = encoded_each(&edit.before, at, p.wave64, p.vgprs)?;
        match &edit.own {
            Own::Words(words) => {
                let own = make(words)?;
                if own.machine.words.len() != inst.machine.words.len() {
                    return Err(format!("the instruction at {at:#x} would change its length"));
                }
                insts.push(own);
            }
            Own::Kept => insts.push(inst.clone()),
            Own::Gone => {}
        }
        insts.extend(encoded_each(&edit.after, at, p.wave64, p.vgprs)?);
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
            // our words are straight-line code each instruction of which has an IR form
            for op in e.ops {
                if let Op::Plant { words, .. } | Op::PlantIn { words, .. } | Op::Replace { words, .. } | Op::Put { words, .. } = *op {
                    for w in split(words).unwrap_or_else(|e| panic!("entry {i}: {e}")) {
                        if !waits(&w) {
                            encoded(&w, 0, true, 256).unwrap_or_else(|e| panic!("entry {i}: {e}"));
                        }
                    }
                }
                if let Op::Set { to, .. } | Op::SetEach { to, .. } | Op::Swap { to, .. } = *op {
                    assert!(to.code().is_some(), "entry {i}");
                }
                if let Op::PlantIn { from, to, .. } = *op {
                    assert!(from < to && to <= e.len && to.is_multiple_of(4), "entry {i}");
                }
            }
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

    /// Code of our own words, then `s_endpgm`, as bytes.
    fn bytes(words: &[u32]) -> Vec<u8> {
        words.iter().chain(&[0xBF81_0000]).flat_map(|w| w.to_le_bytes()).collect()
    }

    /// The decoded text of `code`.
    fn decoded(code: &[u8]) -> Vec<String> {
        gfx10::decode(code).expect("decodes").iter().map(|i| i.text(true)).collect()
    }

    /// `code` with `ops` (on its words) written in.
    fn rewrite(ops: &[Op], code: &[u8]) -> Result<Vec<u8>, String> {
        let mut out = code.to_vec();
        for (at, words) in rewritten(ops, code, true)? {
            for (k, w) in words.iter().enumerate() {
                out[at + 4 * k..at + 4 * k + 4].copy_from_slice(&w.to_le_bytes());
            }
        }
        Ok(out)
    }

    /// `v_writelane_b32 v56, s59, 3`, `v_readlane_b32 s59, v56, 3`, `v_cmpx_eq_u32 0, v19`,
    /// `s_mov_b32 s1, s2`, `v_add_f32 v5, v4, v3`.
    const LANES: [u32; 7] = [0xD761_0038, 0x0001_063B, 0xD760_003B, 0x0001_0738, 0x7DA4_2680, 0xBE81_0302, 0x060A_0704];
    const S: Is = Is { name: "s_mov_b32", dst: Arg::S(1), src: &[Arg::S(2)] };
    const PARK: Is = Is { name: "v_writelane_b32", dst: Arg::V(56), src: &[Arg::S(59), Arg::K(131)] };
    const TAKE: Is = Is { name: "v_readlane_b32", dst: Arg::Any, src: &[Arg::K(131), Arg::V(56)] };
    const NARROW: Is = Is { name: "v_cmpx_eq_u32", dst: Arg::Any, src: &[Arg::V(19), Arg::K(128)] };

    #[test]
    fn the_lane_program_is_what_its_comment_says() {
        let t = decoded(&bytes(&LANES));
        assert_eq!(&t[..2], ["v_writelane_b32 v56, s59, 3", "v_readlane_b32 s59, v56, 3"]);
        assert!(t[2].starts_with("v_cmpx_eq_u32") && t[2].ends_with("0, v19"), "{}", t[2]);
        assert_eq!(&t[3..], ["s_mov_b32 s1, s2", "v_add_f32 v5, v4, v3", "s_endpgm"]);
    }

    /// [`Op::Set`]: one source in its field (VOP3, SOP1), the rest as it was; [`Op::Drop`]: the
    /// instruction's words `s_nop`. The IR of the result parks s59 in lane 5.
    #[test]
    fn set_and_drop_rewrite_the_words() {
        let code = bytes(&LANES);
        let ops = [
            Op::Set { at: 0, is: PARK, from: Arg::K(131), to: Arg::K(133) },
            Op::Set { at: 8, is: TAKE, from: Arg::K(131), to: Arg::K(133) },
            Op::Drop { at: 16, is: NARROW },
            Op::Set { at: 20, is: S, from: Arg::S(2), to: Arg::K(129) },
        ];
        let out = rewrite(&ops, &code).expect("every place fits");
        let t = decoded(&out);
        assert_eq!(&t[..2], ["v_writelane_b32 v56, s59, 5", "v_readlane_b32 s59, v56, 5"]);
        assert_eq!(out[16..20], S_NOP.to_le_bytes());
        assert_eq!(&t[3..], ["s_mov_b32 s1, 1", "v_add_f32 v5, v4, v3", "s_endpgm"]);
        // the rest of the code byte for byte
        assert_eq!(out[24..], code[24..]);
        // a VOP2 source (src0, then vsrc1 to another VGPR)
        let add = Is { name: "v_add_f32", dst: Arg::V(5), src: &[Arg::V(4), Arg::V(3)] };
        let out = rewrite(&[Op::Set { at: 24, is: add, from: Arg::V(4), to: Arg::K(242) }], &code).unwrap();
        assert_eq!(decoded(&out)[4], "v_add_f32 v5, 1.0, v3");
        let out = rewrite(&[Op::Set { at: 24, is: add, from: Arg::V(3), to: Arg::V(9) }], &code).unwrap();
        assert_eq!(decoded(&out)[4], "v_add_f32 v5, v4, v9");
        // the IR of the parked lanes: a save and a restore of one scalar
        let p = ir::build(&rewrite(&ops[..2], &code).unwrap(), true, 64).expect("builds");
        let insts: Vec<&Inst> = p.blocks.iter().flat_map(|b| b.insts.iter()).collect();
        assert_eq!((insts[0].name(), insts[1].name()), ("s_mov_b32", "s_mov_b32"));
    }

    #[test]
    fn a_set_or_drop_that_does_not_fit_leaves_the_code() {
        let code = bytes(&LANES);
        let fits = Op::Set { at: 0, is: PARK, from: Arg::K(131), to: Arg::K(133) };
        let other_lane = Is { src: &[Arg::S(59), Arg::K(132)], ..PARK };
        let other_dst = Is { dst: Arg::V(57), ..PARK };
        let wide = Is { name: "s_mov_b32", dst: Arg::S(1), src: &[Arg::S(2)] };
        let end = Is { name: "s_endpgm", dst: Arg::Any, src: &[] };
        for (misfit, why) in [
            (Op::Set { at: 8, is: PARK, from: Arg::K(131), to: Arg::K(133) }, "v_writelane_b32 expected at 0x8"),
            (Op::Set { at: 0, is: other_lane, from: Arg::K(132), to: Arg::K(133) }, "does not read K(132)"),
            (Op::Set { at: 0, is: other_dst, from: Arg::K(131), to: Arg::K(133) }, "does not write V(57)"),
            (Op::Set { at: 8, is: TAKE, from: Arg::S(5), to: Arg::K(133) }, "does not read S(5)"),
            (Op::Set { at: 8, is: TAKE, from: Arg::K(131), to: Arg::K(255) }, "no operand code"),
            (Op::Set { at: 20, is: wide, from: Arg::S(2), to: Arg::V(3) }, "has no field"),
            (Op::Drop { at: 28, is: end }, "branches or ends the program"),
            (Op::Drop { at: 4, is: NARROW }, "no instruction at 0x4"),
            (Op::Plant { at: 20, is: S, words: &[] }, "one on the IR"),
        ] {
            let other = if misfit.at() == fits.at() { Op::Drop { at: 16, is: NARROW } } else { fits };
            for ops in [vec![misfit], vec![other, misfit]] {
                let refused = rewritten(&ops, &code, true).expect_err("a misfit");
                assert!(refused.contains(why), "{misfit:?}: {refused}");
            }
        }
        assert_eq!(rewritten(&[fits, fits], &code, true).unwrap_err(), "two operations at 0x0");
        // `in_code` with no entry for the code: nothing changes
        let mut same = code.clone();
        in_code(&code, &mut same, true);
        assert_eq!(same, code);
    }

    /// `v_mov_b32 v105, s0`, `v_readfirstlane_b32 s88, v105`, `v_cndmask_b32 v0, v0, v7, vcc`.
    const MOVES: [u32; 3] = [0x7ED2_0200, 0x7EB0_0569, 0x0200_0F00];
    const MOVE: Is = Is { name: "v_mov_b32", dst: Arg::V(105), src: &[Arg::S(0)] };
    const FIRST: Is = Is { name: "v_readfirstlane_b32", dst: Arg::S(88), src: &[Arg::V(105)] };
    const PICK: Is = Is { name: "v_cndmask_b32", dst: Arg::V(0), src: &[Arg::V(7), Arg::V(0)] };

    /// [`Op::Replace`] (by one, by none, by four) and [`Op::Plant`] in the IR; the values named
    /// anew.
    #[test]
    fn plant_and_replace_edit_the_ir() {
        let p = program(&MOVES);
        assert_eq!(texts(&p), ["v_mov_b32 v105, s0", "v_readfirstlane_b32 s88, v105", "v_cndmask_b32 v0, v0, v7, vcc", "s_endpgm"]);
        let corners = TABLE.iter().find(|e| e.len == 704).expect("the corners' entry");
        let Op::Replace { words: four, .. } = corners.ops[0] else { panic!("a replace") };
        let ops = [
            Op::Replace { at: 0, is: MOVE, words: &[0xBED8_0300] },
            Op::Replace { at: 4, is: FIRST, words: &[] },
            Op::Replace { at: 8, is: PICK, words: four },
        ];
        let q = planted(&ops, &p).expect("every place fits");
        assert_eq!(
            texts(&q),
            [
                "s_mov_b32 s88, s0",
                "v_add_nc_u32 v3, 1, v3",
                "v_lshrrev_b32 v3, 1, v3",
                "v_and_b32 v3, 2, v3",
                "v_add_nc_u32 v0, v0, v3",
                "s_endpgm"
            ]
        );
        let insts: Vec<&Inst> = q.blocks.iter().flat_map(|b| b.insts.iter()).collect();
        assert_eq!(insts[2].read(Reg::V(3)), insts[1].write(Reg::V(3)));
        assert_eq!(insts[4].read(Reg::V(3)), insts[3].write(Reg::V(3)));
        assert!(insts.iter().all(|i| i.read(Reg::S(ir::VCC)).is_none()));
        // a plant after the instruction, which stays
        let q = planted(&[Op::Plant { at: 0, is: MOVE, words: &[0xBE81_0381] }], &p).unwrap();
        assert_eq!(texts(&q)[..3], ["v_mov_b32 v105, s0", "s_mov_b32 s1, 1", "v_readfirstlane_b32 s88, v105"]);
        // the corners: v0 gets 2 for places 3 to 5, 0 below
        let add = |place: u32| ((place + 1) >> 1) & 2;
        assert_eq!((0..6).map(add).collect::<Vec<_>>(), [0, 0, 0, 2, 2, 2]);
    }

    #[test]
    fn a_plant_or_replace_that_does_not_fit_leaves_the_program() {
        let p = program(&MOVES);
        let end = Is { name: "s_endpgm", dst: Arg::Any, src: &[] };
        for (misfit, why) in [
            (Op::Replace { at: 0, is: FIRST, words: &[] }, "v_readfirstlane_b32 expected at 0x0"),
            (Op::Replace { at: 0, is: Is { src: &[Arg::S(6)], ..MOVE }, words: &[] }, "does not read S(6)"),
            (Op::Replace { at: 4, is: Is { dst: Arg::S(89), ..FIRST }, words: &[] }, "does not write S(89)"),
            (Op::Plant { at: 12, is: end, words: &[0xBE81_0381] }, "branches or ends the program"),
            // our words must be straight-line code: no branch, no end, no half instruction
            (Op::Plant { at: 0, is: MOVE, words: &[0xBF82_0000] }, "not straight-line code"),
            (Op::Replace { at: 0, is: MOVE, words: &[0xBF81_0000] }, "not straight-line code"),
            (Op::Replace { at: 0, is: MOVE, words: &[0x8702_12FF] }, "not straight-line code"),
            (Op::Set { at: 0, is: MOVE, from: Arg::S(5), to: Arg::S(1) }, "does not read S(5)"),
        ] {
            let refused = planted(&[misfit], &p).expect_err("a misfit");
            assert!(refused.contains(why), "{misfit:?}: {refused}");
        }
        // the operations that can work on the words, in the IR: the same words
        let q = planted(&[Op::Set { at: 0, is: MOVE, from: Arg::S(0), to: Arg::S(1) }, Op::Drop { at: 4, is: FIRST }], &p).unwrap();
        assert_eq!(texts(&q), ["v_mov_b32 v105, s1", "v_cndmask_b32 v0, v0, v7, vcc", "s_endpgm"]);
    }

    /// The entries of `by_hash/fixes.rs`: the words are the instructions their comments say,
    /// and the lane park's places are its second sources.
    #[test]
    fn the_fixes_words_are_what_they_say() {
        let entry = |len: usize| TABLE.iter().find(|e| e.len == len).expect("an entry");
        let words = |op: &Op| match *op {
            Op::Replace { words, .. } | Op::Plant { words, .. } => decoded(&bytes(words)),
            _ => Vec::new(),
        };
        let loop_bits = entry(22592);
        assert_eq!(loop_bits.when, When::Wave32);
        assert_eq!(words(&loop_bits.ops[0]), ["s_mov_b32 s88, s0", "s_endpgm"]);
        assert_eq!(words(&loop_bits.ops[1]), ["s_mov_b32 s88, s6", "s_endpgm"]);
        assert_eq!(words(&loop_bits.ops[2]), ["s_endpgm"]);
        let park = entry(17024);
        assert!(park.ops.iter().all(|op| matches!(op, Op::Set { from: Arg::K(131), to: Arg::K(133), .. })));
        // on our own copy of the two lane instructions at the entry's places' distance
        let mut code = vec![0u8; 0x3190];
        let put = |code: &mut Vec<u8>, at: usize, w: &[u32]| {
            for (k, w) in w.iter().enumerate() {
                code[at + 4 * k..at + 4 * k + 4].copy_from_slice(&w.to_le_bytes());
            }
        };
        // (a branch from 0 over the gap to the write, then the read after another)
        put(&mut code, 0, &[0xBF82_0000 | ((0x2df8 - 4) / 4)]);
        put(&mut code, 0x2df8, &[LANES[0], LANES[1], 0xBF82_0000 | ((0x3184 - 0x2e04) / 4)]);
        put(&mut code, 0x3184, &[LANES[2], LANES[3], 0xBF81_0000]);
        let out = rewrite(park.ops, &code).expect("fits");
        let t = decoded(&out);
        assert_eq!((t[1].as_str(), t[3].as_str()), ("v_writelane_b32 v56, s59, 5", "v_readlane_b32 s59, v56, 5"));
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

    /// Code of `len` bytes of our own: `s_nop` everywhere but `put`'s instructions at their
    /// offsets, and `s_endpgm` last.
    fn spread(len: usize, put: &[(usize, &[u32])]) -> Vec<u8> {
        let mut code: Vec<u8> = std::iter::repeat_n(S_NOP, len / 4).flat_map(u32::to_le_bytes).collect();
        code[len - 4..].copy_from_slice(&0xBF81_0000u32.to_le_bytes());
        for &(at, words) in put {
            for (k, w) in words.iter().enumerate() {
                code[at + 4 * k..at + 4 * k + 4].copy_from_slice(&w.to_le_bytes());
            }
        }
        code
    }

    /// The text of each instruction of `p`, by its offset.
    fn by_offset(p: &Program) -> Vec<(usize, String)> {
        p.blocks.iter().flat_map(|b| b.insts.iter()).map(|i| (i.machine.offset, i.machine.text(p.wave64))).collect()
    }

    /// The texts at `at` in `p`, in order.
    fn at(p: &Program, at: usize) -> Vec<String> {
        by_offset(p).into_iter().filter(|e| e.0 == at).map(|e| e.1).collect()
    }

    /// The entry of the table with this key.
    fn entry_of(len: usize, fnv: u64) -> &'static Entry {
        TABLE.iter().find(|e| e.len == len && e.fnv == fnv).expect("an entry")
    }

    // Instructions of ours for the tests below.
    /// `v_and_b32 v2, 7, v0`
    const AND7: u32 = 0x3604_0087;
    /// `v_lshrrev_b32 v3, 3, v0`
    const SHR3: u32 = 0x2C06_0083;
    /// `v_lshlrev_b32 v4, 3, v2`
    const SHL3: u32 = 0x3408_0483;
    /// `v_lshl_add_u32 v4, v2, 3, v3`
    const SHL3_ADD: [u32; 2] = [0xD746_0004, 0x040D_0702];
    /// `ds_write_b32 v5, v6 offset:4`
    const STORE4: [u32; 2] = [0xD834_0004, 0x0000_0605];
    /// `ds_read_b32 v7, v5 offset:4`
    const READ4: [u32; 2] = [0xD8D8_0004, 0x0700_0005];
    /// `v_cmp_gt_u32 vcc, 64, v8`
    const LOOP_VOPC: u32 = 0x7D88_10C0;
    /// `s_cmpk_lt_u32 s9, 64`
    const LOOP_SOPK: u32 = 0xB689_0040;
    /// `v_cmp_gt_u32 s[10:11], v8, 63` in the long form
    const LOOP_VOP3: [u32; 2] = [0xD4C4_000A, 0x0001_7F08];
    /// `s_cmp_lt_u32 s9, 64`
    const LOOP_SOPC: u32 = 0xBF0A_C009;
    /// `s_waitcnt` of the scalar loads
    const WAIT: u32 = 0xBF8C_C07F;
    /// `v_lshlrev_b32 v10, 1, v11`
    const SHL1: u32 = 0x3414_1681;
    /// `v_lshl_or_b32 v12, v11, 1, 1`
    const SHL1_OR1: [u32; 2] = [0xD76F_000C, 0x0205_030B];
    /// `v_sqrt_f32 v5, v4`, `v_cvt_u32_f32 v5, v5`, `v_mov_b32 v6, v5`
    const ROOT: u32 = 0x7E0A_6704;
    const CVT5: u32 = 0x7E0A_0F05;
    const COPY: u32 = 0x7E0C_0305;
    /// `v_lshl_or_b32 v7, v8, 6, v9`
    const PACK: [u32; 2] = [0xD76F_0007, 0x0425_0D08];

    #[test]
    fn the_new_test_words_are_what_their_comments_say() {
        let one = |w: &[u32]| decoded(&bytes(w))[0].clone();
        assert_eq!(one(&[AND7]), "v_and_b32 v2, 7, v0");
        assert_eq!(one(&[SHR3]), "v_lshrrev_b32 v3, 3, v0");
        assert_eq!(one(&[SHL3]), "v_lshlrev_b32 v4, 3, v2");
        assert_eq!(one(&SHL3_ADD), "v_lshl_add_u32 v4, v2, 3, v3");
        assert!(one(&STORE4).starts_with("ds_write_b32 v5, v6") && one(&STORE4).contains("offset:4"), "{}", one(&STORE4));
        assert!(one(&READ4).starts_with("ds_read_b32 v7, v5") && one(&READ4).contains("offset:4"), "{}", one(&READ4));
        assert_eq!(one(&[LOOP_VOPC]), "v_cmp_gt_u32 vcc, 64, v8");
        assert!(one(&[LOOP_SOPK]).starts_with("s_cmpk_lt_u32 s9, "), "{}", one(&[LOOP_SOPK]));
        assert_eq!(one(&LOOP_VOP3), "v_cmp_gt_u32 s[10:11], v8, 63");
        assert_eq!(one(&[LOOP_SOPC]), "s_cmp_lt_u32 s9, 64");
        assert!(one(&[WAIT]).starts_with("s_waitcnt"), "{}", one(&[WAIT]));
        assert_eq!(one(&[SHL1]), "v_lshlrev_b32 v10, 1, v11");
        assert_eq!(one(&SHL1_OR1), "v_lshl_or_b32 v12, v11, 1, 1");
        assert_eq!(one(&[ROOT]), "v_sqrt_f32 v5, v4");
        assert_eq!(one(&[CVT5]), "v_cvt_u32_f32 v5, v5");
        assert_eq!(one(&[COPY]), "v_mov_b32 v6, v5");
        assert_eq!(one(&PACK), "v_lshl_or_b32 v7, v8, 6, v9");
        // the words the entries plant
        assert_eq!(one(&[0x340A_0A82]), "v_lshlrev_b32 v5, 2, v5");
        assert_eq!(one(&[0x80DA_0682]), "s_sub_u32 s90, 2, s6");
    }

    /// [`Op::SetEach`], [`Op::Offset`] and [`Op::Put`] on the words; [`Op::Swap`],
    /// [`Op::PlantIn`] and [`Op::AtLeast`] (in each of the compare's forms) in the IR.
    #[test]
    fn the_new_kinds_do_what_they_say() {
        let any = |name: &'static str| Is { name, dst: Arg::Any, src: &[] };
        // on the words
        let code = bytes(&[WAIT, SHL1, SHL1_OR1[0], SHL1_OR1[1], STORE4[0], STORE4[1]]);
        let ops = [
            Op::Put { at: 0, is: any("s_waitcnt*"), words: &[0x80DA_0682] },
            Op::SetEach { at: 4, is: any("v_lshlrev_b32"), from: Arg::K(129), to: Arg::S(90) },
            Op::SetEach { at: 8, is: any("v_lshl_or_b32"), from: Arg::K(129), to: Arg::S(90) },
            Op::Offset { at: 16, is: any("ds_write_b32"), from: 4, to: 3332 },
        ];
        let t = decoded(&rewrite(&ops, &code).expect("fits"));
        assert_eq!(&t[..3], ["s_sub_u32 s90, 2, s6", "v_lshlrev_b32 v10, s90, v11", "v_lshl_or_b32 v12, v11, s90, s90"]);
        assert!(t[3].starts_with("ds_write_b32 v5, v6") && t[3].contains("offset:3332"), "{}", t[3]);
        for (misfit, why) in [
            (Op::Put { at: 0, is: any("s_waitcnt*"), words: &[0x80DA_0682, 0x80DA_0682] }, "2 words in place of the 1"),
            (Op::Put { at: 4, is: any("s_waitcnt*"), words: &[0x80DA_0682] }, "expected at 0x4"),
            (Op::SetEach { at: 4, is: any("v_lshlrev_b32"), from: Arg::K(130), to: Arg::S(90) }, "does not read K(130)"),
            (Op::Offset { at: 16, is: any("ds_write_b32"), from: 8, to: 3332 }, "has the offset 4, not 8"),
            (Op::Offset { at: 4, is: any("v_lshlrev_b32"), from: 4, to: 3332 }, "no LDS access"),
        ] {
            let refused = rewritten(&[misfit], &code, true).expect_err("a misfit");
            assert!(refused.contains(why), "{misfit:?}: {refused}");
        }
        // in the IR
        let p = program(&[ROOT, CVT5, COPY, PACK[0], PACK[1]]);
        let ops = [
            Op::PlantIn { from: 0, to: 12, is: Is { name: "v_cvt_u32_f32", dst: Arg::V(5), src: &[] }, words: &[0x340A_0A82] },
            Op::Swap { at: 12, is: any("v_lshl_or_b32"), from: Arg::K(134), to: Arg::K(130) },
        ];
        let q = planted(&ops, &p).expect("fits");
        assert_eq!(
            texts(&q),
            ["v_sqrt_f32 v5, v4", "v_cvt_u32_f32 v5, v5", "v_lshlrev_b32 v5, 2, v5", "v_mov_b32 v6, v5", "v_lshl_or_b32 v7, v9, 2, v8", "s_endpgm"]
        );
        let insts: Vec<&Inst> = q.blocks.iter().flat_map(|b| b.insts.iter()).collect();
        assert_eq!(insts[3].read(Reg::V(5)), insts[2].write(Reg::V(5)));
        for (misfit, why) in [
            (Op::PlantIn { from: 0, to: 4, is: Is { name: "v_cvt_u32_f32", dst: Arg::V(5), src: &[] }, words: &[] }, "no v_cvt_u32_f32"),
            (Op::PlantIn { from: 0, to: 12, is: Is { name: "v_*", dst: Arg::V(5), src: &[] }, words: &[] }, "2 instructions"),
            (Op::Swap { at: 12, is: any("v_lshl_or_b32"), from: Arg::K(133), to: Arg::K(130) }, "does not take K(133) second"),
            (Op::Swap { at: 8, is: any("v_mov_b32"), from: Arg::K(134), to: Arg::K(130) }, "not of three sources"),
        ] {
            let refused = planted(&[misfit], &p).expect_err("a misfit");
            assert!(refused.contains(why), "{misfit:?}: {refused}");
        }
        // the loop's exit test, "the register is 128 or more", in each form
        let test = any("v_cmp_*|v_cmpx_*|s_cmp_*|s_cmpk_*");
        for (words, want) in [
            (&[LOOP_VOPC][..], ["v_cmp_le_u32 vcc, ", "lit(0x00000080)", "v8"]),
            (&[LOOP_SOPK][..], ["s_cmpk_ge_u32 s9, ", "0x0080", ""]),
            (&LOOP_VOP3[..], ["v_cmp_ge_u32 s[10:11], v8, ", "lit(0x00000080)", ""]),
            (&[LOOP_SOPC][..], ["s_cmp_ge_u32 s9, ", "lit(0x00000080)", ""]),
        ] {
            let q = planted(&[Op::AtLeast { at: 0, is: test, k: 128 }], &program(words)).expect("fits");
            let t = &texts(&q)[0];
            assert!(t.starts_with(want[0]) && t.contains(want[1]) && t.ends_with(want[2]), "{t}");
        }
        // an inline constant where it is one
        let q = planted(&[Op::AtLeast { at: 0, is: test, k: 32 }], &program(&[LOOP_VOPC])).unwrap();
        assert_eq!(texts(&q)[0], "v_cmp_le_u32 vcc, 32, v8");
        // a compare of two registers, or of floats, is not a loop's test of ours
        let two = program(&[0x7D88_1109]); // v_cmp_gt_u32 vcc, v9, v8
        assert!(planted(&[Op::AtLeast { at: 0, is: test, k: 128 }], &two).unwrap_err().contains("one register and one constant"));
        let float = program(&[0x7C08_10C0]); // v_cmp_gt_f32 vcc, 64, v8
        assert!(planted(&[Op::AtLeast { at: 0, is: test, k: 128 }], &float).unwrap_err().contains("32-bit integers"));
    }

    /// The reflections' resolves: every operation of each entry at its place, on our own code with
    /// one instruction of the kind the entry expects at each; and a place that is not leaves the
    /// program.
    #[test]
    fn the_resolves_entries_fit_their_places() {
        for (len, fnv) in [(8512, 0x425f_4f8e_ab8c_7578), (9728, 0x4a91_3b36_d8c4_f41d)] {
            let e = entry_of(len, fnv);
            assert_eq!(e.when, When::GiUltraReflect);
            assert!(!e.ops.iter().all(Op::on_words), "an entry on the IR");
            let mut put: Vec<(usize, &[u32])> = Vec::new();
            let mut shift_ats = Vec::new();
            for op in e.ops {
                match *op {
                    Op::Set { at, from: Arg::K(135), .. } => put.push((at, &[AND7])),
                    Op::Set { at, is, .. } if is.name == "v_lshrrev_b32" => put.push((at, &[SHR3])),
                    Op::Set { at, .. } => {
                        // a one-word shift where the next place is a word away, else the long form
                        let near = e.ops.iter().any(|o| o.at() == at + 4);
                        put.push((at, if near { &[SHL3] } else { &SHL3_ADD }));
                        shift_ats.push(at);
                    }
                    Op::Offset { at, is, .. } => put.push((at, if is.name == "ds_write_b32" { &STORE4 } else { &READ4 })),
                    Op::AtLeast { at, .. } => put.push((at, &[LOOP_VOPC])),
                    _ => panic!("{op:?}"),
                }
            }
            let p = ir::build(&spread(len, &put), true, 16).expect("builds");
            let q = planted(e.ops, &p).expect("every place fits");
            for op in e.ops {
                let t = at(&q, op.at()).join("; ");
                let ok = match *op {
                    Op::Set { from: Arg::K(135), .. } => t == "v_and_b32 v2, 15, v0",
                    Op::Set { is, .. } if is.name == "v_lshrrev_b32" => t == "v_lshrrev_b32 v3, 4, v0",
                    Op::Set { .. } => t == "v_lshlrev_b32 v4, 4, v2" || t == "v_lshl_add_u32 v4, v2, 4, v3",
                    Op::Offset { .. } => t.contains("offset:3332"),
                    Op::AtLeast { .. } => t == "v_cmp_le_u32 vcc, lit(0x00000080), v8",
                    _ => false,
                };
                assert!(ok, "{fnv:#018x} at {:#x}: {t}", op.at());
            }
            assert!(!shift_ats.is_empty());
            // one place not what it expects (a shift by 2): nothing of the entry
            let at0 = shift_ats[0];
            let mut other = put.clone();
            other.retain(|e| e.0 != at0);
            other.push((at0, &[0x3408_0482]));
            let p = ir::build(&spread(len, &other), true, 16).expect("builds");
            assert!(planted(e.ops, &p).unwrap_err().contains("does not read K(131)"));
        }
    }

    /// The reflections' spatial filters: s90 made in place of the wait, the eight coordinates
    /// shifted by and combined with s90, on the words; a place that is not leaves the code.
    #[test]
    fn the_filters_entries_fit_their_places() {
        for (len, fnv) in [(5504, 0x5760_82ff_a6c8_171c), (14336, 0x0af3_8db4_05c5_9ec3)] {
            let e = entry_of(len, fnv);
            assert_eq!(e.when, When::GiUltraReflect);
            assert!(e.ops.iter().all(Op::on_words), "an entry on the words");
            let mut put: Vec<(usize, &[u32])> = vec![(0xcc, &[WAIT])];
            for op in &e.ops[1..] {
                let Op::SetEach { at, .. } = *op else { panic!("{op:?}") };
                let near = e.ops.iter().any(|o| o.at() == at + 4);
                put.push((at, if near { &[SHL1] } else { &SHL1_OR1 }));
            }
            let code = spread(len, &put);
            let out = rewrite(e.ops, &code).expect("every place fits");
            let list = gfx10::decode(&out).unwrap();
            let text = |at: usize| list.iter().find(|i| i.offset == at).unwrap().text(true);
            assert_eq!(text(0xcc), "s_sub_u32 s90, 2, s6");
            for op in &e.ops[1..] {
                let t = text(op.at());
                assert!(t == "v_lshlrev_b32 v10, s90, v11" || t == "v_lshl_or_b32 v12, v11, s90, s90", "{fnv:#018x} at {:#x}: {t}", op.at());
            }
            // the rest of the code as it was
            let changed = (0..len / 4).filter(|&k| out[4 * k..4 * k + 4] != code[4 * k..4 * k + 4]).count();
            assert!(changed <= e.ops.len() * 2);
            // a wait that is something else
            let mut other = put.clone();
            other[0] = (0xcc, &[SHL1]);
            assert!(rewritten(e.ops, &spread(len, &other), true).unwrap_err().contains("s_waitcnt* expected at 0xcc"));
        }
    }

    /// The atlas's two screen-space writers: the shift after the conversion, and the packing of
    /// the other pixel the other way round.
    #[test]
    fn the_atlas_writers_entries_fit_their_places() {
        let e = entry_of(29632, 0x40c3_10aa_bce1_82f4);
        assert_eq!(e.when, When::AtlasLayout);
        let p = ir::build(&spread(29632, &[(0x60d0, &[ROOT]), (0x60e8, &[CVT5]), (0x60ec, &[COPY])]), true, 16).unwrap();
        let q = planted(e.ops, &p).expect("fits");
        assert_eq!(at(&q, 0x60e8), ["v_cvt_u32_f32 v5, v5", "v_lshlrev_b32 v5, 2, v5"]);
        assert_eq!(at(&q, 0x60ec), ["v_mov_b32 v6, v5"]);
        // the conversion outside the stretch: nothing
        let p = ir::build(&spread(29632, &[(0x60d0, &[ROOT]), (0x60f0, &[CVT5])]), true, 16).unwrap();
        assert!(planted(e.ops, &p).unwrap_err().contains("no v_cvt_u32_f32"));

        let e = entry_of(32896, 0x342a_9848_c7dc_1377);
        assert_eq!(e.when, When::AtlasLayout);
        let code = spread(32896, &[(0x6ccc, &[ROOT]), (0x6ce4, &[CVT5]), (0x6f94, &PACK)]);
        let q = planted(e.ops, &ir::build(&code, true, 16).unwrap()).expect("fits");
        assert_eq!(at(&q, 0x6ce4), ["v_cvt_u32_f32 v5, v5", "v_lshlrev_b32 v5, 2, v5"]);
        assert_eq!(at(&q, 0x6f94), ["v_lshl_or_b32 v7, v9, 2, v8"]);
        // the class and value packed by 6 and 2 give the new layout: value * 4 + class
        for (class, value) in [(0u32, 63u32), (3, 0), (2, 17)] {
            assert_eq!((value << 2) | class, value * 4 + class);
        }
        // a packing by another shift: nothing of the entry
        let other = spread(32896, &[(0x6ccc, &[ROOT]), (0x6ce4, &[CVT5]), (0x6f94, &[0xD76F_0007, 0x0425_0B08])]);
        assert!(planted(e.ops, &ir::build(&other, true, 16).unwrap()).unwrap_err().contains("does not read K(134)"));
    }

    // The fog reconstruction's tile classifier (`When::FogTileClamp`, `by_hash/fixes.rs`).

    /// The key of the classifier's code: its length and FNV-1a.
    const FOG_TILES: (usize, u64) = (2240, 0x344d_95a2_00f6_26b7);
    /// The hash of the classifier's container.
    const FOG_TILES_HASH: u64 = 0x022e_b453_1da1_421b;

    /// The classifier's entry and its one operation's words, split.
    fn fog_tiles() -> (&'static Entry, Vec<Vec<u32>>) {
        let e = entry_of(FOG_TILES.0, FOG_TILES.1);
        let Op::PlantIn { words, .. } = e.ops[0] else { panic!("a plant: {:?}", e.ops[0]) };
        (e, split(words).expect("straight-line"))
    }

    /// The instructions of ours the classifier's tests stand in for the program's with:
    /// `v_lshl_add_u32 v0, v1, 3, s6` (tile x) and `v_lshl_add_u32 v5, v1, 3, s7` (tile y).
    const TILE_X: [u32; 2] = [0xD746_0000, 0x0019_0701];
    const TILE_Y: [u32; 2] = [0xD746_0005, 0x001D_0701];

    /// What the planted compares keep, of a tile (x, y) of a grid (width, height): each compare,
    /// a `v_cmpx_<relation>_u32` of a scalar first and a VGPR second, as the relation it names
    /// between the bound its scalar holds (s12 the width, s13 the height) and the coordinate its
    /// VGPR holds (v0 x, v5 y), unsigned; a lane is kept where every compare holds.
    fn clamp_keeps() -> impl Fn(u32, u32, u32, u32) -> bool {
        let (_, words) = fog_tiles();
        let mut tests: Vec<(fn(u32, u32) -> bool, u8, u8)> = Vec::new();
        for w in &words {
            let inst = one(w, 0).unwrap();
            let name = inst.name().unwrap();
            let Some(rest) = name.strip_prefix("v_cmpx_") else { continue };
            let relation: fn(u32, u32) -> bool = match rest {
                "gt_u32" => |a, b| a > b,
                "ge_u32" => |a, b| a >= b,
                "lt_u32" => |a, b| a < b,
                "le_u32" => |a, b| a <= b,
                "eq_u32" => |a, b| a == b,
                "ne_u32" => |a, b| a != b,
                other => panic!("an unsigned compare of 32 bits, not {other}"),
            };
            let (_, src) = operands(&inst.fields(false));
            let [Operand::Scalar { code, .. }, Operand::Vector { reg, .. }] = src[..] else { panic!("a scalar, then a VGPR: {src:?}") };
            tests.push((relation, code, reg));
        }
        assert_eq!(tests.len(), 2);
        move |x, y, width, height| {
            tests.iter().all(|&(relation, s, v)| {
                let bound = match s {
                    12 => width,
                    13 => height,
                    _ => panic!("s{s}"),
                };
                let coordinate = match v {
                    0 => x,
                    5 => y,
                    _ => panic!("v{v}"),
                };
                relation(bound, coordinate)
            })
        }
    }

    /// Test 1: the switch's arm has a tag of its own, and the entry is under it.
    #[test]
    fn the_fog_tile_clamp_is_an_arm_of_its_own() {
        let all = [When::Always, When::AtlasLayout, When::LampShadowFix, When::Wave32, When::GiUltraReflect, When::FogTileClamp];
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert_ne!(a.tag(), b.tag(), "{a:?} and {b:?}");
            }
        }
        assert!(has_entry(FOG_TILES.0, FOG_TILES.1, When::FogTileClamp));
        let (e, _) = fog_tiles();
        assert_eq!(e.ops.len(), 1);
        assert!(!e.ops.iter().all(Op::on_words), "an entry on the IR");
        let was = by_hash::TEST_FOG_TILE_CLAMP.replace(Some(true));
        assert!(When::FogTileClamp.on());
        by_hash::TEST_FOG_TILE_CLAMP.set(Some(false));
        assert!(!When::FogTileClamp.on());
        by_hash::TEST_FOG_TILE_CLAMP.set(was);
    }

    /// Test 2: the planted words are a two-dword scalar load of the grid's size through the
    /// constant buffer s[48:51] at 0xb90 into s[12:13], a wait for the scalar loads, and two
    /// unsigned compares that write EXEC: the width above x, the height above y.
    #[test]
    fn the_fog_tile_clamp_words_are_what_they_say() {
        let (e, words) = fog_tiles();
        let Op::PlantIn { from, to, is, .. } = e.ops[0] else { unreachable!() };
        assert_eq!((from, to), (0x740, 0x750));
        assert_eq!(is, Is { name: "v_lshl_add_u32", dst: Arg::V(5), src: &[Arg::S(7)] });
        assert_eq!(words.len(), 4);
        let insts: Vec<Instruction> = words.iter().map(|w| one(w, 0).unwrap()).collect();
        assert_eq!(insts[0].name(), Some("s_buffer_load_dwordx2"));
        let Fields::Smem { data, base, offset, soffset, .. } = insts[0].fields(false) else { panic!("a scalar load") };
        assert_eq!(data, Some(Operand::Scalar { code: 12, dwords: 2 }));
        assert!(matches!(base, Operand::Scalar { code: 48, .. }), "{base:?}");
        assert_eq!(offset, 0xb90);
        assert!(!matches!(soffset, Operand::Scalar { code, .. } if code < 106), "no register offset: {soffset:?}");
        assert!(waits(&words[1]));
        assert_eq!(insts[1].text(false), "s_waitcnt lgkmcnt(0)");
        for (inst, s, v) in [(&insts[2], 12u8, 0u8), (&insts[3], 13, 5)] {
            assert_eq!(inst.name(), Some("v_cmpx_gt_u32"));
            let (_, src) = operands(&inst.fields(false));
            assert_eq!(src, [Operand::Scalar { code: s, dwords: 1 }, Operand::Vector { reg: v, dwords: 1 }]);
        }
        // "the bound is above the coordinate" is "the coordinate is below the bound"
        let keeps = clamp_keeps();
        assert!(keeps(9, 9, 10, 10) && !keeps(10, 9, 10, 10) && !keeps(9, 10, 10, 10));
    }

    /// Test 3: groups of 2 x 2 tiles over a grid, with each axis's last group partly past the
    /// grid where the axis is odd and one more group wholly past it; each group's four lanes
    /// in one list (as the program's group-wide test gives), the boundary between the lists
    /// swept over the groups. With the compares every tile of the grid is listed once, no other,
    /// and neither list takes more than its room; without, lists overflow (the defect).
    #[test]
    fn the_fog_tile_clamp_lists_every_visible_tile_once() {
        let keeps = clamp_keeps();
        let sizes = [1u32, 2, 159, 160, 161];
        let mut overflowed = 0;
        for &width in &sizes {
            for &height in &sizes {
                let groups_x = width.div_ceil(2) + 1;
                let groups_y = height.div_ceil(2) + 1;
                let groups = groups_x * groups_y;
                let stride = (width * height) as usize;
                for boundary in [0, 1, 2, groups - 1, groups, groups + 1] {
                    for clamped in [true, false] {
                        let mut lists: [Vec<(u32, u32)>; 2] = [Vec::new(), Vec::new()];
                        for gy in 0..groups_y {
                            for gx in 0..groups_x {
                                let list = usize::from(gy * groups_x + gx >= boundary);
                                for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                                    let (x, y) = (2 * gx + i, 2 * gy + j);
                                    if !clamped || keeps(x, y, width, height) {
                                        lists[list].push((x, y));
                                    }
                                }
                            }
                        }
                        let room = lists.iter().all(|l| l.len() <= stride);
                        if !clamped {
                            overflowed += usize::from(!room);
                            continue;
                        }
                        let what = format!("{width} x {height}, boundary {boundary}");
                        assert!(room, "{what}: a list past its room");
                        assert_eq!(lists[0].len() + lists[1].len(), stride, "{what}");
                        let mut seen = std::collections::HashSet::new();
                        for &(x, y) in lists.iter().flatten() {
                            assert!(x < width && y < height, "{what}: ({x}, {y}) listed");
                            assert!(seen.insert((x, y)), "{what}: ({x}, {y}) twice");
                        }
                        assert_eq!(seen.len(), stride, "{what}");
                    }
                }
            }
        }
        // (the defect the compares are for: lists overflowed without them)
        assert!(overflowed > 0);
    }

    /// Test 4: the compares are unsigned and strict, each axis on its own.
    #[test]
    fn the_fog_tile_clamp_compares_are_unsigned() {
        let keeps = clamp_keeps();
        let x = |c: u32, bound: u32| keeps(c, 0, bound, 1);
        let y = |c: u32, bound: u32| keeps(0, c, 1, bound);
        for axis in [&x as &dyn Fn(u32, u32) -> bool, &y] {
            assert!(axis(159, 160));
            for c in [160, 0x8000_0000, u32::MAX] {
                assert!(!axis(c, 160), "{c:#x} of 160");
            }
            assert!(axis(0x7fff_ffff, 0x8000_0000));
            assert!(!axis(0x8000_0000, 0x8000_0000));
            assert!(axis(u32::MAX - 1, u32::MAX));
            assert!(!axis(u32::MAX, u32::MAX));
            for c in [0, 1, 160, 0x8000_0000, u32::MAX] {
                assert!(!axis(c, 0), "{c:#x} of 0");
            }
        }
        // the other axis out alone rejects too
        assert!(!keeps(0, 1, 1, 1) && !keeps(1, 0, 1, 1) && keeps(0, 0, 1, 1));
    }

    /// The plant on our own code with the two coordinates at the program's places (wave of 32):
    /// after the y coordinate, the load and the two compares (the wait left out, as the IR leaves
    /// out the program's own); the compares read the loaded sizes and the coordinates, and the
    /// second narrows the EXEC the first wrote. A place that is not the one the spec names leaves
    /// the program.
    #[test]
    fn the_fog_tile_clamp_plants_after_the_y_coordinate() {
        let (e, _) = fog_tiles();
        let build = |put: &[(usize, &[u32])]| ir::build(&spread(FOG_TILES.0, put), false, 16).expect("builds");
        let p = build(&[(0x740, &TILE_X), (0x748, &TILE_Y)]);
        let q = planted(e.ops, &p).expect("fits");
        let t = at(&q, 0x748);
        assert_eq!(t.len(), 4, "{t:?}");
        assert_eq!(t[0], "v_lshl_add_u32 v5, v1, 3, s7");
        assert!(t[1].starts_with("s_buffer_load_dwordx2 s[12:13], s[48:51], ") && t[1].ends_with("b90"), "{}", t[1]);
        assert!(t[2].starts_with("v_cmpx_gt_u32") && t[2].ends_with("s12, v0"), "{}", t[2]);
        assert!(t[3].starts_with("v_cmpx_gt_u32") && t[3].ends_with("s13, v5"), "{}", t[3]);
        assert_eq!(at(&q, 0x740), ["v_lshl_add_u32 v0, v1, 3, s6"]);
        let insts: Vec<&Inst> = q.blocks.iter().flat_map(|b| b.insts.iter()).filter(|i| i.machine.offset == 0x748 || i.machine.offset == 0x740).collect();
        let (xi, yi, load, first, second) = (insts[0], insts[1], insts[2], insts[3], insts[4]);
        assert!(load.write(Reg::S(12)).is_some() && load.write(Reg::S(13)).is_some());
        assert_eq!(first.read(Reg::S(12)), load.write(Reg::S(12)));
        assert_eq!(second.read(Reg::S(13)), load.write(Reg::S(13)));
        assert_eq!(first.read(Reg::V(0)), xi.write(Reg::V(0)));
        assert_eq!(second.read(Reg::V(5)), yi.write(Reg::V(5)));
        assert!(first.write(Reg::S(ir::EXEC)).is_some());
        assert_eq!(second.read(Reg::S(ir::EXEC)), first.write(Reg::S(ir::EXEC)));
        assert!(first.write(Reg::S(ir::VCC)).is_none() && second.write(Reg::S(ir::VCC)).is_none());
        // misfits: no such instruction in the stretch, two, another register, outside the stretch
        let other_src = [0xD746_0005, 0x0021_0701]; // v_lshl_add_u32 v5, v1, 3, s8
        let other_dst = [0xD746_0006, 0x001D_0701]; // v_lshl_add_u32 v6, v1, 3, s7
        for (put, why) in [
            (vec![(0x740, &TILE_X[..])], "no v_lshl_add_u32 writing V(5)"),
            (vec![(0x740, &TILE_Y[..]), (0x748, &TILE_Y[..])], "2 instructions"),
            (vec![(0x740, &TILE_X[..]), (0x748, &other_src[..])], "no v_lshl_add_u32 writing V(5)"),
            (vec![(0x740, &TILE_X[..]), (0x748, &other_dst[..])], "no v_lshl_add_u32 writing V(5)"),
            (vec![(0x740, &TILE_X[..]), (0x750, &TILE_Y[..])], "no v_lshl_add_u32 writing V(5)"),
        ] {
            let refused = planted(e.ops, &build(&put)).expect_err("a misfit");
            assert!(refused.contains(why), "{put:x?}: {refused}");
        }
    }

    /// The containers of a `created-shaders.bin` (length-prefixed after `VICPSHD1`), else none.
    fn created(data: &[u8]) -> Vec<&[u8]> {
        let mut out = Vec::new();
        let Some(mut rest) = data.strip_prefix(b"VICPSHD1") else { return out };
        while rest.len() >= 4 {
            let n = u32::from_le_bytes(rest[..4].try_into().unwrap()) as usize;
            let Some(c) = rest.get(4..4 + n) else { break };
            out.push(c);
            rest = &rest[4 + n..];
        }
        out
    }

    /// The environment variable naming the test harness's own `created-shaders.bin`, the only
    /// file test 5 reads.
    const TEST_CREATED_SHADERS: &str = "LARP_TEST_CREATED_SHADERS";

    /// Test 5: the classifier itself, from the test harness's `created-shaders.bin`
    /// (named by [`TEST_CREATED_SHADERS`]; skipped where that is unset or the file or the program
    /// is absent; the program is never in the repository): no barrier from 0x6c0 on; the
    /// operation applies at its place (with the switch, through `applied`, as a translation
    /// builds its IR); no code swap applies to it; and the program translates with the plant,
    /// and without it.
    #[test]
    fn the_fog_tile_clamp_fits_the_real_program() {
        let Some(path) = std::env::var_os(TEST_CREATED_SHADERS) else {
            eprintln!("skipped: {TEST_CREATED_SHADERS} is not set");
            return;
        };
        let Ok(data) = std::fs::read(&path) else {
            eprintln!("skipped: no {}", path.to_string_lossy());
            return;
        };
        let Some(raw) = created(&data).into_iter().find(|raw| {
            crate::dxbc::Container::parse(raw).is_ok_and(|c| by_hash::hash(&c) == FOG_TILES_HASH)
        }) else {
            eprintln!("skipped: {FOG_TILES_HASH:016x} is not in {}", path.to_string_lossy());
            return;
        };
        let c = crate::dxbc::Container::parse(raw).unwrap();
        let native = super::super::translated_program(&c).expect("the program");
        assert_eq!((native.code.len(), by_hash::code_key(&native.code)), FOG_TILES);
        assert!(!native.wave64, "a console wave of 32 lanes");
        let list = gfx10::decode(&native.code).expect("decodes");
        assert!(list.iter().all(|i| i.offset < 0x6c0 || i.name() != Some("s_barrier")), "a barrier from 0x6c0 on");
        let _hash = by_hash::enter_hash(FOG_TILES_HASH);
        let was = by_hash::TEST_FOG_TILE_CLAMP.replace(Some(false));
        assert!(entries(&native.code).is_empty());
        by_hash::TEST_FOG_TILE_CLAMP.set(Some(true));
        assert_eq!(entries(&native.code).len(), 1);
        let mut swapped = native.code.clone();
        by_hash::replace_code(&mut swapped);
        assert!(swapped == native.code, "the code swap applied with the switch on");
        let built = crate::spill::build(&native).expect("builds");
        let t = at(&built, 0x748);
        assert_eq!(t.len(), 4, "the operation at its place");
        assert!(t[1].starts_with("s_buffer_load_dwordx2 s[12:13], s[48:51], "), "{}", t[1]);
        assert!(t[2..].iter().all(|t| t.starts_with("v_cmpx_gt_u32")));
        assert!(any(&native.code));
        let with = super::super::translate_with_ops(raw);
        by_hash::TEST_FOG_TILE_CLAMP.set(Some(false));
        let without = super::super::translate_with_ops(raw);
        by_hash::TEST_FOG_TILE_CLAMP.set(was);
        assert!(with.is_ok(), "with the plant: {:?}", with.err());
        assert!(without.is_ok(), "without: {:?}", without.err());
    }
}

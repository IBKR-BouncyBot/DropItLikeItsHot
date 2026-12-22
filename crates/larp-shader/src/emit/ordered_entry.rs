//! The entry into a primitive-ordered section of a pixel program, on a host without one.
//!
//! A console pixel program can have the hardware order its accesses to some images by primitive.
//! Bit 25 of its pixel stage word (`SPI_SHADER_PGM_RSRC2_PS`'s LOAD_COLLISION_WAVEID,
//! `native::StageIo::Ps::rsrc2`) makes the hardware load one value into the first SGPR after the
//! user SGPRs: the wave's own id (bits 0-9), the id of the newest earlier wave whose pixels
//! overlap the wave's (bits 16-25), whether there is such a wave (bit 31) and a packer number
//! (bits 28-29). The program takes the value apart, writes the packer number to a hardware
//! register, and where bit 31 is set waits (sleeps, and reads the id of the wave that is leaving,
//! source operand 239) until the overlapped wave has left; then it reads and writes its images
//! and says the section is done.
//!
//! The host has neither the value nor the leaving wave's id, so such a program does not
//! translate. Its order is the host's rasterizer-ordered views' (`by_hash::ORDERED_VIEWS`): the
//! host keeps overlapping fragments' accesses to those views in primitive order, as the
//! console's wait does. So, for a program of that list whose stage word has the bit, and which
//! reads that SGPR before it writes it:
//!
//! - the SGPR is set to 1 before the program's first instruction ([`planted`], in the IR): own id
//!   1, packer 0, no overlapped wave, so the program's own decoding finds nothing to wait for;
//! - every read of the leaving wave's id reads the constant 1 instead ([`in_code`], in its
//!   words before decoding): the wait, were it entered, would end after one round.
//!
//! The write of the packer number stays: the lowering keeps nothing of a hardware register no
//! value is read from, and the sleep is dropped as every scheduling hint is (`ir`).
//!
//! `LARP_ORDERED_ENTRY` (on unless `0`) switches it, and `LARP_NATIVE_RULES` gates it as a rule
//! by hash; `by_hash::rules_for` digests it (tag "ORDERENT"). Each program says in one line what
//! was done (`NATIVE-ORDERED <hash>: ...`).

use crate::gfx10::{self, Operand};
use crate::ir::{Program, Reg};
use crate::native::{HwStage, NativeProgram, StageIo};

use super::by_hash;
use super::ops::{self, Arg};

/// The stage word's bit that loads the collision value.
const COLLISION: u32 = 1 << 25;

/// The source operand of the leaving wave's id.
const EXITING_ID: u8 = 239;

#[cfg(test)]
thread_local! {
    /// For tests on this thread: the switch, and the programs as if listed in ORDERED_VIEWS.
    static TEST_ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `LARP_ORDERED_ENTRY` (on unless `0`; read once).
fn switch_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| dilih_core::switch::on("LARP_ORDERED_ENTRY"))
}

/// Whether the program being translated on this thread is one the rule is for, by its hash.
fn listed() -> bool {
    #[cfg(test)]
    if TEST_ON.get() {
        return true;
    }
    by_hash::ordered_views_of(by_hash::current_hash())
}

/// The SGPRs a pixel stage word gives user data: bits 1-5, and bit 27 for 32 more.
fn user_sgprs(rsrc2: u32) -> u8 {
    ((rsrc2 >> 1 & 0x1F) | (rsrc2 >> 27 & 1) << 5) as u8
}

/// The SGPR the hardware loads the collision value into, for a program the rule is on for (see
/// the module); `None` for every other.
pub(crate) fn sgpr(native: &NativeProgram) -> Option<u8> {
    let StageIo::Ps { rsrc2, .. } = &native.io else {
        return None;
    };
    if native.stage != HwStage::Ps || rsrc2 & COLLISION == 0 || ops::off() || !switch_on() || !listed() {
        return None;
    }
    Some(user_sgprs(*rsrc2))
}

/// `code` (the program's code as the code swaps left it) with every read of the leaving wave's
/// id made a read of the constant 1.
pub(crate) fn in_code(native: &NativeProgram, code: &mut [u8]) {
    if sgpr(native).is_none() {
        return;
    }
    // (a program that does not decode says so where its IR is built)
    let Ok(list) = gfx10::decode(code) else { return };
    let mut reads = 0;
    for inst in &list {
        let (_, src) = ops::operands(&inst.fields(native.wave64));
        let mut made = inst.clone();
        // (one source at a time: an instruction may read it twice)
        for (i, _) in src.iter().enumerate().filter(|(_, s)| **s == Operand::Const(EXITING_ID)) {
            if let Ok(words) = ops::with_source_at(&made, native.wave64, i, Arg::K(129)) {
                made.words = words;
                reads += 1;
            }
        }
        if made.words != inst.words {
            for (k, w) in made.words.iter().enumerate() {
                code[inst.offset + 4 * k..inst.offset + 4 * k + 4].copy_from_slice(&w.to_le_bytes());
            }
        }
    }
    note(&format!("{reads} reads of the leaving wave's id read 1"));
}

/// `p`, the IR of `native`, with the collision SGPR set to 1 before its first instruction,
/// where the program reads it before it writes it.
pub(crate) fn planted(native: &NativeProgram, p: Program) -> Program {
    let Some(s) = sgpr(native) else { return p };
    if !p.inputs.iter().any(|i| i.0 == Reg::S(s)) {
        note(&format!("s{s} is not read before it is written: left as it was"));
        return p;
    }
    // s_mov_b32 s<s>, 1
    let mov = 0xBE80_0381 | u32::from(s) << 16;
    match ops::at_entry(&p, &[mov]) {
        Ok(q) => {
            note(&format!("s{s} set to 1 at the start (no overlapped wave)"));
            q
        }
        Err(why) => {
            note(&format!("left as it was: {why}"));
            p
        }
    }
}

fn note(what: &str) {
    eprintln!("NATIVE-ORDERED {:016x}: {what}", by_hash::current_hash());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pixel program of our own words with the stage word `rsrc2`.
    fn program(words: &[u32], rsrc2: u32) -> NativeProgram {
        NativeProgram {
            stage: HwStage::Ps,
            wave64: true,
            vgprs: 16,
            layout: Vec::new(),
            used: Vec::new(),
            io: StageIo::Ps { inputs: Vec::new(), input_addr: 0, db_shader_control: 0, patches: Vec::new(), rsrc2 },
            code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
            postfx: Vec::new(),
        }
    }

    fn with_rule<R>(f: impl FnOnce() -> R) -> R {
        let was = TEST_ON.replace(true);
        let r = f();
        TEST_ON.set(was);
        r
    }

    fn texts(p: &Program) -> Vec<String> {
        p.blocks.iter().flat_map(|b| b.insts.iter()).map(|i| i.machine.text(p.wave64)).collect()
    }

    /// 18 user SGPRs and the collision bit.
    const WORD: u32 = 18 << 1 | COLLISION;

    /// A section's entry of our own: the collision value's own id and overlap bit taken apart
    /// (`s_and_b32 s2, 0x3ff, s18`, `s_lshr_b32 s0, s18, 31`), a wait that reads the leaving
    /// wave's id (`s_mov_b32 s1, src_pops_exiting_wave_id`, `v_mov_b32 v0, src_pops_exiting_wave_id`),
    /// the end.
    const CODE: [u32; 6] = [0x8702_12FF, 0x0000_03FF, 0x9000_9F12, 0xBE81_03EF, 0x7E00_02EF, 0xBF81_0000];

    #[test]
    fn the_test_program_is_what_its_comment_says() {
        let p = crate::ir::build(&program(&CODE, WORD).code, true, 16).unwrap();
        assert_eq!(
            texts(&p),
            ["s_and_b32 s2, lit(0x000003ff), s18", "s_lshr_b32 s0, s18, 31", "s_mov_b32 s1, src_pops_exiting_wave_id", "v_mov_b32 v0, src_pops_exiting_wave_id", "s_endpgm"]
        );
        assert_eq!(user_sgprs(WORD), 18);
        assert_eq!(user_sgprs(2 << 1 | 1 << 27), 34);
    }

    /// With the rule: the reads of the leaving wave's id read 1, and s18 is 1 before the first
    /// instruction, which the decoding then reads.
    #[test]
    fn the_entry_finds_nothing_to_wait_for() {
        let native = program(&CODE, WORD);
        let p = with_rule(|| crate::spill::build(&native)).expect("builds");
        let t = texts(&p);
        assert_eq!(t[0], "s_mov_b32 s18, 1");
        assert_eq!(&t[3..5], ["s_mov_b32 s1, 1", "v_mov_b32 v0, 1"]);
        assert!(!p.inputs.iter().any(|i| i.0 == Reg::S(18)));
        let insts: Vec<_> = p.blocks.iter().flat_map(|b| b.insts.iter()).collect();
        assert_eq!(insts[1].read(Reg::S(18)), insts[0].write(Reg::S(18)));
    }

    /// Without the bit, without the stage, without the list or with the operations off: the
    /// program as it is.
    #[test]
    fn only_listed_programs_with_the_bit_change() {
        let plain = |native: &NativeProgram| texts(&crate::spill::build(native).unwrap());
        let native = program(&CODE, WORD);
        let before = plain(&native);
        assert_eq!(before[0], "s_and_b32 s2, lit(0x000003ff), s18");
        assert_eq!(with_rule(|| plain(&program(&CODE, 18 << 1))), before);
        let mut compute = program(&CODE, WORD);
        compute.stage = HwStage::Cs;
        assert_eq!(with_rule(|| plain(&compute)), before);
        assert_eq!(with_rule(|| ops::without(|| plain(&native))), before);
        assert!(sgpr(&native).is_none());
        assert_eq!(with_rule(|| sgpr(&native)), Some(18));
        // `LARP_NATIVE_RULES=none`: the list is empty
        let _hash = by_hash::enter_hash(0x8c5a_e9ea_0f21_58eb);
        assert!(by_hash::ordered_views_of(0x8c5a_e9ea_0f21_58eb));
        assert!(!by_hash::with_native_rules(by_hash::NativeRules::None, || by_hash::ordered_views_of(0x8c5a_e9ea_0f21_58eb)));
    }

    /// A program that writes the SGPR before it reads it is left as it was.
    #[test]
    fn a_written_sgpr_is_left() {
        // s_mov_b32 s18, 0; s_lshr_b32 s0, s18, 31; s_endpgm
        let native = program(&[0xBE92_0380, 0x9000_9F12, 0xBF81_0000], WORD);
        let p = with_rule(|| crate::spill::build(&native)).unwrap();
        assert_eq!(texts(&p)[0], "s_mov_b32 s18, 0");
        assert_eq!(texts(&p).len(), 3);
    }
}

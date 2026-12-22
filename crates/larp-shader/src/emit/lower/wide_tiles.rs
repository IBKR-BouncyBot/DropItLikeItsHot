//! Lighting tile lists for `LARP_NATIVE_5K`. Based on the packing scheme in
//! outcome's VI-Ultrawide (Vodka's larp-ultrawide, src/tiles.rs, #303).
//!
//! A 16-pixel tile uses x:8, y:8, flags:16. The final column is 319 at
//! 5120x2880 and 479 at 7680x2160. Put x bit 8 in the unused flags bit
//! 14, keeping the byte for y intact. This represents columns 0..=511
//! and rows 0..=255. The render size guard separately limits their product
//! to 65535 tiles. Lower the matched operations directly to DXIL. The original
//! program hash, instruction offsets and control flow stay intact, including
//! RC7's per-program rules and ray query substitutions.

use super::{Bin, Fields, HwStage, Inst, Lower, Operand, Program, Reg, V, Value};

const HIGH_X: u32 = 1 << 8;
const STORED_X: u32 = 1 << 30;
const SHIFT: u32 = 30 - 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Sites {
    None,
    Pack(usize),
    Read { x: usize, flags: usize },
}

#[cfg(test)]
thread_local! {
    pub(in crate::emit) static TEST_ENABLED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

fn enabled() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_ENABLED.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| dilih_core::switch::on("LARP_NATIVE_5K"))
}

impl Sites {
    pub(super) fn for_program(p: &Program, stage: HwStage) -> Self {
        if stage == HwStage::Cs && enabled() {
            Self::find(p)
        } else {
            Self::None
        }
    }

    fn find(p: &Program) -> Self {
        for (b, block) in p.blocks.iter().enumerate() {
            for (i, inst) in block.insts.iter().enumerate() {
                let x = inst.machine.offset;
                if inst.name() == "v_or3_b32" && writes_tile(&block.insts[..i], inst) {
                    return Self::Pack(x);
                }
                // A reader extracts both bytes together. The flags can follow
                // later, across branches (76 words for the distant shadow
                // temporal variants).
                // Check the SSA value, since register numbers are often reused.
                if let Some((source, 0x80000)) = field(inst)
                    && let Some(y) = block.insts.get(i + 1)
                    && y.machine.offset == x + 8
                    && field(y) == Some((source, 0x80008))
                    && let Some(f) = block.insts[i + 2..]
                        .iter()
                        .chain(p.blocks[b + 1..].iter().flat_map(|next| &next.insts))
                        .take_while(|f| f.machine.offset <= x + 80 * 4)
                        .find(|f| field(f) == Some((source, 0x100010)))
                {
                    return Self::Read {
                        x,
                        flags: f.machine.offset,
                    };
                }
            }
        }
        Self::None
    }
}

/// (Source value, offset | width << 16), for plain unsigned bit extracts.
fn field(i: &Inst) -> Option<(Value, u32)> {
    match (i.name(), &i.fields) {
        ("s_bfe_u32", Fields::Sop { src, .. }) => {
            let [Operand::Scalar { code, .. }, Operand::Literal(bits)] = src[..] else {
                return None;
            };
            Some((i.read(Reg::S(code))?, bits))
        }
        ("v_bfe_u32", Fields::Valu(v)) if v.sdwa.is_none() && v.dpp.is_none() => {
            let [
                Operand::Vector { reg, .. },
                Operand::Const(off @ 128..=159),
                Operand::Const(width @ 128..=159),
            ] = v.src[..]
            else {
                return None;
            };
            Some((
                i.read(Reg::V(reg))?,
                u32::from(off - 128) | u32::from(width - 128) << 16,
            ))
        }
        _ => None,
    }
}

/// Both classification programs OR together y << 8, x, flags << 16.
/// Require both adjacent shifts in place and the shifted values as inputs.
fn writes_tile(before: &[Inst], pack: &Inst) -> bool {
    let Fields::Valu(v) = &pack.fields else {
        return false;
    };
    let [
        Operand::Vector { reg: y, .. },
        Operand::Vector { reg: x, .. },
        Operand::Vector { reg: flags, .. },
    ] = v.src[..]
    else {
        return false;
    };
    let shifted = |reg: u8, bits: u8| {
        let r = Operand::Vector { reg, dwords: 1 };
        before.iter().rev()
            .take_while(|i| i.machine.offset + 24 >= pack.machine.offset)
            .any(|i| i.name() == "v_lshlrev_b32"
                && matches!(&i.fields, Fields::Valu(s) if s.dst == Some(r)
                    && s.src == [Operand::Const(128 + bits), r] && s.dpp.is_none() && s.sdwa.is_none())
                && i.write(Reg::V(reg)) == pack.read(Reg::V(reg)))
    };
    x != y && x != flags && y != flags && shifted(y, 8) && shifted(flags, 16)
}

impl Lower<'_> {
    pub(super) fn pack_tile(&mut self, y: V, x: V, flags: V) -> V {
        let m = &mut self.s.m;
        let c = self.cur;
        let low_mask = m.i32(0xff);
        let high_mask = m.i32(HIGH_X);
        let shift = m.i32(SHIFT);
        let low = m.bin(c, Bin::And, x, low_mask);
        let high = m.bin(c, Bin::And, x, high_mask);
        let stored = m.bin(c, Bin::Shl, high, shift);
        let xy = m.bin(c, Bin::Or, y, low);
        let payload = m.bin(c, Bin::Or, flags, stored);
        m.bin(c, Bin::Or, xy, payload)
    }

    pub(super) fn tile_part(&mut self, inst: &Inst, packed: V, part: V) -> V {
        let Sites::Read { x, flags } = self.wide_tiles else {
            return part;
        };
        let m = &mut self.s.m;
        let c = self.cur;
        if inst.machine.offset == x {
            let mask = m.i32(STORED_X);
            let shift = m.i32(SHIFT);
            let stored = m.bin(c, Bin::And, packed, mask);
            let high = m.bin(c, Bin::LShr, stored, shift);
            m.bin(c, Bin::Or, part, high)
        } else if inst.machine.offset == flags {
            let mask = m.i32(!(STORED_X >> 16));
            m.bin(c, Bin::And, part, mask)
        } else {
            part
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_wide_tile_coordinates_and_flags_round_trip() {
        let check = |x: u32, y: u32, flags: u32| {
            let packed = (x & HIGH_X) << SHIFT | flags << 16 | y << 8 | (x & 255);
            if x < 256 {
                assert_eq!(packed, flags << 16 | y << 8 | x);
            }
            assert_eq!((packed & 255) | ((packed & STORED_X) >> SHIFT), x);
            assert_eq!((packed >> 8) & 255, y);
            assert_eq!((packed >> 16) & !(STORED_X >> 16), flags);
        };
        // All representable coordinate pairs, including the edges of every
        // valid render size. They do not all fit in a single dispatch.
        for x in 0..512 {
            for y in 0..256 {
                for flags in [0, 1, 0x3fff, 0x8000, 0xbfff] {
                    check(x, y, flags);
                }
            }
        }
        // Every combination of the 15 live flag bits either side of 4K.
        for low in 0..0x4000 {
            for flags in [low, low | 0x8000] {
                check(255, 255, flags);
                check(256, 0, flags);
            }
        }
    }

    fn program(words: &[u32]) -> Program {
        let bytes = words
            .iter()
            .copied()
            .chain([0xbf81_0000])
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>();
        crate::ir::build(&bytes, false, 64).unwrap()
    }

    /// Optional local check against the cache from a Series X run. No game
    /// program is checked in. Compare the actual DXIL of both translations.
    #[test]
    fn cached_lighting_programs() {
        let Some(path) = dilih_core::env::var_os("LARP_CREATED_SHADERS") else {
            return;
        };
        let file = std::fs::read(path).unwrap();
        let mut rest = file.strip_prefix(b"VICPSHD1").unwrap();
        let mut counts = [0; 3];
        while let Some(header) = rest.get(..4) {
            let len = u32::from_le_bytes(header.try_into().unwrap()) as usize;
            let Some(raw) = rest.get(4..4 + len) else {
                break;
            };
            rest = &rest[4 + len..];
            let Some(end) = raw.windows(8).position(|w| w == b"_Wrapped") else {
                continue;
            };
            let start = raw[..end]
                .iter()
                .rposition(|b| !(b.is_ascii_alphanumeric() || *b == b'_'))
                .map_or(0, |i| i + 1);
            let name = String::from_utf8_lossy(&raw[start..end]);
            let index = if name.starts_with("CS_WriteRTClassificationResults_")
                || name.starts_with("CS_WriteRasterClassificationResults_")
            {
                0
            } else if name.starts_with("CS_ShadowRenderTiled")
                || name.contains("ShadowTrace32") && name.contains("_Tiled")
            {
                1
            } else if name.starts_with("CS_RTDistantShadowTrace") && name.contains("32_Tiled") {
                usize::from(name.contains("TemporalUpsample")) + 1
            } else {
                continue;
            };
            let translate = |on| {
                let prev = TEST_ENABLED.replace(Some(on));
                let result = super::super::with_forced_wave32(|| crate::emit::translate(raw));
                TEST_ENABLED.set(prev);
                result
                    .unwrap_or_else(|err| panic!("{name} enabled={on}: {err}"))
                    .dxil
            };
            let (before, after) = (translate(false), translate(true));
            assert!(before != after, "{name} did not change");
            counts[index] += 1;
        }
        eprintln!(
            "5K lighting translations checked [writers, scalar readers, vector readers] = {counts:?}"
        );
    }

    #[test]
    fn match_the_whole_layout() {
        let scalar = [
            0x9388_ff07,
            0x80000,
            0x9389_ff07,
            0x80008,
            0x938a_ff07,
            0x100010,
        ];
        let reader = program(&scalar);
        let expected = Sites::Read { x: 0, flags: 16 };
        assert_eq!(Sites::find(&reader), expected);
        let bfe = |d, off, width| {
            [
                0xd548_0000u32 | d,
                256u32 | ((128u32 + off) << 9) | ((128u32 + width) << 18),
            ]
        };
        let vector = [bfe(2u32, 0u32, 8u32), bfe(3, 8, 8), bfe(4, 16, 16)].concat();
        assert_eq!(Sites::find(&program(&vector)), expected);
        let split = [&vector[..4], &[0xbf82_0000], &vector[4..]].concat();
        assert_eq!(
            Sites::find(&program(&split)),
            Sites::Read { x: 0, flags: 20 }
        );
        let mut unrelated = scalar;
        unrelated[4] ^= 1;
        assert_eq!(Sites::find(&program(&unrelated)), Sites::None);
        let mut reused = scalar;
        reused[2] = 0x9387_ff07; // overwrite the register before extracting flags
        assert_eq!(Sites::find(&program(&reused)), Sites::None);
        let pack = [0x3404_0488, 0x3406_0690, 0xd772_0004, 0x040e_0302];
        assert_eq!(Sites::find(&program(&pack)), Sites::Pack(8));
        assert_eq!(Sites::find(&program(&pack[1..])), Sites::None);
        let prev = TEST_ENABLED.replace(Some(false));
        assert_eq!(Sites::for_program(&reader, HwStage::Cs), Sites::None);
        TEST_ENABLED.set(Some(true));
        assert_eq!(Sites::for_program(&reader, HwStage::Ps), Sites::None);
        assert_eq!(Sites::for_program(&reader, HwStage::Cs), expected);
        TEST_ENABLED.set(prev);
    }
}

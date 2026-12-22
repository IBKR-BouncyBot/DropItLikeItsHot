//! Linear lamp visibility in tiled lighting, after Zedjones' Vodka PR #4057.
//! The atlas writers and denoisers are already handled by by_hash/lamp_shadow.rs.
//! Keep the four-bit path intact. Only the eight-bit lighting read changes.

use super::{Fields, HwStage, Inst, Lower, Operand, Program, Reg, Value};

const INV_255: u32 = (1.0f32 / 255.0).to_bits();

impl Lower<'_> {
    pub(super) fn lamp_atlas_byte(&self, mul: &Inst) -> Option<Value> {
        if self.x.native.stage != HwStage::Ps || !crate::emit::lamp_shadow_unpack() {
            return None;
        }
        atlas_byte(self.x.p, mul, |value| {
            let block = *self.def_block.get(&value)?;
            self.x.p.blocks[block]
                .insts
                .iter()
                .find(|i| i.writes.iter().any(|w| w.1 == value))
        })
    }
}

fn plain(i: &Inst) -> Option<&[Operand]> {
    let Fields::Valu(v) = &i.fields else {
        return None;
    };
    (v.dpp.is_none() && v.sdwa.is_none() && !v.clamp && v.omod == 0 && v.abs == 0 && v.neg == 0)
        .then_some(&v.src)
}

fn four(op: &Operand) -> bool {
    matches!(op, Operand::Literal(4) | Operand::Const(132))
}

// Recognize the paired unpack of one image load. Require the exact SSA value
// and the nearby nibble read. Ordinary UNORM colours also multiply by 1/255.
fn atlas_byte<'a>(
    p: &Program,
    mul: &Inst,
    writer: impl Fn(Value) -> Option<&'a Inst>,
) -> Option<Value> {
    let reg = match plain(mul)? {
        [Operand::Literal(INV_255), Operand::Vector { reg, .. }]
        | [Operand::Vector { reg, .. }, Operand::Literal(INV_255)] => *reg,
        _ => return None,
    };
    let cvt = writer(mul.read(Reg::V(reg))?)?;
    if cvt.name() != "v_cvt_f32_u32" || cvt.machine.offset + 4 != mul.machine.offset {
        return None;
    }
    let [Operand::Vector { reg, .. }] = plain(cvt)? else {
        return None;
    };
    let raw = cvt.read(Reg::V(*reg))?;
    let load = writer(raw)?;
    if load.name() != "image_load"
        || !matches!(
            cvt.machine.offset.checked_sub(load.machine.offset),
            Some(20 | 24)
        )
    {
        return None;
    }
    let nibble = p
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .find(|i| i.machine.offset == cvt.machine.offset + 28)?;
    let [Operand::Vector { reg, .. }, offset, width] = plain(nibble)? else {
        return None;
    };
    (nibble.name() == "v_bfe_u32"
        && nibble.read(Reg::V(*reg)) == Some(raw)
        && four(offset)
        && four(width))
    .then_some(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches_reader(words: &[u32]) -> bool {
        let bytes = words
            .iter()
            .copied()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>();
        let p = crate::ir::build(&bytes, false, 64).unwrap();
        let insts = &p.blocks[0].insts;
        let mul = insts
            .iter()
            .find(|i| i.name() == "v_mul_legacy_f32")
            .unwrap();
        atlas_byte(&p, mul, |v| {
            insts.iter().find(|i| i.writes.iter().any(|w| w.1 == v))
        })
        .is_some()
    }

    #[test]
    fn only_a_paired_unpack_of_the_same_image_byte_matches() {
        const NOP: u32 = 0xbf80_0000;
        // Synthetic image load into v5, convert to v0, multiply by 1/255
        // and extract the high nibble from v5 into v2.
        let words = [
            0xf000_0108,
            0x0004_0501,
            NOP,
            NOP,
            NOP,
            0x7e00_0d05,
            0x0e00_00ff,
            INV_255,
            NOP,
            NOP,
            NOP,
            NOP,
            0xd548_0002,
            261 | (132 << 9) | (132 << 18),
            0xbf81_0000,
        ];
        assert!(matches_reader(&words));
        let mut longer = words.to_vec();
        longer.insert(2, NOP);
        assert!(matches_reader(&longer));
        for (index, replacement) in [
            (7, (1.0f32 / 127.0).to_bits()),
            (13, words[13] ^ 1),   // unrelated source
            (13, words[13] ^ 512), // different bit offset
            (8, 0x7e0a_0280),      // reuse v5 for a different value
        ] {
            let mut other = words;
            other[index] = replacement;
            assert!(!matches_reader(&other));
        }
    }
}

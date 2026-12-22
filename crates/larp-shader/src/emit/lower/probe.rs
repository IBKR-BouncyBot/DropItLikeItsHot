// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Legend[FAC] (FiXaFAiL)
// Provenance: LEGEND-FAC-ORIG-2026
// Repository: https://github.com/fixafail/Legend
// Community:  https://fluxer.fixafail.dev/
// Original Legend[FAC] source file. Reuse under GPL-3.0-or-later;
// please preserve attribution to Legend[FAC] (FiXaFAiL) in derived works.

//! Adapted from Legend's screen-probe lists for RC8, extending them to 18 bits.
//! At 8 px per probe, 3840x2160 has 129,600 cells and 5120x2880 has
//! 230,400. The original OR aliases the upper index with the ray. Carry
//! probe bits 16 and 17 in bits 29 and 30. Leave the low 16, ray bits
//! 16..=22, and the sign bit alone. The 65,535-tile ceiling allows at
//! most 262,140 cells. RC8 uses native translations for both ends.

use super::{Bin, HwStage, Inst, Lower, Reg, V, Why, pred};
use super::super::by_hash;

/// The two screen-probe ray lists share a wire format. Reflection lists do not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ProbeList {
    Pack(usize),
    Trace,
    Miss,
    Resolve(usize),
}

const PROBE_RESOLVERS: &[(u64, usize)] = include!("probe_resolvers.rs");

pub(super) fn probe_list(h: u64) -> Option<ProbeList> {
    Some(match h {
        0x66d8f8f6a74feddb => ProbeList::Pack(0x274),
        0xffdb43445541c981 => ProbeList::Pack(0x7cc),
        0xf22a76fcb967ee59 | 0x3adb6fc86da11a5b | 0x306e8053bb5c7b83 | 0x9ac4b1d124bf5473 => ProbeList::Trace,
        0xb48d48f8304e5bd3 => ProbeList::Miss,
        0xa9c43aa1a29e7b32 => ProbeList::Resolve(0xe4), // DummyResolve
        _ => {
            let i = PROBE_RESOLVERS.binary_search_by_key(&h, |&(hash, _)| hash).ok()?;
            ProbeList::Resolve(PROBE_RESOLVERS[i].1)
        }
    })
}

#[cfg(test)]
thread_local! {
    pub(in crate::emit) static TEST_ENABLED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

pub(super) fn for_program(stage: HwStage) -> Option<ProbeList> {
    if stage != HwStage::Cs {
        return None;
    }
    let h = by_hash::current_hash();
    #[cfg(test)]
    if let Some(on) = TEST_ENABLED.get() {
        return on.then(|| probe_list(h)).flatten();
    }
    if crate::gi_ultra_fix() && by_hash::native(h) {
        probe_list(h)
    } else {
        None
    }
}

impl Lower<'_> {
    pub(super) fn probe_word(&mut self, inst: &Inst, list: ProbeList) -> Result<Option<V>, Why> {
        use ProbeList::*;
        let pc = inst.machine.offset;
        let words = inst.machine.words.as_slice();
        let c = self.cur;
        // Match both the container-specific PC and the original operands.
        let (ray, expected): (bool, &[u32]) = match list {
            Pack(site) if pc == site => {
                if words != [0xd76f_0000, 0x0405_2102] {
                    return Err("unexpected screen probe pack instruction");
                }
                let r = self.src(inst, 0)?;
                let p = self.src(inst, 2)?;
                let mask = self.s.m.i32(0xffff);
                let extra = self.s.m.i32(3 << 16);
                let shift = self.s.m.i32(13);
                let half = self.s.m.i32(16);
                let low = self.s.m.bin(c, Bin::And, p, mask);
                let high = self.s.m.bin(c, Bin::And, p, extra);
                let flag = self.s.m.bin(c, Bin::Shl, high, shift);
                let ray_bits = self.s.m.bin(c, Bin::Shl, r, half);
                let base = self.s.m.bin(c, Bin::Or, low, ray_bits);
                return Ok(Some(self.s.m.bin(c, Bin::Or, base, flag)));
            }
            Trace if pc == 0x84 => (false, &[0x360c_00ff, 65535]),
            Trace if pc == 0x8c => (true, &[0x2c0a_0090]),
            Miss if pc == 0xd8 => (true, &[0x2c06_0090]),
            Miss if pc == 0xdc => (false, &[0x3608_00ff, 65535]),
            Resolve(site) if pc == site => (true, &[0x2c06_0090]),
            Resolve(site) if pc == site + 4 => (false, &[0x3600_00ff, 65535]),
            _ => return Ok(None),
        };
        if words != expected {
            return Err("unexpected screen probe unpack instruction");
        }
        let word = self.src(inst, 1)?;
        // A sentinel or any other high-bit pattern retains the old split.
        // A wide word has one of three tags and no other bits above bit 22.
        let mask_hi = self.s.m.i32(0x6000_0000);
        let tag = self.s.m.bin(c, Bin::And, word, mask_hi);
        let upper_mask = self.s.m.i32(0xff80_0000);
        let upper = self.s.m.bin(c, Bin::And, word, upper_mask);
        let known = self.s.m.cmp(c, pred::EQ, upper, tag);
        let zero = self.s.m.i32(0);
        let marked = self.s.m.cmp(c, pred::NE, tag, zero);
        let mut wide = self.s.m.bin(c, Bin::And, known, marked);
        if matches!(list, Resolve(_)) {
            // These containers also consume reflection records. Only root
            // constant s7 == 0 identifies a screen-probe list here.
            let &(_, mode) = self
                .x
                .p
                .inputs
                .iter()
                .find(|i| i.0 == Reg::S(7))
                .ok_or("missing screen probe resolve mode")?;
            let mode = self.i32_of(mode)?;
            let zero = self.s.m.i32(0);
            let probes = self.s.m.cmp(c, pred::EQ, mode, zero);
            wide = self.s.m.bin(c, Bin::And, wide, probes);
        }
        let half = self.s.m.i32(16);
        let mask = self.s.m.i32(0xffff);
        let (old, extended) = if ray {
            let old = self.s.m.bin(c, Bin::LShr, word, half);
            let rays = self.s.m.i32(127);
            (old, self.s.m.bin(c, Bin::And, old, rays))
        } else {
            let old = self.s.m.bin(c, Bin::And, word, mask);
            let right = self.s.m.i32(13);
            let extra = self.s.m.bin(c, Bin::LShr, tag, right);
            (old, self.s.m.bin(c, Bin::Or, old, extra))
        };
        Ok(Some(self.s.m.select(c, wide, extended, old)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn screen_probe_table_has_only_the_shared_readers() {
        assert_eq!(PROBE_RESOLVERS.len(), 340);
        assert!(PROBE_RESOLVERS.windows(2).all(|w| w[0].0 < w[1].0));
        for &(hash, pc) in PROBE_RESOLVERS {
            assert_eq!(probe_list(hash), Some(ProbeList::Resolve(pc)));
            assert_eq!(pc % 4, 0);
        }
        assert_eq!(probe_list(0x44a9625f01769f33), None);
    }
}

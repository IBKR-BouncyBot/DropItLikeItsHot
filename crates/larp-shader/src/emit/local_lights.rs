// SPDX-License-Identifier: GPL-3.0-or-later
// Capacity and queue accounting adapted from Legend[FAC] (FiXaFAiL),
// Copyright (C) 2026 Legend[FAC] (FiXaFAiL), GPL-3.0-or-later.
// https://github.com/fixafail/Legend, 2620618869072a85.compute.hlsl (G20).
//! Native local-light shadow tile classifier. The title combines four masks
//! per tile. The union can contain more than the sixteen FP16 weights that
//! fit in its eight registers. Keep its lighting, slot selection, sum, atlas
//! coordinates and queue instructions. Extend just the two rank tests and
//! the weights. These are synthetic GFX10 operations for the translator.
//!
//! Every work queue has 48 dwords per 8x8 cell. A light contributes up to
//! four dwords to one queue. Reserve 12 lights for each actual cell, including
//! partial rows and columns. A full tile may take 64 instead of 48 only if
//! each tile needing more than 48 has a distinct full tile asking for at
//! most 32 in the same group. The masks include lights without a shadow
//! slot, so their population is an upper bound on the number emitted.
//! No extension of a host resource, queue or pointer is needed.

use super::by_hash;

const HASH: u64 = 0x2620_6188_6907_2a85;
const SIZE: usize = 12_544;
const KEY: u64 = 0xb65c_23c4_01d0_60aa;
const FIRST_TEST: usize = 0xbb4;
const SECOND_TEST: usize = 0x255c;
const ORIGINAL: u32 = 16;
const FULL: u32 = 48;
const MAX: u32 = 64;
const CELL: u32 = FULL / 4;
const LEND: u32 = FULL - (MAX - FULL);

// The native program has 117 VGPRs. The additional registers are direct
// SSA names beyond the end of every M0-indexed access. Keep vgprs at 117.
const LIMIT: u32 = 117;
const WEIGHTS: u32 = LIMIT + 1;
const COUNT: u32 = WEIGHTS + MAX - ORIGINAL;
const WIDTH: u32 = COUNT + 1;
const HEIGHT: u32 = WIDTH + 1;
const TMP: u32 = HEIGHT + 1;
const BOTH: u32 = 90; // spare SGPR pairs for lane masks
const TEST: u32 = 92;

pub(crate) fn extend(code: &mut Vec<u8>) {
    if by_hash::current_hash() != HASH || !crate::rc8_visuals() || super::ops::off()
        || !by_hash::native(HASH) || !by_hash::local_shadow_classifier()
    {
        return;
    }
    // Title 1.0.2.1, including the code rules that run before this pass.
    // Refuse the entire change if even one of those instructions differs.
    if code.len() != SIZE || by_hash::code_key(code) != KEY {
        static WARNING: std::sync::Once = std::sync::Once::new();
        WARNING.call_once(|| eprintln!("WARN NATIVE-OPS {HASH:016x}: unrecognized local shadow classifier, keeping its original limit"));
        return;
    }
    apply(code);
}

fn v(i: u32) -> u32 {
    256 + i
}

fn k(n: u32) -> u32 {
    debug_assert!(n <= 64);
    128 + n
}

fn vector(op: u32, dst: u32, a: u32, b: u32, c: u32) -> [u32; 2] {
    [0x35 << 26 | op << 16 | dst, a | b << 9 | c << 18]
}

fn scalar(op: u32, dst: u32, a: u32, b: u32) -> u32 {
    0x8000_0000 | op << 23 | dst << 16 | b << 8 | a
}

fn mov(dst: u32, value: u32) -> u32 {
    0x7e00_0000 | dst << 17 | 1 << 9 | value
}

fn count_mask(dst: u32, mask: u32) -> u32 {
    0xbe80_0000 | dst << 16 | 0x10 << 8 | mask
}

fn select(dst: u32, no: u32, yes: u32, mask: u32) -> [u32; 2] {
    vector(0x101, dst, no, yes, mask)
}

fn capacity(out: &mut Vec<u32>) {
    // All lanes have completed the twelve mask words v5..16. s[12:19]
    // still names the list texture. Query level zero's actual width/height
    // in 8x8 cells rather than counting the dispatch's padding as capacity.
    out.push(mov(COUNT, k(0)));
    out.extend([0x3c << 26 | 0x0e << 18 | 3 << 8 | 2 << 3, 3 << 16 | WIDTH << 8 | COUNT]);
    for mask in 5..=16 {
        out.extend(vector(0x364, COUNT, v(mask), v(COUNT), 0)); // v_bcnt_u32_b32
    }
    // v2,v3 are the first cell of the tile. First count the second
    // column and row, then exclude tiles wholly outside the texture.
    for (coord, size, low, high) in [(2, WIDTH, k(CELL), k(CELL * 2)), (3, HEIGHT, v(LIMIT), v(TMP))] {
        out.extend(vector(0x125, TMP, k(1), v(coord), 0));
        out.extend(vector(0xc1, TEST, v(TMP), v(size), 0)); // +1 < size
        if coord == 3 {
            out.extend(vector(0x11a, TMP, k(1), v(LIMIT), 0)); // second row
        }
        out.extend(select(LIMIT, low, high, TEST));
    }
    for (coord, size) in [(2, WIDTH), (3, HEIGHT)] {
        out.extend(vector(0xc1, TEST, v(coord), v(size), 0));
        out.extend(select(LIMIT, k(0), v(LIMIT), TEST));
    }
    // Both popcounts use the same set of lanes. The bound also holds if
    // the host counts two independent halves of a wave.
    out.extend(vector(0xc2, BOTH, k(FULL), v(LIMIT), 0));
    for (op, threshold, dst) in [(0xc3, LEND, 86), (0xc4, FULL, 87)] {
        out.extend(vector(op, TEST, v(COUNT), k(threshold), 0));
        out.push(scalar(0x0f, TEST, BOTH, TEST)); // s_and_b64
        out.push(count_mask(dst, TEST));
    }
    out.push(0xbf00_0000 | 0x0b << 16 | 86 << 8 | 87); // s_cmp_le_u32 borrowers, lenders
    out.push(scalar(0x0a, 88, k(MAX), k(FULL))); // s_cselect_b32
    out.extend(select(LIMIT, v(LIMIT), 88, BOTH));
    for reg in WEIGHTS..COUNT {
        out.push(mov(reg, k(0)));
    }
}

fn overflow(out: &mut Vec<u32>, store: bool) {
    // The title converts v81 to half before the sum and reads the selected
    // half in v42. The store sees v52 before advancing, the load sees v38
    // after advancing. The low sixteen continue to use the original slots.
    for rank in ORIGINAL..MAX {
        let reg = WEIGHTS + rank - ORIGINAL;
        let (index, key, dst, value) = if store {
            (52, rank, reg, v(81))
        } else {
            (38, rank + 1, 42, v(reg))
        };
        out.extend(vector(0xc2, TEST, k(key), v(index), 0));
        out.extend(select(dst, v(dst), value, TEST));
    }
}

fn branch(from: usize, to: usize) -> [u8; 4] {
    let relative = (to as isize - from as isize) / 4 - 1;
    let offset = i16::try_from(relative).expect("short local classifier branch");
    (0xbf82_0000 | u32::from(offset as u16)).to_le_bytes()
}

// Move one complete, non-branch instruction to the end and come straight
// back. The original branch offsets, inputs and all other sites stay put.
fn after(code: &mut Vec<u8>, pc: usize, len: usize, body: &[u32]) {
    let tail = code.len();
    code.extend_from_within(pc..pc + len);
    code[pc..pc + 4].copy_from_slice(&branch(pc, tail));
    code.extend(body.iter().copied().flat_map(u32::to_le_bytes));
    code.extend(branch(code.len(), pc + len));
}

fn apply(code: &mut Vec<u8>) {
    let mut body = Vec::new();
    capacity(&mut body);
    after(code, 0x57c, 4, &body);
    for (pc, store) in [(0x21f4, true), (0x26d0, false)] {
        body.clear();
        overflow(&mut body, store);
        after(code, pc, 8, &body);
    }
    for pc in [FIRST_TEST, SECOND_TEST] {
        // v_cmp_gt_i32: replace only the first source, inline 16.
        let op = &mut code[pc + 4..pc + 8];
        let value = u32::from_le_bytes(op.try_into().unwrap());
        op.copy_from_slice(&(value & !0x1ff | v(LIMIT)).to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx10;

    #[test]
    fn both_counters_and_all_extra_weight_slots_match() {
        // An artificial straight-line program with the same instruction
        // widths at the three branches. Follow all six jumps in the decoder.
        let mut words = vec![0xbf80_0000u32; SIZE / 4];
        *words.last_mut().unwrap() = 0xbf81_0000;
        for pc in [0x21f4, 0x26d0] {
            words[pc / 4..pc / 4 + 2].copy_from_slice(&vector(0x125, 0, v(0), k(1), 0));
        }
        for (pc, rank) in [(FIRST_TEST, 52), (SECOND_TEST, 38)] {
            words[pc / 4..pc / 4 + 2].copy_from_slice(&vector(0x084, 0, k(16), v(rank), 0));
        }
        let mut code = words.into_iter().flat_map(u32::to_le_bytes).collect();
        apply(&mut code);
        let ops = gfx10::decode(&code).unwrap();
        let count = |op| ops.iter().filter(|i| i.name() == Some(op)).count();
        assert_eq!(count("s_branch"), 6);
        assert_eq!(count("s_endpgm"), 1);
        assert_eq!(count("image_get_resinfo"), 1);
        assert_eq!(count("v_bcnt_u32_b32"), 12);
        assert_eq!(count("s_bcnt1_i32_b64"), 2);
        let text: Vec<_> = ops.iter().filter(|i| i.name() != Some("s_nop")).map(|i| i.text(true)).collect();
        for rank in [52, 38] {
            assert!(text.contains(&format!("v_cmp_gt_i32 s[0:1], v117, v{rank}")));
        }
        assert!(text.contains(&"s_cmp_le_u32 s87, s86".to_owned()));
        assert!(text.contains(&"s_cselect_b32 s88, 64, 48".to_owned()));
        for index in 16..64 {
            let reg = 118 + index - 16;
            for (key, rank, dst, src) in [(index, 52, reg, 81), (index + 1, 38, 42, reg)] {
                let cmp = format!("v_cmp_eq_u32 s[92:93], {key}, v{rank}");
                let select = format!("v_cndmask_b32 v{dst}, v{dst}, v{src}, s[92:93]");
                assert!(text.windows(2).any(|p| p[0] == cmp && p[1] == select), "{cmp} / {select}");
            }
        }
    }

    #[test]
    fn every_wave_split_fits_even_if_all_lights_choose_the_same_queue() {
        for tiles in 0..=64 {
            for lenders in 0..=tiles {
                for borrowers in 0..=tiles - lenders {
                    let cap = if borrowers <= lenders { MAX } else { FULL };
                    let middle = tiles - lenders - borrowers;
                    let ranks = borrowers * cap + middle * FULL + lenders * LEND;
                    assert!(4 * ranks <= tiles * 4 * 48);
                }
            }
        }
    }

    #[test]
    fn native_5k_and_partial_tiles_count_only_real_cells() {
        for (width, height) in [(640u32, 360u32), (480, 270), (641, 361), (1, 1), (0, 0)] {
            let mut ranks = 0;
            // A rounded-up 8x8 dispatch also has threads wholly outside.
            for y in (0..height.div_ceil(16) * 16).step_by(2) {
                for x in (0..width.div_ceil(16) * 16).step_by(2) {
                    let columns = width.saturating_sub(x).min(2);
                    let rows = height.saturating_sub(y).min(2);
                    ranks += CELL * columns * rows;
                }
            }
            assert_eq!(4 * ranks, width * height * 48);
        }
    }
}

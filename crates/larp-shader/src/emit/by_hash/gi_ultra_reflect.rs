// SPDX-License-Identifier: GPL-3.0-or-later
// After zeldapkmn/larp-RT 60d5d4a16 via DropItLikeItsHot 3cce948 and
// Legend[FAC] (FiXaFAiL), gi_ultra_reflect.rs. Tile coverage only. RC8's
// reflections.rs already adjusts the store coordinates and the temporal
// resolves' caches. No Ray Reconstruction bypass or history changes here.
//
// The two spatial filters get one group and one half-size corner per tile
// even at full resolution. Use the group as the list index at both sizes.
// For s6 == 2, double the corner and filter all four 8x8 quadrants. For
// s6 == 1, keep the corner and run once. Both exits advance the pass.
&{
    // Keep the original table setup at 0x1c..0x28 in each program. The
    // initial padding has room to save the four inputs the loop needs.
    const SAVE: (usize, usize, &[u32]) = (0, 0x1c, &[
        0xBEE0_0304, // s96 = s4
        0xBEDE_047E, // s[94:95] = exec
        0xBEDC_030A, // s92 = group
        0xBEDB_0380, // s91 = pass 0
    ]);
    const PASSES: (usize, usize, &[u32]) = (0x64, 0xc0, &[
        0x935D_0606, // s93 = s6 * s6
        0xBE89_035C, // s9 = s92
        0xBF82_0014, // jump to 0xc0
        0x815B_815B, // 0x70: ++s91
        0xBF0A_5D5B, // s91 < s93
        0xBF84_0006, // otherwise end at 0x94
        0xBEFE_045E, // restore exec before restoring per-lane coordinates
        0x3600_0087, // v0 &= 7
        0x3602_0287, // v1 &= 7
        0xBE84_0360, // s4 = s96
        0xBE85_0380, // s5 = 0
        0xBF82_FFE5, // restart at 0x28
        0xBF81_0000, // 0x94: end
    ]);
    // Reuse the program's own s6 -= 1 between setting the quadrant and
    // shifting the corner. RC8 has already computed s90 = 2 - s6 at 0xcc.
    const SHIFT: &[(usize, usize, usize)] = &[(0xfc, 0x100, 0xf4)];
    const QUADRANT: (usize, usize, &[u32]) = (0xf0, 0xf4, &[0xBE80_035B]);
    const CORNER: (usize, usize, &[u32]) = (0xf8, 0x100, &[0x8F03_0603, 0x8F02_0602]);
    [
        GiCoverage { // 63381c3250b287fa, SpatialFilter_Std
            len: 5504,
            fnv: 0x5760_82ff_a6c8_171c,
            moves: SHIFT,
            writes: &[
                SAVE, PASSES, QUADRANT, CORNER,
                (0x29c, 0x2a0, &[0xBF82_FF74]),
                (0x14dc, 0x14e0, &[0xBF82_FAE4]),
            ],
        },
        GiCoverage { // ff6fdf23ce0b9048, SpatialFilter
            len: 14336,
            fnv: 0x0af3_8db4_05c5_9ec3,
            moves: SHIFT,
            writes: &[
                SAVE, PASSES, QUADRANT, CORNER,
                (0x2a8, 0x2ac, &[0xBF82_FF71]),
                (0x376c, 0x3770, &[0xBF82_F240]),
            ],
        },
    ]
}

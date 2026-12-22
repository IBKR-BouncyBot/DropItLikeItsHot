// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Legend[FAC] (FiXaFAiL)
// Provenance: LEGEND-FAC-ORIG-2026
// Repository: https://github.com/fixafail/Legend
// Community:  https://fluxer.fixafail.dev/
// Adapted for RC8 from Legend's gi_ultra_probes.rs. The moves below
// preserve the original instructions from the program being translated.
//
// DepthProcessingHBO records the nearest and farthest samples of each
// 16x16 block. At Ultra, four 8x8 cells share each entry. Looking up the
// map with an unscaled cell index goes out of bounds halfway across each
// axis. Read the parent block, fold its two positions into the cell and
// allow the extra depth search only for samples belonging to this cell.
// Larger cells already have a matching map.
&[
    GiCoverage { // b538852f58c99307, ScreenProbes_ActivateProbes
        len: 488960,
        fnv: 0xcd23_0f7c_c5d9_725e,
        moves: &[
            (0x300, 0x324, 0x77618), // loads, waits, depth difference and compare
            (0x324, 0x34c, 0x77698), // decode the two positions from v10
        ],
        writes: &[
            (0x2f8, 0x34c, &[ // go to the appended block at 0x77600
                0xBEB0_1F00, 0x8030_FF30, 0x0007_7304, 0x8231_8031, 0xBE80_2030,
            ]),
            // Read both depths at v[26:27] too.
            (0x5c0, 0x5c8, &[0xF000_1108, 0x0006_0A1A]),
            (0x5dc, 0x5e4, &[0xF000_1108, 0x0008_0B1A]),
            // Gate the missing-depth tests on ownership (v28 and v29).
            (0x65c, 0x664, &[0x021A_3880]),
            (0x66c, 0x674, &[0x021C_3A80]),
            (0x77600, 0x77618, &[
                0xBF06_884A, // s74 == 8
                0x852E_8081, // s46 = 1 if true, 0 otherwise
                0x2C34_002E, 0x2C36_022E, // v[26:27] = cell >> s46
                0xF000_1108, 0x0002_0A1A, // load block positions into v10
            ]),
            (0x7763c, 0x77698, &[
                0x7E38_0281, 0x7E3A_0281, // default both ownership flags to 1
                0xBF84_0014, // skip folding for larger cells
                0x363C_14FF, 0xF8F8_F8F8, // quadrant of each position
                0x363E_0081, 0x3640_0281, // low bit of each cell coordinate
                0xD76F_001F, 0x0481_111F, 0x343E_3E83, // this quadrant as packed (x,y)
                0x3640_3CFF, 0x0000_FFFF, // farthest
                0xD4C2_0030, 0x0002_3F20,
                0xD501_001D, 0x00C1_0280, // v29 = farthest belongs to this cell
                0x2C40_3C90, // nearest
                0xD4C2_0030, 0x0002_3F20,
                0xD501_001C, 0x00C1_0280, // v28 = nearest belongs to this cell
                0x3614_14FF, 0x0707_0707, // fold both positions to 0..7
            ]),
            (0x776c0, 0x776d4, &[ // resume at 0x34c
                0xBEB0_1F00, 0x8030_FF30, 0xFFF8_8C88, 0x8231_C131, 0xBE80_2030,
            ]),
        ],
    },
    GiCoverage { // 39f0e9aeb156a61c, ScreenProbes_ActivateRays
        len: 333760,
        fnv: 0x8631_d364_a1b0_2e46,
        moves: &[
            (0xc50, 0xc60, 0x517c0), // the two depth descriptors
            (0xc60, 0xc68, 0x517d8), // cell coordinates to v7 and v6
        ],
        writes: &[
            (0xc50, 0xc68, &[ // go to the appended block at 0x517c0
                0xBEC6_1F00, 0x8046_FF46, 0x0005_0B6C, 0x8247_8047, 0xBE80_2046,
            ]),
            (0x517d0, 0x517d8, &[0xBF06_881E, 0x8536_8081]), // s54 = (s30 == 8)
            (0x517e0, 0x517fc, &[
                0x2C0E_0E36, 0x2C0C_0C36, // read depths at cell >> s54
                0xBEC6_1F00, 0x8046_FF46, 0xFFFA_F47C, 0x8247_C147, 0xBE80_2046, // resume at 0xc68
            ]),
        ],
    },
]

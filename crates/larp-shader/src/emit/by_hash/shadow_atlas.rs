// The entries of `by_hash::SHADOW_ATLAS` (`LARP_SHADOW_ATLAS_LAYOUT=1`): data only, read by the code
// there; not part of the translator's identity (`crate::sources`): each program's cache key takes
// what applies to it (`crate::emit::rules_for`), and only with the switch on.
//
// The shadow-mask atlas of the ray-traced local shadows above Low (the constant-cost path): 8 x 8
// tiles of bytes that the tiled lighting (TL_PS_*) reads as a plain visibility, byte / 255, and that
// the passes of that path write as `min(class, 3) << 6 | round(63 sqrt(v))` (class: the pixel's
// history length, 0..3) and read back the same way. A fully shadowed pixel with a settled history
// (0xC0) is then lit at 192/255, so in tiles with an atlas block the shadow is lost and only the
// tiles whose table entry is 0 stay dark (the 16 x 16 blocks), and a pixel whose history restarted
// (class 0) reads at most 63/255 (dark trails behind moving casters). With the switch every writer
// and reader of the atlas takes `round(63 sqrt(v)) << 2 | min(class, 3)`, which the lighting reads
// to within 3/255 of sqrt(v). The two screen-space writers (eb9a057a81d18c42, e6ac855a4cddb16d) are
// `super::ops` operations now (`by_hash/fixes.rs`, written from a description); the other seven are
// below: they had the layout in replacement files until the rework (`<hash>.compute.atlas.hlsl`; a
// research folder may still hold them, `LARP_SHADER_REPLACE`), and their entries here are ours.
// (With `LARP_LAMP_SHADOW_FIX`, `lamp_shadow.rs`, the value is v itself, not its square root.)
&[
    // The five trace programs and the two denoisers of the path. In each, a read of the atlas byte
    // takes the value from its low six bits and the class from its high two (12 bytes of code);
    // our two words named with the entry take them from the new places instead (and an `s_nop`
    // fills the rest). A store ends by packing class and value into the byte; our words pack
    // value then class. The denoisers' values
    // are also held to 6 bits (`ops.rs`). The five trace programs read structure memory through
    // the light's own view and do not translate until their view load is a rule too (the ray-query
    // table's work): these entries change their code and wait for that.
    // 96ccb14ef981fd85, CS_TraceShadowRays_Eighth.
    // 0x8abc, a read: v_lshrrev_b32 v45, 2, v41 (the value); v_and_b32 v41, 3, v41 (the class)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0x8abc, to: 0x8ac8, every_host: true, words: &[0x2C5A_5282, 0x3652_5283] },
    // 0x9240, a read: v_lshrrev_b32 v52, 2, v51 (the value); v_and_b32 v51, 3, v51 (the class)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0x9240, to: 0x924c, every_host: true, words: &[0x2C68_6682, 0x3666_6683] },
    // 0x99bc, a read: v_lshrrev_b32 v58, 2, v57 (the value); v_and_b32 v57, 3, v57 (the class)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0x99bc, to: 0x99c8, every_host: true, words: &[0x2C74_7282, 0x3672_7283] },
    // 0xa138, a read: v_lshrrev_b32 v60, 2, v59 (the value); v_and_b32 v59, 3, v59 (the class)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0xa138, to: 0xa144, every_host: true, words: &[0x2C78_7682, 0x3676_7683] },
    // 0xa8b8, a read: v_lshrrev_b32 v61, 2, v60 (the value); v_and_b32 v60, 3, v60 (the class)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0xa8b8, to: 0xa8c4, every_host: true, words: &[0x2C7A_7882, 0x3678_7883] },
    // 0xb024, a read: v_lshrrev_b32 v60, 2, v59 (the value); v_and_b32 v59, 3, v59 (the class)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0xb024, to: 0xb030, every_host: true, words: &[0x2C78_7682, 0x3676_7683] },
    // 0xb790, a read: v_lshrrev_b32 v59, 2, v58 (the value); v_and_b32 v58, 3, v58 (the class)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0xb790, to: 0xb79c, every_host: true, words: &[0x2C76_7482, 0x3674_7483] },
    // 0xbef4, a read: v_lshrrev_b32 v54, 2, v53 (the value); v_and_b32 v53, 3, v53 (the class)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0xbef4, to: 0xbf00, every_host: true, words: &[0x2C6C_6A82, 0x366A_6A83] },
    // 0xcf40, a store: v_lshl_or_b32 v6, v6, 2, v7 (value << 2 | class)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0xcf40, to: 0xcf48, every_host: true, words: &[0xD76F_0006, 0x041D_0506] },
    // 0xd0d8, a store: v_lshl_or_b32 v6, v6, 2, v7 (value << 2 | class)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0xd0d8, to: 0xd0e0, every_host: true, words: &[0xD76F_0006, 0x041D_0506] },
    // 0xd260, a store: v_lshl_or_b32 v6, v6, 2, v7 (value << 2 | class)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0xd260, to: 0xd268, every_host: true, words: &[0xD76F_0006, 0x041D_0506] },
    // 0xd3e8, a store: v_lshl_or_b32 v6, v6, 2, v7 (value << 2 | class)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0xd3e8, to: 0xd3f0, every_host: true, words: &[0xD76F_0006, 0x041D_0506] },
    // 0e64f14fae060d04, CS_TraceShadowRays_Quarter.
    // 0x8a64, a read: v_lshrrev_b32 v45, 2, v44 (the value); v_and_b32 v44, 3, v44 (the class)
    Code { len: 46144, fnv: 0x45c8_7111_6503_c504, from: 0x8a64, to: 0x8a70, every_host: true, words: &[0x2C5A_5882, 0x3658_5883] },
    // 0x91e8, a read: v_lshrrev_b32 v49, 2, v48 (the value); v_and_b32 v48, 3, v48 (the class)
    Code { len: 46144, fnv: 0x45c8_7111_6503_c504, from: 0x91e8, to: 0x91f4, every_host: true, words: &[0x2C62_6082, 0x3660_6083] },
    // 0x994c, a read: v_lshrrev_b32 v50, 2, v49 (the value); v_and_b32 v49, 3, v49 (the class)
    Code { len: 46144, fnv: 0x45c8_7111_6503_c504, from: 0x994c, to: 0x9958, every_host: true, words: &[0x2C64_6282, 0x3662_6283] },
    // 0xa0ac, a read: v_lshrrev_b32 v45, 2, v44 (the value); v_and_b32 v44, 3, v44 (the class)
    Code { len: 46144, fnv: 0x45c8_7111_6503_c504, from: 0xa0ac, to: 0xa0b8, every_host: true, words: &[0x2C5A_5882, 0x3658_5883] },
    // 0xaf18, a store: v_lshl_or_b32 v5, v5, 2, v6 (value << 2 | class)
    Code { len: 46144, fnv: 0x45c8_7111_6503_c504, from: 0xaf18, to: 0xaf20, every_host: true, words: &[0xD76F_0005, 0x0419_0505] },
    // 0xb018, a store: v_lshl_or_b32 v5, v5, 2, v6 (value << 2 | class)
    Code { len: 46144, fnv: 0x45c8_7111_6503_c504, from: 0xb018, to: 0xb020, every_host: true, words: &[0xD76F_0005, 0x0419_0505] },
    // 0xb118, a store: v_lshl_or_b32 v5, v5, 2, v6 (value << 2 | class)
    Code { len: 46144, fnv: 0x45c8_7111_6503_c504, from: 0xb118, to: 0xb120, every_host: true, words: &[0xD76F_0005, 0x0419_0505] },
    // 0xb218, a store: v_lshl_or_b32 v5, v5, 2, v6 (value << 2 | class)
    Code { len: 46144, fnv: 0x45c8_7111_6503_c504, from: 0xb218, to: 0xb220, every_host: true, words: &[0xD76F_0005, 0x0419_0505] },
    // 002e93a6cc2aa355, CS_TraceShadowRays_Half.
    // 0x89d0, a read: v_lshrrev_b32 v36, 2, v35 (the value); v_and_b32 v35, 3, v35 (the class)
    Code { len: 41664, fnv: 0x5690_0878_bb3a_ee8d, from: 0x89d0, to: 0x89dc, every_host: true, words: &[0x2C48_4682, 0x3646_4683] },
    // 0x9178, a read: v_lshrrev_b32 v36, 2, v35 (the value); v_and_b32 v35, 3, v35 (the class)
    Code { len: 41664, fnv: 0x5690_0878_bb3a_ee8d, from: 0x9178, to: 0x9184, every_host: true, words: &[0x2C48_4682, 0x3646_4683] },
    // 0x9ffc, a store: v_lshl_or_b32 v7, v7, 2, v8 (value << 2 | class)
    Code { len: 41664, fnv: 0x5690_0878_bb3a_ee8d, from: 0x9ffc, to: 0xa004, every_host: true, words: &[0xD76F_0007, 0x0421_0507] },
    // 0xa110, a store: v_lshl_or_b32 v5, v6, 2, v5 (value << 2 | class)
    Code { len: 41664, fnv: 0x5690_0878_bb3a_ee8d, from: 0xa110, to: 0xa118, every_host: true, words: &[0xD76F_0005, 0x0415_0506] },
    // 07c93bfb77fecebb, CS_TraceShadowRays_Full.
    // 0x81dc, a read: v_lshrrev_b32 v31, 2, v18 (the value); v_and_b32 v18, 3, v18 (the class)
    Code { len: 36608, fnv: 0x9505_05c0_774f_7e5b, from: 0x81dc, to: 0x81e8, every_host: true, words: &[0x2C3E_2482, 0x3624_2483] },
    // 0x8d6c, a store: v_lshl_or_b32 v4, v6, 2, v4 (value << 2 | class)
    Code { len: 36608, fnv: 0x9505_05c0_774f_7e5b, from: 0x8d6c, to: 0x8d74, every_host: true, words: &[0xD76F_0004, 0x0411_0506] },
    // dbdbf36298727135, TraceShadowRays_FullAdaptive.
    // 0x101d4, a read: v_lshrrev_b32 v37, 2, v36 (the value); v_and_b32 v36, 3, v36 (the class)
    Code { len: 72512, fnv: 0xb9d2_35c2_9630_452e, from: 0x101d4, to: 0x101e0, every_host: true, words: &[0x2C4A_4882, 0x3648_4883] },
    // 0x1099c, a read: v_lshrrev_b32 v36, 2, v35 (the value); v_and_b32 v35, 3, v35 (the class)
    Code { len: 72512, fnv: 0xb9d2_35c2_9630_452e, from: 0x1099c, to: 0x109a8, every_host: true, words: &[0x2C48_4682, 0x3646_4683] },
    // 0x11860, a store: v_lshl_or_b32 v8, v6, 2, v8 (value << 2 | class)
    Code { len: 72512, fnv: 0xb9d2_35c2_9630_452e, from: 0x11860, to: 0x11868, every_host: true, words: &[0xD76F_0008, 0x0421_0506] },
    // 0x11980, a store: v_lshl_or_b32 v5, v6, 2, v5 (value << 2 | class)
    Code { len: 72512, fnv: 0xb9d2_35c2_9630_452e, from: 0x11980, to: 0x11988, every_host: true, words: &[0xD76F_0005, 0x0415_0506] },
    // b1eb5db361c10621, CS_DenoiseShadowMaskPoissonDisc.
    // 0x264, a read: v_lshrrev_b32 v12, 2, v5 (the value); v_and_b32 v5, 3, v5 (the class)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0x264, to: 0x270, every_host: true, words: &[0x2C18_0A82, 0x360A_0A83] },
    // 0x664, a store: v_lshl_or_b32 v0, v6, 2, v7 (value << 2 | class)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0x664, to: 0x66c, every_host: true, words: &[0xD76F_0000, 0x041D_0506] },
    // 0x914, a read: v_lshrrev_b32 v28, 2, v27 (the value); v_and_b32 v27, 3, v27 (the class)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0x914, to: 0x920, every_host: true, words: &[0x2C38_3682, 0x3636_3683] },
    // 0xc78, a read: v_lshrrev_b32 v28, 2, v27 (the value); v_and_b32 v27, 3, v27 (the class)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0xc78, to: 0xc84, every_host: true, words: &[0x2C38_3682, 0x3636_3683] },
    // 0xfdc, a read: v_lshrrev_b32 v28, 2, v27 (the value); v_and_b32 v27, 3, v27 (the class)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0xfdc, to: 0xfe8, every_host: true, words: &[0x2C38_3682, 0x3636_3683] },
    // 0x1340, a read: v_lshrrev_b32 v28, 2, v27 (the value); v_and_b32 v27, 3, v27 (the class)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0x1340, to: 0x134c, every_host: true, words: &[0x2C38_3682, 0x3636_3683] },
    // 0x16a8, a read: v_lshrrev_b32 v28, 2, v27 (the value); v_and_b32 v27, 3, v27 (the class)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0x16a8, to: 0x16b4, every_host: true, words: &[0x2C38_3682, 0x3636_3683] },
    // 0x1a14, a read: v_lshrrev_b32 v28, 2, v27 (the value); v_and_b32 v27, 3, v27 (the class)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0x1a14, to: 0x1a20, every_host: true, words: &[0x2C38_3682, 0x3636_3683] },
    // 0x1d7c, a read: v_lshrrev_b32 v28, 2, v27 (the value); v_and_b32 v27, 3, v27 (the class)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0x1d7c, to: 0x1d88, every_host: true, words: &[0x2C38_3682, 0x3636_3683] },
    // 0x20e0, a read: v_lshrrev_b32 v24, 2, v23 (the value); v_and_b32 v23, 3, v23 (the class)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0x20e0, to: 0x20ec, every_host: true, words: &[0x2C30_2E82, 0x362E_2E83] },
    // 0x244c, a store: v_lshl_or_b32 v0, v0, 2, v5 (value << 2 | class)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0x244c, to: 0x2454, every_host: true, words: &[0xD76F_0000, 0x0415_0500] },
    // c07823591d4c66c0, CS_DenoiseShadowMaskPoissonDiscPacked.
    // 0x248, a read: v_lshrrev_b32 v12, 2, v7 (the value); v_and_b32 v7, 3, v7 (the class)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0x248, to: 0x254, every_host: true, words: &[0x2C18_0E82, 0x360E_0E83] },
    // 0x648, a store: v_lshl_or_b32 v0, v5, 2, v6 (value << 2 | class)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0x648, to: 0x650, every_host: true, words: &[0xD76F_0000, 0x0419_0505] },
    // 0x8f4, a read: v_lshrrev_b32 v28, 2, v27 (the value); v_and_b32 v27, 3, v27 (the class)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0x8f4, to: 0x900, every_host: true, words: &[0x2C38_3682, 0x3636_3683] },
    // 0xc58, a read: v_lshrrev_b32 v28, 2, v27 (the value); v_and_b32 v27, 3, v27 (the class)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0xc58, to: 0xc64, every_host: true, words: &[0x2C38_3682, 0x3636_3683] },
    // 0xfbc, a read: v_lshrrev_b32 v28, 2, v27 (the value); v_and_b32 v27, 3, v27 (the class)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0xfbc, to: 0xfc8, every_host: true, words: &[0x2C38_3682, 0x3636_3683] },
    // 0x1320, a read: v_lshrrev_b32 v28, 2, v27 (the value); v_and_b32 v27, 3, v27 (the class)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0x1320, to: 0x132c, every_host: true, words: &[0x2C38_3682, 0x3636_3683] },
    // 0x1688, a read: v_lshrrev_b32 v28, 2, v27 (the value); v_and_b32 v27, 3, v27 (the class)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0x1688, to: 0x1694, every_host: true, words: &[0x2C38_3682, 0x3636_3683] },
    // 0x19f4, a read: v_lshrrev_b32 v28, 2, v27 (the value); v_and_b32 v27, 3, v27 (the class)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0x19f4, to: 0x1a00, every_host: true, words: &[0x2C38_3682, 0x3636_3683] },
    // 0x1d5c, a read: v_lshrrev_b32 v28, 2, v27 (the value); v_and_b32 v27, 3, v27 (the class)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0x1d5c, to: 0x1d68, every_host: true, words: &[0x2C38_3682, 0x3636_3683] },
    // 0x20b8, a read: v_lshrrev_b32 v24, 2, v23 (the value); v_and_b32 v23, 3, v23 (the class)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0x20b8, to: 0x20c4, every_host: true, words: &[0x2C30_2E82, 0x362E_2E83] },
    // 0x2414, a store: v_lshl_or_b32 v0, v0, 2, v5 (value << 2 | class)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0x2414, to: 0x241c, every_host: true, words: &[0xD76F_0000, 0x0415_0500] },
]

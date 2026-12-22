// The entries of `by_hash::LAMP_SHADOW` (`LARP_LAMP_SHADOW_FIX`, on unless `=0`, with
// `LARP_SHADOW_ATLAS_LAYOUT` on): data only, read by the code there; not part of the translator's
// identity (`crate::sources`): each program's cache key takes what applies to it
// (`crate::emit::rules_for`), and only with the switches on.
//
// The ray-traced local (lamp) shadows' atlas byte holds the visibility itself: `round(63 v) << 2 |
// class`. The title stores `round(63 sqrt(v))` and squares what it reads back, which is right for
// its own passes; but the tiled lighting shows the byte as the visibility (`shadow_atlas.rs`), so
// with the square root kept a pixel 5 % lit is shown 22 % lit and the ray noise of a soft edge is
// stretched with it. From zeldapkmn/larp-RT (branch v1.3.0-patched, 60d5d4a16, GPL-3.0-or-later),
// which made the change in the seven replacement files of the path; here it is each program's own
// code: every square root taken of a value about to be scaled to 63 and stored becomes a copy
// of that value (our `v_mov_b32`), and every squaring of a value just read back (after its
// scale by 1/63) becomes a copy too. The denoisers' mean of nine and the packed denoiser's columns are
// operations (`ops.rs`).
//
// The two screen-space writers of the same atlas (eb9a057a81d18c42 and e6ac855a4cddb16d, which
// translate and never had a replacement) are here too. Until the rework they kept the square
// root while every reader took the byte for v (the note the replacement files carried): a shadow
// written by them was shown, and denoised, as sqrt(v). Every writer and every reader of the atlas
// now has one meaning for the byte under this switch, v, and with the switch off one other,
// sqrt(v). e6ac's second store (0x6f50) is the other pixel of its checkerboard pair.
//
// Not carried over: the replacement files' "one ballot a reservation" (a second ballot of one
// predicate that dxc copied into both arms of a branch): that was the compiled HLSL's, and the
// translation has the title's one count of the wave's lanes.
&[
    // 96ccb14ef981fd85, CS_TraceShadowRays_Eighth.
    // 0x8ad8, the read at 0x8abc: v_mov_b32 v41, v46 (a copy where the value read was squared)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0x8ad8, to: 0x8adc, every_host: true, words: &[0x7E52_032E] },
    // 0x925c, the read at 0x9240: v_mov_b32 v51, v54 (a copy where the value read was squared)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0x925c, to: 0x9260, every_host: true, words: &[0x7E66_0336] },
    // 0x99d8, the read at 0x99bc: v_mov_b32 v57, v59 (a copy where the value read was squared)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0x99d8, to: 0x99dc, every_host: true, words: &[0x7E72_033B] },
    // 0xa154, the read at 0xa138: v_mov_b32 v59, v61 (a copy where the value read was squared)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0xa154, to: 0xa158, every_host: true, words: &[0x7E76_033D] },
    // 0xa8d4, the read at 0xa8b8: v_mov_b32 v60, v62 (a copy where the value read was squared)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0xa8d4, to: 0xa8d8, every_host: true, words: &[0x7E78_033E] },
    // 0xb040, the read at 0xb024: v_mov_b32 v59, v61 (a copy where the value read was squared)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0xb040, to: 0xb044, every_host: true, words: &[0x7E76_033D] },
    // 0xb7ac, the read at 0xb790: v_mov_b32 v58, v60 (a copy where the value read was squared)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0xb7ac, to: 0xb7b0, every_host: true, words: &[0x7E74_033C] },
    // 0xbf10, the read at 0xbef4: v_mov_b32 v63, v55 (a copy where the value read was squared)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0xbf10, to: 0xbf14, every_host: true, words: &[0x7E7E_0337] },
    // 0xcf20, a store's value: v_mov_b32 v6, v6 (a copy where the value's square root was taken)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0xcf20, to: 0xcf24, every_host: true, words: &[0x7E0C_0306] },
    // 0xd0b8, a store's value: v_mov_b32 v6, v6 (a copy where the value's square root was taken)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0xd0b8, to: 0xd0bc, every_host: true, words: &[0x7E0C_0306] },
    // 0xd244, a store's value: v_mov_b32 v6, v6 (a copy where the value's square root was taken)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0xd244, to: 0xd248, every_host: true, words: &[0x7E0C_0306] },
    // 0xd3cc, a store's value: v_mov_b32 v6, v6 (a copy where the value's square root was taken)
    Code { len: 54848, fnv: 0x7d4f_6a98_8048_f8a5, from: 0xd3cc, to: 0xd3d0, every_host: true, words: &[0x7E0C_0306] },
    // 0e64f14fae060d04, CS_TraceShadowRays_Quarter.
    // 0x8a80, the read at 0x8a64: v_mov_b32 v35, v46 (a copy where the value read was squared)
    Code { len: 46144, fnv: 0x45c8_7111_6503_c504, from: 0x8a80, to: 0x8a84, every_host: true, words: &[0x7E46_032E] },
    // 0x9204, the read at 0x91e8: v_mov_b32 v35, v50 (a copy where the value read was squared)
    Code { len: 46144, fnv: 0x45c8_7111_6503_c504, from: 0x9204, to: 0x9208, every_host: true, words: &[0x7E46_0332] },
    // 0x9968, the read at 0x994c: v_mov_b32 v63, v51 (a copy where the value read was squared)
    Code { len: 46144, fnv: 0x45c8_7111_6503_c504, from: 0x9968, to: 0x996c, every_host: true, words: &[0x7E7E_0333] },
    // 0xa0c8, the read at 0xa0ac: v_mov_b32 v49, v46 (a copy where the value read was squared)
    Code { len: 46144, fnv: 0x45c8_7111_6503_c504, from: 0xa0c8, to: 0xa0cc, every_host: true, words: &[0x7E62_032E] },
    // 0xaee0, a store's value: v_mov_b32 v5, v5 (a copy where the value's square root was taken)
    Code { len: 46144, fnv: 0x45c8_7111_6503_c504, from: 0xaee0, to: 0xaee4, every_host: true, words: &[0x7E0A_0305] },
    // 0xaffc, a store's value: v_mov_b32 v5, v5 (a copy where the value's square root was taken)
    Code { len: 46144, fnv: 0x45c8_7111_6503_c504, from: 0xaffc, to: 0xb000, every_host: true, words: &[0x7E0A_0305] },
    // 0xb0fc, a store's value: v_mov_b32 v5, v5 (a copy where the value's square root was taken)
    Code { len: 46144, fnv: 0x45c8_7111_6503_c504, from: 0xb0fc, to: 0xb100, every_host: true, words: &[0x7E0A_0305] },
    // 0xb1fc, a store's value: v_mov_b32 v5, v5 (a copy where the value's square root was taken)
    Code { len: 46144, fnv: 0x45c8_7111_6503_c504, from: 0xb1fc, to: 0xb200, every_host: true, words: &[0x7E0A_0305] },
    // 002e93a6cc2aa355, CS_TraceShadowRays_Half.
    // 0x89ec, the read at 0x89d0: v_mov_b32 v45, v37 (a copy where the value read was squared)
    Code { len: 41664, fnv: 0x5690_0878_bb3a_ee8d, from: 0x89ec, to: 0x89f0, every_host: true, words: &[0x7E5A_0325] },
    // 0x9194, the read at 0x9178: v_mov_b32 v35, v37 (a copy where the value read was squared)
    Code { len: 41664, fnv: 0x5690_0878_bb3a_ee8d, from: 0x9194, to: 0x9198, every_host: true, words: &[0x7E46_0325] },
    // 0x9fc4, a store's value: v_mov_b32 v7, v7 (a copy where the value's square root was taken)
    Code { len: 41664, fnv: 0x5690_0878_bb3a_ee8d, from: 0x9fc4, to: 0x9fc8, every_host: true, words: &[0x7E0E_0307] },
    // 0xa0f4, a store's value: v_mov_b32 v6, v6 (a copy where the value's square root was taken)
    Code { len: 41664, fnv: 0x5690_0878_bb3a_ee8d, from: 0xa0f4, to: 0xa0f8, every_host: true, words: &[0x7E0C_0306] },
    // 07c93bfb77fecebb, CS_TraceShadowRays_Full.
    // 0x81f8, the read at 0x81dc: v_mov_b32 v40, v32 (a copy where the value read was squared)
    Code { len: 36608, fnv: 0x9505_05c0_774f_7e5b, from: 0x81f8, to: 0x81fc, every_host: true, words: &[0x7E50_0320] },
    // 0x8d34, a store's value: v_mov_b32 v6, v6 (a copy where the value's square root was taken)
    Code { len: 36608, fnv: 0x9505_05c0_774f_7e5b, from: 0x8d34, to: 0x8d38, every_host: true, words: &[0x7E0C_0306] },
    // dbdbf36298727135, TraceShadowRays_FullAdaptive.
    // 0x101f0, the read at 0x101d4: v_mov_b32 v36, v36 (a copy where the value read was squared)
    Code { len: 72512, fnv: 0xb9d2_35c2_9630_452e, from: 0x101f0, to: 0x101f4, every_host: true, words: &[0x7E48_0324] },
    // 0x109b8, the read at 0x1099c: v_mov_b32 v46, v35 (a copy where the value read was squared)
    Code { len: 72512, fnv: 0xb9d2_35c2_9630_452e, from: 0x109b8, to: 0x109bc, every_host: true, words: &[0x7E5C_0323] },
    // 0x11828, a store's value: v_mov_b32 v6, v6 (a copy where the value's square root was taken)
    Code { len: 72512, fnv: 0xb9d2_35c2_9630_452e, from: 0x11828, to: 0x1182c, every_host: true, words: &[0x7E0C_0306] },
    // 0x11964, a store's value: v_mov_b32 v6, v6 (a copy where the value's square root was taken)
    Code { len: 72512, fnv: 0xb9d2_35c2_9630_452e, from: 0x11964, to: 0x11968, every_host: true, words: &[0x7E0C_0306] },
    // b1eb5db361c10621, CS_DenoiseShadowMaskPoissonDisc.
    // 0x280, the read at 0x264: v_mov_b32 v5, v12 (a copy where the value read was squared)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0x280, to: 0x284, every_host: true, words: &[0x7E0A_030C] },
    // 0x634, a store's value: v_mov_b32 v6, v5 (a copy where the value's square root was taken)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0x634, to: 0x638, every_host: true, words: &[0x7E0C_0305] },
    // 0x930, the read at 0x914: v_mov_b32 v32, v28 (a copy where the value read was squared)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0x930, to: 0x934, every_host: true, words: &[0x7E40_031C] },
    // 0xc94, the read at 0xc78: v_mov_b32 v32, v28 (a copy where the value read was squared)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0xc94, to: 0xc98, every_host: true, words: &[0x7E40_031C] },
    // 0xff8, the read at 0xfdc: v_mov_b32 v32, v28 (a copy where the value read was squared)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0xff8, to: 0xffc, every_host: true, words: &[0x7E40_031C] },
    // 0x135c, the read at 0x1340: v_mov_b32 v32, v28 (a copy where the value read was squared)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0x135c, to: 0x1360, every_host: true, words: &[0x7E40_031C] },
    // 0x16c4, the read at 0x16a8: v_mov_b32 v32, v28 (a copy where the value read was squared)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0x16c4, to: 0x16c8, every_host: true, words: &[0x7E40_031C] },
    // 0x1a30, the read at 0x1a14: v_mov_b32 v32, v28 (a copy where the value read was squared)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0x1a30, to: 0x1a34, every_host: true, words: &[0x7E40_031C] },
    // 0x1d98, the read at 0x1d7c: v_mov_b32 v32, v28 (a copy where the value read was squared)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0x1d98, to: 0x1d9c, every_host: true, words: &[0x7E40_031C] },
    // 0x20fc, the read at 0x20e0: v_mov_b32 v26, v24 (a copy where the value read was squared)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0x20fc, to: 0x2100, every_host: true, words: &[0x7E34_0318] },
    // 0x2420, a store's value: v_mov_b32 v0, v5 (a copy where the value's square root was taken)
    Code { len: 9536, fnv: 0xb4e6_f7a4_f66f_a67a, from: 0x2420, to: 0x2424, every_host: true, words: &[0x7E00_0305] },
    // c07823591d4c66c0, CS_DenoiseShadowMaskPoissonDiscPacked.
    // 0x264, the read at 0x248: v_mov_b32 v7, v12 (a copy where the value read was squared)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0x264, to: 0x268, every_host: true, words: &[0x7E0E_030C] },
    // 0x614, a store's value: v_mov_b32 v5, v7 (a copy where the value's square root was taken)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0x614, to: 0x618, every_host: true, words: &[0x7E0A_0307] },
    // 0x910, the read at 0x8f4: v_mov_b32 v32, v28 (a copy where the value read was squared)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0x910, to: 0x914, every_host: true, words: &[0x7E40_031C] },
    // 0xc74, the read at 0xc58: v_mov_b32 v32, v28 (a copy where the value read was squared)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0xc74, to: 0xc78, every_host: true, words: &[0x7E40_031C] },
    // 0xfd8, the read at 0xfbc: v_mov_b32 v32, v28 (a copy where the value read was squared)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0xfd8, to: 0xfdc, every_host: true, words: &[0x7E40_031C] },
    // 0x133c, the read at 0x1320: v_mov_b32 v32, v28 (a copy where the value read was squared)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0x133c, to: 0x1340, every_host: true, words: &[0x7E40_031C] },
    // 0x16a4, the read at 0x1688: v_mov_b32 v32, v28 (a copy where the value read was squared)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0x16a4, to: 0x16a8, every_host: true, words: &[0x7E40_031C] },
    // 0x1a10, the read at 0x19f4: v_mov_b32 v32, v28 (a copy where the value read was squared)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0x1a10, to: 0x1a14, every_host: true, words: &[0x7E40_031C] },
    // 0x1d78, the read at 0x1d5c: v_mov_b32 v32, v28 (a copy where the value read was squared)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0x1d78, to: 0x1d7c, every_host: true, words: &[0x7E40_031C] },
    // 0x20d4, the read at 0x20b8: v_mov_b32 v26, v24 (a copy where the value read was squared)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0x20d4, to: 0x20d8, every_host: true, words: &[0x7E34_0318] },
    // 0x23e8, a store's value: v_mov_b32 v0, v5 (a copy where the value's square root was taken)
    Code { len: 9536, fnv: 0xc068_29c0_7137_5be2, from: 0x23e8, to: 0x23ec, every_host: true, words: &[0x7E00_0305] },
    // eb9a057a81d18c42, CS_TraceShadowRays_ScreenSpaceOnlyFullRes.
    // 0x60d0, a store's value: v_mov_b32 v5, v5 (a copy where the value's square root was taken)
    Code { len: 29632, fnv: 0x40c3_10aa_bce1_82f4, from: 0x60d0, to: 0x60d4, every_host: true, words: &[0x7E0A_0305] },
    // e6ac855a4cddb16d, CS_TraceShadowRays_ScreenSpaceOnlyCheckerboard.
    // 0x6ccc, a store's value: v_mov_b32 v9, v9 (a copy where the value's square root was taken)
    Code { len: 32896, fnv: 0x342a_9848_c7dc_1377, from: 0x6ccc, to: 0x6cd0, every_host: true, words: &[0x7E12_0309] },
    // 0x6f50, a store's value: v_mov_b32 v6, v7 (a copy where the value's square root was taken)
    Code { len: 32896, fnv: 0x342a_9848_c7dc_1377, from: 0x6f50, to: 0x6f54, every_host: true, words: &[0x7E0C_0307] },
]

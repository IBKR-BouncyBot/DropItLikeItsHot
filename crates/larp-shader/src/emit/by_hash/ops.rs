// The entries of `emit::ops::TABLE`: data only, read by the code there; not part of the translator's
// identity (`crate::sources`): each program's cache key takes what applies to it
// (`crate::emit::rules_for`). Offsets are places in the program's console code; the comments say in
// our words what the code there does. `docs/dev/NATIVE-RULES.md` has the kinds.
//
// 559d9f0184e15fe3, CS_TraceShadowRays_Checkerboard (one shadow ray for each pixel of a checkerboard
// pair of an 8 x 8 tile; the other pixel of the pair is filled from its four neighbours). The fill
// reads the neighbours' depths as halves from group memory, makes of each `1 - d * (1 / |n|)` (d the
// pixel's own depth term) and takes a neighbour as a match unless `0.025 < |that|`: four
// `v_cmp_lt_f32` at 0x2a70, 0x2a88, 0x2aa4 and 0x2ac0, each followed by the `v_cndmask_b32` that makes
// the weight 0 or 1. A neighbour whose depth is NaN makes the compare unordered, so false, so a match
// with weight 1, and the NaN goes on into the fill (speckles in ray-traced local shadows). With the
// guard an unordered compare rejects; an infinite depth rejected already (its reciprocal is 0, the
// difference 1). The fix is larpcity/larp PR #521's (ZerefDragnee1l; the same change is
// SaymonMaster14/larp e4ad62310, GPL-3.0-or-later), which tested the neighbour's depth for
// finiteness in the program's replacement; here it is the compare's own sense.
//
// b1eb5db361c10621, CS_DenoiseShadowMaskPoissonDisc, and c07823591d4c66c0,
// CS_DenoiseShadowMaskPoissonDiscPacked (the denoisers of the ray-traced local shadows' atlas: one
// 8 x 8 tile a group, or two tiles of 4 x 8 lanes). Each stores its byte twice: the lanes that store
// at once (`v_cvt_u32_f32` at 0x660 of v6 / at 0x644 of v5 is the value) and, at the end, every lane
// (`v_cvt_u32_f32 v0, v0` at 0x2444 / 0x240c).
// - With the atlas layout (`shadow_atlas.rs`) the value is the byte's high 6 bits: it is held to 63
//   after each conversion, so that a value above 1 cannot spill past the byte (ours; in the title's
//   layout it spilt into the class). A lane that stored at once hands its neighbours the address it
//   stored at where they expect a value, which is how such values come about.
// - With the lamp shadow fix (`lamp_shadow.rs`; zeldapkmn/larp-RT 60d5d4a16, GPL-3.0-or-later): the
//   lanes that read eight neighbours two lanes away (class 0 in a busy tile) add the eight to their own
//   value, the last add `v_add_f32 v5, v11, v0` at 0x2418 / 0x23e0, and the title stores that sum,
//   which reaches 9: they store its ninth, the mean. In the packed program a group is two unrelated
//   tiles side by side, lane columns 0..3 and 4..7 (v0 is the lane's column), and the columns two away
//   are held to 0..7 by `v_med3_i32` at 0x2228 (column - 2) and 0x2268 (column + 2): they are held to
//   the lane's own tile, `v0 & 4 ..= v0 | 3`.
&[
    Entry {
        len: 11648,
        fnv: 0x8cf4_fea5_e616_778d,
        when: When::Always,
        ops: &[
            Op::Guard { at: 0x2a70, form: Guard::NanFails },
            Op::Guard { at: 0x2a88, form: Guard::NanFails },
            Op::Guard { at: 0x2aa4, form: Guard::NanFails },
            Op::Guard { at: 0x2ac0, form: Guard::NanFails },
        ],
    },
    Entry {
        len: 9536,
        fnv: 0xb4e6_f7a4_f66f_a67a,
        when: When::AtlasLayout,
        ops: &[
            Op::Guard { at: 0x660, form: Guard::MostU { reg: 6, most: 63 } },
            Op::Guard { at: 0x2444, form: Guard::MostU { reg: 0, most: 63 } },
        ],
    },
    Entry {
        len: 9536,
        fnv: 0xb4e6_f7a4_f66f_a67a,
        when: When::LampShadowFix,
        // (0x3de3_8e39: 1/9)
        ops: &[Op::Times { at: 0x2418, reg: 5, by: 0x3de3_8e39 }],
    },
    Entry {
        len: 9536,
        fnv: 0xc068_29c0_7137_5be2,
        when: When::AtlasLayout,
        ops: &[
            Op::Guard { at: 0x644, form: Guard::MostU { reg: 5, most: 63 } },
            Op::Guard { at: 0x240c, form: Guard::MostU { reg: 0, most: 63 } },
        ],
    },
    Entry {
        len: 9536,
        fnv: 0xc068_29c0_7137_5be2,
        when: When::LampShadowFix,
        ops: &[
            Op::Times { at: 0x23e0, reg: 5, by: 0x3de3_8e39 },
            Op::Within { at: 0x2228, of: 0, low: 4, high: 3 },
            Op::Within { at: 0x2268, of: 0, low: 4, high: 3 },
        ],
    },
]

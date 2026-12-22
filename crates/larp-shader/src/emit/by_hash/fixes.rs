// More entries of `emit::ops::TABLE` (after `ops.rs`'s): data only, read by the code there; not
// part of the translator's identity (`crate::sources`): each program's cache key takes what
// applies to it (`crate::emit::rules_for`). Each operation names its place by an offset and the
// instruction it expects there; the instructions it plants are ours, written below as words with
// their meaning beside them. No word of a program is here.
&[
    // A voxelization pixel pass (code of 17,024 bytes). It keeps scalars in lanes 0 to 4 of v56,
    // through single-lane writes and reads: no other instruction names v56. Lanes 3 and 4 hold a
    // 64-bit lane mask early on; later, a block entered and left only by falling through parks a
    // scalar in lane 3 (the write at 0x2df8) and takes it back at 0x3184. Where the two paths after that
    // block meet, lane 3 is a lane mask on one edge and a plain scalar on the other, and the
    // translation refuses the program (an opaque lane mask). Lane 3 is not read again after 0x3184.
    // Here the scalar is parked in lane 5, which no instruction uses: the lane number of that write and
    // of that read (their second source, an inline constant) becomes 5. The write comes before the
    // read on every path and nothing between them writes lane 5.
    Entry {
        len: 17024,
        fnv: 0xa936_ffd2_ae90_59be,
        when: When::Always,
        ops: &[
            Op::Set {
                at: 0x2df8,
                is: Is { name: "v_writelane_b32", dst: Arg::V(56), src: &[Arg::S(59), Arg::K(128 + 3)] },
                from: Arg::K(128 + 3),
                to: Arg::K(128 + 5),
            },
            Op::Set {
                at: 0x3184,
                is: Is { name: "v_readlane_b32", dst: Arg::Any, src: &[Arg::V(56), Arg::K(128 + 3)] },
                from: Arg::K(128 + 3),
                to: Arg::K(128 + 5),
            },
        ],
    },
    // A water volumetrics compute program with tiles of local lights (code of 22,592 bytes). A loop
    // over the set bits of a light mask carries the bits still to visit in a vector register: it
    // is set from one scalar where the loop is entered (0x3030) and from another on its back edge
    // (0x3038), and read back into the loop's scalar from the first lane at 0x3040; the entry path
    // jumps over the back edge's set. On the console EXEC is never empty there, so the loop's
    // scalar is simply the first value, then the second. A 32-lane host wave with no lane in that
    // region reads a lane that was never written: the scalar does not change, the loop runs to
    // the translation's limit, and the wave leaves before its final stores. Here our two
    // `s_mov_b32` write the loop's scalar directly and the first-lane read is left out. The vector
    // register is written again under the same EXEC before anything else reads it.
    Entry {
        len: 22592,
        fnv: 0x8ea4_3934_218a_8a8f,
        when: When::Wave32,
        ops: &[
            Op::Replace {
                at: 0x3030,
                is: Is { name: "v_mov_b32", dst: Arg::V(105), src: &[Arg::S(0)] },
                // s_mov_b32 s88, s0
                words: &[0xBED8_0300],
            },
            Op::Replace {
                at: 0x3038,
                is: Is { name: "v_mov_b32", dst: Arg::V(105), src: &[Arg::S(6)] },
                // s_mov_b32 s88, s6
                words: &[0xBED8_0306],
            },
            Op::Replace {
                at: 0x3040,
                is: Is { name: "v_readfirstlane_b32", dst: Arg::S(88), src: &[Arg::V(105)] },
                words: &[],
            },
        ],
    },
    // The water surface's vertex program (code of 704 bytes): six vertices, two triangles, a
    // 128 x 128 screen block. The vertex's place in its block (0 to 5) is in v3 at 0x1c8, and the
    // corner comes from the two low bits of the vertex number after 2 is added to it where the
    // place is above 2: a compare, then a select at 0x1d8 between the vertex number (v0) and
    // that number plus 2. The translation of that compare reads as false on the host (the
    // compare's mask held earlier tests before it), so places 3 to 5 took the first triangle's
    // corners: holes in the water's stencil and colour. Here the select is left out and our words
    // add ((place + 1) >> 1) & 2 to v0, which is 2 for places 3 to 5 and 0 below: no compare
    // mask. v3 is written again right after (0x1dc); the compare's mask and the number plus 2
    // are not read after the select.
    Entry {
        len: 704,
        fnv: 0x38bf_6bf8_a176_2414,
        when: When::Always,
        ops: &[Op::Replace {
            at: 0x1d8,
            is: Is { name: "v_cndmask_b32", dst: Arg::V(0), src: &[Arg::V(0), Arg::V(7)] },
            words: &[
                0x4A06_0681, // v_add_nc_u32 v3, 1, v3
                0x2C06_0681, // v_lshrrev_b32 v3, 1, v3
                0x3606_0682, // v_and_b32 v3, 2, v3
                0x4A00_0700, // v_add_nc_u32 v0, v0, v3
            ],
        }],
    },
    // The ray-traced local shadows' two screen-space writers (`LARP_SHADOW_ATLAS_LAYOUT`): with the
    // switch every writer and reader of the atlas byte keeps the value (0 to 63) in its high six
    // bits and the class (0 to 3) in its low two, value * 4 + class, where the title has
    // class * 64 + value. The other seven programs of the atlas are code swaps of ours
    // (`by_hash.rs`, `SHADOW_ATLAS`).
    //
    // eb9a057a81d18c42 (code of 29,632 bytes) stores one byte to the atlas and its twin from v5,
    // which is the unsigned conversion of round(63 sqrt(v)) made after the square root at 0x60d0,
    // by 0x60ec, and copied to v6..v8 for the stores; its class is 0. Here v5 is shifted left by 2
    // right after that conversion.
    Entry {
        len: 29632,
        fnv: 0x40c3_10aa_bce1_82f4,
        when: When::AtlasLayout,
        ops: &[Op::PlantIn {
            from: 0x60d4,
            to: 0x60f0,
            is: Is { name: "v_cvt_u32_f32", dst: Arg::V(5), src: &[] },
            words: &[0x340A_0A82], // v_lshlrev_b32 v5, 2, v5
        }],
    },
    // e6ac855a4cddb16d (code of 32,896 bytes, a checkerboard): the same for its own pixel, v5
    // converted from v9 after the square root at 0x6ccc, by 0x6cec; and at 0x6f94 it packs the
    // other pixel of the pair's byte as (class << 6) | value. Here v5 is shifted left by 2 after
    // its conversion, and the packing takes the value first: (value << 2) | class.
    Entry {
        len: 32896,
        fnv: 0x342a_9848_c7dc_1377,
        when: When::AtlasLayout,
        ops: &[
            Op::PlantIn {
                from: 0x6cd0,
                to: 0x6cf0,
                is: Is { name: "v_cvt_u32_f32", dst: Arg::V(5), src: &[] },
                words: &[0x340A_0A82], // v_lshlrev_b32 v5, 2, v5
            },
            Op::Swap {
                at: 0x6f94,
                is: Is { name: "v_lshl_or_b32|v_lshl_add_u32", dst: Arg::Any, src: &[Arg::K(128 + 6)] },
                from: Arg::K(128 + 6),
                to: Arg::K(128 + 2),
            },
        ],
    },
]

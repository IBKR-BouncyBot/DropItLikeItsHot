// More entries of `emit::ops::TABLE` (after `fixes.rs`'s): global illumination Ultra's reflections,
// traced at the screen's resolution where the title's builds of these programs assume half of it
// (`LARP_GI_ULTRA_REFLECT_FIX`, on unless `=0`; at High and below nothing here changes what the
// programs do). Data only, read by the code there; not part of the translator's identity
// (`crate::sources`): each program's cache key takes what applies to it (`crate::emit::rules_for`).
// Each operation names its place by an offset and what it expects there, from the functional spec;
// a place that is not what it expects leaves the program as it was, with one `NATIVE-OPS` line. No
// word of a program is here.
//
// The two temporal resolves. An 8 x 8 group caches reflection texels in group memory: entry
// x * 8 + y, the colour at 260 + 12 * entry, the sample position at 4 + 4 * entry; the fill takes
// thread i to (i & 7, i >> 3), one pass. At the screen's resolution a group reads 12 x 12 texels
// with its neighbours, so entries from 64 on were read unwritten (dark lines every 8 pixels). Here:
// entry x * 16 + y (every shift by 3 that makes an entry from an x becomes a shift by 4; the
// colour's x 12 is a shift by 2 of its own and stays), the fill (i & 15, i >> 4) for i below 192,
// three passes a thread (the loop's exit test "index >= 128"), the positions at 3332 + 4 * entry
// (the colours end below 3332). `lds_bytes.rs` gives both programs the 4,608 bytes that takes.
// The register the loop's index is in is written again, unread, after the loop.
//
// The two spatial filters. Each stores a texel's colour at (2x + i, 2y + j) for the 2 x 2 pixels
// of a half-resolution texel; at the screen's resolution the resolve reads texel (x, y) at (x, y).
// s6 is 1 at half resolution and 2 at the screen's. Here s90 = 2 - s6 (1, or 0) is made at 0xcc,
// where the program only waits for its scalar loads (the translation keeps no waits; SCC is
// written again before it is read), and the eight coordinates of the four stores shift by s90 and
// combine with s90 where they took the constant 1: at half resolution the program's own values.
// Not here: the filters' tiles at the screen's resolution (each group is a quarter of a tile
// there, so three quarters of the tiles are not filtered); see `by_hash::gi_ultra_reflect_fix`.
&[
    // 71883e40620a567a, the opaque reflections' temporal resolve (code of 8,512 bytes).
    Entry {
        len: 8512,
        fnv: 0x425f_4f8e_ab8c_7578,
        when: When::GiUltraReflect,
        ops: &[
            // the fill's x: i & 7 -> i & 15, its y: i >> 3 -> i >> 4
            Op::Set { at: 0x2a8, is: Is { name: "v_and_b32", dst: Arg::Any, src: &[Arg::K(128 + 7)] }, from: Arg::K(128 + 7), to: Arg::K(128 + 15) },
            Op::Set { at: 0x2ac, is: Is { name: "v_lshrrev_b32", dst: Arg::Any, src: &[Arg::K(128 + 3)] }, from: Arg::K(128 + 3), to: Arg::K(128 + 4) },
            // the entry the fill writes
            Op::Set { at: 0x3a8, is: Is { name: "v_lshl_add_u32|v_lshl_or_b32|v_lshlrev_b32", dst: Arg::Any, src: &[Arg::K(128 + 3)] }, from: Arg::K(128 + 3), to: Arg::K(128 + 4) },
            // the fill's position store
            Op::Offset { at: 0x478, is: Is { name: "ds_write_b32", dst: Arg::Any, src: &[] }, from: 4, to: 3332 },
            // the fill loop's exit test
            Op::AtLeast { at: 0x480, is: Is { name: "v_cmp_*|v_cmpx_*|s_cmp_*|s_cmpk_*", dst: Arg::Any, src: &[] }, k: 128 },
            // the entries read
            Op::Set { at: 0x668, is: Is { name: "v_lshl_add_u32|v_lshl_or_b32|v_lshlrev_b32", dst: Arg::Any, src: &[Arg::K(128 + 3)] }, from: Arg::K(128 + 3), to: Arg::K(128 + 4) },
            Op::Set { at: 0x7e8, is: Is { name: "v_lshl_add_u32|v_lshl_or_b32|v_lshlrev_b32", dst: Arg::Any, src: &[Arg::K(128 + 3)] }, from: Arg::K(128 + 3), to: Arg::K(128 + 4) },
            // the positions read
            Op::Offset { at: 0x868, is: Is { name: "ds_read_b32", dst: Arg::Any, src: &[] }, from: 4, to: 3332 },
            Op::Offset { at: 0x938, is: Is { name: "ds_read_b32", dst: Arg::Any, src: &[] }, from: 4, to: 3332 },
            Op::Offset { at: 0xa08, is: Is { name: "ds_read_b32", dst: Arg::Any, src: &[] }, from: 4, to: 3332 },
            Op::Offset { at: 0xad8, is: Is { name: "ds_read_b32", dst: Arg::Any, src: &[] }, from: 4, to: 3332 },
            Op::Offset { at: 0xba4, is: Is { name: "ds_read_b32", dst: Arg::Any, src: &[] }, from: 4, to: 3332 },
        ],
    },
    // 34992f2b65a789a5, the alpha reflections' temporal resolve (code of 9,728 bytes).
    Entry {
        len: 9728,
        fnv: 0x4a91_3b36_d8c4_f41d,
        when: When::GiUltraReflect,
        ops: &[
            Op::Set { at: 0x2d0, is: Is { name: "v_and_b32", dst: Arg::Any, src: &[Arg::K(128 + 7)] }, from: Arg::K(128 + 7), to: Arg::K(128 + 15) },
            Op::Set { at: 0x2d4, is: Is { name: "v_lshrrev_b32", dst: Arg::Any, src: &[Arg::K(128 + 3)] }, from: Arg::K(128 + 3), to: Arg::K(128 + 4) },
            Op::Set { at: 0x39c, is: Is { name: "v_lshl_add_u32|v_lshl_or_b32|v_lshlrev_b32", dst: Arg::Any, src: &[Arg::K(128 + 3)] }, from: Arg::K(128 + 3), to: Arg::K(128 + 4) },
            Op::Offset { at: 0x470, is: Is { name: "ds_write_b32", dst: Arg::Any, src: &[] }, from: 4, to: 3332 },
            Op::AtLeast { at: 0x478, is: Is { name: "v_cmp_*|v_cmpx_*|s_cmp_*|s_cmpk_*", dst: Arg::Any, src: &[] }, k: 128 },
            Op::Set { at: 0x8c8, is: Is { name: "v_lshl_add_u32|v_lshl_or_b32|v_lshlrev_b32", dst: Arg::Any, src: &[Arg::K(128 + 3)] }, from: Arg::K(128 + 3), to: Arg::K(128 + 4) },
            Op::Set { at: 0xa48, is: Is { name: "v_lshl_add_u32|v_lshl_or_b32|v_lshlrev_b32", dst: Arg::Any, src: &[Arg::K(128 + 3)] }, from: Arg::K(128 + 3), to: Arg::K(128 + 4) },
            Op::Set { at: 0xb6c, is: Is { name: "v_lshl_add_u32|v_lshl_or_b32|v_lshlrev_b32", dst: Arg::Any, src: &[Arg::K(128 + 3)] }, from: Arg::K(128 + 3), to: Arg::K(128 + 4) },
            Op::Set { at: 0xc98, is: Is { name: "v_lshl_add_u32|v_lshl_or_b32|v_lshlrev_b32", dst: Arg::Any, src: &[Arg::K(128 + 3)] }, from: Arg::K(128 + 3), to: Arg::K(128 + 4) },
            Op::Set { at: 0xdd8, is: Is { name: "v_lshl_add_u32|v_lshl_or_b32|v_lshlrev_b32", dst: Arg::Any, src: &[Arg::K(128 + 3)] }, from: Arg::K(128 + 3), to: Arg::K(128 + 4) },
            Op::Set { at: 0xddc, is: Is { name: "v_lshl_add_u32|v_lshl_or_b32|v_lshlrev_b32", dst: Arg::Any, src: &[Arg::K(128 + 3)] }, from: Arg::K(128 + 3), to: Arg::K(128 + 4) },
            Op::Set { at: 0x1008, is: Is { name: "v_lshl_add_u32|v_lshl_or_b32|v_lshlrev_b32", dst: Arg::Any, src: &[Arg::K(128 + 3)] }, from: Arg::K(128 + 3), to: Arg::K(128 + 4) },
            Op::Set { at: 0x12b8, is: Is { name: "v_lshl_add_u32|v_lshl_or_b32|v_lshlrev_b32", dst: Arg::Any, src: &[Arg::K(128 + 3)] }, from: Arg::K(128 + 3), to: Arg::K(128 + 4) },
            Op::Offset { at: 0xab0, is: Is { name: "ds_read_b32", dst: Arg::Any, src: &[] }, from: 4, to: 3332 },
            Op::Offset { at: 0xbd0, is: Is { name: "ds_read_b32", dst: Arg::Any, src: &[] }, from: 4, to: 3332 },
            Op::Offset { at: 0xd00, is: Is { name: "ds_read_b32", dst: Arg::Any, src: &[] }, from: 4, to: 3332 },
            Op::Offset { at: 0x1020, is: Is { name: "ds_read_b32", dst: Arg::Any, src: &[] }, from: 4, to: 3332 },
            Op::Offset { at: 0x12d0, is: Is { name: "ds_read_b32", dst: Arg::Any, src: &[] }, from: 4, to: 3332 },
        ],
    },
    // 63381c3250b287fa, a spatial filter (code of 5,504 bytes).
    Entry {
        len: 5504,
        fnv: 0x5760_82ff_a6c8_171c,
        when: When::GiUltraReflect,
        ops: &[
            Op::Put {
                at: 0xcc,
                is: Is { name: "s_waitcnt*", dst: Arg::Any, src: &[] },
                words: &[0x80DA_0682], // s_sub_u32 s90, 2, s6
            },
            Op::SetEach { at: 0x13dc, is: Is { name: "v_lshlrev_b32|v_lshl_or_b32|v_lshl_add_u32", dst: Arg::Any, src: &[Arg::K(128 + 1)] }, from: Arg::K(128 + 1), to: Arg::S(90) },
            Op::SetEach { at: 0x13e4, is: Is { name: "v_lshlrev_b32|v_lshl_or_b32|v_lshl_add_u32", dst: Arg::Any, src: &[Arg::K(128 + 1)] }, from: Arg::K(128 + 1), to: Arg::S(90) },
            Op::SetEach { at: 0x1410, is: Is { name: "v_lshlrev_b32|v_lshl_or_b32|v_lshl_add_u32", dst: Arg::Any, src: &[Arg::K(128 + 1)] }, from: Arg::K(128 + 1), to: Arg::S(90) },
            Op::SetEach { at: 0x1418, is: Is { name: "v_lshlrev_b32|v_lshl_or_b32|v_lshl_add_u32", dst: Arg::Any, src: &[Arg::K(128 + 1)] }, from: Arg::K(128 + 1), to: Arg::S(90) },
            Op::SetEach { at: 0x145c, is: Is { name: "v_lshlrev_b32|v_lshl_or_b32|v_lshl_add_u32", dst: Arg::Any, src: &[Arg::K(128 + 1)] }, from: Arg::K(128 + 1), to: Arg::S(90) },
            Op::SetEach { at: 0x1460, is: Is { name: "v_lshlrev_b32|v_lshl_or_b32|v_lshl_add_u32", dst: Arg::Any, src: &[Arg::K(128 + 1)] }, from: Arg::K(128 + 1), to: Arg::S(90) },
            Op::SetEach { at: 0x14a4, is: Is { name: "v_lshlrev_b32|v_lshl_or_b32|v_lshl_add_u32", dst: Arg::Any, src: &[Arg::K(128 + 1)] }, from: Arg::K(128 + 1), to: Arg::S(90) },
            Op::SetEach { at: 0x14a8, is: Is { name: "v_lshlrev_b32|v_lshl_or_b32|v_lshl_add_u32", dst: Arg::Any, src: &[Arg::K(128 + 1)] }, from: Arg::K(128 + 1), to: Arg::S(90) },
        ],
    },
    // ff6fdf23ce0b9048, the other spatial filter (code of 14,336 bytes).
    Entry {
        len: 14336,
        fnv: 0x0af3_8db4_05c5_9ec3,
        when: When::GiUltraReflect,
        ops: &[
            Op::Put {
                at: 0xcc,
                is: Is { name: "s_waitcnt*", dst: Arg::Any, src: &[] },
                words: &[0x80DA_0682], // s_sub_u32 s90, 2, s6
            },
            Op::SetEach { at: 0x366c, is: Is { name: "v_lshlrev_b32|v_lshl_or_b32|v_lshl_add_u32", dst: Arg::Any, src: &[Arg::K(128 + 1)] }, from: Arg::K(128 + 1), to: Arg::S(90) },
            Op::SetEach { at: 0x3674, is: Is { name: "v_lshlrev_b32|v_lshl_or_b32|v_lshl_add_u32", dst: Arg::Any, src: &[Arg::K(128 + 1)] }, from: Arg::K(128 + 1), to: Arg::S(90) },
            Op::SetEach { at: 0x36a0, is: Is { name: "v_lshlrev_b32|v_lshl_or_b32|v_lshl_add_u32", dst: Arg::Any, src: &[Arg::K(128 + 1)] }, from: Arg::K(128 + 1), to: Arg::S(90) },
            Op::SetEach { at: 0x36a8, is: Is { name: "v_lshlrev_b32|v_lshl_or_b32|v_lshl_add_u32", dst: Arg::Any, src: &[Arg::K(128 + 1)] }, from: Arg::K(128 + 1), to: Arg::S(90) },
            Op::SetEach { at: 0x36ec, is: Is { name: "v_lshlrev_b32|v_lshl_or_b32|v_lshl_add_u32", dst: Arg::Any, src: &[Arg::K(128 + 1)] }, from: Arg::K(128 + 1), to: Arg::S(90) },
            Op::SetEach { at: 0x36f0, is: Is { name: "v_lshlrev_b32|v_lshl_or_b32|v_lshl_add_u32", dst: Arg::Any, src: &[Arg::K(128 + 1)] }, from: Arg::K(128 + 1), to: Arg::S(90) },
            Op::SetEach { at: 0x3734, is: Is { name: "v_lshlrev_b32|v_lshl_or_b32|v_lshl_add_u32", dst: Arg::Any, src: &[Arg::K(128 + 1)] }, from: Arg::K(128 + 1), to: Arg::S(90) },
            Op::SetEach { at: 0x3738, is: Is { name: "v_lshlrev_b32|v_lshl_or_b32|v_lshl_add_u32", dst: Arg::Any, src: &[Arg::K(128 + 1)] }, from: Arg::K(128 + 1), to: Arg::S(90) },
        ],
    },
]

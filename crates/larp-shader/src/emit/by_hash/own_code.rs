// The entries of `by_hash::OWN_CODE`: data only, read by the code there (which says what an
// entry means); not part of the translator's identity (`crate::sources`): each program's cache
// key takes what applies to it (`crate::emit::rules_for`). Every word below is ours: a move of a
// constant we wrote, or no word at all (the stretch becomes `s_nop`). No entry carries a word of
// the program it is for.
&[
    // A compute pass that writes the record of an indirect mesh dispatch for tessellated
    // geometry (code of 768 bytes). The console's mesh dispatches are one-dimensional: it reads
    // only the record's first dword, and the program writes the record as (x, 0, 0, 0) from
    // four registers, the middle two set to 0 at 0x1c4 and 0x1c8. The host's dispatch runs
    // x * y * z groups, so it would run none. Here our two moves set them to 1, so the record
    // reads (x, 1, 1, 0): x groups on both. Nothing reads those two between 0x1c8 and the store.
    Code {
        len: 768,
        fnv: 0x89a2_528d_b866_59d0,
        from: 0x1c4,
        to: 0x1cc,
        // v_mov_b32 v5, 1; v_mov_b32 v6, 1
        words: &[0x7E0A_0281, 0x7E0C_0281],
        every_host: true,
    },
    // Four water compute programs (one console wave an 8 x 8 group) that take the minimum and the
    // maximum of a value over the group with LDS atomics. Before those, one compare narrows the
    // lanes in EXEC to the group's thread 0, which alone writes the two starting values (dword 0
    // and dword 4 of the group's LDS), and EXEC is restored right after. A group whose thread 0 is
    // not in EXEC (its pixel holds no water) never writes them, and its minimum and maximum come
    // from whatever the LDS held. Each entry makes that compare `s_nop`: every lane in EXEC writes
    // the same two constants to the same two dwords, which every later reader of them is a subset
    // of. A group whose thread 0 runs gets what it got before. The compare writes only EXEC; the
    // registers it compares are written again before they are read. The two programs with two
    // copies of their body have the compare once in each; no group runs both copies.
    Code { len: 14528, fnv: 0xdd96_a4a9_16a1_62b7, from: 0x224, to: 0x228, words: &[], every_host: true },
    Code { len: 22592, fnv: 0x8ea4_3934_218a_8a8f, from: 0x238, to: 0x23c, words: &[], every_host: true },
    Code { len: 44800, fnv: 0x19f9_5310_bb6c_3a94, from: 0x1c0, to: 0x1c4, words: &[], every_host: true },
    Code { len: 44800, fnv: 0x19f9_5310_bb6c_3a94, from: 0x58b8, to: 0x58bc, words: &[], every_host: true },
    Code { len: 44032, fnv: 0x3167_8bb5_96b1_579e, from: 0x1c0, to: 0x1c4, words: &[], every_host: true },
    Code { len: 44032, fnv: 0x3167_8bb5_96b1_579e, from: 0x5728, to: 0x572c, words: &[], every_host: true },
]

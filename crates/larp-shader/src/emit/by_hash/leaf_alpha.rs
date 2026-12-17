// The entries of `by_hash::LEAF_ALPHA`: data only, read by the code there (which says what an
// entry means) and by `emit::leaf` (the test itself); not part of the translator's identity
// (`crate::sources`): each program's cache key takes what applies to it (`crate::emit::rules_for`).
//
// The twenty sun shadow programs (RTShadowTrace32HQ / TemporalHQ, their FarOnly, Tiled and
// OneOver<n>RPP forms), whose candidate bodies take the alpha test at their commits. Per program:
// where its bodies' own reads find the pass's material records (a fixed place of a table: root
// table slot 0, byte 0x100; the bodies read a record's words +0, +4 and +84 through it) and the
// bodies' own sampler (the immediate sampler of their one texture read, these four words). Both
// read from our own translation's output for the programs' 256 candidate bodies (every body has
// the same two), not from the programs' code.
&[
    LeafAlpha { hash: 0x1250_dc06_56b3_c091, records: Place { slot: 0, offset: 0x100 }, sampler: [0x92, 0xc0_0000, 0x1850_0000, 0] },
    LeafAlpha { hash: 0x2219_25bf_9ed4_e06e, records: Place { slot: 0, offset: 0x100 }, sampler: [0x92, 0xc0_0000, 0x1850_0000, 0] },
    LeafAlpha { hash: 0x22f3_f0f7_4693_bff9, records: Place { slot: 0, offset: 0x100 }, sampler: [0x92, 0xc0_0000, 0x1850_0000, 0] },
    LeafAlpha { hash: 0x43ce_3255_529b_200a, records: Place { slot: 0, offset: 0x100 }, sampler: [0x92, 0xc0_0000, 0x1850_0000, 0] },
    LeafAlpha { hash: 0x534b_3645_dd34_4ab2, records: Place { slot: 0, offset: 0x100 }, sampler: [0x92, 0xc0_0000, 0x1850_0000, 0] },
    LeafAlpha { hash: 0x693d_1d78_7d4a_22eb, records: Place { slot: 0, offset: 0x100 }, sampler: [0x92, 0xc0_0000, 0x1850_0000, 0] },
    LeafAlpha { hash: 0x7ec1_22fc_9eed_f367, records: Place { slot: 0, offset: 0x100 }, sampler: [0x92, 0xc0_0000, 0x1850_0000, 0] },
    LeafAlpha { hash: 0x8137_8347_8ebb_80e6, records: Place { slot: 0, offset: 0x100 }, sampler: [0x92, 0xc0_0000, 0x1850_0000, 0] },
    LeafAlpha { hash: 0x8816_46f6_29ed_5b13, records: Place { slot: 0, offset: 0x100 }, sampler: [0x92, 0xc0_0000, 0x1850_0000, 0] },
    LeafAlpha { hash: 0x9701_445d_b7a7_e2f9, records: Place { slot: 0, offset: 0x100 }, sampler: [0x92, 0xc0_0000, 0x1850_0000, 0] },
    LeafAlpha { hash: 0x9ad3_5778_22ed_8af2, records: Place { slot: 0, offset: 0x100 }, sampler: [0x92, 0xc0_0000, 0x1850_0000, 0] },
    LeafAlpha { hash: 0xa41f_0b55_3a07_e79d, records: Place { slot: 0, offset: 0x100 }, sampler: [0x92, 0xc0_0000, 0x1850_0000, 0] },
    LeafAlpha { hash: 0xa96b_b7e1_9625_fc8d, records: Place { slot: 0, offset: 0x100 }, sampler: [0x92, 0xc0_0000, 0x1850_0000, 0] },
    LeafAlpha { hash: 0xb1e1_f8b5_8b12_a8bb, records: Place { slot: 0, offset: 0x100 }, sampler: [0x92, 0xc0_0000, 0x1850_0000, 0] },
    LeafAlpha { hash: 0xc2d3_fdef_fa83_9418, records: Place { slot: 0, offset: 0x100 }, sampler: [0x92, 0xc0_0000, 0x1850_0000, 0] },
    LeafAlpha { hash: 0xd50c_03da_6d93_5d87, records: Place { slot: 0, offset: 0x100 }, sampler: [0x92, 0xc0_0000, 0x1850_0000, 0] },
    LeafAlpha { hash: 0xe9c3_9e7e_fe3c_508d, records: Place { slot: 0, offset: 0x100 }, sampler: [0x92, 0xc0_0000, 0x1850_0000, 0] },
    LeafAlpha { hash: 0xf656_e96a_62bb_116b, records: Place { slot: 0, offset: 0x100 }, sampler: [0x92, 0xc0_0000, 0x1850_0000, 0] },
    LeafAlpha { hash: 0xfb51_5ca9_5d69_4c18, records: Place { slot: 0, offset: 0x100 }, sampler: [0x92, 0xc0_0000, 0x1850_0000, 0] },
    LeafAlpha { hash: 0xffd9_788b_a9fe_c033, records: Place { slot: 0, offset: 0x100 }, sampler: [0x92, 0xc0_0000, 0x1850_0000, 0] },
]

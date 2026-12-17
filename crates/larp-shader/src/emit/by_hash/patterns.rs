// The entries of `emit::patterns::TABLE`: data only, read by the code there (which says what a
// pattern fits and what its guard is); not part of the translator's identity (`crate::sources`):
// each program's cache key takes what applies to it (`crate::emit::rules_for`). An entry is a
// program's hash and the patterns it takes: no offset, no word of the program.
// `docs/dev/NATIVE-RULES.md` has the kinds and what each entry leaves out.
&[
    // CS_ProjDecalResolve_Scalarized (an 8 x 8 pixel tile's decals). The blend's terms go
    // through square roots of values a rounding can leave a hair below 0: a NaN there went on
    // into the decal (black or flashing road decals). The fix is larpcity/larp PR #521's
    // (ZerefDragnee1l; the same change is SaymonMaster14/larp e4ad62310, GPL-3.0-or-later):
    // the root of the greater of the value and 0. A root of an absolute value and of a value
    // held above 0 already are left.
    //
    // The decal's texture samples take their derivatives from the lanes of a pixel quad, read
    // with quad swizzles. A lane of the quad that is not at the read (outside the target, or
    // not on the decal) holds no coordinate: the reader takes its own, so the difference is 0
    // and not a number made of whatever the other lane's register held (black ground squares
    // where the picture's width is no multiple of 128).
    Entry {
        hash: 0xe4a9_f58e_3acf_cf7b,
        patterns: &[Pattern::Roots(Root::Held), Pattern::QuadsOwn],
    },
    // CS_ProjDecalResolve_Vectorized: the same tile with the same roots and quad reads. Its
    // roots, inverse roots and reciprocals give 0 where they have no number to give (a length
    // of 0, a sum of weights of 0), so that a decal with such a pixel is not a NaN from there on.
    Entry {
        hash: 0xc418_3d3c_bee2_8e8e,
        patterns: &[Pattern::Roots(Root::Safe), Pattern::InverseRoots, Pattern::Reciprocals, Pattern::QuadsOwn],
    },
    // CS_ProjDecalReduceClassification_Scalarized: the tile's bounding radius is the root of
    // the greatest squared distance of its pixels, which starts as minus infinity: a tile with
    // no pixel that counts has the radius 0, not a NaN (PR #521, as above).
    Entry {
        hash: 0x1f1f_bd86_759b_3da2,
        patterns: &[Pattern::Roots(Root::Held)],
    },
    // CS_TransmissionVolumetrics_VolumePortalsOnly and CS_TransmissionVolumetrics (the water's
    // in-scatter and transmittance over the half-size image, one 8 x 8 block a group). One
    // lane whose in-scatter or transmittance is no number made the block's sums, which the
    // froxel slices take, no number, and the lane's own outputs with them: black squares on
    // water at night. The fix is ZerefDragnee1l's water fix (larp
    // fix/water-night-and-black-squares, GPL-3.0-or-later): a term that is no number adds 0 to
    // a sum over the wave, and the three outputs store 0 (in-scatter, table byte 0x260), 1
    // (transmittance, 0x240) and 0 (the third, 0x220) for a channel that is no number.
    Entry {
        hash: 0xa101_79ab_7eda_0dc3,
        patterns: &[
            Pattern::SumsOfNumbers,
            Pattern::StoresOfNumbers { table: 0x260, otherwise: 0 },
            Pattern::StoresOfNumbers { table: 0x240, otherwise: 0x3f80_0000 },
            Pattern::StoresOfNumbers { table: 0x220, otherwise: 0 },
        ],
    },
    Entry {
        hash: 0x6871_d6e4_b3ac_9a10,
        patterns: &[
            Pattern::SumsOfNumbers,
            Pattern::StoresOfNumbers { table: 0x260, otherwise: 0 },
            Pattern::StoresOfNumbers { table: 0x240, otherwise: 0x3f80_0000 },
            Pattern::StoresOfNumbers { table: 0x220, otherwise: 0 },
        ],
    },
    // CS_TransmissionVolumetricsSubmerged: the same under water, with two outputs: in-scatter
    // at table byte 0x180, transmittance at 0x160.
    Entry {
        hash: 0x926c_46ba_b3b8_6bd6,
        patterns: &[
            Pattern::SumsOfNumbers,
            Pattern::StoresOfNumbers { table: 0x180, otherwise: 0 },
            Pattern::StoresOfNumbers { table: 0x160, otherwise: 0x3f80_0000 },
        ],
    },
    // PS_Composite, the final picture's full-screen pass. The colour goes into the grading
    // lookup as three coordinates, each made of log2(0.003105052 + channel) (0x3b4b_7e21). A
    // channel that is no number is 0 there, and the logarithm of a sum that is not a number
    // above 0 is -126 (0xc2fc_0000), so that the lookup is read at a place and not at a NaN.
    // The program's other logarithms are left: they give minus infinity for 0 on purpose.
    Entry {
        hash: 0x7c64_9c42_2f62_08e4,
        patterns: &[Pattern::LogsOfSums { plus: 0x3b4b_7e21, least: 0xc2fc_0000 }],
    },
]

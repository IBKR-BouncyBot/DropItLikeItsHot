// The entries of `by_hash::OPT_PASSES`: data only, read by the code there (which says what an
// entry means); not part of the translator's identity (`crate::sources`): each program's cache
// key takes what applies to it (`crate::emit::rules_for`).
//
// A program's clean-up passes (`emit::shader_opt`, the bits of `bitcode::opt`) held to the
// entry's bits, with `LARP_SHADER_OPT` on top: for telling a translator fault from a clean-up
// fault in one program without translating every other again. 0: none.
&[
    // The deferred lighting pass (`whole.rs`): flat 8 x 4-pixel blocks in its output, its console
    // code per lane but for a lane count and a uniform first-lane read. Is it a clean-up pass?
    // (community patch, nullpaste.org/rAgI_uV_eEkj)
    (0xf0c91b4d2578f5bf, 0),
    // CS_UpdateSkinnedAttachMeshTreeParticles (a particle compute pass): AMD's `amdxc64` faults
    // making its pipeline (`+0x861b9f`, read 0x8; RX 9070 XT, driver 32.0.32029.2010) and the
    // pipeline is left out. LarpCity #1723: a buffer's size query and its loads on one
    // view-heap index, which 4, 16 and 64 can make of the two the lowering gives them. 43: every
    // default pass but those three (what `LARP_SHADER_OPT=43` gives every program).
    (0xc1eee35dbc50a9ef, 43),
]

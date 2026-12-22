// The entries of `by_hash::WHOLE`: data only, read by the code there (which says what
// an entry means); not part of the translator's identity (`crate::sources`): each
// program's cache key takes what applies to it (`crate::emit::rules_for`).
&[
    // CS_GenerateShadowMasks_HairOnly (8 x 8 threads: one 8 x 8-pixel tile per console wave).
    // The wave is the tile, and its 64 lanes are also 64 workers on a list:
    // - 0x7128-0x7364: six reductions over all 64 lanes (every lane switched on, then
    //   cross-lane minimum and maximum steps down to lanes 32 and 0): the minimum and maximum
    //   of the tile's positions, its bounding box.
    // - 0x7368-0x75e0: lane n tests list entries n, n + 64, ... against that box (each lane
    //   from its own number, stepping by 64 while below the list's length), a loop the wave
    //   leaves together (the branch at 0x75e0 on a mask operation).
    // - 0x1ba4, 0x1bd0, 0x27e4 ... 0x762c: counts of the set lanes of masks read as "some
    //   pixel of the tile" / "every pixel of the tile" choosing the path of the whole tile.
    // - 0x7720-0x7ad8: the tile's results go out through first-lane atomics (adds at 0x782c,
    //   0x7908, 0x7a70, a maximum at 0x78a0) with counts over the tile's lanes, and through
    //   LDS (0x79f0, 0x7ad8).
    // Each host wave on its own gives the upper four rows of the tile their own box, tested
    // by lanes 32-63 against entries 32-63 only, and two paths through one tile.
    (0x0a5ecfee6b79e13b, Rule::WaveWide),
    // CS_GenerateShadowMasks and CS_GenerateShadowMasks_Raytraced: the wave-wide values of
    // CS_GenerateShadowMasks_HairOnly (0a5ecfee6b79e13b) at other offsets (the list loop's step
    // of 64 at 0x7598 / 0x7530, the first-lane atomics from 0x77fc / 0x776c, ends at 0x7c20 /
    // 0x7b90).
    (0xbc76_c37f_9fa3_672b, Rule::WaveWide),
    (0x12b0_005a_30bc_18a9, Rule::WaveWide),
    // The deferred lighting pass that writes the lit picture (1920 x 1088 RGBA16F, 240 x 136
    // groups of 8 x 8: one console wave a tile). Found from a frame capture (community patch,
    // nullpaste.org/rAgI_uV_eEkj): without a rule the picture had flat 8 x 4-pixel blocks (one
    // host wave of 32 lanes, half the tile) left unlit in shadowed and lit places alike. Not read
    // from its code: the rule is tried first, and the translation goes on as before if it does
    // not take.
    (0xf0c9_1b4d_2578_f5bf, Rule::WaveWide),
    // The 64-lane program among the ray-traced local shadows' screen-space trace passes (of its
    // siblings 07c93bfb77fecebb is below, 96ccb14ef981fd85, 0e64f14fae060d04, 002e93a6cc2aa355,
    // dbdbf36298727135 and e6ac855a4cddb16d are 32-lane programs). One console
    // wave of 64 an 8 x 8 tile (64 x 1 x 1, indirect over a tile list): its lanes' ballots,
    // reductions and first-lane reads decide for the tile, and it writes the tile's word of the
    // per-light grid (11520 x 136, R32) the light passes read to take a flat value or an atlas
    // slot. Without a rule it was taken last of all with each host wave on its own: each 8 x 4
    // half decided for the tile, and the half that wrote last left the other half's pixels flat
    // (8 x 4 blocks in local lights' shadows with ray-traced local shadows above Low). Same
    // source.
    (0xeb9a_057a_81d1_8c42, Rule::WaveWide),
    // CS_TraceShadowRays_Full: the other 64-lane program of those trace passes, the one that traces
    // (64 x 1 x 1 over the same tile list, the same tile word and grid, the same ballots, first-lane
    // reads, minimum, maximum and sums over the tile). It had a replacement file whose text
    // combined those across the two host waves by hand (larpcity/larp PR #521, ZerefDragnee1l:
    // blocky or two-tone squares in ray-traced local shadows, the two halves of a tile
    // disagreeing); as a translation it takes the same form as eb9a057a81d18c42 for the same
    // reason. Not seen translated: the program reads structure memory through the light's own
    // view and does not translate until that load is a rule (the ray-query table's work); the
    // rule is tried first then, and the translation goes on as before if it does not take.
    (0x07c9_3bfb_77fe_cebb, Rule::WaveWide),
    // CS_ProjDecalResolve_Vectorized (64 x 1 x 1: an 8 x 8 pixel tile). 0x398: the number of
    // lanes inside the target (a count of the lanes in EXEC after the bounds test).
    // Each round of the decal loop (0x1c30) takes the lowest decal of every lane's own mask
    // and asks whether the whole tile is on one decal: 0x1c3c-0x1c54 read the first lane's
    // decal number, 0x1c5c-0x1c68 count the lanes that hold the same, and 0x1c6c-0x1c78 make
    // "all the same" (that count equal to the number inside the target) and "not" into two
    // lane masks. Every sample of the decal's textures goes by them: a sample with the tile's
    // derivatives when the tile is on one decal, a sample at a level chosen by the "all the
    // same" mask when it is not. Half a tile on one decal is no tile on one decal.
    (0xc4183d3cbee28e8e, Rule::ConsoleBranches),
    // CS_ProjDecalResolve_Scalarized (64 x 1 x 1). The whole tile goes by its first lane's
    // records: 0x1a38-0x1a98 read three of the pixel's own values (a loaded word and two bit
    // fields) at the first lane inside the target, and the scalar loads that serve every lane
    // are indexed with them (table offsets 0x5c0 and 0x5c); 0x3a0 counts the lanes inside the
    // target and each round of the decal loop (0x1c98) compares it with the count of lanes
    // still there (0x1ca8-0x1ccc) for the same two masks as the vectorized program. The
    // upper half-wave's first lane is lane 32, another pixel with other data.
    (0xe4a9f58e3acfcf7b, Rule::ConsoleBranches),
    // CS_GatherDensityAreaForReadBack (4 x 4 x 4). Each step of the march (0x5e8-0x13e4, left
    // when no lane is still marching) ORs the two words of light bits the lanes loaded for
    // their own cells over the wave (0xe20, 0x10d4: cross-lane ORs down to lanes 32 and 0) and
    // walks the bits of the OR (0xe90, 0x1140): every lane in EXEC adds every light of the walk
    // to its sums, whether its own word has that bit or not. A half-wave's OR leaves out the
    // lights only the other half has.
    (0x136986812880cead, Rule::ConsoleBranches),
    // CS_GenerateShaderBinOffsets (64 x 1 x 1). Thread t holds bin 64 g + t and its two
    // counts. 0x88, 0x100: their exclusive prefix sums over the 64 lanes (cross-lane row sums,
    // then lane 31's into lanes 32-63). 0x190-0x3cc: lane 63 alone (a test of the lane number)
    // adds the wave's totals, its prefix plus its count, to two counters (atomic adds at 0x224
    // and 0x33c); 0x3d4 and 0x3f4 give what the counters held to every lane (a read of lane
    // 63), and a bin's offset is that plus its prefix. A lower half-wave has no lane 63, and an
    // upper one's prefixes and totals leave out the lower half's counts.
    (0x8dd8d739047fe557, Rule::ConsoleBranches),
    // CS_GatherDiffusion (4 x 4 x 4, one voxel a lane). As the density program: 0xc5c ORs the
    // lanes' word masks over the wave and 0xcf8, once per word (0xce8-0xfb0), their light
    // bits; the walk at 0xd70 adds each light of the OR to the sums of every lane in EXEC.
    (0xce2378e5e8711aad, Rule::ConsoleBranches),
    // ptfx_CS_lightAtlas_Sprite (64 x 1 x 1). Wave-wide values: the minimum and maximum of the
    // lanes' z-bin bounds (0x36a0, 0x36f8: `WaveActiveMin` / `Max` expanded) give the words of
    // the light mask to walk (0x3754-0x3764) and, per word, the bits inside the bounds
    // (0x3938-0x3964); the OR of the lanes' mask words (0x38dc) ANDed with those bits is walked
    // bit by bit (0x3978-0x6124), each lane working at its own bits (0x3990-0x3998). The
    // minimum, maximum and OR are used as data, so each must be the console wave's: both host
    // waves give theirs where every thread stands (the skips at 0x1cc, 0x24c, 0x33c, 0x13b4,
    // 0x352c, 0x377c and the branches at 0x3970 and 0x612c taken by the console wave). The skip
    // at 0x377c is kept: the word loop 0x3898-0x612c is left only by the per-lane compare and
    // the branch on it back to 0x3898 (0x6128), which needs a lane in EXEC. The other first-lane
    // reads are of values made of scalars (light records read with scalar loads, squared,
    // normalised and converted in VGPRs: 0x35b8, 0x3824-0x3854, 0x38a0, 0x3960, 0x3980,
    // 0x3ab0-0x3b00, 0x401c, 0x414c, 0x4168).
    (0x2561_af95_77c4_7289, Rule::WaveWideMade),
    // CS_DeferredFallbacksAlpha_SkyProbe (8 x 8 x 1). Wave-wide values: the OR over the wave of
    // the lanes' probe-mask words (0x1ff0 and 0x2d38: `WaveActiveBitOr` expanded, over a word
    // loop of two rounds), whose set bits the wave walks (0x2068-0x2324, 0x2db0-0x3054) with
    // every lane in EXEC blending each probe whether or not its own word has the bit. A lane's
    // result depends on the words of all 64 lanes of its tile: the two host waves OR their
    // halves' words where every thread stands. The other first-lane reads in the loops are of
    // values made of scalars (0x205c, 0x2078, 0x2114, 0x2154, 0x226c and the second copy's).
    (0xb795_3a05_b189_dfc1, Rule::WaveWideMade),
    // CS_DeferredFallback_Fallback (8 x 8 x 1: one console wave, one 8 x 8-pixel tile). As
    // CS_DeferredFallbacksAlpha_SkyProbe: twice (a word loop of two rounds, its test at 0x313c;
    // again at 0x3b30-0x3e5c, its test at 0x3e5c) each lane loads its probe-cell word (a load
    // from a 3D mask, 0x2df8 / 0x3b30), the wave ORs them (0x2e08-0x2e50 / 0x3b40-0x3b88: every
    // lane switched on, cross-lane ORs down to lanes 32 and 0) and walks the OR's bits (the
    // lowest set bit at 0x2e9c / 0x3bcc, cleared each round until one is left: 0x3128 / 0x3e48)
    // with every lane in EXEC blending each probe: no lane tests its own bit. A half-wave's OR
    // blends the upper four rows of a tile with other probes than the lower four. The walks
    // stand behind per-lane skips (0x2d64, 0x2d90; 0x3a9c, 0x3ac8). The other first-lane reads
    // in the loops are of values made of scalars (0x2e74, 0x2f2c, 0x2f64). Its only end is at
    // 0x59a0.
    (0x40bc_5fd0_52ac_fdf4, Rule::WaveWideMade),
    // CS_DeferredFallback_BVH and _Voxels: the same code at other offsets (BVH: ORs at 0x2e40 and
    // 0x3b78, walks to 0x3160 / 0x3e80, word loops to 0x3174 / 0x3e94, end 0x59d8; Voxels: ORs at
    // 0x2e48 and 0x3b80, walks to 0x3168 / 0x3e88, word loops to 0x317c / 0x3e9c, end 0x59e0).
    (0xf8f7_1293_0c60_6707, Rule::WaveWideMade),
    (0x294e_7cdd_91eb_d1f1, Rule::WaveWideMade),
    // CS_Gather (8 x 8 x 1). The OR over the wave of the lanes' word masks (a 3D load at 0x2530,
    // OR 0x253c-0x2584) gives the words to visit (from its lowest to its highest set bit, 0x25ac
    // and 0x25a8; the word loop 0x25d0-0x2af8, one word a round, at most 32 rounds); per word the
    // OR of the lanes' cell words (0x25e0, 0x25ec-0x2634) is walked bit by bit (0x2658-0x2aec,
    // until one bit is left: at most 32 rounds) with every lane in EXEC weighing each probe. The
    // wave's minimum and maximum bin (0x4e70, 0x4ec4) bound a word loop over own bits (0x4f90-).
    // Its only end is at 0x7380, after the last exchange (0x5068).
    (0xb271_1644_ca55_66cc, Rule::WaveWide),
    // CS_Gather_Reference: the same walks (word ORs at 0x23b4, cell ORs at 0x2464, bit walk to
    // 0x2960, word loop to 0x2970); its only end is at 0x75c8.
    (0x0903_8027_4598_5664, Rule::WaveWide),
    // CS_ResolveVBuffer_Voxels (8 x 8 x 1). Two probe walks as CS_DeferredFallback_*: 3D cell words
    // (0x41a0 / 0x4f18) ORed over the wave (0x41ac / 0x4f24), walked bit by bit (0x423c-0x44c8 /
    // 0x4fbc-0x5238) with every lane in EXEC weighing each probe, in word loops of two rounds
    // (their tests at 0x44dc and 0x524c). The light loop before them (OR 0x174c, eight rounds to
    // 0x30ac) tests each lane's own bit (0x17dc-0x17e0). Its only end is at 0x655c.
    (0xa893_b565_f109_94b2, Rule::WaveWide),
    // CS_ClusterLightsWorldSpace (4 x 4 x 4). The wave is used as 64 workers: lane n tests
    // light base + n against the bounds of the group's 4 x 4 x 4 block, built from the first
    // lane's position (0x181c-0x1824, 0x237c-0x2384); the lanes' answers are read as one
    // 64-bit number (0x1a34, 0x2594: one dword for the lower 32 lanes, one for the upper 32),
    // and every lane then tests each light that number names against its own cluster. A host
    // wave on its own would see only the 32 lights its own lanes tested: both halves give their
    // 32 bits where every thread stands, and the first lane's position comes from the half that
    // holds it. The block's extents (0x100, 0x258, 0x3a8, 0x18a8, 0x2408) and each light's
    // record (0x1af8-0x1f70, 0x2658-0x2ad0) are made of scalars.
    (0xd3e5_b737_ea7c_c150, Rule::WaveWideMade),
    // CS_ClusterLightsWorldSpaceIntensityBased: the code of CS_ClusterLightsWorldSpace
    // (d3e5b737ea7cc150), instruction for instruction at the same offsets.
    (0x55d2_bce9_1ec9_abcc, Rule::WaveWideMade),
    // CS_IrradianceCache_Shade (64 x 1 x 1: one console wave per group, one lane per texel of
    // a probe's 8 x 8 map). Offsets are this program's.
    // - Volume loops (wave OR at 0xa668, 0xb410, 0xded8, 0xec08, 0x11b80, 0x12880; each inside
    //   a loop over two z layers, its test at 0xa994): the OR over the wave of the lanes' cell
    //   masks (a load per lane at 0xa658; every lane switched on, cross-lane ORs down to lanes
    //   32 and 0, 0xa668-0xa6b4), whose bits the wave then walks (the OR read from the first
    //   lane at 0xa6f0, its lowest set bit at 0xa6f4, that bit cleared at 0xa8d0, until one bit
    //   is left, 0xa980-0xa98c) with EVERY lane in EXEC weighing every volume found: there is no
    //   test of the lane's own bit, so a lane's result depends on the other lanes' cells. The OR
    //   is taken where only the lanes inside the volume grid run: skips of an empty EXEC at
    //   0x868, 0xa4c, 0xa5b0, 0xa5dc (and the branches at 0xc1c, 0x1bbc, 0x9c00, 0x9db0 between
    //   them).
    // - Light loops (wave OR at 0x71f8, 0xc398, 0xfb64; eight rounds, the test at 0x92e4): each
    //   lane works only at its own bits (a per-lane test of its mask, 0x728c-0x7290), but they
    //   stand inside the regions above.
    // On the console the wave stands at each OR as long as one lane is in it, so the OR has the
    // whole wave's bits. Here the 35 branches around these places (0x868 ... 0x12804) are
    // taken by the whole console wave: both host waves vote, walk the region together (lanes
    // outside EXEC under their guard, as on the console), and exchange the OR and the loop's
    // first-lane reads. Among them the branch at 0x9f4, around no OR: its region holds the
    // first-lane read (0xa24) of the scalar the branch at 0x5ff4 goes by (parked in a lane of a
    // vector register, back at 0x5fe4), whose region holds the branch at 0x713c. Every loop with
    // an exchange in it is bounded by its code, whatever the data: 2 or 8 rounds outside, and
    // inside, a walk over the bits of a 32-bit OR that stops when one bit is left (33 rounds at
    // most, even for a zero). No lane ends before the last exchange (the program's only ends are
    // at 0x14df0 and 0x14e60, after the last meeting at 0x14de8).
    (0xa53a_7977_fe76_2268, Rule::WaveWide),
    // CS_IrradianceCache_ShadeSecondary: the same code at other offsets (volume ORs at 0x8c20,
    // 0x99b0, 0xc478, 0xd1a8, 0xffd8, 0x10cd8; light ORs at 0x5a34, 0xa94c, 0xe0f0; loops
    // bounded as in Shade: two and eight rounds, bit walks of 32-bit ORs), 34 branches taken by
    // the wave (0x834 ... 0x10c5c): Shade's, but for the branch at 0x9f4. Its only end is at
    // 0x13164.
    (0xbe14_e72d_8636_2031, Rule::WaveWide),
    // CS_Tiling_Generate_Opaque (64 x 1 x 1: one 8 x 8 half-resolution tile per console wave).
    // Wave-wide values:
    // - The class loop (0x1e0-0x4cc) over up to four gather4 samples (0x1c4): a lane whose
    //   class & 12 is 4 writes LDS[0] (0x488) and every other lane still in the loop reads it
    //   (0x49c), so the tile stops at the first round in which any of its lanes found that
    //   class. The wave leaves when no lane is still in the loop (0x4b8-0x4bc) or after four
    //   rounds (0x4c4-0x4cc). LDS[0] needs both host waves at the barriers around 0x488 and
    //   0x49c in every round, and a host wave leaving on its own lanes alone (none of its 32
    //   left in the loop) would stand at the barriers after the loop while the other is still at
    //   those, and the two would come to the exchanges after it (0x4f8 on, the tile's appends)
    //   having passed different numbers.
    // - The branches around the loop and LDS[1] (set at 0x198, read at 0x4dc): "some lane of
    //   the tile in bounds" (0x98) and "some lane gathered a value that is not 0 and has bit 2
    //   clear" (0xe4-0x184). A half-wave with none would skip the barriers the other half
    //   stands at.
    // The tile's appends (0x530-0x680 at table+0x80, 0x73c-0x7fc at table+0x140 by LDS[0],
    // read at 0x758) are made by lane 0 alone (EXEC at 0x4f4: lane 0 of the test at 0x28, with
    // LDS[1] set), with counts of 1, 2, 4, 8, 1 and 4, their returns given to the wave by
    // first-lane reads. ConsoleBranches and not WaveWide: only with its rules is the
    // loop's last block (0x470-0x4bc) taken as reached by the lanes still in the loop after the
    // first round, so that the exit at 0x4bc becomes one the wave takes. The only loop is
    // bounded by its code, whatever the data: four rounds (a counter from 0 at 0x194, its test
    // at 0x4c8). The program's only end is at 0x960, after the last exchange.
    (0x2cc4_c197_ee29_e291, Rule::ConsoleBranches),
    // TV_Tiled_LocalLights (8 x 8 x 1: one console wave, one 8 x 8-pixel tile). Wave-wide
    // values: the tile's sums over all 64 lanes (0x580-0x700 and 0x4c80-0x4d14: cross-lane
    // adds down to lanes 32 and 0). The skip at 0x4d24 is kept: EXEC there is a mask made at
    // 0x520-0x558, the lane whose x and y are the bytes of the tile's max word LDS[0], so at
    // most one lane. A wave without it skips 0x4d28-0x4e2c as the console's does; otherwise
    // that lane alone runs it, and the first-lane reads at 0x4d94 / 0x4d98 read it. In the
    // forms that leave skips out, a wave with no lane walked the loop 0x4dd8-0x4e2c, whose exit
    // test at 0x4e04 lies behind the skip at 0x4de4, to the iteration limit and left the
    // program before its stores at 0x5774-0x578c. A wave with no lane at the skip at 0x2ea4
    // would go round the light loop 0x2f50-0x48c4 the same way: its only exit, a branch on a
    // per-lane compare at 0x48c4, needs a lane in EXEC.
    (0x6f22_5b64_1c5b_0708, Rule::WaveWide),
    // TV_GenerateTiles (8 x 8 x 1: one lane per water tile). Its wave-wide values are the two
    // reservations of its tile lists alone: 0x6a8-0x700 (tiles with no local light, the count at
    // byte 0 of the record buffer) and 0x70c-0x76c (the others, the count at byte 32): the first
    // lane of the list's lanes adds their number (a count of the mask, an atomic add), every
    // lane takes that base (a first-lane read) plus its own place among them (the count of the
    // list's lanes below it), and stores its tile there (0x794). The first-lane read at 0x1a0 is
    // of a value made of scalars.
    // Its first form, with the lane masks and the base exchanged between the two host waves
    // behind the per-lane cluster loop 0x288-0x694, lost tiles on native Windows D3D12:
    // the transmission target was black in blocks of 8 x 4 tiles on
    // this program's group grid, one host wave's tiles of one list, differing from frame to
    // frame. Under vkd3d-proton the same form lost none.
    (0x1aa2_47ed_3653_b616, Rule::LocalWaves),
]

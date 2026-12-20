// The entries of `by_hash::SPEED`: data only, read by the code there (which says what an entry
// means); not part of the translator's identity (`crate::sources`): each program's cache key takes
// what applies to it (`crate::emit::rules_for`, tag 14).
//
// Speed rules: what the translator does for a program so that it runs as fast as the replacement
// file it had in 1.4.2 (docs/dev/NATIVE-RULES.md, "Speed rules"). Each entry is
// (program hash, what changes, exact). Exact: the program computes the same values for every input
// as without the rule; such entries are on by default (`LARP_NATIVE_SPEED`). An approximate entry
// is taken only with `LARP_NATIVE_SPEED=all`.
&[
    // CS_GenerateMaterialMasks (`whole.rs`, `opt_passes.rs`): held to no clean-up pass at all
    // (`opt_passes.rs`, entry 0) while a fault of the lit picture was told apart from the
    // translator's; every release since 1.4.1 ran a replacement file for it instead, so the hold
    // decided nothing that shipped. The clean-up passes are exact.
    (0xf0c9_1b4d_2578_f5bf, Speed::Passes(0), true),
    // ptfx_CS_lightAtlas_Sprite (64 x 1 x 1, `whole.rs`: `WaveWideMade`). Its wave-wide values are
    // the minimum and maximum of the lanes' z-bin bounds and the OR of their light-mask words; they
    // only bound the walk over light words and bits, and each lane works at its own bits. Each host
    // wave on its own walks the words and bits of its own 32 lanes, a subset of the console wave's
    // that holds every bit each of those lanes has; what can differ is a light a lane's mask names
    // inside the console wave's z range but outside its host wave's (a light whose bin no lane of
    // that half is in). Approximate: on only with `LARP_NATIVE_SPEED=all`, where it is taken before
    // the next entry.
    (0x2561_af95_77c4_7289, Speed::Form(Rule::HalfWaves), false),
    // The same program as the console runs it with two console lanes to a host thread (`LanePairs`):
    // a host wave of 32 then holds the whole console wave and gives the minimum, maximum and OR
    // itself, with no group barrier and no group memory, where `WaveWideMade` has the two host waves
    // meet at group barriers around each of them and around the branches the wave takes together.
    // Exact. Each thread does the work of two lanes (half as many threads).
    (0x2561_af95_77c4_7289, Speed::Form(Rule::LanePairs), true),
    // CS_WriteRasterClassificationResults and CS_CalcRasterClassificationListCounts (1,024 x 1 x 1,
    // 16 console waves of 64). Their own exact form on 32-lane waves has the two host waves of each
    // console wave meet at a group barrier for every ballot and wave-wide value, among them
    // barriers inside a loop (all 1,024 threads wait at each, every pass); `wave_local` refuses
    // both (per-wave counts are data). With two console lanes to a host thread a host wave of 32
    // holds a whole console wave: its ballots and counts are its own, and the group barriers left
    // are the program's own. Exact where it takes; where the form does not take the program goes
    // on through its forms as before (the precompile log says `NATIVE-FORM <hash>: translated as
    // LanePairs` where it took). Picture check first: the tiled shadow programs left lane pairs
    // for dark blocks (`stripped_gone.rs`); here a fault would show as wrong lighting tiles.
    (0xb8f3_f797_9d6b_bc50, Speed::Form(Rule::LanePairs), true),
    (0xeae3_498e_6553_afa8, Speed::Form(Rule::LanePairs), true),
    // These two have group memory and group barriers of their own, which lane pairs take only
    // with `LARP_LANE_PAIRS_LDS` (`bitcode/pairs.rs`); without it the form is refused and they
    // go on as above. CS_TV_Tiled (1,024 threads, group memory, in `STRIPPED_GONE` as wave-wide
    // branches: every lane walks the skips the console takes, 0.12 ms a frame at the bench
    // where larp-more-better v0.4.1 takes under 0.01) the same way: as the console runs it,
    // where the form takes. Exact.
    (0x5dc3_b259_8662_2949, Speed::Form(Rule::LanePairs), true),
    // The particle emitters on models (`emit_loops.rs`, issue #409's fire): one console wave of
    // 64 lanes a group, here two host waves of 32 that meet in group memory, and some walks of
    // their outer work loop never see its end vote (`LARP_EMIT_FIX` bounds them). As lane pairs
    // (with `LARP_LANE_PAIRS_LDS`) the console wave is one host wave: the vote, the atomic adds
    // on the group's work counters and the first lane's picks are that wave's own, as on the
    // console, with no exchange between halves. Exact where it takes.
    (0x18d9_57e6_2926_ed3e, Speed::Form(Rule::LanePairs), true),
    (0x407e_ca66_9212_d400, Speed::Form(Rule::LanePairs), true),
    (0x57f1_b81d_e55c_2842, Speed::Form(Rule::LanePairs), true),
    (0x5e3d_d99e_0f06_7aee, Speed::Form(Rule::LanePairs), true),
    (0x9fe7_1156_6bec_0d0a, Speed::Form(Rule::LanePairs), true),
    (0xae0d_eeaf_e219_c15c, Speed::Form(Rule::LanePairs), true),
]

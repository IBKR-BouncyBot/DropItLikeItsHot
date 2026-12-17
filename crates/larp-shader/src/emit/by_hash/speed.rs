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
]

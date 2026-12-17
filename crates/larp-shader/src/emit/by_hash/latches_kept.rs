// The entries of `by_hash::LATCHES_KEPT`: data only, read by the code there (which says what
// an entry means); not part of the translator's identity (`crate::sources`): each
// program's cache key takes what applies to it (`crate::emit::rules_for`).
//
// The ray-traced reflections' V-buffer programs, translated with their structure walks as
// host ray queries (`sites`, `LARP_NATIVE_RT_SITES`). AMD's D3D12 compiler faulted making their
// pipelines on an RX 7800 XT, driver 32.0.32029.2010 (`amdxc64.dll+0xe6c340`, read 0x1d0; #437 on
// RicerBoy/DropItLikeItsHot), and an RX 6600M on 32.0.21045 made them. AMD's offline compiler
// (Radeon GPU Analyzer 2.15, its own amdxc64.dll) fails all six for gfx1100 and gfx1101 (RDNA3)
// and makes them for gfx1201 (RDNA4); it makes every other site program it was given, for
// gfx1101 too. Each program has two loops after its walks whose latch is a block of its own
// (`Lower::folded_latch`, `LARP_LOOP_EXIT`: 0fa0 at 0x45f0 and 0x5258, 08e5 0x4510 and 0x5178,
// 41d9 0x3b50 and 0x47c8, 6d7f 0x9130 and 0x9dd0); with their latches folded (the iteration
// limit leaving through the loop's exit) gfx1101 fails, with the latches kept it makes them
// (0fa0 needs only its second kept; the program as a whole is listed). Neither the getter of the
// committed object-space ray, the corners' reads, the candidate bodies' sample and size reads
// nor the bindings changed the outcome.
&[
    0x08e5_0a38_1bf0_a55d, // RaytraceVBuffer_RayBinning_ShaderBinning_Shared
    0x8e5d_070d_8d47_93ea, // RaytraceVBuffer_RayBinning_ShaderBinning_Shared_WithFar
    0x41d9_4341_5588_0e8a, // RaytraceVBuffer_RayBinning_ShaderBinning_Mixed
    0x6d7f_e774_5ab9_c6d8, // RaytraceVBuffer_RayBinning_ShaderBinning_Mixed_WithFar
    0x0fa0_a1fc_b90a_8d21, // RaytraceVBuffer_ShaderBinning
    0x381e_f164_94cc_782d, // RaytraceVBuffer_ShaderBinning_WithFar
]

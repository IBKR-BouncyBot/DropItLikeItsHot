// The entries of `by_hash::EMIT_LOOPS`: data only, read by the code there (which says what
// an entry means); not part of the translator's identity (`crate::sources`): each
// program's cache key takes what applies to it (`crate::emit::rules_for`).
&[
    // The GPU particle emitters that place particles on a model's surface (one console wave of
    // 64 lanes a group, run here as two 32-lane halves that meet in group memory). Each has the
    // same outer work loop: the lanes take work from counters in group memory with atomic adds
    // and the wave leaves the loop once no lane has any left (a wave-wide vote exchanged by the
    // halves). Counted in play (`LARP_LOOP_COUNT`, a fire scene): the other loops run
    // 1 to 8 rounds, and this one a few rounds for most walks, but 1 to 7 % of its walks ran
    // to the compute stage's 4,096 rounds.
    0x18d957e62926ed3e, // GpuParticleEmit:CS_Emit_Dynamic_Model
    0x407eca669212d400, // GpuParticleEmit:CS_Emit_Dynamic_Model_AttachMesh
    0x57f1b81de55c2842, // GpuParticleEmit:CS_Emit_Dynamic_Model_EdgeHashGrid
    0x5e3dd99e0f067aee, // GpuParticleEmit:CS_Emit_Dynamic_Model_AttachMesh_Skinned
    0x9fe711566bec0d0a, // GpuParticleEmit:CS_Emit_Dynamic_Model_Edge
    0xae0deeafe219c15c, // GpuParticleEmit:CS_Emit_Dynamic_Model_Skinned
]

// The entries of `by_hash::NATIVE_FAST`: data only, read by the code there (which says what an
// entry means) and by `emit::levers` (`Lower::fused`); not part of the translator's identity
// (`crate::sources`): each program's cache key takes what applies to it (`crate::emit::rules_for`).
//
// `LARP_NATIVE_FAST`: the 64 ray-tracing programs of the ray-query sites table (`sites/table/`;
// shadow, reflection, GI and collision traces), each of which had a replacement file compiled
// without `precise` (1.4.2's `.fast` twins, `LARP_FAST_REPLACE=1`; the names alone were read: the
// plain twin and its `.atlas`, `.lamp` and `.leaf` variants are one program each, 94 files). For
// these, the console's fused multiply-adds are translated fused (DXIL `FMad`) and not as the
// strict multiply and add of `LARP_FMA_SPLIT`: the latitude the twins gave the host compiler.
// Sorted, each once.
&[
    0x002e_93a6_cc2a_a355, // TraceShadowRays_Half
    0x0273_7aba_304c_298a, // ComputeClosestDepth
    0x07c9_3bfb_77fe_cebb, // TraceShadowRays_Full
    0x0873_f80d_d84a_3c5c, // RaytraceShadows_Mixed
    0x08e5_0a38_1bf0_a55d, // RaytraceVBuffer_RayBinning_ShaderBinning_Shared
    0x0e64_f14f_ae06_0d04, // TraceShadowRays_Quarter
    0x0f93_82de_7390_1605, // ScreenProbes_TraceRays_BVH_Shared_ShaderBinning
    0x0fa0_a1fc_b90a_8d21, // RaytraceVBuffer_ShaderBinning
    0x1250_dc06_56b3_c091, // RTShadowTrace32TemporalHQ_Tiled
    0x1782_9ac7_1aab_4e8d, // RTDistantShadowTraceTemporalUpsample4X32_Tiled
    0x2219_25bf_9ed4_e06e, // RTShadowTrace32TemporalHQ_OneOver8RPP_TiledFarOnly
    0x22f3_f0f7_4693_bff9, // RTShadowTrace32TemporalHQ_OneOver4RPP_TiledFarOnly
    0x306e_8053_bb5c_7b83, // ScreenProbes_TraceRays_RayBinning_BVH_Shared_ShaderBinning_WithFar
    0x32ed_072b_9f84_5048, // LaserLightShadowRaytracing
    0x3592_426e_3e91_42d8, // Primary_GatherVBuffer_WithFar
    0x36f0_4a4e_d0ad_1d9b, // GatherAlphaVBuffer_WithFar
    0x381e_f164_94cc_782d, // RaytraceVBuffer_ShaderBinning_WithFar
    0x3adb_6fc8_6da1_1a5b, // ScreenProbes_TraceRays_RayBinning_BVH_Shared_ShaderBinning
    0x3d12_1c93_c7f9_a057, // GatherAlphaVBuffer
    0x41d9_4341_5588_0e8a, // RaytraceVBuffer_RayBinning_ShaderBinning_Mixed
    0x43ce_3255_529b_200a, // RTShadowTrace32TemporalHQ
    0x47c4_6db3_87f3_0d7e, // DeferredGather_Shared_Wave32
    0x4e81_6e1e_f600_ddcf, // TraceShadowRays_Fullres
    0x51ad_a146_938b_49a2, // RaytraceShadows_Shared
    0x534b_3645_dd34_4ab2, // RTShadowTrace32HQ_TiledFarOnly
    0x559d_9f01_84e1_5fe3, // TraceShadowRays_Checkerboard
    0x5f13_c955_0dc4_ab39, // IrradianceCache_ShadowTrace
    0x645f_9200_02a6_a43f, // DeferredGather_Mixed_Wave32
    0x693d_1d78_7d4a_22eb, // RTShadowTrace32TemporalHQ_OneOver4RPP_Tiled
    0x6d7f_e774_5ab9_c6d8, // RaytraceVBuffer_RayBinning_ShaderBinning_Mixed_WithFar
    0x7ec1_22fc_9eed_f367, // RTShadowTrace32TemporalHQ_OneOver8RPP_Tiled
    0x8137_8347_8ebb_80e6, // RTShadowTrace32TemporalHQ_TiledFarOnly
    0x8816_46f6_29ed_5b13, // RTShadowTrace32HQFarOnly
    0x8e5d_070d_8d47_93ea, // RaytraceVBuffer_RayBinning_ShaderBinning_Shared_WithFar
    0x96cc_b14e_f981_fd85, // TraceShadowRays_Eighth
    0x9701_445d_b7a7_e2f9, // RTShadowTrace32TemporalHQ_OneOver4RPPFarOnly
    0x9ac4_b1d1_24bf_5473, // ScreenProbes_TraceRays_RayBinning_BVH_Mixed_ShaderBinning
    0x9ad3_5778_22ed_8af2, // RTShadowTrace32TemporalHQ_OneOver4RPP
    0xa1b2_0bc4_7e3c_9597, // RTDistantShadowTrace32_Tiled
    0xa41f_0b55_3a07_e79d, // RTShadowTrace32TemporalHQ_OneOver2RPP_TiledFarOnly
    0xa74a_0746_279f_960d, // IrradianceCache_GatherVBuffer
    0xa96b_b7e1_9625_fc8d, // RTShadowTrace32TemporalHQ_OneOver2RPPFarOnly
    0xaeb9_3e08_8825_0bd3, // Primary_GatherVBuffer
    0xafee_a48b_bb99_13ad, // RTDistantShadowTraceLeakPlugTemporalUpsample4X32_Tiled
    0xb0f7_1128_0e29_8008, // RTDistantLODLightShadow
    0xb1e1_f8b5_8b12_a8bb, // RTShadowTrace32TemporalHQFarOnly
    0xb58e_b3ca_6ee4_6427, // IrradianceCache_GatherVBuffer_WithFar
    0xbe1e_7049_f0bd_75d0, // DeferredGather_Shared
    0xbe59_cd59_3738_e557, // PPR_Raytrace
    0xc2d3_fdef_fa83_9418, // RTShadowTrace32TemporalHQ_OneOver2RPP
    0xc446_97c4_f620_d86e, // DeferredGather_Mixed
    0xca91_c139_2fd0_98a4, // ScreenProbes_TraceRays_BVH_Shared_ShaderBinning_WithFar
    0xcaf9_6a32_2914_5fa6, // CollisionRaytraced
    0xd50c_03da_6d93_5d87, // RTShadowTrace32TemporalHQ_OneOver8RPP
    0xd5f6_125b_5272_3fc9, // ScreenProbes_TraceRays_BVH_Mixed_ShaderBinning_WithFar
    0xdbdb_f362_9872_7135, // TraceShadowRays_FullAdaptive
    0xe8c9_6235_8d86_2e3f, // RTDistantShadowTraceLeakPlug32_Tiled
    0xe9c3_9e7e_fe3c_508d, // RTShadowTrace32HQ
    0xf22a_76fc_b967_ee59, // ScreenProbes_TraceRays_RayBinning_BVH_Mixed_ShaderBinning_WithFar
    0xf607_780a_a8e5_02d0, // IrradianceCache_ShadowTrace_WithFar
    0xf656_e96a_62bb_116b, // RTShadowTrace32TemporalHQ_OneOver8RPPFarOnly
    0xf76a_be01_1ea6_78b3, // ScreenProbes_TraceRays_BVH_Mixed_ShaderBinning
    0xfb51_5ca9_5d69_4c18, // RTShadowTrace32HQ_Tiled
    0xffd9_788b_a9fe_c033, // RTShadowTrace32TemporalHQ_OneOver2RPP_Tiled
]

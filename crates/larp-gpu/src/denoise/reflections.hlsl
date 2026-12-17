// The layer's own reflection denoiser (`LARP_OWN_DENOISER=reflections`, `crate::denoise`): the
// bindings and entry points of its five passes. Three of them are the reflection passes of AMD's
// FidelityFX Denoiser 1.2 (MIT; `third-party/ffx-denoiser/`, unchanged), which `passes.rs` puts
// at the line marked for it, before the entry points; what they ask of their host (the
// `FFX_DNSR_Reflections_Load...`, `Sample...` and `Store...` functions) is written here. The
// other two, `prepare` and `upsample`, are ours: they are the only ones that touch the title's
// textures.
//
// One root signature for all: 32 constants, a table of 9 shader resources and 5 unordered
// access views, a linear sampler. Every pass runs in groups of 8 x 8 at the trace's resolution,
// but `upsample`, which runs at the render resolution.

cbuffer Set : register(b0) {
    // A point of this frame's camera space (a row vector) to the last frame's clip space.
    row_major float4x4 view_to_prev_clip;
    // This frame's projection: clip = (x * proj.x, y * proj.y, z * proj.z + proj.w, -z).
    float4 proj;
    // The trace's size (our textures') and the render size (the guides').
    uint2 size;
    uint2 full;
    // The title's motion vector times this is the offset to the last frame's uv.
    float2 motion_scale;
    // RESET, MOTION, HIT.
    uint flags;
    uint max_samples;
    float clip_weight;
    // The hit distance texture's size.
    uint2 hit_size;
    // Frames of the trace's own history behind this one (0 to 2): with fewer than two, no texel
    // counts as traced this frame.
    uint warm;
};
static const uint RESET = 1;   // no history is read
static const uint MOTION = 2;  // the title's motion vectors are bound
static const uint HIT = 4;     // the title's hit distance is bound

SamplerState linear_clamp : register(s0);

float3 finite(float3 c) { return (any(isnan(c)) || any(isinf(c))) ? float3(0.0, 0.0, 0.0) : c; }
float finite1(float v) { return (isnan(v) || isinf(v)) ? 0.0 : v; }

// The distance along the view direction of device depth `d`.
float linear_depth(float d) {
    float q = d + proj.z;
    return proj.w / (abs(q) < 1e-7 ? (proj.w < 0.0 ? -1e-7 : 1e-7) : q);
}
// The camera-space point at `uv` with device depth `d` (x right, y up, looking down -z).
float3 view_at(float2 uv, float d) {
    float z = linear_depth(d);
    float2 ndc = float2(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    return float3(ndc.x * z / proj.x, ndc.y * z / proj.y, -z);
}
// Where a point of this frame's camera space was on the screen a frame ago: uv and device depth.
float3 prev_screen(float3 view) {
    float4 c = mul(float4(view, 1.0), view_to_prev_clip);
    float w = abs(c.w) < 1e-6 ? 1e-6 : c.w;
    return float3(c.x / w * 0.5 + 0.5, 0.5 - c.y / w * 0.5, c.z / w);
}
// The title's 24-bit octahedral world normal: green, blue, alpha bytes; 12 bits of u, then 12
// of v, low byte first (as `crate::rrdecode`).
float3 oct24(float4 t) {
    uint3 b = (uint3)round(saturate(t.yzw) * 255.0);
    uint u = b.x | ((b.y & 15u) << 8);
    uint v = (b.y >> 4) | (b.z << 4);
    float2 e = float2(u, v) * (2.0 / 4095.0) - 1.0;
    float3 n = float3(e, 1.0 - abs(e.x) - abs(e.y));
    float f = saturate(-n.z);
    n.x += n.x >= 0.0 ? -f : f;
    n.y += n.y >= 0.0 ? -f : f;
    return normalize(n);
}
// The render-size pixel a trace texel's guides are read at.
int2 full_of(int2 texel) {
    return min(int2((float2(texel) + 0.5) * float2(full) / float2(size)), int2(full) - 1);
}

#ifdef PASS_PREPARE
// The title's: the noisy radiance (trace size), the hit distance, the G-buffer's normals with
// smoothness, depth and motion vectors (render size).
Texture2D<float4> noisy_in : register(t0);
Texture2D<float4> hit_in : register(t1);
Texture2D<float4> normals_in : register(t2);
Texture2D<float> depth_in : register(t3);
Texture2D<float4> motion_in : register(t4);
// Ours: the trace's raw values (light, hit distance) a frame ago and two frames ago, and our
// resolved light of the last frame.
Texture2D<uint4> trace_last : register(t5);
Texture2D<uint4> trace_before : register(t6);
Texture2D<float4> history_in : register(t7);
// Ours, the last frame's: depth with whether the title traced the texel then.
Texture2D<float2> depth_history : register(t8);
// Ours: radiance with the ray's length, world normal with roughness, device depth with whether
// the title traced the texel (1 this frame; a half: the last frame, not this one, so it is still
// written, with its held light; 0 not), the motion as the passes take it (this frame's uv less the
// last frame's), and the trace's raw values for the next two frames.
RWTexture2D<float4> input_out : register(u0);
RWTexture2D<float4> guide_out : register(u1);
RWTexture2D<float2> depth_out : register(u2);
RWTexture2D<float2> motion_out : register(u3);
RWTexture2D<uint4> trace_out : register(u4);

[RootSignature(LARP_DENOISE_ROOT)]
[numthreads(8, 8, 1)]
void prepare(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= size)) return;
    int2 p = full_of(int2(id.xy));
    float3 raw = noisy_in[id.xy].rgb;
    // The title's miss is below zero: the sky, far away. Zero: no ray, the surface's own motion.
    float raw_t = 0.0;
    if (flags & HIT) {
        raw_t = hit_in[min(uint2((float2(id.xy) + 0.5) * float2(hit_size) / float2(size)), hit_size - 1)].x;
    }
    // (Kept as their bits: an integer texture keeps every bit, a NaN's too.)
    uint4 now = asuint(float4(raw, raw_t));
    // Which texels the title traced this frame. Its trace textures keep what they held where no
    // ray went (stale light and lengths of earlier frames, or of another view), and its resolve
    // writes only the pixels of the texels it traced: everywhere else its image holds the light
    // of the title's other passes (the probes'). A texel counts as traced when its raw light or
    // length differs, bit for bit, from both the last frame's and the one before's (a texture the
    // title alternates between two frames holds the one before's), as every ray of the title's
    // does from frame to frame; one whose values stand still, or that is zero frame after frame,
    // is not written. (Not "nonzero light or length": that took every stale texel for a ray's and
    // wrote this layer's light over the probes' in blocks of the title's tiles.)
    // A ray's light and length are stored in few bits (the title's light in 6 or 5 of mantissa),
    // so a traced texel now and then repeats a value: one that moved last frame is held for this
    // one (written, with no new sample).
    bool traced = warm >= 2 && any(now != trace_last[id.xy]) && any(now != trace_before[id.xy]);
    bool held = !traced && warm >= 2 && !(flags & RESET) && finite1(depth_history[id.xy].y) >= 1.0;
    float reached = traced ? 1.0 : (held ? 0.5 : 0.0);
    trace_out[id.xy] = now;
    float t = 0.0;
    if (flags & HIT) {
        t = finite1(raw_t);
        t = t < 0.0 ? 10000.0 : min(t, 10000.0);
    }
    // An untraced texel brings no sample: it holds its last resolved light (none after a reset),
    // so its stale value is in no neighbourhood, average or clip box of a traced one.
    float3 radiance = traced ? clamp(finite(raw), 0.0, 65000.0)
        : ((flags & RESET) ? float3(0.0, 0.0, 0.0) : clamp(finite(history_in[id.xy].rgb), 0.0, 65000.0));
    if (!traced) t = 0.0;
    float4 g = normals_in[p];
    float d = depth_in[p];
    float2 uv = (float2(id.xy) + 0.5) / float2(size);
    float2 moved;
    if (flags & MOTION) {
        moved = -finite(float3(motion_in[p].xy, 0.0)).xy * motion_scale;
    } else {
        // Without the title's vectors: where the point was if only the camera moved.
        moved = uv - prev_screen(view_at(uv, d)).xy;
    }
    input_out[id.xy] = float4(radiance, t);
    guide_out[id.xy] = float4(oct24(g), saturate(1.0 - g.x));
    depth_out[id.xy] = float2(d, reached);
    motion_out[id.xy] = moved;
}
#endif

// What all three FidelityFX passes ask.
bool FFX_DNSR_Reflections_IsGlossyReflection(float roughness) { return true; }
bool FFX_DNSR_Reflections_IsMirrorReflection(float roughness) { return roughness < 0.0001; }

#ifdef PASS_REPROJECT
Texture2D<float4> input_in : register(t0);
Texture2D<float4> guide_in : register(t1);
Texture2D<float2> depth_in : register(t2);
Texture2D<float2> motion_in : register(t3);
// The last frame's: resolved radiance with variance, guides, depth, sample counts.
Texture2D<float4> history_in : register(t4);
Texture2D<float4> guide_history : register(t5);
Texture2D<float2> depth_history : register(t6);
Texture2D<float> samples_history : register(t7);
RWTexture2D<float4> reprojected_out : register(u0);
RWTexture2D<float> variance_out : register(u1);
RWTexture2D<float> samples_out : register(u2);
RWTexture2D<float4> average_out : register(u3);

float3 FFX_DNSR_Reflections_LoadRadiance(int2 p) { return input_in.Load(int3(p, 0)).rgb; }
float FFX_DNSR_Reflections_LoadRayLength(int2 p) { return input_in.Load(int3(p, 0)).a; }
float FFX_DNSR_Reflections_LoadRoughness(int2 p) { return guide_in.Load(int3(p, 0)).a; }
float3 FFX_DNSR_Reflections_LoadWorldSpaceNormal(int2 p) { return guide_in.Load(int3(p, 0)).xyz; }
float FFX_DNSR_Reflections_LoadDepth(int2 p) { return depth_in.Load(int3(p, 0)).x; }
float2 FFX_DNSR_Reflections_LoadMotionVector(int2 p) { return motion_in.Load(int3(p, 0)); }
float FFX_DNSR_Reflections_GetLinearDepth(float2 uv, float depth) { return linear_depth(depth); }
float3 FFX_DNSR_Reflections_ScreenSpaceToViewSpace(float3 p) { return view_at(p.xy, p.z); }
// (The passes' "world" is this frame's camera space: the one matrix takes it to the last frame.)
float3 FFX_DNSR_Reflections_ViewSpaceToWorldSpace(float4 p) { return p.xyz; }
float3 FFX_DNSR_Reflections_WorldSpaceToScreenSpacePrevious(float3 p) { return prev_screen(p); }
float3 FFX_DNSR_Reflections_SampleRadianceHistory(float2 uv) {
    return (flags & RESET) ? float3(0.0, 0.0, 0.0) : finite(history_in.SampleLevel(linear_clamp, uv, 0.0).rgb);
}
float3 FFX_DNSR_Reflections_LoadRadianceHistory(int2 p) {
    return (flags & RESET) ? float3(0.0, 0.0, 0.0) : finite(history_in.Load(int3(p, 0)).rgb);
}
float FFX_DNSR_Reflections_SampleVarianceHistory(float2 uv) {
    return (flags & RESET) ? 1.0 : finite1(history_in.SampleLevel(linear_clamp, uv, 0.0).a);
}
float FFX_DNSR_Reflections_SampleNumSamplesHistory(float2 uv) {
    // Only frames the texel was traced in count: one the title did not trace last frame starts
    // its history again (what it held was a value kept, not samples).
    float traced = finite1(depth_history.SampleLevel(linear_clamp, uv, 0.0).y) > 0.0 ? 1.0 : 0.0;
    return (flags & RESET) ? 0.0 : finite1(samples_history.SampleLevel(linear_clamp, uv, 0.0)) * traced;
}
float3 FFX_DNSR_Reflections_SampleWorldSpaceNormalHistory(float2 uv) { return guide_history.SampleLevel(linear_clamp, uv, 0.0).xyz; }
float3 FFX_DNSR_Reflections_LoadWorldSpaceNormalHistory(int2 p) { return guide_history.Load(int3(p, 0)).xyz; }
float FFX_DNSR_Reflections_SampleRoughnessHistory(float2 uv) { return guide_history.SampleLevel(linear_clamp, uv, 0.0).a; }
float FFX_DNSR_Reflections_SampleDepthHistory(float2 uv) { return depth_history.SampleLevel(linear_clamp, uv, 0.0).x; }
float FFX_DNSR_Reflections_LoadDepthHistory(int2 p) { return depth_history.Load(int3(p, 0)).x; }
void FFX_DNSR_Reflections_StoreRadianceReprojected(int2 p, float3 v) { reprojected_out[p] = float4(v, 0.0); }
void FFX_DNSR_Reflections_StoreVariance(int2 p, float v) { variance_out[p] = v; }
void FFX_DNSR_Reflections_StoreNumSamples(int2 p, float v) { samples_out[p] = v; }
void FFX_DNSR_Reflections_StoreAverageRadiance(int2 p, float3 v) { average_out[p] = float4(v, 0.0); }
#endif

#ifdef PASS_PREFILTER
Texture2D<float4> input_in : register(t0);
Texture2D<float4> guide_in : register(t1);
Texture2D<float2> depth_in : register(t2);
Texture2D<float> variance_in : register(t3);
Texture2D<float4> average_in : register(t4);
RWTexture2D<float4> prefiltered_out : register(u0);

float FFX_DNSR_Reflections_LoadRoughness(int2 p) { return guide_in.Load(int3(p, 0)).a; }
void FFX_DNSR_Reflections_LoadNeighborhood(int2 p, out float3 radiance, out float variance, out float3 normal, out float depth, int2 screen_size) {
    radiance = input_in.Load(int3(p, 0)).rgb;
    variance = variance_in.Load(int3(p, 0));
    float2 dq = depth_in.Load(int3(p, 0));
    // A texel the title did not trace this frame is no neighbour: a zero normal weighs nothing
    // in the filter's edge test (its value is a held one, not a sample).
    normal = dq.y > 0.0 ? guide_in.Load(int3(p, 0)).xyz : float3(0.0, 0.0, 0.0);
    depth = linear_depth(dq.x);
}
float3 FFX_DNSR_Reflections_SampleAverageRadiance(float2 uv) { return average_in.SampleLevel(linear_clamp, uv, 0.0).rgb; }
void FFX_DNSR_Reflections_StorePrefilteredReflections(int2 p, float3 radiance, float variance) { prefiltered_out[p] = float4(radiance, variance); }
#endif

#ifdef PASS_RESOLVE
Texture2D<float4> prefiltered_in : register(t0);
Texture2D<float4> reprojected_in : register(t1);
Texture2D<float> samples_in : register(t2);
Texture2D<float4> average_in : register(t3);
Texture2D<float4> guide_in : register(t4);
RWTexture2D<float4> resolved_out : register(u0);

float3 FFX_DNSR_Reflections_LoadRadiance(int2 p) { return prefiltered_in.Load(int3(p, 0)).rgb; }
float FFX_DNSR_Reflections_LoadVariance(int2 p) { return prefiltered_in.Load(int3(p, 0)).a; }
float FFX_DNSR_Reflections_LoadRoughness(int2 p) { return guide_in.Load(int3(p, 0)).a; }
float FFX_DNSR_Reflections_LoadNumSamples(int2 p) { return samples_in.Load(int3(p, 0)); }
float3 FFX_DNSR_Reflections_SampleAverageRadiance(float2 uv) { return average_in.SampleLevel(linear_clamp, uv, 0.0).rgb; }
float3 FFX_DNSR_Reflections_LoadRadianceReprojected(int2 p) { return finite(reprojected_in.Load(int3(p, 0)).rgb); }
void FFX_DNSR_Reflections_StoreTemporalAccumulation(int2 p, float3 radiance, float variance) { resolved_out[p] = float4(radiance, variance); }
#endif

FFX_PASSES_GO_HERE

#ifdef PASS_REPROJECT
[RootSignature(LARP_DENOISE_ROOT)]
[numthreads(8, 8, 1)]
void reproject(uint3 id : SV_DispatchThreadID, uint3 in_group : SV_GroupThreadID) {
    FFX_DNSR_Reflections_Reproject(int2(id.xy), int2(in_group.xy), size, clip_weight, int(max_samples));
}
#endif

#ifdef PASS_PREFILTER
[RootSignature(LARP_DENOISE_ROOT)]
[numthreads(8, 8, 1)]
void prefilter(uint3 id : SV_DispatchThreadID, uint3 in_group : SV_GroupThreadID) {
    FFX_DNSR_Reflections_Prefilter(int2(id.xy), int2(in_group.xy), size);
}
#endif

#ifdef PASS_RESOLVE
[RootSignature(LARP_DENOISE_ROOT)]
[numthreads(8, 8, 1)]
void resolve(uint3 id : SV_DispatchThreadID, uint3 in_group : SV_GroupThreadID) {
    FFX_DNSR_Reflections_ResolveTemporal(int2(id.xy), int2(in_group.xy), size, 1.0 / float2(size), clip_weight);
}
#endif

#ifdef PASS_UPSAMPLE
// Ours: the resolved radiance and this frame's guides at the trace's size; the title's normals
// and depth at the render size; the title's reflection image, written in its own format.
Texture2D<float4> resolved_in : register(t0);
Texture2D<float4> guide_in : register(t1);
Texture2D<float2> depth_half : register(t2);
Texture2D<float4> normals_in : register(t3);
Texture2D<float> depth_in : register(t4);
#ifdef OUT_PACKED
RWTexture2D<uint> image_out : register(u0);
// The title's packed light: three 9-bit parts and a shared 5-bit exponent (as `crate::ambient`).
uint pack(float3 c) {
    c = clamp(c, 0.0, 65408.0);
    float top = max(c.r, max(c.g, c.b));
    int e = clamp(int(floor(log2(max(top, 1e-9)))) + 16, 0, 31);
    float scale = exp2(float(24 - e));
    if (top * scale >= 511.5) { e = min(e + 1, 31); scale = exp2(float(24 - e)); }
    uint3 m = min(uint3(c * scale + 0.5), 511u);
    return m.r | (m.g << 9) | (m.b << 18) | (uint(e) << 27);
}
#else
RWTexture2D<float3> image_out : register(u0);
#endif

[RootSignature(LARP_DENOISE_ROOT)]
[numthreads(8, 8, 1)]
void upsample(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= full)) return;
    // Only the pixels of a texel the title traced this frame: the title's resolve writes those and
    // no others, so every other pixel keeps what the title's passes put there.
    int2 own = min(int2((float2(id.xy) + 0.5) * float2(size) / float2(full)), int2(size) - 1);
    if (depth_half[own].y <= 0.0) return;
    float z = linear_depth(depth_in[id.xy]);
    float3 n = oct24(normals_in[id.xy]);
    // Between the four texels around, those of the pixel's own surface first.
    float2 g = (float2(id.xy) + 0.5) * float2(size) / float2(full) - 0.5;
    int2 g0 = int2(floor(g));
    float2 f = g - float2(g0);
    float3 sum = 0.0;
    float weights = 0.0;
    for (int k = 0; k < 4; k++) {
        int2 q = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(size) - 1);
        float2 b = float2((k & 1) ? f.x : 1.0 - f.x, (k >> 1) ? f.y : 1.0 - f.y);
        float2 dq = depth_half[q];
        // Only texels traced this frame: the others hold a value, not a sample.
        if (dq.y <= 0.0) continue;
        float zq = linear_depth(dq.x);
        float w = (b.x * b.y + 1e-3) * exp(-abs(zq - z) / max(z, 1e-4) * 16.0) * pow(saturate(dot(n, guide_in[q].xyz)), 32.0);
        sum += w * finite(resolved_in[q].rgb);
        weights += w;
    }
    // A pixel no traced texel of its own surface is near keeps what the title wrote there (the
    // texels around lie on another depth or normal).
    if (weights <= 1e-4) return;
    float3 colour = sum / weights;
#ifdef OUT_PACKED
    image_out[id.xy] = pack(colour);
#else
    image_out[id.xy] = colour;
#endif
}
#endif

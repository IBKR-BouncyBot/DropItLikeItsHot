// The layer's own reflection denoiser (`LARP_OWN_DENOISER=reflections`, `crate::denoise`): the
// bindings and entry points of its passes. Three of them are the reflection passes of AMD's
// FidelityFX Denoiser 1.2 (MIT; `third-party/ffx-denoiser/`, unchanged), which `passes.rs` puts at
// the line marked for it, before the entry points; what they ask of their host (the
// `FFX_DNSR_Reflections_Load...`, `Sample...` and `Store...` functions) is written here. The others,
// `snapshot`, `prepare` and `output`, are ours: they are the only ones that touch the title's
// textures.
//
// Version 2: every pass runs at the render size (the title's reflection image's), as the title's
// own resolve does, with a history of that size. The title traces one ray for each 2 x 2 pixels;
// `prepare` spreads those rays to the pixels by the G-buffer's depth and normals, and the
// FidelityFX passes then work on every pixel with its own normal, roughness, depth and motion.
// Which pixels are the reflections' this frame is the title's word, not a guess: `snapshot` keeps
// the image's bits right before the title's resolve runs, and a pixel whose bits the resolve
// changed is one it wrote. Only those are written; the texels whose pixels it wrote are the
// frame's rays, and only pixels with such a texel around are neighbours in the filter.
//
// One root signature for all: 32 constants, a table of 9 shader resources and 5 unordered access
// views, a linear sampler. Every pass runs in groups of 8 x 8 pixels.

cbuffer Set : register(b0) {
    // A point of this frame's camera space (a row vector) to the last frame's clip space.
    row_major float4x4 view_to_prev_clip;
    // This frame's projection: clip = (x * proj.x, y * proj.y, z * proj.z + proj.w, -z).
    float4 proj;
    // The render size (the image's, the guides' and our textures') and the trace's.
    uint2 size;
    uint2 trace;
    // The title's motion vector times this is the offset to the last frame's uv.
    float2 motion_scale;
    // RESET, MOTION, HIT.
    uint flags;
    uint max_samples;
    float clip_weight;
    // The hit distance texture's size.
    uint2 hit_size;
    uint unused;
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

// The title's reflection image, under unordered access, in its own format, and its bits as the
// snapshot keeps them: the packed light's word, or R11G11B10's three parts as halves (exact).
#if defined(PASS_SNAPSHOT) || defined(PASS_PREPARE) || defined(PASS_OUTPUT)
#ifdef PASS_PREPARE
#define IMAGE_SLOT u4
#else
#define IMAGE_SLOT u0
#endif
#ifdef IMAGE_PACKED
RWTexture2D<uint> image : register(IMAGE_SLOT);
uint2 bits_at(int2 p) { return uint2(image[p], 0u); }
#else
RWTexture2D<float3> image : register(IMAGE_SLOT);
uint2 bits_at(int2 p) {
    float3 c = image[p];
    return uint2(f32tof16(c.r) | (f32tof16(c.g) << 16), f32tof16(c.b));
}
#endif
#endif

#ifdef PASS_SNAPSHOT
// Right before the title's resolve: the image's bits.
RWTexture2D<uint2> before_out : register(u1);

[RootSignature(LARP_DENOISE_ROOT)]
[numthreads(8, 8, 1)]
void snapshot(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= size)) return;
    before_out[id.xy] = bits_at(int2(id.xy));
}
#endif

#ifdef PASS_PREPARE
// The title's: the noisy radiance and the hit distance (the trace's size), the G-buffer's normals
// with smoothness, depth and motion vectors (the render size); ours: the image's bits before the
// resolve.
Texture2D<float4> noisy_in : register(t0);
Texture2D<float4> hit_in : register(t1);
Texture2D<float4> normals_in : register(t2);
Texture2D<float> depth_in : register(t3);
Texture2D<float4> motion_in : register(t4);
Texture2D<uint2> before_in : register(t5);
// Ours: radiance with the ray's length, world normal with roughness (the normal zero where no
// texel around the pixel was traced: no neighbour of any, no history for the next frame), device
// depth, the motion as the passes take it (this frame's uv less the last frame's).
RWTexture2D<float4> input_out : register(u0);
RWTexture2D<float4> guide_out : register(u1);
RWTexture2D<float> depth_out : register(u2);
RWTexture2D<float2> motion_out : register(u3);

// Whether the title's resolve wrote pixel `p` this frame: its bits are not what they were right
// before the resolve ran. (A pixel it wrote with the very bits it held is left as it is.)
bool written(int2 p) { return any(bits_at(p) != before_in[p]); }
// The first render pixel of trace texel `q`, and the one its centre falls on.
int2 first_pixel(int2 q) { return min(int2(float2(q) * float2(size) / float2(trace)), int2(size) - 1); }
int2 centre_pixel(int2 q) { return min(int2((float2(q) + 0.5) * float2(size) / float2(trace)), int2(size) - 1); }
// Whether the title wrote any of a texel's pixels (its 2 x 2 at half size) this frame: then its
// ray is one of this frame's reflections. Elsewhere the trace's textures keep stale values.
bool texel_written(int2 q) {
    int2 a = first_pixel(q);
    int2 last = int2(size) - 1;
    return written(a) || written(min(a + int2(1, 0), last)) || written(min(a + int2(0, 1), last)) || written(min(a + int2(1, 1), last));
}
float hit_of(int2 q) {
    float t = 0.0;
    if (flags & HIT) {
        t = finite1(hit_in[min(uint2((float2(q) + 0.5) * float2(hit_size) / float2(trace)), hit_size - 1)].x);
        // The title's miss is below zero: the sky, far away.
        t = t < 0.0 ? 10000.0 : min(t, 10000.0);
    }
    return t;
}

[RootSignature(LARP_DENOISE_ROOT)]
[numthreads(8, 8, 1)]
void prepare(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= size)) return;
    int2 p = int2(id.xy);
    float d = depth_in[p];
    float z = linear_depth(d);
    float4 g = normals_in[p];
    float3 n = oct24(g);
    // The pixel's light from the four texels around it that the title traced this frame: by
    // distance, and most by those on the pixel's own surface (depth and normal). The pixel's own
    // texel is one of the four, so a pixel the title wrote always has one. A pixel beside them that
    // the title did not write takes their light too, as a neighbour and a history of its own (it
    // is never written: `output` asks the title's bits again), so a pixel the title happens to
    // write with the very bits it held keeps its history. Only a pixel with no traced texel
    // around is no neighbour and keeps no history.
    float2 at = (float2(p) + 0.5) * float2(trace) / float2(size) - 0.5;
    int2 t0 = int2(floor(at));
    float2 f = at - float2(t0);
    float3 sum = float3(0.0, 0.0, 0.0);
    float weights = 0.0;
    float best = -1.0;
    float t = 0.0;
    for (int k = 0; k < 4; k++) {
        int2 q = clamp(t0 + int2(k & 1, k >> 1), int2(0, 0), int2(trace) - 1);
        if (!texel_written(q)) continue;
        float2 b = float2((k & 1) ? f.x : 1.0 - f.x, (k >> 1) ? f.y : 1.0 - f.y);
        int2 c = centre_pixel(q);
        float surface = exp(-abs(linear_depth(depth_in[c]) - z) / max(z, 1e-4) * 16.0) * pow(saturate(dot(n, oct24(normals_in[c]))), 32.0);
        float w = (b.x * b.y + 1e-3) * max(surface, 1e-3);
        sum += w * clamp(finite(noisy_in[q].rgb), 0.0, 65000.0);
        weights += w;
        // The ray length of the texel that counts most (lengths are not averaged: a miss is far).
        if (w > best) {
            best = w;
            t = hit_of(q);
        }
    }
    bool traced = weights > 0.0;
    float2 uv = (float2(p) + 0.5) / float2(size);
    float2 moved;
    if (flags & MOTION) {
        moved = -finite(float3(motion_in[p].xy, 0.0)).xy * motion_scale;
    } else {
        // Without the title's vectors: where the point was if only the camera moved.
        moved = uv - prev_screen(view_at(uv, d)).xy;
    }
    input_out[p] = float4(weights > 0.0 ? sum / weights : float3(0.0, 0.0, 0.0), traced ? t : 0.0);
    guide_out[p] = float4(traced ? n : float3(0.0, 0.0, 0.0), saturate(1.0 - g.x));
    depth_out[p] = d;
    motion_out[p] = moved;
}
#endif

// What all three FidelityFX passes ask.
bool FFX_DNSR_Reflections_IsGlossyReflection(float roughness) { return true; }
bool FFX_DNSR_Reflections_IsMirrorReflection(float roughness) { return roughness < 0.0001; }

#ifdef PASS_REPROJECT
Texture2D<float4> input_in : register(t0);
Texture2D<float4> guide_in : register(t1);
Texture2D<float> depth_in : register(t2);
Texture2D<float2> motion_in : register(t3);
// The last frame's: resolved radiance with variance, guides, depth, sample counts.
Texture2D<float4> history_in : register(t4);
Texture2D<float4> guide_history : register(t5);
Texture2D<float> depth_history : register(t6);
Texture2D<float> samples_history : register(t7);
RWTexture2D<float4> reprojected_out : register(u0);
RWTexture2D<float> variance_out : register(u1);
RWTexture2D<float> samples_out : register(u2);
RWTexture2D<float4> average_out : register(u3);

float3 FFX_DNSR_Reflections_LoadRadiance(int2 p) { return input_in.Load(int3(p, 0)).rgb; }
float FFX_DNSR_Reflections_LoadRayLength(int2 p) { return input_in.Load(int3(p, 0)).a; }
float FFX_DNSR_Reflections_LoadRoughness(int2 p) { return guide_in.Load(int3(p, 0)).a; }
float3 FFX_DNSR_Reflections_LoadWorldSpaceNormal(int2 p) { return guide_in.Load(int3(p, 0)).xyz; }
float FFX_DNSR_Reflections_LoadDepth(int2 p) { return depth_in.Load(int3(p, 0)); }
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
// (Zero where no traced texel was around the pixel last frame: its history starts again.)
float FFX_DNSR_Reflections_SampleNumSamplesHistory(float2 uv) {
    return (flags & RESET) ? 0.0 : finite1(samples_history.SampleLevel(linear_clamp, uv, 0.0));
}
float3 FFX_DNSR_Reflections_SampleWorldSpaceNormalHistory(float2 uv) { return guide_history.SampleLevel(linear_clamp, uv, 0.0).xyz; }
float3 FFX_DNSR_Reflections_LoadWorldSpaceNormalHistory(int2 p) { return guide_history.Load(int3(p, 0)).xyz; }
float FFX_DNSR_Reflections_SampleRoughnessHistory(float2 uv) { return guide_history.SampleLevel(linear_clamp, uv, 0.0).a; }
float FFX_DNSR_Reflections_SampleDepthHistory(float2 uv) { return depth_history.SampleLevel(linear_clamp, uv, 0.0); }
float FFX_DNSR_Reflections_LoadDepthHistory(int2 p) { return depth_history.Load(int3(p, 0)); }
void FFX_DNSR_Reflections_StoreRadianceReprojected(int2 p, float3 v) { reprojected_out[p] = float4(v, 0.0); }
void FFX_DNSR_Reflections_StoreVariance(int2 p, float v) { variance_out[p] = v; }
// A pixel with no traced texel around keeps no samples for the next frame.
void FFX_DNSR_Reflections_StoreNumSamples(int2 p, float v) {
    float3 n = guide_in.Load(int3(p, 0)).xyz;
    samples_out[p] = dot(n, n) > 0.25 ? v : 0.0;
}
void FFX_DNSR_Reflections_StoreAverageRadiance(int2 p, float3 v) { average_out[p] = float4(v, 0.0); }
#endif

#ifdef PASS_PREFILTER
Texture2D<float4> input_in : register(t0);
Texture2D<float4> guide_in : register(t1);
Texture2D<float> depth_in : register(t2);
Texture2D<float> variance_in : register(t3);
Texture2D<float4> average_in : register(t4);
RWTexture2D<float4> prefiltered_out : register(u0);

float FFX_DNSR_Reflections_LoadRoughness(int2 p) { return guide_in.Load(int3(p, 0)).a; }
void FFX_DNSR_Reflections_LoadNeighborhood(int2 p, out float3 radiance, out float variance, out float3 normal, out float depth, int2 screen_size) {
    radiance = input_in.Load(int3(p, 0)).rgb;
    variance = variance_in.Load(int3(p, 0));
    // A pixel with no traced texel around is no neighbour: its zero normal weighs nothing in the
    // filter's edge test.
    normal = guide_in.Load(int3(p, 0)).xyz;
    depth = linear_depth(depth_in.Load(int3(p, 0)));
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

#ifdef PASS_OUTPUT
// Ours: the resolved radiance and the image's bits before the title's resolve; the title's
// reflection image is written in its own format at the pixels the title wrote this frame.
Texture2D<float4> resolved_in : register(t0);
Texture2D<uint2> before_in : register(t1);
bool written(int2 p) { return any(bits_at(p) != before_in[p]); }
#ifdef IMAGE_PACKED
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
#endif

[RootSignature(LARP_DENOISE_ROOT)]
[numthreads(8, 8, 1)]
void output(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= size)) return;
    int2 p = int2(id.xy);
    // Every other pixel keeps what the title's passes put there.
    if (!written(p)) return;
    float3 colour = clamp(finite(resolved_in[p].rgb), 0.0, 65000.0);
#ifdef IMAGE_PACKED
    image[p] = pack(colour);
#else
    image[p] = colour;
#endif
}
#endif

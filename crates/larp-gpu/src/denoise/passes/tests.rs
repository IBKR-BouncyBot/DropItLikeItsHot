//! The passes run on the software adapter over images made here: a flat wall, every texel of
//! one surface. Its upper part is traced every frame and reflects a noisy light. Its lower part
//! is in tiles of the title's size (8 x 8 texels, 16 x 16 pixels), in a checker: "stale" tiles,
//! whose trace textures hold the same bright light and ray length frame after frame (no ray went
//! there: the title left last frames' values), and tiles traced every frame whose rays found
//! darkness (no light, a new length each frame).

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter, IDXGIFactory4};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
use windows::core::Interface;

use super::*;

/// The render size and the trace's.
const FULL: [u32; 2] = [256, 144];
const HALF: [u32; 2] = [128, 72];
/// Frames run: the heaps of one chain, as all are recorded into one list.
const FRAMES: u32 = 12;
/// Statistics texels the measure writes.
const STATS: usize = 5;

const HELPERS: &str = r#"
#define FILL_ROOT "RootConstants(num32BitConstants=4, b0), DescriptorTable(UAV(u0, numDescriptors=5))"
#define MEASURE_ROOT "RootConstants(num32BitConstants=4, b0), DescriptorTable(SRV(t0, numDescriptors=2), UAV(u0))"
cbuffer Set : register(b0) { uint seed; uint packed; uint unused0; uint unused1; };
static const float3 BASE = float3(0.5, 0.4, 0.3);
// The stale tiles' light: bright, so a stale texel taken for a ray's, or one among the
// neighbours of a traced texel, shows.
static const float3 STALE = BASE * 3.0;
// The first texel row (trace size) of the tiles below; a multiple of the tile.
static const uint LOWER = 40;
static const float TITLE = 0.25;
float rnd(uint2 p, uint s) {
    uint h = p.x * 374761393u + p.y * 668265263u + s * 2246822519u;
    h = (h ^ (h >> 13)) * 1274126177u;
    return float((h ^ (h >> 16)) & 0xffffu) / 65535.0;
}
bool bad(float v) { return (asuint(v) & 0x7f800000u) == 0x7f800000u; }
float luma(float3 c) { return dot(c, float3(0.299, 0.587, 0.114)); }
float3 unpack(uint v) { return float3(v & 511, (v >> 9) & 511, (v >> 18) & 511) * exp2(float(v >> 27) - 24.0); }
// A texel's tile below is stale (else traced dark).
bool stale(uint2 texel) { return ((texel.x / 8 + texel.y / 8) & 1) == 0; }

#ifdef FILL
RWTexture2D<float3> noisy : register(u0);
RWTexture2D<float4> normals : register(u1);
RWTexture2D<float> depth : register(u2);
#ifdef PACKED
RWTexture2D<uint> image : register(u3);
#else
RWTexture2D<float3> image : register(u3);
#endif
RWTexture2D<float> hit : register(u4);
[RootSignature(FILL_ROOT)]
[numthreads(8, 8, 1)]
void fill(uint3 id : SV_DispatchThreadID) {
    uint w, h;
    noisy.GetDimensions(w, h);
    if (id.x < w && id.y < h) {
        float3 c;
        float t;
        if (id.y < LOWER) {
            // Traced: a light of BASE on average, a texel anywhere from a quarter to seven
            // quarters of it; one texel in 500 is not a number. A new length each frame.
            c = BASE * (0.25 + 1.5 * rnd(id.xy, seed));
            if (rnd(id.yx, seed + 77u) < 0.002) c = asfloat(0x7fc00000u).xxx;
            t = 0.5 + rnd(id.xy, seed + 5u);
        } else if (stale(id.xy)) {
            // Stale: what an earlier frame left, the same every frame.
            c = STALE;
            t = 0.7;
        } else {
            // Traced, the rays found darkness.
            c = float3(0.0, 0.0, 0.0);
            t = 0.5 + rnd(id.xy, seed + 9u);
        }
        noisy[id.xy] = c;
        hit[id.xy] = t;
    }
    // Smoothness a half; the world normal (0, 0, 1) as the title packs it.
    normals[id.xy] = float4(0.5, 0.0, 8.0 / 255.0, 128.0 / 255.0);
    depth[id.xy] = 0.5;
    // What the title's passes wrote this frame, everywhere.
#ifdef PACKED
    // (0.25 in each part: mantissa 256, exponent 14.)
    image[id.xy] = 256u | (256u << 9) | (256u << 18) | (14u << 27);
#else
    image[id.xy] = float3(TITLE, TITLE, TITLE);
#endif
}
#endif

#ifdef MEASURE
Texture2D<float3> noisy : register(t0);
#ifdef PACKED
Texture2D<uint> image : register(t1);
#else
Texture2D<float3> image : register(t1);
#endif
RWTexture2D<float4> stats : register(u0);
float3 at(uint2 p) {
#ifdef PACKED
    return unpack(image[p]);
#else
    return image[p];
#endif
}
bool titles(float3 c) { return all(abs(c - TITLE) < 1e-3); }
[RootSignature(MEASURE_ROOT)]
[numthreads(1, 1, 1)]
void measure() {
    uint w, h, fw, fh;
    noisy.GetDimensions(w, h);
    image.GetDimensions(fw, fh);
    // 0: what went in, over the traced texels well inside the upper part.
    float sum = 0.0, squares = 0.0, n = 0.0;
    for (uint y = 0; y < LOWER - 8; y++) for (uint x = 0; x < w; x++) {
        float3 c = noisy[uint2(x, y)];
        if (bad(c.r) || bad(c.g) || bad(c.b)) continue;
        float l = luma(c);
        sum += l; squares += l * l; n += 1.0;
    }
    stats[uint2(0, 0)] = float4(sum / n, squares / n - (sum / n) * (sum / n), n, luma(BASE));
    // 1: what came out there; 4: the steps between neighbouring pixels across the tiles' edges
    // (every 16 pixels) and inside them.
    float out_sum = 0.0, out_squares = 0.0, out_n = 0.0, not_finite = 0.0, kept = 0.0;
    float edge = 0.0, edges = 0.0, inner = 0.0, inners = 0.0;
    for (uint y2 = 0; y2 < 2 * (LOWER - 8); y2++) for (uint x2 = 0; x2 < fw; x2++) {
        float3 c = at(uint2(x2, y2));
        if (bad(c.r) || bad(c.g) || bad(c.b)) { not_finite += 1.0; continue; }
        if (titles(c)) kept += 1.0;
        float l = luma(c);
        out_sum += l; out_squares += l * l; out_n += 1.0;
        if (x2 > 0 && y2 >= 8) {
            float step = abs(l - luma(at(uint2(x2 - 1, y2))));
            if (x2 % 16 == 0) { edge += step; edges += 1.0; } else { inner += step; inners += 1.0; }
        }
    }
    float m = out_sum / max(out_n, 1.0);
    stats[uint2(1, 0)] = float4(m, out_squares / max(out_n, 1.0) - m * m, not_finite, kept);
    stats[uint2(4, 0)] = float4(edge / max(edges, 1.0), inner / max(inners, 1.0), edges, inners);
    // 2: the stale tiles below: pixels not the title's, the whole image not finite.
    // 3: the dark tiles below, a tile's height away from the lit part (the same plane, traced:
    // its light is their neighbours'): pixels left as the title's, and the brightest.
    float stale_written = 0.0, stale_n = 0.0, all_bad = 0.0, dark_kept = 0.0, dark_n = 0.0, dark_top = 0.0;
    for (uint y3 = 0; y3 < fh; y3++) for (uint x3 = 0; x3 < fw; x3++) {
        float3 c = at(uint2(x3, y3));
        if (bad(c.r) || bad(c.g) || bad(c.b)) { all_bad += 1.0; continue; }
        if (y3 < 2 * LOWER) continue;
        if (stale(uint2(x3, y3) / 2)) {
            stale_n += 1.0;
            if (!titles(c)) stale_written += 1.0;
        } else if (y3 >= 2 * (LOWER + 8)) {
            dark_n += 1.0;
            if (titles(c)) dark_kept += 1.0;
            else dark_top = max(dark_top, luma(c));
        }
    }
    stats[uint2(2, 0)] = float4(stale_written, stale_n, all_bad, 0.0);
    stats[uint2(3, 0)] = float4(dark_kept, dark_n, dark_top, 0.0);
}
#endif
"#;

fn device() -> ID3D12Device {
    // SAFETY: plain creations with out pointers of ours.
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).expect("a DXGI factory");
        let adapter: IDXGIAdapter = factory.EnumWarpAdapter().expect("the software adapter");
        let mut device: Option<ID3D12Device> = None;
        D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut device).expect("a device on the software adapter");
        device.expect("a device")
    }
}

fn texture(device: &ID3D12Device, size: [u32; 2], format: DXGI_FORMAT) -> ID3D12Resource {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(size[0]),
        Height: size[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, None, &mut made) }
        .expect("a texture");
    made.expect("a texture")
}

fn helper(device: &ID3D12Device, define: &str, packed: bool, entry: PCSTR) -> (ID3D12RootSignature, ID3D12PipelineState) {
    let packed = if packed { "#define PACKED\n" } else { "" };
    let code = crate::host::compile(&format!("#define {define}\n{packed}{HELPERS}"), entry, s!("cs_5_1")).expect(define);
    // SAFETY: the root signature is inside the code; plain creations.
    unsafe {
        let root: ID3D12RootSignature = device.CreateRootSignature(0, &code).expect("a root signature");
        let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
            ..Default::default()
        };
        let pso = device.CreateComputePipelineState(&desc).expect("a pipeline");
        (root, pso)
    }
}

fn views(device: &ID3D12Device, count: u32) -> ID3D12DescriptorHeap {
    // SAFETY: plain creation.
    unsafe {
        device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            NumDescriptors: count,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            NodeMask: 0,
        })
    }
    .expect("a descriptor heap")
}

/// The camera the test looks through: 60 degrees, 16:9, depth 1 at 0.1 and 0 at 1000.
fn camera() -> ([[f32; 4]; 4], [f32; 4]) {
    let (near, far) = (0.1f32, 1000.0f32);
    let sy = 1.0 / (30.0f32).to_radians().tan();
    let sx = sy * 9.0 / 16.0;
    let (a, b) = (near / (far - near), near * far / (far - near));
    ([[sx, 0.0, 0.0, 0.0], [0.0, sy, 0.0, 0.0], [0.0, 0.0, a, -1.0], [0.0, 0.0, b, 0.0]], [sx, sy, a, b])
}

/// Runs [`FRAMES`] frames and gives the texels of the helper's statistics. `guided`: with the
/// trace's hit distance (at the trace's size) and motion vectors (a texture of the title's kind
/// whose vectors count for nothing).
fn run(packed: bool, guided: bool) -> [[f32; 4]; STATS] {
    let device = device();
    let chain = Chain::make(&device).expect("the passes compile and their pipelines are made");
    let set = Set::make(&device, HALF).expect("our textures");
    let noisy = texture(&device, HALF, DXGI_FORMAT_R11G11B10_FLOAT);
    let normals = texture(&device, FULL, DXGI_FORMAT_R8G8B8A8_UNORM);
    let depth = texture(&device, FULL, DXGI_FORMAT_R32_FLOAT);
    let image_format = if packed { DXGI_FORMAT_R32_UINT } else { DXGI_FORMAT_R11G11B10_FLOAT };
    let image = texture(&device, FULL, image_format);
    let stats = texture(&device, [STATS as u32, 1], DXGI_FORMAT_R32G32B32A32_FLOAT);
    let hit = texture(&device, HALF, DXGI_FORMAT_R32_FLOAT);
    let vectors = texture(&device, FULL, DXGI_FORMAT_R16G16_FLOAT);
    let (fill_root, fill) = helper(&device, "FILL", packed, s!("fill"));
    let (measure_root, measure) = helper(&device, "MEASURE", packed, s!("measure"));
    let fill_views = views(&device, 5);
    let measure_views = views(&device, 3);
    let (to_clip, proj) = camera();
    let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
    let write = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    // SAFETY: plain D3D12 calls on objects made here, each used in the state its barriers put
    // it in; the list is run and waited for before anything it names is let go.
    unsafe {
        let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
        let at = |heap: &ID3D12DescriptorHeap, i: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: heap.GetCPUDescriptorHandleForHeapStart().ptr + i * step };
        for (i, (t, format)) in
            [
                (&noisy, DXGI_FORMAT_R11G11B10_FLOAT),
                (&normals, DXGI_FORMAT_R8G8B8A8_UNORM),
                (&depth, DXGI_FORMAT_R32_FLOAT),
                (&image, image_format),
                (&hit, DXGI_FORMAT_R32_FLOAT),
            ]
            .into_iter()
            .enumerate()
        {
            device.CreateUnorderedAccessView(Some(t), None::<&ID3D12Resource>, Some(&uav_desc(format)), at(&fill_views, i));
        }
        device.CreateShaderResourceView(Some(&noisy), Some(&srv_desc(DXGI_FORMAT_R11G11B10_FLOAT)), at(&measure_views, 0));
        device.CreateShaderResourceView(Some(&image), Some(&srv_desc(image_format)), at(&measure_views, 1));
        device.CreateUnorderedAccessView(Some(&stats), None::<&ID3D12Resource>, Some(&uav_desc(DXGI_FORMAT_R32G32B32A32_FLOAT)), at(&measure_views, 2));

        let queue: ID3D12CommandQueue =
            device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).expect("a queue");
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).expect("an allocator");
        let list: ID3D12GraphicsCommandList =
            device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None::<&ID3D12PipelineState>).expect("a list");
        let guides = [&noisy, &normals, &depth, &vectors, &hit];
        for frame in 0..FRAMES {
            list.SetDescriptorHeaps(&[Some(fill_views.clone())]);
            list.SetComputeRootSignature(&fill_root);
            list.SetPipelineState(&fill);
            list.SetComputeRoot32BitConstants(0, 4, [frame, 0u32, 0, 0].as_ptr().cast(), 0);
            list.SetComputeRootDescriptorTable(1, fill_views.GetGPUDescriptorHandleForHeapStart());
            list.Dispatch(FULL[0].div_ceil(8), FULL[1].div_ceil(8), 1);
            list.ResourceBarrier(&guides.map(|t| crate::host::transition(t, write, read)));
            let title = Title {
                noisy: Image { texture: &noisy, format: DXGI_FORMAT_R11G11B10_FLOAT },
                hit: guided.then_some((Image { texture: &hit, format: DXGI_FORMAT_R32_FLOAT }, HALF)),
                normals: Image { texture: &normals, format: DXGI_FORMAT_R8G8B8A8_UNORM },
                depth: Image { texture: &depth, format: DXGI_FORMAT_R32_FLOAT },
                motion: guided.then_some(Image { texture: &vectors, format: DXGI_FORMAT_R16G16_FLOAT }),
                output: Image { texture: &image, format: image_format },
                packed,
            };
            let numbers = Frame {
                view_to_prev_clip: to_clip,
                proj,
                full: FULL,
                motion_scale: [0.0; 2],
                reset: frame == 0,
                max_samples: 16,
                clip_weight: 0.7,
            };
            record(&device, &list, &chain, &set, &title, &numbers);
            list.ResourceBarrier(&guides.map(|t| crate::host::transition(t, read, write)));
        }
        list.ResourceBarrier(&[crate::host::transition(&noisy, write, read), crate::host::transition(&image, write, read)]);
        list.SetDescriptorHeaps(&[Some(measure_views.clone())]);
        list.SetComputeRootSignature(&measure_root);
        list.SetPipelineState(&measure);
        list.SetComputeRoot32BitConstants(0, 4, [0u32; 4].as_ptr().cast(), 0);
        list.SetComputeRootDescriptorTable(1, measure_views.GetGPUDescriptorHandleForHeapStart());
        list.Dispatch(1, 1, 1);
        // The statistics into memory the CPU reads.
        let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        let mut bytes = 0u64;
        device.GetCopyableFootprints(&stats.GetDesc(), 0, 1, 0, Some(&mut footprint), None, None, Some(&mut bytes));
        let buffer_desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut back: Option<ID3D12Resource> = None;
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
        device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &buffer_desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut back).expect("a buffer");
        let back = back.expect("a buffer");
        list.ResourceBarrier(&[crate::host::transition(&stats, write, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
        let from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&stats),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&back),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
        };
        list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
        list.Close().expect("the list closes");
        queue.ExecuteCommandLists(&[Some(list.cast().expect("a command list"))]);
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).expect("a fence");
        queue.Signal(&fence, 1).expect("a signal");
        let event = CreateEventW(None, false, false, None).expect("an event");
        fence.SetEventOnCompletion(1, event).expect("the fence's event");
        WaitForSingleObject(event, INFINITE);
        let _ = CloseHandle(event);
        device.GetDeviceRemovedReason().expect("the device still stands");
        let mut at: *mut std::ffi::c_void = std::ptr::null_mut();
        back.Map(0, None, Some(&mut at)).expect("the buffer maps");
        let mut out = [[0f32; 4]; STATS];
        std::ptr::copy_nonoverlapping(at.cast::<u8>().add(footprint.Offset as usize), out.as_mut_ptr().cast::<u8>(), STATS * 16);
        back.Unmap(0, None);
        out
    }
}

fn check(packed: bool, guided: bool) {
    let [input, output, stale, dark, steps] = run(packed, guided);
    let (in_mean, in_std, base) = (input[0], input[1].max(0.0).sqrt(), input[3]);
    let (out_mean, out_std, not_finite, kept) = (output[0], output[1].max(0.0).sqrt(), output[2], output[3]);
    let (stale_written, stale_pixels, bad_anywhere) = (stale[0], stale[1], stale[2]);
    let (dark_kept, dark_pixels, dark_top) = (dark[0], dark[1], dark[2]);
    let (edge_step, inner_step) = (steps[0], steps[1]);
    eprintln!(
        "own denoiser (packed {packed}, guided {guided}): in mean {in_mean:.4} std {in_std:.4} over {} texels; out mean {out_mean:.4} std {out_std:.4}; \
         not finite {not_finite}/{bad_anywhere}, left as the title's {kept}; stale tiles written {stale_written}/{stale_pixels}; \
         dark tiles left {dark_kept}/{dark_pixels}, brightest {dark_top:.5}; step across tile edges {edge_step:.5}, inside {inner_step:.5}",
        input[2]
    );
    // The test's own images are what it means them to be.
    assert!(input[2] > 1000.0 && (in_mean - base).abs() < 0.05 * base, "the noisy input is not the light meant: mean {in_mean}, base {base}");
    assert!(in_std > 0.3 * base, "the input is not noisy: {in_std}");
    assert!(stale_pixels > 1000.0 && dark_pixels > 1000.0 && steps[2] > 500.0);
    // Finite everywhere, though the input has texels that are not numbers.
    assert_eq!(bad_anywhere, 0.0, "the output has values that are not finite");
    // Written where the light is, and smoother than what went in, at about its brightness. A
    // traced texel is known by its values moving; without the hit distance only its light, a few
    // bits a channel, says so, and once in a while repeats twice running: such a texel's pixels
    // keep the title's value for the frame. With the hit distance (as the game runs) none may.
    let lit = (FULL[0] * 2 * (40 - 8)) as f32;
    if guided {
        assert_eq!(kept, 0.0, "pixels with a reflection kept the title's value");
    } else {
        assert!(kept < 0.005 * lit, "pixels with a reflection kept the title's value: {kept} of {lit}");
    }
    assert!(out_std < 0.4 * in_std, "the output is not smoother than the input: {out_std} against {in_std}");
    assert!((out_mean - base).abs() < 0.25 * base, "the output's brightness is off: {out_mean} against {base}");
    // The blocks of the first game run: a texel whose trace textures stand still (no ray went
    // there this frame) is not written, whatever light and length they hold; its pixels keep the
    // title's value, though the plane is one surface with the traced texels around.
    assert_eq!(stale_written, 0.0, "pixels of untraced (stale) tiles were written: blocks of the layer's light over the title's");
    // No step at the edges of the title's tiles (16 pixels, a group of the passes) where the
    // whole plane is traced alike.
    assert!(edge_step < 1.5 * inner_step + 1e-4, "a step at the tiles' edges: {edge_step} against {inner_step} inside them");
    if guided {
        // Traced dark (a new length each frame, no light): written, and black; the bright stale
        // tiles beside them on the same plane are no neighbours of theirs.
        assert_eq!(dark_kept, 0.0, "pixels whose rays found darkness kept the title's value");
        assert!(dark_top < 0.02 * base, "the stale tiles' light leaked into the traced dark ones: {dark_top}");
    } else {
        // Without the hit distance a texel that stays black is not known to be traced: left.
        assert_eq!(dark_kept, dark_pixels, "black texels whose values stand still were written");
    }
}

#[test]
fn the_passes_clean_a_noisy_reflection() {
    check(false, false);
}

#[test]
fn with_the_titles_hit_distance_and_motion_vectors() {
    check(false, true);
}

#[test]
fn the_packed_light_is_written_in_its_packing() {
    check(true, false);
}

/// As the game runs it: the packed light, with the trace's hit distance.
#[test]
fn the_packed_light_with_the_titles_guides() {
    check(true, true);
}

/// The constants' last word says how many frames of the trace's own history there are.
#[test]
fn the_constants_carry_the_traces_history() {
    let device = device();
    let noisy = texture(&device, HALF, DXGI_FORMAT_R11G11B10_FLOAT);
    let title = Title {
        noisy: Image { texture: &noisy, format: DXGI_FORMAT_R11G11B10_FLOAT },
        hit: Some((Image { texture: &noisy, format: DXGI_FORMAT_R11G11B10_FLOAT }, [64, 36])),
        normals: Image { texture: &noisy, format: DXGI_FORMAT_R11G11B10_FLOAT },
        depth: Image { texture: &noisy, format: DXGI_FORMAT_R11G11B10_FLOAT },
        motion: None,
        output: Image { texture: &noisy, format: DXGI_FORMAT_R11G11B10_FLOAT },
        packed: false,
    };
    let (to_clip, proj) = camera();
    let frame = Frame { view_to_prev_clip: to_clip, proj, full: FULL, motion_scale: [0.0; 2], reset: true, max_samples: 16, clip_weight: 0.7 };
    let w = frame.words(HALF, &title, 2);
    assert_eq!((w[20], w[21], w[22], w[23]), (HALF[0], HALF[1], FULL[0], FULL[1]));
    assert_eq!(w[26], RESET | HIT);
    assert_eq!((w[29], w[30], w[31]), (64, 36, 2));
}

#[test]
fn every_pass_has_the_fidelityfx_code_it_runs() {
    for pass in Pass::ALL {
        let text = source(pass);
        assert!(!text.contains("FFX_PASSES_GO_HERE") && !text.contains("#include") && !text.contains("0b111"), "{pass:?}");
        let ffx = matches!(pass, Pass::Reproject | Pass::Prefilter | Pass::Resolve);
        assert_eq!(text.contains("Advanced Micro Devices"), ffx, "{pass:?}: AMD's notice goes with AMD's code");
    }
    assert!(source(Pass::Reproject).contains("void FFX_DNSR_Reflections_Reproject("));
    assert!(source(Pass::Prefilter).contains("void FFX_DNSR_Reflections_Prefilter("));
    assert!(source(Pass::Resolve).contains("void FFX_DNSR_Reflections_ResolveTemporal("));
    // The one literal set right is where it was.
    assert!(FFX_COMMON.contains("~0b111") && header(FFX_COMMON).contains("~7u"));
}

/// The vendored headers are the published files, byte for byte (FidelityFX Denoiser 1.2, commit
/// d7dfecbabe7b9523b14e7b067216e06b86e8d189): each one's length and FNV-1a. `.gitattributes`
/// keeps their line ends as published.
#[test]
fn the_vendored_headers_are_unchanged() {
    let fnv = |text: &str| text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    let files = [
        ("common", FFX_COMMON, 6431, 0xe78f932e013f7154),
        ("config", FFX_CONFIG, 2203, 0xa1496b771afa0cc6),
        ("prefilter", FFX_PREFILTER, 8886, 0x869871aa9d5d465a),
        ("reproject", FFX_REPROJECT, 22868, 0x6debe449a95b304a),
        ("resolve_temporal", FFX_RESOLVE, 8121, 0xa92244864d24dc37),
    ];
    for (name, text, len, hash) in files {
        assert_eq!((text.len(), fnv(text)), (len, hash), "ffx_denoiser_reflections_{name}.h is not the published file");
    }
}

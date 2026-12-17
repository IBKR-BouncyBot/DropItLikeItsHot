//! The reflection denoiser's passes on the card: their shaders, their own textures (this frame's
//! and the history) and the recording of one frame into a command list. Works on a plain device
//! and list, so a test runs it without the game ([`tests`]).
//!
//! Version 2: every pass at the render size, the size of the title's reflection image (as the
//! title's own resolve works, with a history of that size), and the pixels written exactly those
//! the title's resolve wrote this frame:
//! 0. `snapshot` (ours, recorded right before the title's resolve, [`record_snapshot`]): the
//!    image's bits, kept to tell which pixels the resolve writes.
//! 1. `prepare` (ours): which pixels the title wrote (their bits changed), the trace's rays spread
//!    to the pixels by the G-buffer's depth and normals, and the guides into our own textures:
//!    radiance with ray length, world normal with roughness (zero at a pixel the title did not
//!    write: no neighbour, no history), depth, motion.
//! 2. `reproject`, 3. `prefilter`, 4. `resolve`: the reflection passes of AMD's FidelityFX
//!    Denoiser 1.2 (MIT, `third-party/ffx-denoiser/`, the files unchanged): the history fetched
//!    by the surface's motion or by the reflected point's (from the hit distance), a spatial
//!    filter led by the variance, and the blend with the clipped history.
//! 5. `output` (ours): the result into the title's reflection image in its own format, at the
//!    pixels the title wrote this frame and no others.
//!
//! The shaders are compiled like the layer's others, by the system's compiler from source in the
//! program ([`source`]): `reflections.hlsl` with a pass's FidelityFX header in its middle.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{PCSTR, s};

const OURS: &str = include_str!("reflections.hlsl");
const FFX_CONFIG: &str = include_str!("../../../../third-party/ffx-denoiser/ffx_denoiser_reflections_config.h");
const FFX_COMMON: &str = include_str!("../../../../third-party/ffx-denoiser/ffx_denoiser_reflections_common.h");
const FFX_REPROJECT: &str = include_str!("../../../../third-party/ffx-denoiser/ffx_denoiser_reflections_reproject.h");
const FFX_PREFILTER: &str = include_str!("../../../../third-party/ffx-denoiser/ffx_denoiser_reflections_prefilter.h");
const FFX_RESOLVE: &str = include_str!("../../../../third-party/ffx-denoiser/ffx_denoiser_reflections_resolve_temporal.h");

/// Shader resources, then unordered access views, of a pass's table.
const SRVS: usize = 9;
const UAVS: usize = 5;
const VIEWS: usize = SRVS + UAVS;
/// The most passes one recording holds (the frame's: prepare to output).
const STEPS: usize = 5;
/// Descriptor heaps in turn, one a recording (two a frame): none is written again while a frame
/// in flight reads it.
const HEAPS: usize = 16;
const GROUP: u32 = 8;

const ROOT: &str = "RootConstants(num32BitConstants=32, b0), DescriptorTable(SRV(t0, numDescriptors=9), UAV(u0, numDescriptors=5)), \
                    StaticSampler(s0, filter=FILTER_MIN_MAG_LINEAR_MIP_POINT, addressU=TEXTURE_ADDRESS_CLAMP, addressV=TEXTURE_ADDRESS_CLAMP, \
                    addressW=TEXTURE_ADDRESS_CLAMP)";

/// Where `reflections.hlsl` takes the FidelityFX code.
const FFX_AT: &str = "\nFFX_PASSES_GO_HERE\n";

/// What the system's compiler (FXC) does not take of the FidelityFX headers, which were written
/// for the newer one, set right around them without changing the files: `sample` is a keyword
/// there (a variable's name in the headers), and the minimum-precision types cannot be compiled
/// with strict float rules (which keep the headers' NaN tests), so they are plain floats.
const FFX_BEFORE: &str = "#define sample ffx_sample_\n#define min16float float\n#define min16float2 float2\n\
                          #define min16float3 float3\n#define min16float4 float4\n";
const FFX_AFTER: &str = "#undef sample\n#undef min16float\n#undef min16float2\n#undef min16float3\n#undef min16float4\n";

/// A FidelityFX header as it goes into a pass: without its `#include` lines (the files are put
/// one after the other here) and with its one binary literal, which FXC does not read, in
/// decimal.
fn header(text: &str) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim_start().starts_with("#include")).collect();
    lines.join("\n").replace("~0b111", "~7u")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pass {
    Snapshot,
    Prepare,
    Reproject,
    Prefilter,
    Resolve,
    Output,
    /// The three that touch the title's image, for its packed light (R32_UINT).
    SnapshotPacked,
    PreparePacked,
    OutputPacked,
}

impl Pass {
    const ALL: [Pass; 9] = [
        Pass::Snapshot,
        Pass::Prepare,
        Pass::Reproject,
        Pass::Prefilter,
        Pass::Resolve,
        Pass::Output,
        Pass::SnapshotPacked,
        Pass::PreparePacked,
        Pass::OutputPacked,
    ];

    fn entry(self) -> PCSTR {
        match self {
            Pass::Snapshot | Pass::SnapshotPacked => s!("snapshot"),
            Pass::Prepare | Pass::PreparePacked => s!("prepare"),
            Pass::Reproject => s!("reproject"),
            Pass::Prefilter => s!("prefilter"),
            Pass::Resolve => s!("resolve"),
            Pass::Output | Pass::OutputPacked => s!("output"),
        }
    }

    /// The pass for an image in the packed light (`packed`) or not.
    fn for_image(self, packed: bool) -> Pass {
        match (self, packed) {
            (Pass::Snapshot, true) => Pass::SnapshotPacked,
            (Pass::Prepare, true) => Pass::PreparePacked,
            (Pass::Output, true) => Pass::OutputPacked,
            (pass, _) => pass,
        }
    }
}

/// A pass's whole source.
fn source(pass: Pass) -> String {
    let (defines, ffx) = match pass {
        Pass::Snapshot => ("#define PASS_SNAPSHOT\n", None),
        Pass::SnapshotPacked => ("#define PASS_SNAPSHOT\n#define IMAGE_PACKED\n", None),
        Pass::Prepare => ("#define PASS_PREPARE\n", None),
        Pass::PreparePacked => ("#define PASS_PREPARE\n#define IMAGE_PACKED\n", None),
        // (These two estimate a neighbourhood: the define their own `#include` lines stood behind.)
        Pass::Reproject => ("#define PASS_REPROJECT\n", Some((FFX_REPROJECT, true))),
        Pass::Prefilter => ("#define PASS_PREFILTER\n", Some((FFX_PREFILTER, false))),
        Pass::Resolve => ("#define PASS_RESOLVE\n", Some((FFX_RESOLVE, true))),
        Pass::Output => ("#define PASS_OUTPUT\n", None),
        Pass::OutputPacked => ("#define PASS_OUTPUT\n#define IMAGE_PACKED\n", None),
    };
    let ffx = ffx.map_or(String::new(), |(pass, estimates)| {
        let estimates = if estimates { "#define FFX_DNSR_REFLECTIONS_ESTIMATES_LOCAL_NEIGHBORHOOD\n" } else { "" };
        format!("{FFX_BEFORE}{estimates}{}\n{}\n{}\n{FFX_AFTER}", header(FFX_CONFIG), header(FFX_COMMON), header(pass))
    });
    format!("{defines}#define LARP_DENOISE_ROOT \"{ROOT}\"\n{}", OURS.replace(FFX_AT, &format!("\n{ffx}\n")))
}

/// Compiles a pass with the system's compiler, as `crate::host::compile` but with strict float
/// rules: without them the compiler takes NaN tests out.
fn compile(pass: Pass) -> windows::core::Result<Vec<u8>> {
    use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_IEEE_STRICTNESS, D3DCompile};
    use windows::Win32::Graphics::Direct3D::ID3DBlob;
    let source = source(pass);
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    // SAFETY: the source and names live through the call; the out pointers are ours.
    let compiled = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            s!("larp-denoise"),
            None,
            None,
            pass.entry(),
            s!("cs_5_1"),
            D3DCOMPILE_IEEE_STRICTNESS,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if let Err(e) = compiled {
        if let Some(errors) = errors {
            // SAFETY: the blob's own bytes.
            let text = unsafe { std::slice::from_raw_parts(errors.GetBufferPointer().cast::<u8>(), errors.GetBufferSize()) };
            tracing::warn!(?pass, "own denoiser: a pass did not compile: {}", String::from_utf8_lossy(text));
        }
        return Err(e);
    }
    let code = code.ok_or_else(windows::core::Error::empty)?;
    // SAFETY: the blob's own bytes.
    Ok(unsafe { std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize()) }.to_vec())
}

/// The compiled passes and the descriptor heaps they are bound through.
pub(crate) struct Chain {
    root: ID3D12RootSignature,
    pipelines: [ID3D12PipelineState; 9],
    heaps: Vec<ID3D12DescriptorHeap>,
    next_heap: AtomicUsize,
    step: usize,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Chain {}
// SAFETY: as above.
unsafe impl Sync for Chain {}

impl Chain {
    pub(crate) fn make(device: &ID3D12Device) -> windows::core::Result<Chain> {
        let mut root: Option<ID3D12RootSignature> = None;
        let mut pipelines = Vec::with_capacity(Pass::ALL.len());
        for pass in Pass::ALL {
            let code = compile(pass)?;
            // SAFETY: the root signature is inside the code; plain creations.
            unsafe {
                if root.is_none() {
                    root = Some(device.CreateRootSignature(0, &code)?);
                }
                let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                };
                pipelines.push(device.CreateComputePipelineState::<ID3D12PipelineState>(&desc)?);
            }
        }
        let mut heaps = Vec::with_capacity(HEAPS);
        for _ in 0..HEAPS {
            // SAFETY: plain creation.
            heaps.push(unsafe {
                device.CreateDescriptorHeap::<ID3D12DescriptorHeap>(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: (STEPS * VIEWS) as u32,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
            }?);
        }
        // SAFETY: a plain query.
        let step = unsafe { device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) } as usize;
        let pipelines: [ID3D12PipelineState; 9] = pipelines.try_into().map_err(|_| windows::core::Error::empty())?;
        Ok(Chain { root: root.ok_or_else(windows::core::Error::empty)?, pipelines, heaps, next_heap: AtomicUsize::new(0), step })
    }

    fn pipeline(&self, pass: Pass) -> &ID3D12PipelineState {
        &self.pipelines[Pass::ALL.iter().position(|p| *p == pass).unwrap_or(0)]
    }
}

/// The state our textures rest in between passes.
const READ: D3D12_RESOURCE_STATES = crate::rrdecode::READ;

/// Our textures for one render size: this frame's and the last frame's. Every list that names
/// them holds a share until it has run.
pub(crate) struct Set {
    pub(crate) size: [u32; 2],
    /// The title's image's bits right before its resolve ([`record_snapshot`]).
    before: ID3D12Resource,
    /// Radiance with the ray's length; the motion as the passes take it.
    input: ID3D12Resource,
    motion: ID3D12Resource,
    reprojected: ID3D12Resource,
    variance: ID3D12Resource,
    /// The mean radiance of each 8 x 8 pixels.
    average: ID3D12Resource,
    prefiltered: ID3D12Resource,
    /// In turn, this frame's and the last frame's: resolved radiance with variance, world normal
    /// with roughness (zero where the title did not write the pixel), depth, sample counts.
    history: [ID3D12Resource; 2],
    guide: [ID3D12Resource; 2],
    depth: [ID3D12Resource; 2],
    samples: [ID3D12Resource; 2],
    /// Which of each two is this frame's.
    turn: AtomicUsize,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Set {}
// SAFETY: as above.
unsafe impl Sync for Set {}

impl Set {
    pub(crate) fn make(device: &ID3D12Device, size: [u32; 2]) -> Result<Set, &'static str> {
        let make = |size: [u32; 2], format| crate::rrdecode::output(device, size, format);
        let (colour, one) = (DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16_FLOAT);
        Ok(Set {
            size,
            before: make(size, DXGI_FORMAT_R32G32_UINT)?,
            input: make(size, colour)?,
            motion: make(size, DXGI_FORMAT_R16G16_FLOAT)?,
            reprojected: make(size, colour)?,
            variance: make(size, one)?,
            average: make(size.map(|n| n.div_ceil(GROUP)), colour)?,
            prefiltered: make(size, colour)?,
            history: [make(size, colour)?, make(size, colour)?],
            guide: [make(size, colour)?, make(size, colour)?],
            depth: [make(size, DXGI_FORMAT_R32_FLOAT)?, make(size, DXGI_FORMAT_R32_FLOAT)?],
            samples: [make(size, one)?, make(size, one)?],
            turn: AtomicUsize::new(0),
        })
    }
}

/// A texture of the title's and the format it is viewed in.
#[derive(Clone, Copy)]
pub(crate) struct Image<'a> {
    pub texture: &'a ID3D12Resource,
    pub format: DXGI_FORMAT,
}

/// The title's images of a frame. All are in a layout that holds the use: shader resources but
/// the output, which is under unordered access.
pub(crate) struct Title<'a> {
    /// The traced radiance at the trace's size.
    pub noisy: Image<'a>,
    /// The rays' lengths and the texture's size.
    pub hit: Option<(Image<'a>, [u32; 2])>,
    /// The G-buffer's normals with smoothness, depth and motion vectors, at the render size.
    pub normals: Image<'a>,
    pub depth: Image<'a>,
    pub motion: Option<Image<'a>>,
    /// The reflection image the title's later passes read, at the render size.
    pub output: Image<'a>,
    /// The output is the title's packed light (R32_UINT), not R11G11B10_FLOAT.
    pub packed: bool,
}

/// A frame's numbers.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frame {
    /// This frame's camera space (row vectors) to the last frame's clip space.
    pub view_to_prev_clip: [[f32; 4]; 4],
    /// The projection: clip = (x * p[0], y * p[1], z * p[2] + p[3], -z).
    pub proj: [f32; 4],
    /// The trace's size (the noisy radiance's).
    pub trace: [u32; 2],
    /// The title's motion vector times this is the offset to the last frame's uv.
    pub motion_scale: [f32; 2],
    /// No history is read (the first frame, a cut, a gap).
    pub reset: bool,
    /// The most frames a pixel's history counts for.
    pub max_samples: u32,
    /// How wide the history is clipped around the frame's neighbourhood.
    pub clip_weight: f32,
}

const RESET: u32 = 1;
const MOTION: u32 = 2;
const HIT: u32 = 4;

/// The constants of a pass that reads only the render size: the snapshot's.
fn size_words(size: [u32; 2]) -> [u32; 32] {
    let mut w = [0u32; 32];
    (w[20], w[21]) = (size[0], size[1]);
    w
}

impl Frame {
    /// The passes' 32 constants, as `reflections.hlsl` declares them; `size` the render size.
    fn words(&self, size: [u32; 2], title: &Title) -> [u32; 32] {
        let mut w = size_words(size);
        for (to, v) in w.iter_mut().zip(self.view_to_prev_clip.iter().flatten().chain(&self.proj)) {
            *to = v.to_bits();
        }
        (w[22], w[23]) = (self.trace[0], self.trace[1]);
        (w[24], w[25]) = (self.motion_scale[0].to_bits(), self.motion_scale[1].to_bits());
        w[26] = if self.reset { RESET } else { 0 } | if title.motion.is_some() { MOTION } else { 0 } | if title.hit.is_some() { HIT } else { 0 };
        w[27] = self.max_samples;
        w[28] = self.clip_weight.to_bits();
        let hit = title.hit.as_ref().map_or([1, 1], |h| h.1);
        (w[29], w[30]) = (hit[0], hit[1]);
        w
    }
}

fn srv_desc(format: DXGI_FORMAT) -> D3D12_SHADER_RESOURCE_VIEW_DESC {
    D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
    }
}

fn uav_desc(format: DXGI_FORMAT) -> D3D12_UNORDERED_ACCESS_VIEW_DESC {
    D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 } },
    }
}

/// A texture of ours with the format it was made in.
fn own(texture: &ID3D12Resource) -> Image<'_> {
    // SAFETY: a plain query of a live texture.
    Image { texture, format: unsafe { texture.GetDesc() }.Format }
}

/// What a pass has at one of its `u` registers.
#[derive(Clone, Copy)]
enum Uav<'a> {
    /// A texture of ours: from its resting state to unordered access and back around the pass.
    Ours(&'a ID3D12Resource),
    /// The title's reflection image, which stays under unordered access.
    Title(Image<'a>),
}

/// One pass of a recording: its pipeline, what it reads (in the order of its `t` registers;
/// `None` a register left empty) and what it writes (its `u` registers).
struct Step<'a> {
    pass: Pass,
    reads: Vec<Option<Image<'a>>>,
    writes: Vec<Uav<'a>>,
}

/// Records `steps` into `list`, each over the render size `size`, with the constants `words`.
/// Leaves the list's descriptor heaps, compute root signature and pipeline ours.
fn record_steps(device: &ID3D12Device, list: &ID3D12GraphicsCommandList, chain: &Chain, size: [u32; 2], words: &[u32; 32], steps: &[Step]) {
    let heap = &chain.heaps[chain.next_heap.fetch_add(1, Relaxed) % HEAPS];
    // (Every pass is ordered after what came before it, the title's own work on its image too.)
    let any = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
    // SAFETY: an open list; views of live textures in a heap taken in turn; our textures go from
    // their resting state to unordered access and back around the pass that writes them; the
    // title's are in layouts that hold their use (the caller's word).
    unsafe {
        let cpu = heap.GetCPUDescriptorHandleForHeapStart();
        let gpu = heap.GetGPUDescriptorHandleForHeapStart();
        list.SetDescriptorHeaps(&[Some(heap.clone())]);
        list.SetComputeRootSignature(&chain.root);
        list.SetComputeRoot32BitConstants(0, 32, words.as_ptr().cast(), 0);
        for (k, step) in steps.iter().take(STEPS).enumerate() {
            let at = |i: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + (k * VIEWS + i) * chain.step };
            for i in 0..SRVS {
                match step.reads.get(i).copied().flatten() {
                    Some(image) => device.CreateShaderResourceView(Some(image.texture), Some(&srv_desc(image.format)), at(i)),
                    // (An empty register: a null view, which reads as zero.)
                    None => device.CreateShaderResourceView(None::<&ID3D12Resource>, Some(&srv_desc(DXGI_FORMAT_R8G8B8A8_UNORM)), at(i)),
                }
            }
            for j in 0..UAVS {
                let image = step.writes.get(j).map(|w| match *w {
                    Uav::Ours(texture) => own(texture),
                    Uav::Title(image) => image,
                });
                match image {
                    Some(image) => {
                        device.CreateUnorderedAccessView(Some(image.texture), None::<&ID3D12Resource>, Some(&uav_desc(image.format)), at(SRVS + j))
                    }
                    None => device.CreateUnorderedAccessView(
                        None::<&ID3D12Resource>,
                        None::<&ID3D12Resource>,
                        Some(&uav_desc(DXGI_FORMAT_R8G8B8A8_UNORM)),
                        at(SRVS + j),
                    ),
                }
            }
            let ours = || {
                step.writes.iter().filter_map(|w| match w {
                    Uav::Ours(texture) => Some(*texture),
                    Uav::Title(_) => None,
                })
            };
            let mut before: Vec<_> = ours().map(|w| crate::host::transition(w, READ, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)).collect();
            before.push(any.clone());
            list.ResourceBarrier(&before);
            list.SetPipelineState(chain.pipeline(step.pass));
            list.SetComputeRootDescriptorTable(1, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: gpu.ptr + (k * VIEWS * chain.step) as u64 });
            list.Dispatch(size[0].div_ceil(GROUP), size[1].div_ceil(GROUP), 1);
            let mut after: Vec<_> = ours().map(|w| crate::host::transition(w, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, READ)).collect();
            after.push(any.clone());
            list.ResourceBarrier(&after);
        }
    }
}

/// Records the snapshot into `list` (open, of the graphics queue's kind) right before the
/// title's resolve: the bits of `image` (the title's reflection image, under unordered access, at
/// the set's size; `packed`: the title's packed light) into the set's own texture. Leaves the
/// list's descriptor heaps, compute root signature and pipeline ours, as [`record`].
pub(crate) fn record_snapshot(device: &ID3D12Device, list: &ID3D12GraphicsCommandList, chain: &Chain, set: &Set, image: Image, packed: bool) {
    let step = Step { pass: Pass::Snapshot.for_image(packed), reads: Vec::new(), writes: vec![Uav::Title(image), Uav::Ours(&set.before)] };
    record_steps(device, list, chain, set.size, &size_words(set.size), &[step]);
}

/// Records the frame's passes into `list` (open, of the graphics queue's kind), right after the
/// title's resolve and after [`record_snapshot`] before it. Leaves the list's descriptor heaps,
/// compute root signature and pipeline ours; the caller sets the title's again and keeps `set`
/// alive until the list has run (the chain lives as long as the program).
pub(crate) fn record(device: &ID3D12Device, list: &ID3D12GraphicsCommandList, chain: &Chain, set: &Set, title: &Title, frame: &Frame) {
    let now = set.turn.fetch_xor(1, Relaxed) & 1;
    let last = now ^ 1;
    let words = frame.words(set.size, title);
    let (o, t) = (own, Some::<Image>);
    let steps = [
        Step {
            pass: Pass::Prepare.for_image(title.packed),
            reads: vec![t(title.noisy), title.hit.map(|h| h.0), t(title.normals), t(title.depth), title.motion, t(o(&set.before))],
            writes: vec![
                Uav::Ours(&set.input),
                Uav::Ours(&set.guide[now]),
                Uav::Ours(&set.depth[now]),
                Uav::Ours(&set.motion),
                Uav::Title(title.output),
            ],
        },
        Step {
            pass: Pass::Reproject,
            reads: [&set.input, &set.guide[now], &set.depth[now], &set.motion, &set.history[last], &set.guide[last], &set.depth[last], &set.samples[last]]
                .map(|x| t(o(x)))
                .to_vec(),
            writes: vec![Uav::Ours(&set.reprojected), Uav::Ours(&set.variance), Uav::Ours(&set.samples[now]), Uav::Ours(&set.average)],
        },
        Step {
            pass: Pass::Prefilter,
            reads: [&set.input, &set.guide[now], &set.depth[now], &set.variance, &set.average].map(|x| t(o(x))).to_vec(),
            writes: vec![Uav::Ours(&set.prefiltered)],
        },
        Step {
            pass: Pass::Resolve,
            reads: [&set.prefiltered, &set.reprojected, &set.samples[now], &set.average, &set.guide[now]].map(|x| t(o(x))).to_vec(),
            writes: vec![Uav::Ours(&set.history[now])],
        },
        Step {
            pass: Pass::Output.for_image(title.packed),
            reads: vec![t(o(&set.history[now])), t(o(&set.before))],
            writes: vec![Uav::Title(title.output)],
        },
    ];
    record_steps(device, list, chain, set.size, &words, &steps);
}

#[cfg(test)]
mod tests;

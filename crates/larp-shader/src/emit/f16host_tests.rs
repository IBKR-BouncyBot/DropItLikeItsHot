//! `LARP_F16_HOST_ROUND`'s proof on the card: the host's own f32 -> half conversion against the
//! emulation's round to nearest even (`Lower::f16_bits`), for every f32. D3D does not fix how
//! that conversion rounds, so the switch is exact only on a card (and driver) where this
//! passes. `f16host_prove.hlsl` does the work on the GPU; it is compiled by a `dxc` that signs
//! (the Windows SDK's, beside its `dxil.dll`; `LARP_DXC` names another) in each f32 denormal
//! mode, since the translation declares none (the driver's choice).
//!
//! `cargo test -p larp-shader --release f16host -- --ignored --nocapture`

use std::path::PathBuf;

use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;

fn dxc() -> Option<PathBuf> {
    if let Some(p) = dilih_core::env::var_os("LARP_DXC") {
        return Some(p.into());
    }
    let kits = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut found: Vec<PathBuf> = std::fs::read_dir(&kits)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path().join(r"x64\dxc.exe"))
        .filter(|p| p.exists() && p.with_file_name("dxil.dll").exists())
        .collect();
    found.sort();
    found.pop()
}

fn compile(denorm: Option<&str>) -> Vec<u8> {
    let dxc = dxc().expect("no dxc that signs (Windows SDK, or LARP_DXC)");
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/emit/f16host_prove.hlsl");
    let out = std::env::temp_dir().join(format!("larp-f16host-{}-{}.cso", std::process::id(), denorm.unwrap_or("any")));
    let mut cmd = std::process::Command::new(dxc);
    cmd.args(["-T", "cs_6_6", "-E", "main", "-enable-16bit-types"]);
    if let Some(d) = denorm {
        cmd.args(["-denorm", d]);
    }
    let status = cmd.arg("-Fo").arg(&out).arg(&src).status().expect("dxc runs");
    assert!(status.success(), "dxc failed");
    let bytes = std::fs::read(&out).expect("dxc's output");
    let _ = std::fs::remove_file(&out);
    bytes
}

struct Gpu {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    root: ID3D12RootSignature,
    name: String,
}

fn gpu() -> Gpu {
    // SAFETY: plain D3D12/DXGI calls with valid descriptions and out pointers.
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap();
        let mut device: Option<ID3D12Device> = None;
        D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).unwrap();
        let device = device.unwrap();
        let adapter: IDXGIAdapter1 = factory.EnumAdapterByLuid(device.GetAdapterLuid()).unwrap();
        let desc = adapter.GetDesc1().unwrap();
        let name = String::from_utf16_lossy(&desc.Description).trim_end_matches('\0').to_owned();
        let mut o4 = D3D12_FEATURE_DATA_D3D12_OPTIONS4::default();
        device
            .CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS4, (&raw mut o4).cast(), size_of_val(&o4) as u32)
            .unwrap();
        assert!(o4.Native16BitShaderOpsSupported.as_bool(), "{name}: no native 16-bit shader operations");
        let queue: ID3D12CommandQueue = device
            .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
            .unwrap();
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 2 },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 0, RegisterSpace: 0 },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            ..Default::default()
        };
        let mut blob = None;
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
        let blob = blob.unwrap();
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes).unwrap();
        Gpu { device, queue, root, name }
    }
}

fn buffer(device: &ID3D12Device, bytes: u64, heap: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
    let props = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: if heap == D3D12_HEAP_TYPE_DEFAULT {
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
        } else {
            D3D12_RESOURCE_FLAG_NONE
        },
        ..Default::default()
    };
    let mut r: Option<ID3D12Resource> = None;
    // SAFETY: valid descriptions and out pointer.
    unsafe { device.CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut r) }.unwrap();
    r.unwrap()
}

/// Runs the proof shader: `(base, mode)` per dispatch of `groups` groups, in order; the
/// buffer's first `words` dwords after.
fn run(g: &Gpu, cso: &[u8], dispatches: &[(u32, u32)], groups: u32, words: usize) -> Vec<u32> {
    // SAFETY: D3D12 calls on live objects; everything the list uses outlives its execution
    // (waited for below).
    unsafe {
        let d = &g.device;
        let pso: ID3D12PipelineState = d
            .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&g.root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: cso.as_ptr().cast(), BytecodeLength: cso.len() },
                ..Default::default()
            })
            .unwrap();
        let bytes = (words * 4) as u64;
        let out = buffer(d, bytes, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COPY_DEST);
        let zero = buffer(d, bytes, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
        let mut p = std::ptr::null_mut();
        zero.Map(0, None, Some(&mut p)).unwrap();
        std::ptr::write_bytes(p.cast::<u8>(), 0, bytes as usize);
        zero.Unmap(0, None);
        let back = buffer(d, bytes, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
        let alloc: ID3D12CommandAllocator = d.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
        let list: ID3D12GraphicsCommandList = d.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).unwrap();
        let barrier = |from, to| D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                    pResource: std::mem::transmute_copy(&out),
                    Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                    StateBefore: from,
                    StateAfter: to,
                }),
            },
        };
        list.CopyBufferRegion(&out, 0, &zero, 0, bytes);
        list.ResourceBarrier(&[barrier(D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
        list.SetComputeRootSignature(&g.root);
        list.SetPipelineState(&pso);
        list.SetComputeRootUnorderedAccessView(1, out.GetGPUVirtualAddress());
        for &(base, mode) in dispatches {
            list.SetComputeRoot32BitConstants(0, 2, [base, mode].as_ptr().cast(), 0);
            list.Dispatch(groups, 1, 1);
            let uav = D3D12_RESOURCE_BARRIER {
                Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                Anonymous: D3D12_RESOURCE_BARRIER_0 {
                    UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER { pResource: std::mem::transmute_copy(&out) }),
                },
            };
            list.ResourceBarrier(&[uav]);
        }
        list.ResourceBarrier(&[barrier(D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
        list.CopyBufferRegion(&back, 0, &out, 0, bytes);
        list.Close().unwrap();
        g.queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
        let fence: ID3D12Fence = d.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        g.queue.Signal(&fence, 1).unwrap();
        let start = std::time::Instant::now();
        while fence.GetCompletedValue() < 1 {
            d.GetDeviceRemovedReason().unwrap();
            assert!(start.elapsed().as_secs() < 300, "the dispatches did not complete");
            std::thread::yield_now();
        }
        let mut p = std::ptr::null_mut();
        back.Map(0, None, Some(&mut p)).unwrap();
        let v = std::slice::from_raw_parts(p.cast::<u32>(), words).to_vec();
        back.Unmap(0, None);
        v
    }
}

/// The emulation's port in the shader equals the Rust model (`f16native::model::emulated`,
/// itself proven equal to the emitted emulation) on every input around each power of two's
/// boundaries, the half range's edges, infinities and NaNs.
fn port_matches_model(g: &Gpu, cso: &[u8]) {
    let mut bases: Vec<u32> = Vec::new();
    for e in 0..256u32 {
        for sign in [0, 0x8000_0000] {
            bases.push((sign | e << 23).wrapping_sub(0x8000));
        }
    }
    for b in bases {
        let got = run(g, cso, &[(b, 1)], 64, 65536);
        for (i, &v) in got.iter().enumerate() {
            let x = b.wrapping_add(i as u32);
            assert_eq!(v, super::f16native::model::emulated(x, false), "port vs model at {x:#010x}");
        }
    }
}

#[test]
#[ignore = "runs every f32 on the GPU (seconds on an RTX 4090); needs a dxc that signs"]
fn f16host_round_matches_the_emulation_for_every_f32() {
    let _one = super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let g = gpu();
    for denorm in [None, Some("preserve"), Some("ftz")] {
        let cso = compile(denorm);
        if denorm.is_none() {
            port_matches_model(&g, &cso);
            println!("{}: the shader's port of the emulation equals the model", g.name);
        }
        // 2^32 inputs: 64 per thread, 1,024 threads a group, 16,384 groups a dispatch, 4 dispatches.
        let dispatches: Vec<(u32, u32)> = (0..4u32).map(|k| (k << 30, 0)).collect();
        let out = run(&g, &cso, &dispatches, 16_384, 4 + 2 * 1000);
        let misses = out[0];
        let shown: Vec<String> = out[4..4 + 2 * (misses.min(16) as usize)]
            .chunks(2)
            .map(|p| format!("{:#010x}: host {:#06x}, emulation {:#06x}", p[0], p[1], super::f16native::model::emulated(p[0], false)))
            .collect();
        println!(
            "{} (f32 denormals {}): {} groups ran; {misses} of 2^32 differ with the NaN select; without it {} differ, {} of them not NaN {shown:#?}",
            g.name,
            denorm.unwrap_or("any"),
            out[2],
            out[3],
            out[1]
        );
        assert_eq!(out[2], 4 * 16_384, "not every thread group ran");
        // Every NaN but those whose emulated bits are the host's own NaN: the comparison ran.
        assert!(out[3] > 16_000_000, "the bare conversion matched on NaNs: the comparison did not run");
        assert_eq!(out[1], 0, "the host's conversion differs from the emulation on a number");
        assert_eq!(misses, 0, "the host's conversion with the NaN select differs from the emulation");
    }
}

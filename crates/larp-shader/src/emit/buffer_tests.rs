//! Typed buffer accesses as the console's buffer unit makes them, after
//! cool_fox 9a6c829d6 (whose `valu_tests` these follow):
//!
//! - Normalized buffer codes load as the float nearest their quotient
//!   (`lower.rs` `norm_quotient`, `exact_norm`; commit da82e444). The
//!   method itself is checked for every code of every width it takes, on
//!   the CPU, by a model of the emitted arithmetic (`u32` integers,
//!   conversions of integers below 2^24 to `f32`).
//! - d16 data through a typed view of an integer format the program picks
//!   from the view heap keeps its 16 bits (`lower.rs` `integer_view`,
//!   `shader.rs` `VIEW_INTEGER`; commit 4243a96a).
//!
//! On Windows, synthetic console programs are translated and run on the
//! host GPU and on WARP, their results compared bit for bit.

/// `(Q, r)`: `Q = floor(a * 2^32 / d)` as the translation computes it in
/// 32 bits, `d = 2^w - 1`, and the remainder of `a * (2^32 mod d)` by `d`.
fn quotient(a: u32, w: u32) -> (u32, u32) {
    let d = (1u64 << w) - 1;
    let (kk, r) = ((1u64 << 32) / d, (1u64 << 32) % d);
    let mut q = a.wrapping_mul(kk as u32);
    let mut rem = a;
    if r != 1 {
        let t = a.wrapping_mul(r as u32);
        q = q.wrapping_add(t / d as u32);
        rem = t % d as u32;
    }
    (q, rem)
}

/// A model of `Lower::norm_quotient` (widths but 11 and 12).
fn model_quotient(a: u32, w: u32) -> u32 {
    let (q, _) = quotient(a, w);
    let top = ((q >> 8) as f32).to_bits();
    let e = top >> 23;
    let shift = if q < 1 << 24 { 0 } else { e.wrapping_sub(127 + 15) };
    let up = (q << 1) >> shift & 1;
    let m = (q >> shift) + up;
    let scale = f32::from_bits((shift + 127 - 32) << 23);
    (m as f32 * scale).to_bits()
}

/// A model of `Lower::exact_norm`.
fn model_exact(a: u32, w: u32) -> u32 {
    let d = (1u64 << w) - 1;
    let kk = (1u64 << 32) / d;
    let (mut q, mut rem) = quotient(a, w);
    let mut bias = 127 + 23 - 32u32;
    if kk < 1 << 24 && q < 1 << 24 {
        let t = rem << 8;
        q = (q << 8) | (t / d as u32);
        rem = t % d as u32;
        bias = 127 + 23 - 40;
    }
    let shift = 1 + (25..32).filter(|&bit| q >= 1 << bit).count() as u32;
    let mant = q >> shift;
    let half = q >> (shift - 1) & 1;
    let rest = (q & ((1 << (shift - 1)) - 1)) | rem;
    let up = half & if rest != 0 { 1 } else { mant & 1 };
    let mant = mant + up;
    let carry = mant >> 24;
    let mant = mant >> carry;
    let bits = (bias + shift + carry) << 23 | (mant & 0x7F_FFFF);
    if a == 0 { 0 } else { bits }
}

/// The bits of the float nearest to `a / d`, ties to even, by exact
/// integer comparison of the candidates around the host's quotient.
fn nearest(a: u32, d: u32) -> u32 {
    if a == 0 {
        return 0;
    }
    let f = (f64::from(a) / f64::from(d)) as f32;
    // |m * 2^e * d - a| as an exact rational over 2^-e: compare
    // |m * d - a * 2^-e| at a common scale (the floats here lie in (0, 1)).
    let error = |bits: u32| -> u128 {
        let (exp, frac) = (bits >> 23 & 0xFF, bits & 0x7F_FFFF);
        let m = u128::from(frac | 0x80_0000);
        let k = 150 - exp; // value = m / 2^k
        let lhs = m * u128::from(d);
        let rhs = u128::from(a) << k;
        lhs.abs_diff(rhs)
    };
    let b = f.to_bits();
    let mut best = b;
    for c in [b - 1, b + 1] {
        let (ec, eb) = (error(c), error(best));
        if ec < eb || (ec == eb && c & 1 == 0) {
            best = c;
        }
    }
    best
}

/// Every code of every width from 2 to 16 gives the nearest float by the
/// method `norm_quotient` takes for its width, and by `exact_norm` for any.
#[test]
fn normalized_quotients_are_nearest_for_every_code() {
    for w in 2..=16u32 {
        let d = (1u32 << w) - 1;
        for a in 0..d {
            let want = nearest(a, d);
            let exact = model_exact(a, w);
            assert_eq!(exact, want, "exact_norm: {w}-bit code {a}: {exact:#010x}, want {want:#010x}");
            if !matches!(w, 11 | 12) {
                let got = model_quotient(a, w);
                assert_eq!(got, want, "norm_quotient: {w}-bit code {a}: {got:#010x}, want {want:#010x}");
            }
        }
    }
}

#[cfg(windows)]
mod gpu {
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::Win32::Graphics::Dxgi::*;
    use windows::core::Interface;

    use super::super::binding::USER_TABLE_WORD as TABLE_WORD;
    use super::super::host::Host;
    use super::super::{HostShader, lower, validator};
    use crate::native::{ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource};
    use crate::{io, ir, resource, structure};

    const S_ENDPGM: u32 = 0xBF81_0000;

    /// SOP1 `s_mov_b32 sdst, src0`.
    const fn s_mov_b32(sdst: u8, src0: u8) -> u32 {
        0xBE80_0000 | (sdst as u32) << 16 | 0x03 << 8 | src0 as u32
    }

    /// SMEM `s_load_dwordx4 s[dst:dst+3], s[base:base+1], 0` (soffset = null).
    const fn s_load_dwordx4(dst: u8, base: u8) -> [u32; 2] {
        [0x3D << 26 | 0x02 << 18 | (dst as u32) << 6 | (base as u32 >> 1), 125 << 25]
    }

    /// VOP1 `op vdst, src0` (`src0`: 0..105 = SGPR, 256..511 = VGPR).
    const fn vop1(op: u16, vdst: u8, src0: u16) -> u32 {
        0x7E00_0000 | (vdst as u32) << 17 | (op as u32) << 9 | (src0 as u32 & 0x1FF)
    }

    /// MUBUF `buffer_store_dword vdata, off, s[srsrc:srsrc+3], 0 offset:byte_off`.
    const fn buffer_store_dword(vdata: u8, srsrc: u8, byte_off: u16) -> [u32; 2] {
        [
            0x38 << 26 | 0x1C << 18 | (byte_off as u32 & 0xFFF),
            0x80 << 24 | ((srsrc as u32 >> 2) & 0x1F) << 16 | (vdata as u32) << 8,
        ]
    }

    /// MTBUF `op vdata, off, s[srsrc:srsrc+3], 0 format:format` (at byte 0).
    const fn mtbuf(op: u8, vdata: u8, srsrc: u8, format: u8) -> [u32; 2] {
        [
            0x3A << 26 | (format as u32 & 0x7F) << 19 | (op as u32 & 7) << 16,
            0x80 << 24 | (op as u32 >> 3 & 1) << 21 | (srsrc as u32 >> 2 & 0x1F) << 16 | (vdata as u32) << 8,
        ]
    }

    const fn sgpr(n: u8) -> u16 {
        n as u16
    }

    const fn vgpr(n: u8) -> u16 {
        256 + n as u16
    }

    /// MUBUF `op vdata, vaddr, s[srsrc:srsrc+3], 0 [idxen] offset:byte_off`
    /// (soffset the inline constant 0).
    const fn mubuf(op: u8, vdata: u8, vaddr: u8, srsrc: u8, idxen: bool, byte_off: u16) -> [u32; 2] {
        [
            0x38 << 26 | (op as u32 >> 7 & 1) << 25 | (op as u32 & 0x7F) << 18 | (idxen as u32) << 13 | (byte_off as u32 & 0xFFF),
            0x80 << 24 | ((srsrc as u32 >> 2) & 0x1F) << 16 | (vdata as u32) << 8 | vaddr as u32,
        ]
    }

    /// SMEM `s_load_dwordx4 s[dst:dst+3], s[base:base+1], s<soffset>`.
    const fn s_load_dwordx4_at(dst: u8, base: u8, soffset: u8) -> [u32; 2] {
        [0x3D << 26 | 0x02 << 18 | (dst as u32) << 6 | (base as u32 >> 1), (soffset as u32) << 25]
    }

    /// A one-thread console compute program: 4 dwords of root constants in
    /// `s0..s3` (copied to `v1..v4`), the descriptor of a raw buffer from a
    /// table (user data `s4`) in `s[8:11]`; runs `body`, then stores `v0` to
    /// byte 0 of the buffer. Translated, and validated where `dxil.dll` is.
    fn build_valu_cs(body: &[u32]) -> HostShader {
        build_cs(body, false)
    }

    /// [`build_valu_cs`], with `heap` the view heap's address in `s6` (a
    /// `ResourceHeap` parameter; the body sets `s7`), for descriptors the
    /// body picks from it.
    fn build_cs(body: &[u32], heap: bool) -> HostShader {
        build_cs_full(body, heap, [1, 1, 1], false, false, None, |_| {})
    }

    /// [`build_cs`] for `threads`, a wave64 program with `wave64`; `emitted`: through
    /// [`super::super::emit`] (its retries included, such as taking per-lane branches
    /// wave-wide), else lowered once.
    fn build_cs_with(body: &[u32], heap: bool, threads: [u32; 3], wave64: bool, emitted: bool) -> HostShader {
        build_cs_full(body, heap, threads, wave64, emitted, None, |_| {})
    }

    fn build_cs_with_table_entry(
        body: &[u32],
        heap: bool,
        extra_uav: Option<u32>,
        check: impl FnOnce(&lower::Lowered),
    ) -> HostShader {
        build_cs_full(body, heap, [1, 1, 1], false, false, extra_uav, check)
    }

    fn build_cs_full(
        body: &[u32],
        heap: bool,
        threads: [u32; 3],
        wave64: bool,
        emitted: bool,
        extra_uav: Option<u32>,
        check: impl FnOnce(&lower::Lowered),
    ) -> HostShader {
        let mut words = vec![s_mov_b32(5, 0x80)];
        words.extend_from_slice(&s_load_dwordx4(8, 4));
        for i in 0..4u8 {
            words.push(vop1(0x001, i + 1, sgpr(i)));
        }
        words.extend_from_slice(body);
        words.extend_from_slice(&buffer_store_dword(0, 8, 0));
        words.push(S_ENDPGM);
        let mut native = NativeProgram {
            stage: HwStage::Cs,
            wave64,
            vgprs: 8,
            layout: vec![
                RootParam {
                    root: RootType::Constants,
                    table_offset_dwords: 0,
                    sgprs: 4,
                    base_register: 0,
                    user_data: 0,
                    slot: 0,
                },
                RootParam {
                    root: RootType::Table,
                    table_offset_dwords: 0,
                    sgprs: 1,
                    base_register: 0,
                    user_data: 4,
                    slot: 1,
                },
            ],
            used: vec![UsedResource {
                kind: ResourceType::Uav,
                root: RootType::Table,
                table_offset_dwords: 0,
                lower_bound: 0,
                stride: 0,
                dwords: 4,
                user_data: 4,
                slot: 1,
            }],
            io: StageIo::Cs(ComputeIo {
                rsrc2: 5 << 1, // 5 user SGPRs: s0..s4
                threads,
            }),
            code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
            postfx: Vec::new(),
        };
        if let Some(table_offset_dwords) = extra_uav {
            native.used.push(UsedResource { table_offset_dwords, ..native.used[0] });
        }
        if heap {
            native.layout.push(RootParam {
                root: RootType::ResourceHeap,
                table_offset_dwords: 0,
                sgprs: 1,
                base_register: 0,
                user_data: 6,
                slot: 2,
            });
            native.io = StageIo::Cs(ComputeIo {
                rsrc2: 8 << 1, // 8 user SGPRs: s0..s7
                threads,
            });
        }
        finish_cs(native, emitted, check)
    }

    fn finish_cs(native: NativeProgram, emitted: bool, check: impl FnOnce(&lower::Lowered)) -> HostShader {
        let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
        let st = structure::structure(&p).expect("structure");
        let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
        let io = io::raise(&p, &native).expect("io::raise");
        if emitted {
            let c = crate::dxbc::Container { digest: [0; 16], version: (0, 0), size: 0, parts: Vec::new(), raw: &[] };
            let shader = super::super::emit(&c, &native, &p, &st, &io, &res).expect("emit");
            if let Ok(mut v) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
                let mut copy = shader.dxil.clone();
                v.validate(&mut copy).expect("DXIL validation failed");
            }
            return shader;
        }
        let l = lower::lower(&lower::Parts {
            native: &native,
            p: &p,
            st: &st,
            io: &io,
            res: &res,
            inputs: Vec::new(),
            outputs: Vec::new(),
            prims: Vec::new(),
            mesh_stride: 0,
        })
        .expect("lower");
        check(&l);
        let shader = HostShader {
            stage: HwStage::Cs,
            dxil: l.dxil,
            user_data: l.user_data,
            static_samplers: Vec::new(),
            samplers: l.samplers,
            root_cbvs: l.root_cbvs,
            root_srvs: l.root_srvs,
            root_uavs: l.root_uavs,
            root_indexed_views: res.root_indexed_views.clone(),
            half_views: l.half_views,
            half_accesses: l.half_accesses,
            lds_meetings: l.lds_meetings,
            constant_reads: l.constant_reads,
            slot_views: l.slot_views,
            const_roots: l.const_roots,
            table_roots: l.table_roots,
        };
        if let Ok(mut v) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
            let mut copy = shader.dxil.clone();
            v.validate(&mut copy).expect("DXIL validation failed");
        }
        shader
    }

    /// Stores `v1` to the buffer, then reads it back into `v0` with the
    /// tbuffer load `op` in buffer format `format`.
    fn tbuffer_load_of_v1(op: u8, format: u8) -> HostShader {
        let mut body = buffer_store_dword(1, 8, 0).to_vec();
        body.extend(mtbuf(op, 0, 8, format));
        build_valu_cs(&body)
    }

    #[test]
    fn scalar_uint_table_uav_emits_integer_load_and_full_mask_store() {
        use super::super::by_hash::{Lowering, enter_lowering};

        let _lowering = enter_lowering(Lowering {
            uint_buffer: Some((4, 480)),
            ..Lowering::default()
        });
        for (dword, format, ty) in [(480, 0x105, "i32"), (484, 0x409, "f32")] {
            let mut body = vec![vop1(0x001, 5, 128)]; // element 0
            let mut descriptor = s_load_dwordx4(12, 4);
            descriptor[1] |= dword * 4;
            body.extend(descriptor);
            body.extend(mubuf(0x07, 1, 5, 12, true, 0));
            body.extend(mubuf(0x00, 0, 5, 12, true, 0));
            // Put the next descriptor inside the same declared UAV range; it is not the UINT view.
            build_cs_with_table_entry(&body, false, Some(480), |lowered| {
                assert_eq!(
                    lowered.typed_buffer_accesses,
                    [
                        (format!("dx.op.bufferStore.{ty}"), [0x100a, format], Some(15)),
                        (format!("dx.op.bufferLoad.{ty}"), [0x100a, format], None),
                    ],
                    "table dword {dword}"
                );
            });
        }
    }

    fn device(warp: bool) -> Result<Host, String> {
        let err = |e: windows::core::Error| e.message().to_string();
        // SAFETY: plain D3D12/DXGI calls with valid out pointers.
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).map_err(err)?;
            let mut device: Option<ID3D12Device> = None;
            if warp {
                let adapter: IDXGIAdapter = factory.EnumWarpAdapter().map_err(err)?;
                D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut device).map_err(err)?;
            } else {
                D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).map_err(err)?;
                if let Some(made) = &device
                    && let Ok(adapter) = factory.EnumAdapterByLuid::<IDXGIAdapter1>(made.GetAdapterLuid())
                    && let Ok(desc) = adapter.GetDesc1()
                    && (desc.Flags & 2 != 0 || (desc.VendorId == 0x1414 && desc.DeviceId == 0x8c))
                {
                    return Err("the default device is the software adapter".to_owned());
                }
            }
            let device = device.ok_or("no device")?;
            let mut sm = D3D12_FEATURE_DATA_SHADER_MODEL { HighestShaderModel: D3D_SHADER_MODEL_6_6 };
            device
                .CheckFeatureSupport(D3D12_FEATURE_SHADER_MODEL, (&raw mut sm).cast(), size_of_val(&sm) as u32)
                .map_err(err)?;
            if sm.HighestShaderModel.0 < D3D_SHADER_MODEL_6_6.0 {
                return Err(format!("SM {:#x} only", sm.HighestShaderModel.0));
            }
            Ok(Host { device })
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
        unsafe { device.CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut r) }
            .expect("CreateCommittedResource");
        r.expect("a buffer")
    }

    fn transition(r: &ID3D12Resource, from: D3D12_RESOURCE_STATES, to: D3D12_RESOURCE_STATES) -> D3D12_RESOURCE_BARRIER {
        D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                    // SAFETY: a borrowed pointer the barrier never releases.
                    pResource: unsafe { std::mem::transmute_copy(r) },
                    Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                    StateBefore: from,
                    StateAfter: to,
                }),
            },
        }
    }

    /// What the view heap holds besides the raw view of the buffer at slot
    /// 0: at `slot`, a typed view of `format` of 4 elements, and the host's
    /// table of strides by slot ([`super::super::SLOT_STRIDES`]) its
    /// `stride` there. An unordered view of the buffer from byte 64 (for
    /// stores; the translation reads a view the program picks from the heap
    /// and does not write as a shader resource), or with `read` a shader
    /// resource view of other memory whose first two dwords are those.
    #[derive(Clone, Copy)]
    struct Typed {
        slot: u32,
        format: DXGI_FORMAT,
        stride: u32,
        read: Option<[u32; 2]>,
    }

    /// Runs `shader` once per case (the case in its root constants) on
    /// `host`; the dword it stores, per case. The table's list (t252), the
    /// shifts (t253) and every other root view the translation declares
    /// read zeros (the table's descriptor is the raw view at heap slot 0),
    /// but the table of strides, which holds `typed`'s.
    fn run(host: &Host, shader: &HostShader, cases: &[[u32; 4]], typed: Option<Typed>) -> Result<Vec<u32>, String> {
        let (root, pso) = host.compute_pipeline(shader)?;
        let device = &host.device;
        let n = cases.len() as u64;
        // SAFETY: D3D12 calls on live objects with valid descriptions; the
        // list's resources outlive its execution (waited for below).
        unsafe {
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                    Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                    ..Default::default()
                })
                .map_err(|e| e.to_string())?;
            let alloc: ID3D12CommandAllocator =
                device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).map_err(|e| e.to_string())?;
            let list: ID3D12GraphicsCommandList = device
                .CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None)
                .map_err(|e| e.to_string())?;
            let target = buffer(device, 256, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            let zeros = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
            // (one dword more: the table words' counter of a program that verifies them)
            let back = buffer(device, 4 * (n + 1), D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: 16,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .map_err(|e| e.to_string())?;
            let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_UAV {
                        FirstElement: 0,
                        NumElements: 64,
                        Flags: D3D12_BUFFER_UAV_FLAG_RAW,
                        ..Default::default()
                    },
                },
            };
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
            let cpu = heap.GetCPUDescriptorHandleForHeapStart();
            device.CreateUnorderedAccessView(&target, None, Some(&uav), cpu);
            for k in 1..16 {
                let at = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + k * step };
                device.CreateUnorderedAccessView(&target, None, Some(&uav), at);
            }
            // For a program with a table word (`binding::USER_TABLE_WORD`, the case's last
            // dword): heap slot 9 shows another buffer, so a word of 9 stores aside.
            let aside = buffer(device, 256, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
            if shader.user_data.iter().any(|u| u.root == RootType::Other(TABLE_WORD)) {
                let at = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + 9 * step };
                device.CreateUnorderedAccessView(&aside, None, Some(&uav), at);
            }
            let strides = buffer(device, 1 << 16, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
            let mut p = std::ptr::null_mut();
            strides.Map(0, None, Some(&mut p)).map_err(|e| e.to_string())?;
            std::ptr::write_bytes(p.cast::<u8>(), 0, 1 << 16);
            let mut _source = None;
            if let Some(t) = typed {
                p.cast::<u32>().add(t.slot as usize).write(t.stride);
                let at = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + t.slot as usize * step };
                match t.read {
                    None => {
                        let view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                            Format: t.format,
                            ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                                Buffer: D3D12_BUFFER_UAV { FirstElement: 8, NumElements: 4, ..Default::default() },
                            },
                        };
                        device.CreateUnorderedAccessView(&target, None, Some(&view), at);
                    }
                    Some(words) => {
                        let b = buffer(device, 256, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
                        let mut q = std::ptr::null_mut();
                        b.Map(0, None, Some(&mut q)).map_err(|e| e.to_string())?;
                        std::ptr::write_bytes(q.cast::<u8>(), 0, 256);
                        std::ptr::copy_nonoverlapping(words.as_ptr(), q.cast::<u32>(), 2);
                        b.Unmap(0, None);
                        let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                            Format: t.format,
                            ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                                Buffer: D3D12_BUFFER_SRV { FirstElement: 0, NumElements: 4, ..Default::default() },
                            },
                        };
                        device.CreateShaderResourceView(&b, Some(&view), at);
                        _source = Some(b);
                    }
                }
            }
            strides.Unmap(0, None);
            list.SetDescriptorHeaps(&[Some(heap.clone())]);
            list.SetComputeRootSignature(&root);
            list.SetPipelineState(&pso);
            // Root views after the user data, by slot then kind, as
            // `Host::root_signature_for` declares them.
            let mut views: Vec<(u8, u8)> = shader
                .root_cbvs
                .iter()
                .map(|&r| (r, 0))
                .chain(shader.root_srvs.iter().map(|&r| (r, 1)))
                .chain(shader.root_uavs.iter().map(|&r| (r, 2)))
                .collect();
            views.sort_unstable();
            views.dedup();
            let zero_va = zeros.GetGPUVirtualAddress();
            let mut scratch = Vec::new();
            for (k, &(slot, kind)) in views.iter().enumerate() {
                let param = 1 + k as u32;
                match kind {
                    0 => list.SetComputeRootConstantBufferView(param, zero_va),
                    1 if slot == super::super::SLOT_STRIDES => {
                        list.SetComputeRootShaderResourceView(param, strides.GetGPUVirtualAddress())
                    }
                    1 => list.SetComputeRootShaderResourceView(param, zero_va),
                    _ => {
                        let b = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                        list.SetComputeRootUnorderedAccessView(param, b.GetGPUVirtualAddress());
                        scratch.push((slot, b));
                    }
                }
            }
            let dwords = shader.user_data_dwords().max(1) as usize;
            for (i, case) in cases.iter().enumerate() {
                let mut ud = vec![0u32; dwords];
                for u in &shader.user_data {
                    ud[u.index as usize] = match (u.root, u.slot) {
                        (RootType::Constants, 0) => case[u.dword as usize],
                        (RootType::Table, 1) | (RootType::ResourceHeap, 2) => 0,
                        (RootType::Other(crate::emit::USER_ZERO), 0) => 0,
                        (RootType::Other(TABLE_WORD), 1) => case[3],
                        other => return Err(format!("unexpected user data {other:?}")),
                    };
                }
                list.SetComputeRoot32BitConstants(0, ud.len() as u32, ud.as_ptr().cast(), 0);
                list.Dispatch(1, 1, 1);
                list.ResourceBarrier(&[transition(
                    &target,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                )]);
                list.CopyBufferRegion(&back, 4 * i as u64, &target, 0, 4);
                list.ResourceBarrier(&[transition(
                    &target,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                )]);
            }
            // The counter of the words that differed (`binding::SLOT_WORD_COUNTS`, dword 0),
            // after the cases' results.
            let counts = scratch.iter().find(|s| s.0 == super::super::binding::SLOT_WORD_COUNTS).map(|s| &s.1);
            if let Some(counts) = counts {
                list.ResourceBarrier(&[transition(counts, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                list.CopyBufferRegion(&back, 4 * n, counts, 0, 4);
            }
            list.Close().map_err(|e| e.to_string())?;
            queue.ExecuteCommandLists(&[Some(list.cast().map_err(|e| e.to_string())?)]);
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(|e| e.to_string())?;
            queue.Signal(&fence, 1).map_err(|e| e.to_string())?;
            let start = std::time::Instant::now();
            while fence.GetCompletedValue() < 1 {
                if let Err(e) = device.GetDeviceRemovedReason() {
                    return Err(format!("device removed: {e}"));
                }
                if start.elapsed().as_secs() > 60 {
                    return Err("the dispatches did not complete".to_owned());
                }
                std::thread::yield_now();
            }
            let mut p = std::ptr::null_mut();
            back.Map(0, None, Some(&mut p)).map_err(|e| e.to_string())?;
            let out = std::slice::from_raw_parts(p.cast::<u32>(), cases.len() + usize::from(counts.is_some())).to_vec();
            back.Unmap(0, None);
            Ok(out)
        }
    }

    /// [`run`] on the hardware adapter and WARP (those there are), checking
    /// each result with `check(backend, case, result)`.
    fn run_cases(shader: &HostShader, cases: &[[u32; 4]], check: impl FnMut(&str, [u32; 4], u32)) {
        run_cases_with(shader, cases, None, check);
    }

    /// [`run_cases`] with a typed view in the heap ([`Typed`]).
    fn run_cases_with(
        shader: &HostShader,
        cases: &[[u32; 4]],
        typed: Option<Typed>,
        mut check: impl FnMut(&str, [u32; 4], u32),
    ) {
        let _one = super::super::host::GPU_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut ran = 0;
        for (label, warp) in [("hardware", false), ("warp", true)] {
            let host = match device(warp) {
                Ok(host) => host,
                Err(e) => {
                    eprintln!("no SM 6.6 {label} device ({e}); skipped");
                    continue;
                }
            };
            let got = run(&host, shader, cases, typed).unwrap_or_else(|e| panic!("{label}: {e}"));
            for (case, got) in cases.iter().zip(&got) {
                check(label, *case, *got);
            }
            // (a program that verifies its table words: the counter, after its cases)
            if let Some(&counted) = got.get(cases.len()) {
                check(label, [u32::MAX; 4], counted);
            }
            ran += 1;
        }
        assert!(ran > 0, "no SM 6.6 device");
    }

    // Derived from Legend[FAC] (FiXaFAiL) probe tests, GPL-3.0-or-later.
    // Check both extra index bits, reflection modes and sentinel words.
    struct ProbeSwitch(Option<bool>);
    impl ProbeSwitch {
        fn enable() -> Self {
            Self(lower::probe::TEST_ENABLED.replace(Some(true)))
        }
    }
    impl Drop for ProbeSwitch {
        fn drop(&mut self) {
            lower::probe::TEST_ENABLED.set(self.0);
        }
    }

    #[test]
    fn screen_probe_packers_keep_ray_and_probe_disjoint() {
        let _on = ProbeSwitch::enable();
        let cases = [
            [0, 0, 0, 0],
            [65535, 127, 0, 0],
            [65536, 0, 0, 0],
            [65536, 1, 0, 0],
            [76959, 2, 0, 0],
            [129599, 126, 0, 0],
            [131071, 127, 0, 0],
            [131072, 1, 0, 0],
            [196607, 23, 0, 0],
            [196608, 71, 0, 0],
            [230399, 127, 0, 0],
            [262143, 127, 0, 0],
        ];
        for (hash, pc) in [(0x66d8f8f6a74feddb, 0x274), (0xffdb43445541c981, 0x7cc)] {
            let _key = super::super::by_hash::enter_hash(hash);
            // build_cs has seven setup words and gives v1 the probe and v2 the ray.
            let mut body = vec![0xbf80_0000; pc / 4 - 7];
            body.extend([0xd76f_0000, 0x0405_2102]);
            let shader = build_cs(&body, false);
            run_cases(&shader, &cases, |device, [probe, ray, ..], word| {
                let expected = (probe % 65536) | (ray << 16) | ((probe / 65536) << 29);
                assert_eq!(word, expected, "{device} {hash:x} probe {probe}, ray {ray}");
            });
        }
    }

    #[test]
    fn screen_probe_trace_readers_restore_both_indices() {
        let _on = ProbeSwitch::enable();
        let cases = [
            [0, 0, 0, 0],
            [0x007fffff, 0, 0, 0],
            [0x40000000, 0, 0, 0],
            [0x40010000, 0, 0, 0],
            [0x407fffff, 0, 0, 0],
            [0x20000000, 0, 0, 0],
            [0x207fffff, 0, 0, 0],
            [0x607fffff, 0, 0, 0],
            [0x60000000, 0, 0, 0],
            [0x60800000, 0, 0, 0],
            [0x80000000, 0, 0, 0],
            [u32::MAX, 0, 0, 0],
        ];
        for (hash, pc, ops, probe, ray) in [
            (0xf22a76fcb967ee59, 0x84, [0x360c00ff, 65535, 0x2c0a0090], 6, 5),
            (0xb48d48f8304e5bd3, 0xd8, [0x2c060090, 0x360800ff, 65535], 4, 3),
        ] {
            for dst in [probe, ray] {
                let _key = super::super::by_hash::enter_hash(hash);
                let mut body = vec![vop1(1, 0, vgpr(1))];
                body.resize(pc / 4 - 7, 0xbf80_0000);
                body.extend(ops);
                body.push(vop1(1, 0, vgpr(dst)));
                let shader = build_cs(&body, false);
                run_cases(&shader, &cases, |device, [w, ..], got| {
                    let p = (w & 65535) + if matches!(w >> 23, 64 | 128 | 192) { (w >> 29) << 16 } else { 0 };
                    let r = if matches!(w >> 23, 64 | 128 | 192) { w >> 16 & 127 } else { w >> 16 };
                    assert_eq!(got, if dst == probe { p } else { r }, "{device} {hash:x} {w:x}");
                });
            }
        }
    }

    #[test]
    fn screen_probe_resolve_preserves_reflections_and_sentinels() {
        let _on = ProbeSwitch::enable();
        let cases = [
            [0x40000000, 0, 0, 0],
            [0x407fffff, 0, 0, 0],
            [0x40010001, 4, 0, 0],
            [0x40010001, 5, 0, 0],
            [0x40010001, 6, 0, 0],
            [0x40010001, 1, 0, 0],
            [0x0001ffff, 0, 0, 0],
            [0x20000000, 0, 0, 0],
            [0x207fffff, 0, 0, 0],
            [0x607fffff, 0, 0, 0],
            [0x60000000, 0, 0, 0],
            [0x60800000, 0, 0, 0],
            [0x80000000, 0, 0, 0],
            [u32::MAX, 0, 0, 0],
            [0xc0010001, 0, 0, 0],
        ];
        for (hash, pc) in [
            (0xa5dcdb5ab74beaeb, 0xe0),
            (0xa9c43aa1a29e7b32, 0xe4),
            (0x44a9625f01769f33, 0xe0),
        ] {
            for dst in [0, 3] {
                let _key = super::super::by_hash::enter_hash(hash);
                let mut words = vec![s_mov_b32(5, 0x80)];
                words.extend(s_load_dwordx4(8, 4));
                words.extend([vop1(1, 0, sgpr(6)), vop1(1, 3, sgpr(7))]);
                words.resize(pc / 4, 0xbf80_0000);
                words.extend([0x2c060090, 0x360000ff, 65535]);
                words.extend(buffer_store_dword(dst, 8, 0));
                words.push(S_ENDPGM);
                let native = NativeProgram {
                    stage: HwStage::Cs,
                    wave64: false,
                    vgprs: 8,
                    layout: vec![
                        RootParam {
                            root: RootType::Constants,
                            table_offset_dwords: 0,
                            sgprs: 2,
                            base_register: 0,
                            user_data: 6,
                            slot: 0,
                        },
                        RootParam {
                            root: RootType::Table,
                            table_offset_dwords: 0,
                            sgprs: 1,
                            base_register: 0,
                            user_data: 4,
                            slot: 1,
                        },
                    ],
                    used: vec![UsedResource {
                        kind: ResourceType::Uav,
                        root: RootType::Table,
                        table_offset_dwords: 0,
                        lower_bound: 0,
                        stride: 0,
                        dwords: 4,
                        user_data: 4,
                        slot: 1,
                    }],
                    io: StageIo::Cs(ComputeIo {
                        rsrc2: 8 << 1,
                        threads: [1, 1, 1],
                    }),
                    postfx: Vec::new(),
                    code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
                };
                let shader = finish_cs(native, false, |_| {});
                run_cases(&shader, &cases, |device, [w, mode, ..], got| {
                    let wide = hash != 0x44a9625f01769f33 && mode == 0 && matches!(w >> 23, 64 | 128 | 192);
                    let p = (w & 65535) + if wide { (w >> 29) << 16 } else { 0 };
                    let r = if wide { w >> 16 & 127 } else { w >> 16 };
                    assert_eq!(got, if dst == 0 { p } else { r }, "{device} {hash:x} {w:x} mode {mode}");
                });
            }
        }
    }

    /// `LARP_TABLE_WORDS` end to end: the program makes its view of the word the host hands
    /// in, and, guarded, of its list's word (slot 0 here) where the host hands in the
    /// unresolved word.
    #[test]
    fn a_table_word_names_the_view_and_the_unresolved_word_sends_to_the_list() {
        use dilih_abi::binding::{TableWord, WordRead};
        const NONE: u32 = TableWord::UNRESOLVED.0;
        for read in [WordRead::Guarded, WordRead::Free] {
            super::super::binding::TEST_TABLE_WORDS.set(Some(Some(read)));
            // v0 = s0, stored through the table's entry 0
            let shader = build_valu_cs(&[vop1(0x001, 0, sgpr(0))]);
            super::super::binding::TEST_TABLE_WORDS.set(None);
            assert_eq!(shader.binding_plan().words.words.len(), 1, "{:?}", shader.user_data);
            // (value stored, the word, what the target then holds): word 0 is the target's
            // slot, word 9 another buffer's (the target keeps what it held).
            let mut steps = vec![(11, 0, 11)];
            if read == WordRead::Guarded {
                steps.push((22, NONE, 22));
            }
            let held = steps.last().map_or(0, |s| s.2);
            steps.extend([(33, 9, held), (44, 0, 44)]);
            let cases: Vec<[u32; 4]> = steps.iter().map(|s| [s.0, 0, 0, s.1]).collect();
            run_cases(&shader, &cases, |label, case, got| {
                let want = steps.iter().find(|s| s.0 == case[0]).map(|s| s.2);
                assert_eq!(Some(got), want, "{label}, {read:?}: stored {} with word {:#x}", case[0], case[3]);
            });
        }
    }

    /// `LARP_TABLE_WORDS=..-verify` on the card: the program counts a word that is not the
    /// one its list holds (the list's is slot 0 here), once a word and thread, and nothing
    /// for the list's own word or, guarded, for the unresolved word. The program does with
    /// the word what it does without the check.
    #[test]
    fn a_program_that_verifies_counts_the_words_that_are_not_its_lists() {
        use dilih_abi::binding::{TableWord, WordRead};
        const NONE: u32 = TableWord::UNRESOLVED.0;
        for read in [WordRead::Guarded, WordRead::Free] {
            super::super::binding::TEST_TABLE_WORDS.set(Some(Some(read)));
            super::super::binding::TEST_WORDS_VERIFY.set(true);
            let shader = build_valu_cs(&[vop1(0x001, 0, sgpr(0))]);
            super::super::binding::TEST_TABLE_WORDS.set(None);
            super::super::binding::TEST_WORDS_VERIFY.set(false);
            assert_eq!(shader.binding_plan().words.words.len(), 1, "{:?}", shader.user_data);
            assert!(shader.root_uavs.contains(&super::super::binding::SLOT_WORD_COUNTS));
            // (value stored, the word, what the target then holds): the words 9 differ from
            // the list's, twice.
            let mut steps = vec![(11, 0, 11), (33, 9, 11)];
            if read == WordRead::Guarded {
                steps.push((22, NONE, 22));
            }
            let held = steps.last().map_or(0, |s| s.2);
            steps.extend([(55, 9, held), (44, 0, 44)]);
            let cases: Vec<[u32; 4]> = steps.iter().map(|s| [s.0, 0, 0, s.1]).collect();
            run_cases(&shader, &cases, |label, case, got| {
                let want = if case == [u32::MAX; 4] { Some(2) } else { steps.iter().find(|s| s.0 == case[0]).map(|s| s.2) };
                assert_eq!(Some(got), want, "{label}, {read:?}: stored {} with word {:#x}", case[0], case[3]);
            });
        }
    }

    /// Codes of the normalized formats sampled below: every code of up to
    /// 10 bits; for 16 bits a stride, the RX 6700 XT's division misses
    /// (257, 261, ...) and the ends.
    fn normalized_codes(bits: u32) -> Vec<u32> {
        if bits <= 10 {
            return (0..1 << bits).collect();
        }
        let edges = [1, 2, 3, 255, 256, 257, 261, 265, 269, 511, 512, 1000, 0x7FFF, 0x8000, 0x8001, 0xFFFE, 0xFFFF];
        (0..=0xFFFF).step_by(257).chain(edges).collect()
    }

    /// A normalized format's ends load as exactly 1.0 and -1.0, the signed
    /// formats' two lowest codes both -1.0.
    #[test]
    fn normalized_buffer_formats_load_their_ends_exactly() {
        // tbuffer_load_format_x; (format, dword stored, value loaded).
        let cases: &[(u8, u32, f32)] = &[
            (1, 0xFF, 1.0),   // 8_UNORM
            (7, 0xFFFF, 1.0), // 16_UNORM
            (2, 0x7F, 1.0),   // 8_SNORM: the top, the one above the lowest, the lowest
            (2, 0x81, -1.0),
            (2, 0x80, -1.0),
            (8, 0x7FFF, 1.0), // 16_SNORM
            (8, 0x8001, -1.0),
            (8, 0x8000, -1.0),
        ];
        for &(format, stored, want) in cases {
            let shader = tbuffer_load_of_v1(0, format);
            run_cases(&shader, &[[stored, 0, 0, 0]], |backend, _, got| {
                assert_eq!(got, want.to_bits(), "{backend}: format {format} of {stored:#x} = {got:#010x}, want {want}");
            });
        }
    }

    /// Every normalized code loads as the float nearest its exact quotient,
    /// as the console's buffer unit converts it, not as the host divides:
    /// unsigned and signed, 8, 10 (the x channel of 2_10_10_10) and 16
    /// bits, the signed formats' two lowest codes -1.0.
    #[test]
    fn normalized_buffer_formats_load_correctly_rounded_quotients() {
        // (format, bits, signed): 8_UNORM, 16_UNORM, 8_SNORM, 16_SNORM,
        // 2_10_10_10_UNORM and _SNORM.
        for (format, bits, signed) in [(1u8, 8u32, false), (7, 16, false), (2, 8, true), (8, 16, true), (50, 10, false), (51, 10, true)] {
            let shader = tbuffer_load_of_v1(0, format);
            let cases: Vec<[u32; 4]> = normalized_codes(bits).iter().map(|&a| [a, 0, 0, 0]).collect();
            run_cases(&shader, &cases, |backend, [a, ..], got| {
                // The magnitude's nearest quotient, its sign; the ends 1.0
                // and -1.0 (and the lowest code -1.0 too).
                let (m, d, negative) = if signed {
                    let top = (1i32 << (bits - 1)) - 1;
                    let s = (((a << (32 - bits)) as i32) >> (32 - bits)).max(-top);
                    (s.unsigned_abs(), top as u32, s < 0)
                } else {
                    (a, (1u32 << bits) - 1, false)
                };
                let q = if m == d { 1.0f32.to_bits() } else { super::nearest(m, d) };
                let want = if negative { q | 0x8000_0000 } else { q };
                let sign = if signed { "signed" } else { "unsigned" };
                assert_eq!(got, want, "{backend}: {bits}-bit {sign} normalized {a:#x} loads as {got:#010x}, want {want:#010x}");
            });
        }
    }

    /// A title truncates `x * (2^n - 1)` back to the code it stored (a
    /// material index read from a vertex colour's alpha, as
    /// `v_mul_legacy_f32` by 255.0 then `v_cvt_u32_f32`): every code comes
    /// back as itself, which a quotient one ulp low breaks.
    #[test]
    fn normalized_codes_truncate_back_to_themselves() {
        for (format, bits) in [(1u8, 8u32), (7, 16)] {
            let scale = (((1u32 << bits) - 1) as f32).to_bits();
            let mut body = buffer_store_dword(1, 8, 0).to_vec();
            body.extend(mtbuf(0, 0, 8, format));
            // v_mul_legacy_f32 v0, literal, v0; v_cvt_u32_f32 v0, v0.
            body.extend([0x07 << 25 | 0xFF, scale]);
            body.push(vop1(0x07, 0, vgpr(0)));
            let shader = build_valu_cs(&body);
            let cases: Vec<[u32; 4]> = normalized_codes(bits).iter().map(|&a| [a, 0, 0, 0]).collect();
            run_cases(&shader, &cases, |backend, [a, ..], got| {
                assert_eq!(got, a, "{backend}: {bits}-bit code {a} comes back as {got}");
            });
        }
    }

    /// d16 data through a typed view the program picks from the view heap,
    /// as the face network keeps its tensors (`R16G16B16A16_UINT`): stored
    /// (`buffer_store_format_d16_xyzw` at element 0 of the unordered view at
    /// slot 1, then the memory read back raw) and loaded
    /// (`buffer_load_format_d16_xyzw` of the view at slot 2), each channel's
    /// 16 bits through a view of an integer format, unsigned or signed, as
    /// they are; through a float view (`R16G16B16A16_FLOAT`) halves, as
    /// before.
    #[test]
    fn d16_data_of_integer_views_picked_from_the_heap_keeps_its_bits() {
        use super::super::{VIEW_INTEGER, VIEW_SIGNED};
        // s7 = 0, the heap address's high half; v_mov_b32 v5, 0: element 0;
        // s[12:15] the descriptor at byte s3 of the view heap.
        let program = |access: [u32; 2], out: [u32; 2]| {
            let mut body = vec![s_mov_b32(7, 0x80), vop1(0x001, 5, 128)];
            body.extend(s_load_dwordx4_at(12, 6, 3));
            body.extend(access);
            body.extend(out);
            build_cs(&body, true)
        };
        // buffer_store_format_d16_xyzw v[1:2], v5, s[12:15] idxen, then
        // buffer_load_dword v0, off, s[8:11] offset:64 / 68.
        let store = mubuf(0x87, 1, 5, 12, true, 0);
        let stores = [mubuf(0x0C, 0, 0, 8, false, 64), mubuf(0x0C, 0, 0, 8, false, 68)];
        // buffer_load_format_d16_xyzw v[6:7], v5, s[12:15] idxen, then
        // v_mov_b32 v0, v6 / v7 (and once more, for two words).
        let load = mubuf(0x83, 6, 5, 12, true, 0);
        let loads = [6, 7].map(|r| [vop1(0x001, 0, vgpr(r)), vop1(0x001, 0, vgpr(r))]);
        // (format, the table's dword, two dwords of data)
        let views = [
            (DXGI_FORMAT_R16G16B16A16_UINT, 8 | VIEW_INTEGER, [0xBEEF_1234u32, 0x8001_7FFF]),
            (DXGI_FORMAT_R16G16B16A16_SINT, 8 | VIEW_INTEGER | VIEW_SIGNED, [0xBEEF_1234, 0x8001_7FFF]),
            (DXGI_FORMAT_R16G16B16A16_FLOAT, 8, [0x4000_3C00, 0x3555_C200]),
        ];
        let mut wrong = Vec::new();
        for (format, stride, data) in views {
            for k in 0..2 {
                for (what, slot, access, out, read) in [
                    ("stored", 1u32, store, stores[k], None),
                    ("loaded", 2, load, loads[k], Some(data)),
                ] {
                    let typed = Typed { slot, format, stride, read };
                    let case = [data[0], data[1], 0, 32 * slot];
                    run_cases_with(&program(access, out), &[case], Some(typed), |backend, _, got| {
                        let want = data[k];
                        if got != want {
                            wrong.push(format!(
                                "{backend}: {format:?} ({stride:#x}), dword {k} {what}: {got:#010x}, want {want:#010x}"
                            ));
                        }
                    });
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    const VCC_LO: u32 = 106;
    const EXEC_LO: u32 = 126;
    /// VOPC `v_cmp_eq_u32 vcc_lo, k, v0` (`k` an inline constant 0..=64; v0: the thread's id).
    const fn v_cmp_eq_v0(k: u32) -> u32 {
        0x7C00_0000 | 0xC2 << 17 | (128 + k)
    }
    /// SOP1 `s_and_saveexec_b32 s<sdst>, vcc_lo`.
    const fn s_and_saveexec_vcc(sdst: u32) -> u32 {
        0xBE80_0000 | sdst << 16 | 0x3C << 8 | VCC_LO
    }
    /// SOP2 `s_or_b32 exec_lo, exec_lo, s<s>`.
    const fn s_or_exec(s: u32) -> u32 {
        0x8000_0000 | 0x10 << 23 | EXEC_LO << 16 | s << 8 | EXEC_LO
    }
    /// SOPP `s_cbranch_execz` `skip` dwords ahead of the next instruction.
    const fn s_cbranch_execz(skip: u32) -> u32 {
        0xBF80_0000 | 8 << 16 | skip
    }

    /// SOPP `s_barrier`.
    const S_BARRIER: u32 = 0xBF8A_0000;
    /// SOP1 `s_and_saveexec_b64 s[sdst:sdst+1], vcc`.
    const fn s_and_saveexec_vcc64(sdst: u32) -> u32 {
        0xBE80_0000 | sdst << 16 | 0x24 << 8 | VCC_LO
    }
    /// SOP2 `s_or_b64 exec, exec, s[s:s+1]`.
    const fn s_or_exec64(s: u32) -> u32 {
        0x8000_0000 | 0x11 << 23 | EXEC_LO << 16 | s << 8 | EXEC_LO
    }

    /// The heap handles (`(sampler, nonuniform)`) that translating `body` (a wave64 program
    /// with `wave64`) in a group of `threads` as `emit` does makes, and how many branches it
    /// took wave-wide. `host_wave32`: on a host whose widest wave is 32 lanes.
    fn translated(body: &[u32], threads: u32, wave64: bool, host_wave32: bool) -> (Vec<(bool, bool)>, usize) {
        super::super::shader::HEAP_HANDLES.with(|h| h.borrow_mut().clear());
        super::super::WIDENED.set(0);
        let was = lower::TEST_HOST_WAVE32.replace(Some(host_wave32));
        build_cs_with(body, false, [threads, 1, 1], wave64, true);
        lower::TEST_HOST_WAVE32.set(was);
        let handles = super::super::shader::HEAP_HANDLES.with(|h| h.take());
        assert!(!handles.is_empty(), "no heap handle made");
        (handles, super::super::WIDENED.get())
    }

    /// [`translated`] for a wave32 program in a group of 32 threads.
    fn handles_of(body: &[u32]) -> (Vec<(bool, bool)>, usize) {
        translated(body, 32, false, false)
    }

    fn all_uniform(handles: &[(bool, bool)]) -> bool {
        handles.iter().all(|&(_, nonuniform)| !nonuniform)
    }

    fn all_non_uniform(handles: &[(bool, bool)]) -> bool {
        handles.iter().all(|&(_, nonuniform)| nonuniform)
    }

    /// A descriptor loaded again in a region that lanes skip on their own (`s_and_saveexec`
    /// of a per-lane compare, `s_cbranch_execz`), used after the join: a phi of two edges,
    /// the skip's and the region's.
    fn per_lane_skip() -> Vec<u32> {
        let mut body = vec![v_cmp_eq_v0(0), s_and_saveexec_vcc(20), s_cbranch_execz(2)];
        body.extend_from_slice(&s_load_dwordx4(8, 4));
        body.push(s_or_exec(20));
        body
    }

    fn scalar_load_skip_body() -> [u32; 9] {
        [
            0xBE94_047E, // s_mov_b64 s[20:21], exec
            0x7DA4_0080, // v_cmpx_eq_u32 exec, 0, v0
            s_cbranch_execz(6),
            0x3D << 26 | 8 << 18 | 12 << 6 | 4, // s_buffer_load_dword s12, s[8:11], 0
            125 << 25,
            0x3D << 26 | 8 << 18 | 13 << 6 | 4, // s_buffer_load_dword s13, s[8:11], 4
            125 << 25 | 4,
            vop1(0x001, 0, sgpr(12)),
            0x08 << 25 | 13, // v_mul_f32 v0, s13, v0
        ]
    }

    fn emit_scalar_load_test(body: &[u32], enabled: bool) -> (HostShader, Vec<String>) {
        let was = lower::TEST_HOST_WAVE32.replace(Some(true));
        let setting = super::super::TEST_EXEC_LOAD_SKIPS.replace(Some(enabled));
        let result = super::super::shader::recording(|| build_cs_with(body, false, [64, 1, 1], true, true));
        super::super::TEST_EXEC_LOAD_SKIPS.set(setting);
        lower::TEST_HOST_WAVE32.set(was);
        result
    }

    /// `LARP_F16_HOST_ROUND` end to end: a console `v_cvt_f16_f32` translated with the switch
    /// and run on the hardware card (not WARP: the switch is proven per card) gives the
    /// emulation's bits on NaNs, infinities, overflow, ties, half denormals, f32 denormals and a
    /// spread of numbers. The whole f32 range is `f16host_tests`. Run alone: the switch is read
    /// once per process.
    /// `cargo test -p larp-shader --release f16_host_round_end_to_end -- --ignored`
    #[test]
    #[ignore = "sets LARP_F16_HOST_ROUND for the process; run alone"]
    fn f16_host_round_end_to_end() {
        // SAFETY: set before any translation reads it; this test runs alone.
        unsafe { std::env::set_var("LARP_F16_HOST_ROUND", "1") };
        assert!(super::super::f16_host_round(), "the switch was read before this test set it");
        let shader = build_valu_cs(&[vop1(0x0A, 0, vgpr(1))]);
        let c = crate::dxbc::Container::parse(&shader.dxil).expect("a container");
        let sfi0 = c.part(crate::dxbc::FourCC(*b"SFI0")).expect("SFI0").data;
        let features = u64::from_le_bytes(sfi0[..8].try_into().unwrap());
        assert_ne!(features & 0x4_0000, 0, "the translation does not use native 16-bit operations");
        let mut xs: Vec<u32> = vec![
            0, 0x8000_0000, 1, 0x8000_0001, 0x007F_FFFF, 0x0080_0000, 0x3380_0000, 0x3380_0001, 0x3300_0000,
            0x3300_0001, 0x387F_E000, 0x387F_F000, 0x3880_0000, 0x3F80_1000, 0x3F80_3000, 0x477F_E000,
            0x477F_EFFF, 0x477F_F000, 0x4780_0000, 0x7F7F_FFFF, 0x7F80_0000, 0xFF80_0000, 0x7F80_0001,
            0x7FC0_0000, 0x7FFF_FFFF, 0xFFC0_1234, 0xFF80_2000, 0x7FA0_0000,
        ];
        let mut r = 0x1234_5678u32;
        for _ in 0..4000 {
            r ^= r << 13;
            r ^= r >> 17;
            r ^= r << 5;
            xs.push(r);
        }
        let cases: Vec<[u32; 4]> = xs.iter().map(|&x| [x, 0, 0, 0]).collect();
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let host = device(false).expect("a hardware SM 6.6 device");
        let got = run(&host, &shader, &cases, None).expect("run");
        let wrong: Vec<String> = xs
            .iter()
            .zip(got)
            .filter_map(|(&x, g)| {
                let want = super::super::f16native::model::emulated(x, false);
                (g & 0xFFFF != want).then(|| format!("{x:#010x}: got {:#06x}, want {want:#06x}", g & 0xFFFF))
            })
            .collect();
        assert!(wrong.is_empty(), "{} of {} differ:\n{}", wrong.len(), xs.len(), wrong.join("\n"));
    }

    #[test]
    fn scalar_load_skip_votes_and_keeps_the_store_after_restoring_exec() {
        let mut body = scalar_load_skip_body().to_vec();
        body.push(0xBEFE_0414); // s_mov_b64 exec, s[20:21]
        let (shader, ops) = emit_scalar_load_test(&body, true);
        let container = crate::Container::parse(&shader.dxil).unwrap();
        let sfi = container.part(crate::FourCC::SFI0).unwrap();
        let features = u64::from_le_bytes(sfi.data.try_into().unwrap());
        assert_ne!(features & 0x4000, 0, "the skip needs a wave vote");
        assert!(ops.iter().any(|op| op.contains("BufferStore") || op.starts_with("bufferStore")));
    }

    #[test]
    fn scalar_load_skip_off_is_the_original_and_unused_votes_need_no_lds() {
        let mut body = scalar_load_skip_body().to_vec();
        body.push(0xBEFE_0414);
        let (off, _) = emit_scalar_load_test(&body, false);
        let (fixed, ops) = emit_scalar_load_test(&body, true);
        let was = lower::TEST_HOST_WAVE32.replace(Some(true));
        let base = build_cs_with(&body, false, [64, 1, 1], true, false);
        lower::TEST_HOST_WAVE32.set(was);
        assert_eq!(off.dxil, base.dxil);
        assert_ne!(fixed.dxil, base.dxil);
        assert!(!ops.iter().any(|op| op.starts_with("lds:")), "{ops:?}");
        let base = crate::Container::parse(&base.dxil).unwrap();
        let fixed = crate::Container::parse(&fixed.dxil).unwrap();
        assert_eq!(
            fixed.part(crate::FourCC::PSV0).unwrap().data,
            base.part(crate::FourCC::PSV0).unwrap().data,
        );
    }

    #[test]
    fn scalar_load_live_after_the_exec_restore_rejects_even_a_partial_overlap() {
        for (opcode, live_reg) in [(8, 12), (9, 13), (10, 15)] {
            let words = [
                s_mov_b32(live_reg, 128),
                0xBE94_047E, // s_mov_b64 s[20:21], exec
                0x7DA4_0080, // v_cmpx_eq_u32 exec, 0, v0
                s_cbranch_execz(3),
                0x3D << 26 | opcode << 18 | 12 << 6 | 4,
                125 << 25,
                vop1(0x001, 0, sgpr(12)),
                0xBEFE_0414, // s_mov_b64 exec, s[20:21]
                vop1(0x001, 0, sgpr(live_reg)),
                S_ENDPGM,
            ];
            let code: Vec<_> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            let p = ir::build(&code, true, 8).unwrap();
            assert!(p.blocks.iter().flat_map(|b| &b.phis).any(|phi| phi.reg == ir::Reg::S(live_reg)));
            assert!(ir::with_scalar_load_skips(|| ir::without_scalar_load_skips(&p)).is_none());
            let body = &words[..words.len() - 1];
            assert_eq!(emit_scalar_load_test(body, true).0.dxil, emit_scalar_load_test(body, false).0.dxil);
        }
    }

    #[test]
    fn scalar_load_skip_does_not_replace_a_wave_wide_rule() {
        use super::super::by_hash::{Rule, TEST_RULE};
        use super::super::WIDENED;

        let mut body = scalar_load_skip_body().to_vec();
        body.push(0xBEFE_0414);
        body.extend([
            0xBE94_047E, // s_mov_b64 s[20:21], exec
            0x7DA4_0080, // v_cmpx_eq_u32 exec, 0, v0
            s_cbranch_execz(3),
            0xD400_0000 | 0x360 << 16 | 14, // v_readlane_b32 s14, v0, 40
            256 | 168 << 9,
            vop1(0x001, 0, sgpr(14)),
            0xBEFE_0414,
        ]);
        let previous = TEST_RULE.replace(Some(Rule::WaveWide));
        let (off, _) = emit_scalar_load_test(&body, false);
        WIDENED.set(0);
        let (on, _) = emit_scalar_load_test(&body, true);
        TEST_RULE.set(previous);
        assert!(WIDENED.get() > 0);
        assert_eq!(on.dxil, off.dxil);
    }

    /// A speed rule's [`Rule::HalfWaves`](super::super::by_hash::Rule::HalfWaves): a wave64
    /// program that reads a lane of the other host wave (`v_readlane_b32` of lane 40) is
    /// translated with each host wave on its own, before every other form: no exchange between
    /// the host waves (fewer group barriers: the forms it tried have only the prologue's, where the
    /// host waves number themselves), said approximate (the read is of the host wave's own lane 8). Without the rule
    /// the two host waves exchange the lane's value and the translation is exact.
    #[test]
    fn a_half_waves_speed_rule_takes_each_host_wave_on_its_own() {
        use super::super::by_hash::{Rule, TEST_SPEED_FORM};
        let body = [
            0xD400_0000 | 0x360 << 16 | 14, // v_readlane_b32 s14, v0, 40
            256 | 168 << 9,
            vop1(0x001, 0, sgpr(14)), // v_mov_b32 v0, s14
        ];
        let translate = |rule: Option<Rule>| {
            let was = lower::TEST_HOST_WAVE32.replace(Some(true));
            let before = TEST_SPEED_FORM.replace(rule);
            let (shader, ops) = super::super::shader::recording(|| build_cs_with(&body, false, [64, 1, 1], true, true));
            let approximate = super::super::last_approximate();
            TEST_SPEED_FORM.set(before);
            lower::TEST_HOST_WAVE32.set(was);
            (shader, ops, approximate)
        };
        let barriers = |ops: &[String]| ops.iter().filter(|op| *op == "barrier").count();
        let (plain, plain_ops, plain_approximate) = translate(None);
        assert!(!plain_approximate);
        let (half, half_ops, half_approximate) = translate(Some(Rule::HalfWaves));
        assert!(barriers(&half_ops) < barriers(&plain_ops), "{half_ops:?} against {plain_ops:?}");
        assert!(half_approximate);
        assert_ne!(half.dxil, plain.dxil);
        // (and the rule ends with the call)
        assert_eq!(translate(None).0.dxil, plain.dxil);
    }

    #[test]
    fn scalar_load_skip_to_a_final_exec_restore_is_not_an_early_out() {
        let mut body = scalar_load_skip_body().to_vec();
        body.extend([0xBEFE_0414, S_ENDPGM]);
        let code: Vec<_> = body.iter().flat_map(|w| w.to_le_bytes()).collect();
        let p = ir::build(&code, true, 8).unwrap();
        ir::with_scalar_load_skips(|| {
            let stripped = ir::without_scalar_load_skips(&p).expect("a proven scalar-load skip");
            let sites = ir::left(&stripped);
            assert_eq!(sites.len(), 1);
            let join = sites[0].to.unwrap();
            assert_eq!(stripped.blocks[join].exit, ir::Exit::End);
            assert!(!sites[0].ends);
        });
    }

    /// [`per_lane_skip`] in wave64 form (`s_and_saveexec_b64`, `s_or_b64 exec`).
    fn per_lane_skip64() -> Vec<u32> {
        let mut body = vec![v_cmp_eq_v0(0), s_and_saveexec_vcc64(20), s_cbranch_execz(2)];
        body.extend_from_slice(&s_load_dwordx4(8, 4));
        body.push(s_or_exec64(20));
        body
    }

    /// [`per_lane_skip`]: the descriptor phi joins the skip's edge and the region's. On the
    /// console the region's scalar load runs once for the wave; the lowering asks for the skip
    /// to be the wave's, the retry takes that one branch wave-wide, and the joined descriptor
    /// is the wave's one, a uniform handle.
    #[test]
    fn a_descriptor_joined_from_two_edges_after_a_per_lane_skip_takes_the_skip_wave_wide() {
        let (handles, widened) = handles_of(&per_lane_skip());
        assert_eq!(widened, 1, "{handles:?}");
        assert!(all_uniform(&handles), "{handles:?}");
    }

    /// Per-lane skips one inside the other, each loading the descriptor: both taken
    /// wave-wide, uniform.
    #[test]
    fn a_descriptor_joined_after_nested_per_lane_skips_takes_both_wave_wide() {
        let mut body = vec![v_cmp_eq_v0(0), s_and_saveexec_vcc(20), s_cbranch_execz(8)];
        body.extend_from_slice(&s_load_dwordx4(8, 4));
        body.extend([v_cmp_eq_v0(1), s_and_saveexec_vcc(21), s_cbranch_execz(2)]);
        body.extend_from_slice(&s_load_dwordx4(8, 4));
        body.extend([s_or_exec(21), s_or_exec(20)]);
        let (handles, widened) = handles_of(&body);
        assert_eq!(widened, 2, "{handles:?}");
        assert!(all_uniform(&handles), "{handles:?}");
    }

    /// A wave32 program on a wave32 host in a group of one wave: the console wave is the
    /// host's, the skip is taken wave-wide.
    #[test]
    fn a_wave32_join_on_a_wave32_host_takes_the_skip_wave_wide() {
        let (handles, widened) = translated(&per_lane_skip(), 32, false, true);
        assert_eq!(widened, 1, "{handles:?}");
        assert!(all_uniform(&handles), "{handles:?}");
    }

    /// A wave64 program on a host of 64-lane waves in a group of one wave: the console wave is
    /// the host's, the skip is taken wave-wide.
    #[test]
    fn a_wave64_join_on_a_wave64_host_takes_the_skip_wave_wide() {
        let (handles, widened) = translated(&per_lane_skip64(), 64, true, false);
        assert_eq!(widened, 1, "{handles:?}");
        assert!(all_uniform(&handles), "{handles:?}");
    }

    /// The same joins in groups of several console waves (four of 32 lanes, on either host;
    /// two of 64 on a wave64 host): each wave would take the skip on its own, so it is not
    /// taken wave-wide. Each lane keeps its own descriptor (non-uniform), nothing is asked of
    /// the retry, and the program is still translated.
    #[test]
    fn a_join_in_a_group_of_several_waves_falls_back_to_non_uniform() {
        for (body, threads, wave64, host_wave32) in [
            (per_lane_skip(), 128, false, true),
            (per_lane_skip(), 128, false, false),
            (per_lane_skip64(), 128, true, false),
        ] {
            let (handles, widened) = translated(&body, threads, wave64, host_wave32);
            let case = format!("{threads} threads, wave64 {wave64}, wave32 host {host_wave32}");
            assert_eq!(widened, 0, "{case}: {handles:?}");
            assert!(all_non_uniform(&handles), "{case}: {handles:?}");
        }
    }

    /// [`per_lane_skip`] with a group barrier (`s_barrier`) in the skipped region, in a group of
    /// four waves: taking the skip wave-wide would leave the barrier to the waves with a lane
    /// in the region, and the group would wait for the others forever. Not widened: each
    /// lane's own descriptor, non-uniform, and still a translation.
    #[test]
    fn a_join_after_a_skip_holding_a_group_barrier_in_several_waves_falls_back_to_non_uniform() {
        let mut body = vec![v_cmp_eq_v0(0), s_and_saveexec_vcc(20), s_cbranch_execz(3)];
        body.extend_from_slice(&s_load_dwordx4(8, 4));
        body.extend([S_BARRIER, s_or_exec(20)]);
        for host_wave32 in [true, false] {
            let (handles, widened) = translated(&body, 128, false, host_wave32);
            assert_eq!(widened, 0, "wave32 host {host_wave32}: {handles:?}");
            assert!(all_non_uniform(&handles), "wave32 host {host_wave32}: {handles:?}");
        }
    }

    /// A panic inside [`lower::with_split_joins`] (caught, as a compile worker does) leaves the
    /// setting it found: the next program on the thread is widened again, and inside an outer
    /// `with_split_joins` it stays per-lane.
    #[test]
    fn a_panic_inside_with_split_joins_restores_the_setting_before() {
        let caught = std::panic::catch_unwind(|| lower::with_split_joins(|| panic!("a lowering that panics")));
        assert!(caught.is_err());
        let (handles, widened) = handles_of(&per_lane_skip());
        assert_eq!(widened, 1, "{handles:?}");
        assert!(all_uniform(&handles), "{handles:?}");
        lower::with_split_joins(|| {
            let caught = std::panic::catch_unwind(|| lower::with_split_joins(|| panic!("a lowering that panics")));
            assert!(caught.is_err());
            let (handles, widened) = handles_of(&per_lane_skip());
            assert_eq!(widened, 0, "{handles:?}");
            assert!(all_non_uniform(&handles), "{handles:?}");
        });
    }

    /// A console mesh program of one wave of 32 lanes with a raw buffer view in its table (user
    /// data 0, so `s8` after the 8 system SGPRs: [`HwStage::user_sgpr`]): `s[12:15]` holds the
    /// view's descriptor, the lane's number is in `v0`, then `body` runs and every lane stores
    /// `v0` through `s[12:15]`. It exports nothing. Translated as `emit` does, and validated
    /// where `dxil.dll` is. The heap handles it made.
    fn mesh_handles_of(body: &[u32]) -> Vec<(bool, bool)> {
        super::super::shader::HEAP_HANDLES.with(|h| h.borrow_mut().clear());
        mesh_shader(body, 32, true);
        let handles = super::super::shader::HEAP_HANDLES.with(|h| h.take());
        assert!(!handles.is_empty(), "no heap handle made");
        handles
    }

    /// [`mesh_handles_of`]'s program with `threads` threads, with or without its `store`:
    /// its translation.
    fn mesh_shader(body: &[u32], threads: u32, store: bool) -> HostShader {
        let mut words = vec![s_mov_b32(9, 0x80)];
        words.extend_from_slice(&s_load_dwordx4(12, 8));
        // v_mbcnt_lo_u32_b32 v0, -1, 0
        words.extend([0xD765_0000, 193 | 128 << 9]);
        words.extend_from_slice(body);
        if store {
            words.extend_from_slice(&buffer_store_dword(0, 12, 0));
        }
        words.push(S_ENDPGM);
        let native = NativeProgram {
            stage: HwStage::Ms,
            wave64: false,
            vgprs: 8,
            layout: vec![RootParam {
                root: RootType::Table,
                table_offset_dwords: 0,
                sgprs: 1,
                base_register: 0,
                user_data: 0,
                slot: 0,
            }],
            used: vec![UsedResource {
                kind: ResourceType::Uav,
                root: RootType::Table,
                table_offset_dwords: 0,
                lower_bound: 0,
                stride: 0,
                dwords: 4,
                user_data: 0,
                slot: 0,
            }],
            io: StageIo::Ms(crate::native::MeshIo {
                outputs: Vec::new(),
                clip_cntl: 0,
                threads,
                max_vertices: 3,
                max_primitives: 1,
                topology: 2,
                lds_bytes: 0,
            }),
            code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
            postfx: Vec::new(),
        };
        let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
        let st = structure::structure(&p).expect("structure");
        let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
        let io = io::raise(&p, &native).expect("io::raise");
        let c = crate::dxbc::Container { digest: [0; 16], version: (0, 0), size: 0, parts: Vec::new(), raw: &[] };
        super::super::WIDENED.set(0);
        let shader = super::super::emit(&c, &native, &p, &st, &io, &res).expect("emit");
        assert_eq!(shader.stage, HwStage::Ms);
        assert_eq!(super::super::WIDENED.get(), 0, "a mesh program is not widened");
        if let Ok(mut v) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
            let mut copy = shader.dxil.clone();
            v.validate(&mut copy).expect("DXIL validation failed");
        }
        shader
    }

    /// Thread 0 asks for 2 vertices and 1 primitive (`m0 = 2 | 1 << 12`, `s_sendmsg` 9 behind
    /// `v0 == 0`).
    fn mesh_count_request() -> [u32; 10] {
        [
            s_mov_b32(20, 128 + 2),
            s_mov_b32(21, 128 + 1),
            // s_lshl_b32 s22, s21, 12
            0x8000_0000 | 0x1E << 23 | 22 << 16 | (128 + 12) << 8 | 21,
            // s_or_b32 s23, s20, s22
            0x8000_0000 | 0x10 << 23 | 23 << 16 | 22 << 8 | 20,
            v_cmp_eq_v0(0),
            s_and_saveexec_vcc(24),
            s_cbranch_execz(2),
            // s_mov_b32 m0, s23
            s_mov_b32(124, 23),
            // s_sendmsg 9 (the allocation request)
            0xBF90_0009,
            s_or_exec(24),
        ]
    }

    /// `LARP_MESH_FOLD` (`bitcode::opt::mesh_fold`) through the lowering, on a host of 32-lane
    /// waves: a mesh program of 64 to 128 threads folds (with `LARP_MESH_EXACT`'s own counts
    /// in `dyn` alone, with the maxima in every form) and validates; one that stores to a
    /// buffer, one of 32 threads and every program inside `without_mesh_fold` are byte for
    /// byte the translation without the switch.
    #[test]
    fn mesh_fold_folds_through_the_lowering_and_the_plain_twin_is_the_translation_without_it() {
        use super::super::bitcode::opt::mesh_fold::{Mode, TEST_MESH_FOLD, take_last};
        use super::super::lower::meshexact::TEST_MESH_EXACT;
        let body = mesh_count_request();
        let with = |mode: Option<Mode>, exact: bool, threads: u32, store: bool| {
            let was = (TEST_MESH_FOLD.replace(Some(mode)), TEST_MESH_EXACT.replace(Some(exact)), lower::TEST_HOST_WAVE32.replace(Some(true)));
            take_last();
            let shader = mesh_shader(&body, threads, store);
            let said = take_last();
            let twin = super::super::without_mesh_fold(|| mesh_shader(&body, threads, store));
            assert!(take_last().is_none(), "the fold looked at the twin");
            TEST_MESH_FOLD.set(was.0);
            TEST_MESH_EXACT.set(was.1);
            lower::TEST_HOST_WAVE32.set(was.2);
            (shader, twin, said)
        };
        for exact in [false, true] {
            for threads in [64, 96, 128] {
                let (off, off_twin, said) = with(None, exact, threads, false);
                assert!(said.is_none() && off == off_twin);
                for mode in [Mode::V1, Mode::V2, Mode::Dyn] {
                    let (on, twin, said) = with(Some(mode), exact, threads, false);
                    assert!(twin == off, "{mode:?}, exact {exact}, {threads} threads: the twin is not the plain translation");
                    let said = said.expect("a mesh program the fold looks at");
                    assert_eq!(on.dxil != off.dxil, said.is_ok(), "{mode:?}, exact {exact}, {threads} threads");
                    assert_eq!((&on.user_data, &on.root_srvs, &on.root_cbvs), (&off.user_data, &off.root_srvs, &off.root_cbvs));
                    // (with its own counts `v1` folds only where they fold to constants in the entry block)
                    assert!(said.is_ok() || (exact && mode != Mode::Dyn), "{mode:?}, exact {exact}, {threads} threads: {said:?}");
                    if let Ok(f) = said {
                        assert_eq!((f.threads, f.trips), (threads, mode == Mode::Dyn), "{mode:?}, exact {exact}");
                        assert!(f.plain || exact, "{mode:?}, {threads} threads");
                    }
                }
            }
            // not folded: a buffer store, 32 threads
            for (threads, store) in [(128, true), (32, false)] {
                let (off, ..) = with(None, exact, threads, store);
                let (on, twin, _) = with(Some(Mode::Dyn), exact, threads, store);
                assert!(on == off && twin == off, "exact {exact}, {threads} threads, store {store}");
            }
        }
    }

    /// [`per_lane_skip`] in a mesh program (the descriptor `s[12:15]`, loaded again in the
    /// region from the table at `s[8:9]`): only compute programs take a skip wave-wide, so each
    /// lane keeps its own descriptor (non-uniform) and the mesh program still translates.
    #[test]
    fn a_descriptor_joined_after_a_per_lane_skip_in_a_mesh_program_is_non_uniform() {
        let mut body = vec![v_cmp_eq_v0(0), s_and_saveexec_vcc(20), s_cbranch_execz(2)];
        body.extend_from_slice(&s_load_dwordx4(12, 8));
        body.push(s_or_exec(20));
        let handles = mesh_handles_of(&body);
        assert!(all_non_uniform(&handles), "{handles:?}");
    }

    /// The control for [`a_descriptor_joined_after_a_per_lane_skip_in_a_mesh_program_is_non_uniform`]:
    /// the same mesh program without the skip makes a uniform handle.
    #[test]
    fn a_descriptor_loaded_once_in_a_mesh_program_is_uniform() {
        let handles = mesh_handles_of(&[]);
        assert!(all_uniform(&handles), "{handles:?}");
    }

    /// `LARP_MESH_EXACT` (`meshexact.rs`, on unless `0`): thread 0 of a mesh program asks for 2 vertices and
    /// 1 primitive (`m0 = 2 | 1 << 12`, `s_sendmsg` 9 behind `v0 == 0`); with the switch the
    /// counts are the program's own, without it the maxima; both validate.
    #[test]
    fn a_mesh_program_takes_its_own_counts_with_mesh_exact() {
        use super::super::lower::meshexact::{TEST_MESH_EXACT, TEST_MESH_TOOK};
        let body = mesh_count_request();
        for on in [false, true] {
            let was = TEST_MESH_EXACT.replace(Some(on));
            TEST_MESH_TOOK.set(None);
            let handles = mesh_handles_of(&body);
            let took = TEST_MESH_TOOK.take();
            TEST_MESH_EXACT.set(was);
            assert!(all_uniform(&handles), "{handles:?}");
            assert_eq!(took, on.then_some(true), "switch {on}");
        }
    }

    /// A wave64 program on a wave32 host, in a group of one console wave and of two: each
    /// console wave is two host waves, and such programs go through the forms of their own
    /// (`emit_forms`), so the skip is not taken wave-wide. Each lane keeps its own descriptor
    /// (non-uniform), nothing is asked of the retry, and the program is still translated.
    #[test]
    fn a_wave64_join_split_across_wave32_halves_falls_back_to_non_uniform() {
        for threads in [64, 128] {
            let (handles, widened) = translated(&per_lane_skip64(), threads, true, true);
            assert_eq!(widened, 0, "{threads} threads: {handles:?}");
            assert!(all_non_uniform(&handles), "{threads} threads: {handles:?}");
        }
    }

    /// [`per_lane_skip`] where the skip is not taken wave-wide (the form after the retry
    /// failed): each lane's own descriptor, a non-uniform handle, and still a translation.
    #[test]
    fn a_descriptor_joined_after_a_skip_left_per_lane_falls_back_to_non_uniform() {
        let (handles, widened) = lower::with_split_joins(|| handles_of(&per_lane_skip()));
        assert_eq!(widened, 0, "{handles:?}");
        assert!(all_non_uniform(&handles), "{handles:?}");
    }

    /// The same join after a branch on SCC of a scalar compare: the whole wave goes one way;
    /// uniform, nothing asked.
    #[test]
    fn a_descriptor_joined_after_a_scalar_branch_stays_uniform() {
        let mut body = vec![
            // s_cmp_eq_u32 s0, 0
            0xBF00_0000 | 0x06 << 16 | 128 << 8,
            // s_cbranch_scc0 over the load
            0xBF80_0000 | 4 << 16 | 2,
        ];
        body.extend_from_slice(&s_load_dwordx4(8, 4));
        let (handles, widened) = handles_of(&body);
        assert_eq!(widened, 0, "{handles:?}");
        assert!(all_uniform(&handles), "{handles:?}");
    }

    /// [`per_lane_skip`] with another scalar the region writes (`s12`) read past the join: with
    /// the skip the wave's, every lane holds the wave's `s12` as on the console; uniform.
    #[test]
    fn a_descriptor_joined_beside_another_escaping_scalar_is_uniform_once_the_skip_is_the_waves() {
        let mut body = vec![s_mov_b32(12, 128), v_cmp_eq_v0(0), s_and_saveexec_vcc(20), s_cbranch_execz(3)];
        body.extend_from_slice(&s_load_dwordx4(8, 4));
        body.extend([s_mov_b32(12, 133), s_or_exec(20), vop1(0x001, 0, sgpr(12))]);
        let (handles, widened) = handles_of(&body);
        assert_eq!(widened, 1, "{handles:?}");
        assert!(all_uniform(&handles), "{handles:?}");
    }

    /// [`per_lane_skip`] taken by `s_cbranch_execnz` (the region runs only when no lane is left
    /// in the mask): wave-wide too, uniform.
    #[test]
    fn a_descriptor_joined_after_an_execnz_skip_is_uniform_once_the_skip_is_the_waves() {
        let mut body = vec![v_cmp_eq_v0(0), s_and_saveexec_vcc(20), 0xBF80_0000 | 9 << 16 | 2];
        body.extend_from_slice(&s_load_dwordx4(8, 4));
        body.push(s_or_exec(20));
        let (handles, widened) = handles_of(&body);
        assert_eq!(widened, 1, "{handles:?}");
        assert!(all_uniform(&handles), "{handles:?}");
    }

    /// A one-group console compute program of 32 threads (wave32) with two raw buffer views in
    /// its table, at table bytes 0 and 32 (`s4` the table, `s0..s3` root constants): `s[8:11]`
    /// holds the first view's descriptor, then `body` runs. Translated as `emit` does, and
    /// validated where `dxil.dll` is.
    fn build_two_view_cs(body: &[u32]) -> HostShader {
        let mut words = vec![s_mov_b32(5, 0x80)];
        words.extend_from_slice(&s_load_dwordx4(8, 4));
        words.extend_from_slice(body);
        words.push(S_ENDPGM);
        let used = |at: u32| UsedResource {
            kind: ResourceType::Uav,
            root: RootType::Table,
            table_offset_dwords: at,
            lower_bound: at / 8,
            stride: 0,
            dwords: 4,
            user_data: 4,
            slot: 1,
        };
        let native = NativeProgram {
            stage: HwStage::Cs,
            wave64: false,
            vgprs: 8,
            layout: vec![
                RootParam { root: RootType::Constants, table_offset_dwords: 0, sgprs: 4, base_register: 0, user_data: 0, slot: 0 },
                RootParam { root: RootType::Table, table_offset_dwords: 0, sgprs: 1, base_register: 0, user_data: 4, slot: 1 },
            ],
            used: vec![used(0), used(8)],
            io: StageIo::Cs(ComputeIo { rsrc2: 5 << 1, threads: [32, 1, 1] }),
            code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
            postfx: Vec::new(),
        };
        let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
        let st = structure::structure(&p).expect("structure");
        let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
        let io = io::raise(&p, &native).expect("io::raise");
        // (as `emit` translates it, its retries included)
        let c = crate::dxbc::Container { digest: [0; 16], version: (0, 0), size: 0, parts: Vec::new(), raw: &[] };
        let shader = super::super::emit(&c, &native, &p, &st, &io, &res).expect("emit");
        if let Ok(mut v) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
            let mut copy = shader.dxil.clone();
            v.validate(&mut copy).expect("DXIL validation failed");
        }
        shader
    }

    /// A device as [`device`] makes it, with the debug layer and GPU-based validation on when
    /// `LARP_TEST_GBV` is set: then an error if either cannot be turned on or the device has no
    /// info queue (no debug layer on it), rather than a device without them.
    fn checked_device(warp: bool) -> Result<Host, String> {
        let gbv = dilih_core::switch::on("LARP_TEST_GBV");
        if gbv {
            // SAFETY: a plain D3D12 call with a valid out pointer, before any device is made.
            unsafe {
                let mut debug: Option<ID3D12Debug1> = None;
                D3D12GetDebugInterface(&mut debug)
                    .map_err(|e| format!("LARP_TEST_GBV: no debug interface: {}", e.message()))?;
                let d = debug.ok_or("LARP_TEST_GBV: no ID3D12Debug1 for GPU-based validation")?;
                d.EnableDebugLayer();
                d.SetEnableGPUBasedValidation(true);
            }
        }
        let host = device(warp)?;
        if gbv {
            host.device
                .cast::<ID3D12InfoQueue>()
                .map_err(|e| format!("LARP_TEST_GBV: the device has no info queue: {}", e.message()))?;
        }
        Ok(host)
    }

    /// Forgets the debug layer's stored messages on `host`'s device.
    fn clear_debug_messages(host: &Host) {
        if let Ok(queue) = host.device.cast::<ID3D12InfoQueue>() {
            // SAFETY: a plain call on a live info queue.
            unsafe { queue.ClearStoredMessages() };
        }
    }

    /// The debug layer's stored messages on `host`'s device (none without it), each with its
    /// severity (`D3D12_MESSAGE_SEVERITY`: 0 corruption, 1 error, 2 warning, 3 info, 4 message).
    /// An error if the device has no info queue (no debug layer).
    fn debug_messages(host: &Host) -> Result<Vec<(i32, String)>, String> {
        let queue = host.device.cast::<ID3D12InfoQueue>().map_err(|e| format!("no info queue: {}", e.message()))?;
        let mut out = Vec::new();
        // SAFETY: the message is read into a buffer of the length the queue reports.
        unsafe {
            for i in 0..queue.GetNumStoredMessages() {
                let mut len = 0usize;
                let _ = queue.GetMessage(i, None, &mut len);
                let mut buffer = vec![0u64; len.div_ceil(8)];
                let m = buffer.as_mut_ptr().cast::<D3D12_MESSAGE>();
                if queue.GetMessage(i, Some(m), &mut len).is_ok() {
                    let m = &*m;
                    let b = std::slice::from_raw_parts(m.pDescription, m.DescriptionByteLength.saturating_sub(1));
                    out.push((m.Severity.0, String::from_utf8_lossy(b).into_owned()));
                }
            }
        }
        Ok(out)
    }

    /// Runs `shader` (from [`build_two_view_cs`]) as one group of 32 threads on `host`, the
    /// table's first view the raw buffer view of bytes 0..256 of a buffer (heap slot 0), the
    /// second that of bytes 256..512 (slot 1); the table's list (t252) names them. The buffer's
    /// 128 dwords after the run.
    fn run_two_views(host: &Host, shader: &HostShader) -> Result<Vec<u32>, String> {
        let (root, pso) = host.compute_pipeline(shader)?;
        let device = &host.device;
        // SAFETY: D3D12 calls on live objects with valid descriptions; the list's resources
        // outlive its execution (waited for below).
        unsafe {
            let queue: ID3D12CommandQueue = device
                .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                .map_err(|e| e.to_string())?;
            let alloc: ID3D12CommandAllocator =
                device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).map_err(|e| e.to_string())?;
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).map_err(|e| e.to_string())?;
            let target = buffer(device, 512, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
            let zeros = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
            let back = buffer(device, 512, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: 2,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .map_err(|e| e.to_string())?;
            // (the root signature indexes the sampler heap too: one must be bound)
            let samplers: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER,
                    NumDescriptors: 1,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .map_err(|e| e.to_string())?;
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
            let cpu = heap.GetCPUDescriptorHandleForHeapStart();
            for k in 0..2u64 {
                let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_UAV {
                            FirstElement: 64 * k,
                            NumElements: 64,
                            Flags: D3D12_BUFFER_UAV_FLAG_RAW,
                            ..Default::default()
                        },
                    },
                };
                let at = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + k as usize * step };
                device.CreateUnorderedAccessView(&target, None, Some(&uav), at);
            }
            // the table's list: the descriptor at table byte b is the view at the slot in dword b / 32
            let lists = buffer(device, 256, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
            let mut p = std::ptr::null_mut();
            lists.Map(0, None, Some(&mut p)).map_err(|e| e.to_string())?;
            std::ptr::write_bytes(p.cast::<u8>(), 0, 256);
            p.cast::<u32>().add(1).write(1);
            lists.Unmap(0, None);
            list.SetDescriptorHeaps(&[Some(heap.clone()), Some(samplers.clone())]);
            list.SetComputeRootSignature(&root);
            list.SetPipelineState(&pso);
            let mut views: Vec<(u8, u8)> = shader
                .root_cbvs
                .iter()
                .map(|&r| (r, 0))
                .chain(shader.root_srvs.iter().map(|&r| (r, 1)))
                .chain(shader.root_uavs.iter().map(|&r| (r, 2)))
                .collect();
            views.sort_unstable();
            views.dedup();
            let zero_va = zeros.GetGPUVirtualAddress();
            let mut scratch = Vec::new();
            for (k, &(slot, kind)) in views.iter().enumerate() {
                let param = 1 + k as u32;
                match kind {
                    0 => list.SetComputeRootConstantBufferView(param, zero_va),
                    1 if slot == super::super::SLOT_TABLES => list.SetComputeRootShaderResourceView(param, lists.GetGPUVirtualAddress()),
                    1 => list.SetComputeRootShaderResourceView(param, zero_va),
                    _ => {
                        let b = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
                        list.SetComputeRootUnorderedAccessView(param, b.GetGPUVirtualAddress());
                        scratch.push(b);
                    }
                }
            }
            let dwords = shader.user_data_dwords().max(1) as usize;
            let mut ud = vec![0u32; dwords];
            for u in &shader.user_data {
                ud[u.index as usize] = match (u.root, u.slot) {
                    (RootType::Constants, 0) | (RootType::Table, 1) => 0,
                    other => return Err(format!("unexpected user data {other:?}")),
                };
            }
            list.SetComputeRoot32BitConstants(0, ud.len() as u32, ud.as_ptr().cast(), 0);
            list.Dispatch(1, 1, 1);
            list.ResourceBarrier(&[transition(&target, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            list.CopyBufferRegion(&back, 0, &target, 0, 512);
            list.Close().map_err(|e| e.to_string())?;
            queue.ExecuteCommandLists(&[Some(list.cast().map_err(|e| e.to_string())?)]);
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(|e| e.to_string())?;
            queue.Signal(&fence, 1).map_err(|e| e.to_string())?;
            let start = std::time::Instant::now();
            while fence.GetCompletedValue() < 1 {
                if let Err(e) = device.GetDeviceRemovedReason() {
                    return Err(format!("device removed: {e}"));
                }
                if start.elapsed().as_secs() > 60 {
                    return Err("the dispatch did not complete".to_owned());
                }
                std::thread::yield_now();
            }
            let mut p = std::ptr::null_mut();
            back.Map(0, None, Some(&mut p)).map_err(|e| e.to_string())?;
            let out = std::slice::from_raw_parts(p.cast::<u32>(), 128).to_vec();
            back.Unmap(0, None);
            Ok(out)
        }
    }

    /// Lanes 0..7 of a wave of 32 load the table's second descriptor in a region the others
    /// skip (`s_and_saveexec` of `v_cmp_gt_u32 8, v0`, `s_cbranch_execz`), and after the join
    /// every lane stores 1 at byte `4 * (lane + 1)` through `s[8:11]`. On the console the
    /// region's scalar load runs once for the wave, so every lane stores through the second
    /// view. Per backend (hardware, WARP): the view each lane stored through. With
    /// `LARP_TEST_GBV` (the debug layer and GPU-based validation) the hardware backend must run
    /// and the debug layer must report no corruption, error or warning; WARP may refuse the
    /// console's wave size.
    #[test]
    fn lanes_that_skipped_a_region_store_through_the_descriptor_it_loaded() {
        let gbv = dilih_core::switch::on("LARP_TEST_GBV");
        const VCC_LO: u32 = 106;
        const EXEC_LO: u32 = 126;
        let body = [
            // v_cmp_gt_u32 vcc_lo, 8, v0
            0x7C00_0000 | 0xC4 << 17 | (128 + 8),
            // s_mov_b32 s13, 32
            s_mov_b32(13, 128 + 32),
            // s_and_saveexec_b32 s20, vcc_lo
            0xBE80_0000 | 20 << 16 | 0x3C << 8 | VCC_LO,
            // s_cbranch_execz over the load
            0xBF80_0000 | 8 << 16 | 2,
            // s_load_dwordx4 s[8:11], s[4:5], s13 (the table's second descriptor)
            s_load_dwordx4_at(8, 4, 13)[0],
            s_load_dwordx4_at(8, 4, 13)[1],
            // s_or_b32 exec_lo, exec_lo, s20
            0x8000_0000 | 0x10 << 23 | EXEC_LO << 16 | 20 << 8 | EXEC_LO,
            // v_lshlrev_b32 v1, 2, v0; v_add_nc_u32 v1, 4, v1; v_mov_b32 v2, 1
            0x1A << 25 | 1 << 17 | (128 + 2), // (vsrc1 v0: 0 in bits 9..17)
            0x25 << 25 | 1 << 17 | 1 << 9 | (128 + 4),
            vop1(0x001, 2, 128 + 1),
            // buffer_store_dword v2, v1, s[8:11], 0 offen
            0x38 << 26 | 0x1C << 18 | 1 << 12,
            0x80 << 24 | (8 >> 2) << 16 | 2 << 8 | 1,
        ];
        let shader = build_two_view_cs(&body);
        let mut wrong = Vec::new();
        let mut ran = Vec::new();
        let mut skipped = Vec::new();
        for (backend, warp) in [("hardware", false), ("WARP", true)] {
            let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let host = match checked_device(warp) {
                Ok(host) => host,
                Err(e) => {
                    eprintln!("{backend}: no device: {e}");
                    skipped.push(format!("{backend}: no device: {e}"));
                    continue;
                }
            };
            // (what the debug layer said of making the device, such as CheckFeatureSupport being
            // superseded under the Agility SDK, is not this program's)
            clear_debug_messages(&host);
            // (WARP's waves are not of 32 lanes: a pipeline that keeps the console's wave of 32
            // is refused there)
            if let Err(e) = host.compute_pipeline(&shader) {
                eprintln!("{backend}: no pipeline: {e}");
                skipped.push(format!("{backend}: no pipeline: {e}"));
                continue;
            }
            let got = run_two_views(&host, &shader);
            let messages = match debug_messages(&host) {
                Ok(messages) => messages,
                Err(e) if gbv => panic!("{backend}: LARP_TEST_GBV: {e}"),
                Err(_) => Vec::new(),
            };
            for (severity, m) in messages {
                eprintln!("{backend} debug layer ({severity}): {m}");
                if gbv && severity <= 2 {
                    wrong.push(format!("{backend}: debug layer message of severity {severity}: {m}"));
                }
            }
            ran.push(backend);
            let words = match got {
                Ok(words) => words,
                Err(e) => panic!("{backend}: {e}"),
            };
            let by: Vec<char> = (0..32)
                .map(|lane| match (words[lane + 1], words[64 + lane + 1]) {
                    (0, 1) => 'B',
                    (1, 0) => 'A',
                    (0, 0) => '-',
                    _ => '?',
                })
                .collect();
            let by: String = by.into_iter().collect();
            eprintln!("{backend}: lanes 0..31 stored through {by}");
            if by != "B".repeat(32) {
                wrong.push(format!("{backend}: a lane that skipped the region stored through another view: {by}"));
            }
        }
        if gbv {
            assert!(ran.contains(&"hardware"), "LARP_TEST_GBV: the hardware backend did not run ({})", skipped.join("; "));
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// MUBUF `buffer_atomic_add` (0x32) or `buffer_atomic_cmpswap` (0x31)
    /// `vdata, vaddr, s[srsrc:srsrc+3], 0 [idxen]`, returning the memory's
    /// value with `glc`.
    const fn buffer_atomic(op: u8, vdata: u8, vaddr: u8, srsrc: u8, idxen: bool, glc: bool) -> [u32; 2] {
        let [w0, w1] = mubuf(op, vdata, vaddr, srsrc, idxen, 0);
        [w0 | (glc as u32) << 14, w1]
    }

    /// A buffer atomic (`op`) through a view picked from the heap, at
    /// element 1 of the slot in root constant 3, or at byte 0 of the
    /// table's raw view (`heap` false): the `dx.op` calls and handles it
    /// emits.
    fn atomic_ops(op: u8, heap: bool) -> Vec<String> {
        // s7 = 0 (the heap's high dword), v5 = 1 (the element), v0 = 7, v1 = 3.
        let mut body = vec![s_mov_b32(7, 0x80), vop1(0x001, 5, 129), vop1(0x001, 0, 135), vop1(0x001, 1, 131)];
        let srsrc = if heap {
            body.extend(s_load_dwordx4_at(12, 6, 3));
            12
        } else {
            8
        };
        body.extend(buffer_atomic(op, 0, 5, srsrc, heap, true));
        let (_, ops) = super::super::shader::recording(|| build_cs(&body, heap));
        ops
    }

    fn after<'a>(ops: &'a [String], handle: &str) -> Vec<&'a str> {
        let at = ops.iter().position(|o| o == handle).unwrap_or_else(|| panic!("no {handle} in {ops:?}"));
        ops[at + 1..].iter().map(String::as_str).collect()
    }

    /// An atomic through a view the program picks from the heap is a typed
    /// one at the element where the host's table marks the slot's view as
    /// one of a 32-bit integer format (a typed view on the host, unsigned
    /// or signed as the table says), raw
    /// elsewhere; one through the table's view stays raw alone.
    #[test]
    fn heap_atomics_go_typed_through_integer_views_and_raw_elsewhere() {
        for (op, name) in [(0x32, "atomicBinOp.i32"), (0x31, "atomicCompareExchange.i32")] {
            let ops = atomic_ops(op, true);
            for handle in ["handle 0x100a 0x105", "handle 0x100a 0x104"] {
                let typed = after(&ops, handle);
                assert_eq!(typed.iter().find(|o| o.starts_with("atomic")), Some(&name), "{handle}: {ops:?}");
            }
            assert_eq!(ops.iter().filter(|o| *o == name).count(), 3, "two typed and a raw {name}: {ops:?}");
            assert!(ops.iter().any(|o| o == "handle 0x100b 0x0"), "the raw handle: {ops:?}");

            let ops = atomic_ops(op, false);
            assert!(!ops.iter().any(|o| o.starts_with("handle 0x100a")), "no typed handle: {ops:?}");
            assert_eq!(ops.iter().filter(|o| *o == name).count(), 1, "{ops:?}");
        }
    }

    /// `body` translated ([`build_cs`], validated where `dxil.dll` is) with `LARP_GLC_COHERENT`
    /// as `mode`: the DXIL, the handles it made, and the views it declared globally coherent.
    fn coherent_cs(body: &[u32], mode: super::super::GlcCoherent) -> (Vec<u8>, Vec<String>, u32) {
        use super::super::TEST_GLC_COHERENT;
        TEST_GLC_COHERENT.set(Some(mode));
        let (shader, ops) = super::super::shader::recording(|| build_cs(body, false));
        TEST_GLC_COHERENT.set(None);
        let handles = ops.into_iter().filter(|o| o.starts_with("handle ")).collect();
        (shader.dxil, handles, super::super::last_coherent_views())
    }

    /// `LARP_GLC_COHERENT`: a store with `glc` through the table's raw view makes every UAV
    /// handle of that view globally coherent (`0x100b | 0x4000`), the program's own store
    /// through it too; a store without `glc`, or the switch off, leaves the translation as it
    /// was, byte for byte.
    #[test]
    fn a_glc_store_declares_its_view_globally_coherent() {
        use super::super::GlcCoherent::{Off, On};
        let [w0, w1] = buffer_store_dword(1, 8, 4);
        let glc = [w0 | 1 << 14, w1];
        let plain = [w0, w1];

        let (dxil, handles, views) = coherent_cs(&glc, On);
        assert_eq!(views, 1, "{handles:?}");
        assert!(handles.iter().any(|h| h == "handle 0x500b 0x0"), "{handles:?}");
        assert!(!handles.iter().any(|h| h == "handle 0x100b 0x0"), "no plain UAV handle of the view: {handles:?}");

        let (off, off_handles, off_views) = coherent_cs(&glc, Off);
        assert_eq!(off_views, 0);
        assert!(off_handles.iter().all(|h| !h.starts_with("handle 0x5")), "{off_handles:?}");
        assert_ne!(dxil, off);

        let (on_plain, plain_handles, plain_views) = coherent_cs(&plain, On);
        assert_eq!(plain_views, 0, "{plain_handles:?}");
        assert_eq!(on_plain, coherent_cs(&plain, Off).0, "without glc the switch changes nothing");
    }

    /// `LARP_GLC_COHERENT`: `dlc` on a load counts as `glc` does; `glc` on an atomic (the value
    /// from before) counts only with `atomics`.
    #[test]
    fn glc_dlc_loads_count_and_returning_atomics_only_when_asked() {
        use super::super::GlcCoherent::{Atomics, On};
        // MUBUF buffer_load_dword (0x0C) v2, s[8:11] at byte 8, with dlc (bit 15 of the first word)
        let [w0, w1] = mubuf(0x0C, 2, 0, 8, false, 8);
        let (_, handles, views) = coherent_cs(&[w0 | 1 << 15, w1], On);
        assert_eq!(views, 1, "{handles:?}");
        assert!(handles.iter().any(|h| h == "handle 0x500b 0x0"), "{handles:?}");

        // v5 = 0 (the byte), v0 = 7; buffer_atomic_add v0, v5, s[8:11] glc
        let mut body = vec![vop1(0x001, 5, 128), vop1(0x001, 0, 135)];
        body.extend(buffer_atomic(0x32, 0, 5, 8, false, true));
        let (_, handles, views) = coherent_cs(&body, On);
        assert_eq!(views, 0, "a returning atomic alone: {handles:?}");
        let (_, handles, views) = coherent_cs(&body, Atomics);
        assert_eq!(views, 1, "{handles:?}");
        assert!(handles.iter().any(|h| h == "handle 0x500b 0x0"), "{handles:?}");
    }

    /// SMEM `s_buffer_load_dword*` (`op` 0x09 = x2, 0x0A = x4, 0x0B = x8, 0x0C = x16)
    /// `s[dst..], s[base:base+3], s<soffset>`.
    const fn s_buffer_load_at(op: u32, dst: u8, base: u8, soffset: u8) -> [u32; 2] {
        [0x3D << 26 | (op & 0xFF) << 18 | (dst as u32) << 6 | (base as u32 >> 1), (soffset as u32) << 25]
    }

    /// `LARP_SMEM_VEC=1`: multi-dword `s_buffer_load_dwordx8` on an SRV emits 2 vectorized
    /// `rawBufferLoad`s instead of 8 scalar ones, and gives the exact same 8 dwords as the scalar
    /// path on both the hardware GPU and WARP across aligned, unaligned, boundary-straddling and
    /// out-of-bounds byte offsets.
    #[test]
    fn smem_vec_matches_scalar_raw_buffer_loads() {
        let mut words = vec![s_mov_b32(5, 0x80)];
        // s[8:11] = UAV (table entry 0), s[12:15] = SRV (table entry 1, offset 32 bytes).
        words.extend_from_slice(&s_load_dwordx4(8, 4));
        let mut load_srv = s_load_dwordx4(12, 4);
        load_srv[1] |= 32;
        words.extend_from_slice(&load_srv);
        // s[16:23] = s_buffer_load_dwordx8(s[12:15], s0)
        words.extend_from_slice(&s_buffer_load_at(0x0B, 16, 12, 0));
        for k in 0..8u8 {
            words.push(vop1(0x001, k, sgpr(16 + k)));
            words.extend_from_slice(&buffer_store_dword(k, 8, u16::from(k) * 4));
        }
        words.push(S_ENDPGM);

        let build = |vec_on: bool| -> (HostShader, Vec<String>) {
            let native = NativeProgram {
                stage: HwStage::Cs,
                wave64: false,
                vgprs: 8,
                layout: vec![
                    RootParam {
                        root: RootType::Constants,
                        table_offset_dwords: 0,
                        sgprs: 4,
                        base_register: 0,
                        user_data: 0,
                        slot: 0,
                    },
                    RootParam {
                        root: RootType::Table,
                        table_offset_dwords: 0,
                        sgprs: 1,
                        base_register: 0,
                        user_data: 4,
                        slot: 1,
                    },
                ],
                used: vec![
                    UsedResource {
                        kind: ResourceType::Uav,
                        root: RootType::Table,
                        table_offset_dwords: 0,
                        lower_bound: 0,
                        stride: 0,
                        dwords: 4,
                        user_data: 4,
                        slot: 1,
                    },
                    UsedResource {
                        kind: ResourceType::Srv,
                        root: RootType::Table,
                        table_offset_dwords: 8,
                        lower_bound: 0,
                        stride: 0,
                        dwords: 4,
                        user_data: 4,
                        slot: 1,
                    },
                ],
                io: StageIo::Cs(ComputeIo { rsrc2: 5 << 1, threads: [1, 1, 1] }),
                code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
                postfx: Vec::new(),
            };
            let prev = super::super::TEST_SMEM_VEC.replace(Some(vec_on));
            let res = super::super::shader::recording(|| {
                let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
                let st = structure::structure(&p).expect("structure");
                let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
                let io = io::raise(&p, &native).expect("io::raise");
                let c = crate::dxbc::Container { digest: [0; 16], version: (0, 0), size: 0, parts: Vec::new(), raw: &[] };
                let shader = super::super::emit(&c, &native, &p, &st, &io, &res).expect("emit");
                if let Ok(mut v) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
                    let mut copy = shader.dxil.clone();
                    v.validate(&mut copy).expect("DXIL validation failed");
                }
                shader
            });
            super::super::TEST_SMEM_VEC.set(prev);
            res
        };

        let (shader_off, ops_off) = build(false);
        let (shader_on, ops_on) = build(true);
        let loads_off = ops_off.iter().filter(|o| o.as_str() == "rawBufferLoad.f32").count();
        let loads_on = ops_on.iter().filter(|o| o.as_str() == "rawBufferLoad.f32").count();
        assert_eq!(loads_off - loads_on, 6, "x8 load should drop 6 rawBufferLoad calls ({loads_off} -> {loads_on})");

        // 10 dwords (40 bytes) in SRV at heap slot 1; UAV at heap slot 0.
        let src_data: [u32; 10] = std::array::from_fn(|i| 0xA500_0001u32 + (i as u32) * 0x0101_0003);
        let offsets: &[u32] = &[0, 4, 8, 12, 16, 20, 24, 28, 32, 36, 40, 64, 0x7FFF_FFC0, 0xFFFF_FFE0];

        let run_one = |host: &Host, shader: &HostShader| -> Result<Vec<[u32; 8]>, String> {
            let (root, pso) = host.compute_pipeline(shader)?;
            let device = &host.device;
            let n = offsets.len() as u64;
            // SAFETY: D3D12 calls on live objects with valid descriptions; waited before readback.
            unsafe {
                let queue: ID3D12CommandQueue = device
                    .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                        Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                        ..Default::default()
                    })
                    .map_err(|e| e.to_string())?;
                let alloc: ID3D12CommandAllocator =
                    device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).map_err(|e| e.to_string())?;
                let list: ID3D12GraphicsCommandList =
                    device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).map_err(|e| e.to_string())?;
                let target = buffer(device, 256, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                let src = buffer(device, 256, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
                let mut sp = std::ptr::null_mut();
                src.Map(0, None, Some(&mut sp)).map_err(|e| e.to_string())?;
                std::ptr::write_bytes(sp.cast::<u8>(), 0, 256);
                std::ptr::copy_nonoverlapping(src_data.as_ptr(), sp.cast::<u32>(), src_data.len());
                src.Unmap(0, None);
                // Table list (t252): entry 0 -> heap slot 0 (UAV), entry 1 -> heap slot 1 (SRV).
                let tables = buffer(device, 256, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
                let mut tp = std::ptr::null_mut();
                tables.Map(0, None, Some(&mut tp)).map_err(|e| e.to_string())?;
                std::ptr::write_bytes(tp.cast::<u8>(), 0, 256);
                tp.cast::<u32>().add(0).write(0);
                tp.cast::<u32>().add(1).write(1);
                tables.Unmap(0, None);
                let zeros = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
                let back = buffer(device, 32 * n, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);

                let heap: ID3D12DescriptorHeap = device
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                        NumDescriptors: 16,
                        Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                        NodeMask: 0,
                    })
                    .map_err(|e| e.to_string())?;
                let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
                let cpu = heap.GetCPUDescriptorHandleForHeapStart();
                let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_UAV {
                            FirstElement: 0,
                            NumElements: 64,
                            Flags: D3D12_BUFFER_UAV_FLAG_RAW,
                            ..Default::default()
                        },
                    },
                };
                device.CreateUnorderedAccessView(&target, None, Some(&uav), cpu);
                // Slot 1: raw SRV of exactly 10 dwords (40 bytes) so boundary straddling is tested.
                let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_SRV {
                            FirstElement: 0,
                            NumElements: src_data.len() as u32,
                            Flags: D3D12_BUFFER_SRV_FLAG_RAW,
                            ..Default::default()
                        },
                    },
                };
                let slot1 = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + step };
                device.CreateShaderResourceView(&src, Some(&srv), slot1);
                // Slot 2: raw SRV for t252 table list.
                let tbl_srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_SRV {
                            FirstElement: 0,
                            NumElements: 64,
                            Flags: D3D12_BUFFER_SRV_FLAG_RAW,
                            ..Default::default()
                        },
                    },
                };
                let slot2 = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + 2 * step };
                device.CreateShaderResourceView(&tables, Some(&tbl_srv), slot2);

                list.SetDescriptorHeaps(&[Some(heap.clone())]);
                list.SetComputeRootSignature(&root);
                list.SetPipelineState(&pso);
                let mut views: Vec<(u8, u8)> = shader
                    .root_cbvs
                    .iter()
                    .map(|&r| (r, 0))
                    .chain(shader.root_srvs.iter().map(|&r| (r, 1)))
                    .chain(shader.root_uavs.iter().map(|&r| (r, 2)))
                    .collect();
                views.sort_unstable();
                views.dedup();
                let zero_va = zeros.GetGPUVirtualAddress();
                let tbl_gpu = tables.GetGPUVirtualAddress();
                for (i, &(slot, kind)) in views.iter().enumerate() {
                    let p = 1 + i as u32;
                    if kind == 1 && slot == super::super::SLOT_TABLES {
                        list.SetComputeRootShaderResourceView(p, tbl_gpu);
                    } else if kind == 1 {
                        list.SetComputeRootShaderResourceView(p, zero_va);
                    } else if kind == 0 {
                        list.SetComputeRootConstantBufferView(p, zero_va);
                    } else {
                        list.SetComputeRootUnorderedAccessView(p, target.GetGPUVirtualAddress());
                    }
                }
                let dwords = shader.user_data_dwords().max(1) as usize;
                for (k, &off) in offsets.iter().enumerate() {
                    let mut ud = vec![0u32; dwords];
                    for u in &shader.user_data {
                        if u.root == RootType::Constants && u.dword == 0 {
                            ud[u.index as usize] = off;
                        }
                    }
                    list.SetComputeRoot32BitConstants(0, ud.len() as u32, ud.as_ptr().cast(), 0);
                    list.Dispatch(1, 1, 1);
                    let uav_b = D3D12_RESOURCE_BARRIER {
                        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                        Anonymous: D3D12_RESOURCE_BARRIER_0 {
                            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                                pResource: std::mem::ManuallyDrop::new(Some(target.clone())),
                            }),
                        },
                    };
                    list.ResourceBarrier(&[uav_b]);
                    list.ResourceBarrier(&[transition(
                        &target,
                        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                        D3D12_RESOURCE_STATE_COPY_SOURCE,
                    )]);
                    list.CopyBufferRegion(&back, k as u64 * 32, &target, 0, 32);
                    list.ResourceBarrier(&[transition(
                        &target,
                        D3D12_RESOURCE_STATE_COPY_SOURCE,
                        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                    )]);
                }
                list.Close().map_err(|e| e.to_string())?;
                queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
                let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(|e| e.to_string())?;
                queue.Signal(&fence, 1).map_err(|e| e.to_string())?;
                while fence.GetCompletedValue() < 1 {
                    std::thread::yield_now();
                }
                let mut rp = std::ptr::null_mut();
                back.Map(0, None, Some(&mut rp)).map_err(|e| e.to_string())?;
                let mut out = Vec::with_capacity(offsets.len());
                for k in 0..offsets.len() {
                    let mut row = [0u32; 8];
                    std::ptr::copy_nonoverlapping(rp.cast::<u32>().add(k * 8), row.as_mut_ptr(), 8);
                    out.push(row);
                }
                back.Unmap(0, None);
                Ok(out)
            }
        };

        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ran = 0;
        for (name, warp) in [("hardware", false), ("WARP", true)] {
            let Ok(host) = device(warp) else { continue };
            let got_off = match run_one(&host, &shader_off) {
                Ok(v) => v,
                Err(_) if warp => continue, // WARP may reject pinned WaveSize=32
                Err(e) => panic!("{name} run OFF: {e}"),
            };
            let got_on = run_one(&host, &shader_on).expect("run ON");
            for (i, &off) in offsets.iter().enumerate() {
                let want: [u32; 8] = std::array::from_fn(|k| {
                    let byte = u64::from(off) + (k as u64) * 4;
                    let idx = (byte / 4) as usize;
                    if byte < 40 && idx < src_data.len() { src_data[idx] } else { 0 }
                });
                assert_eq!(got_on[i], got_off[i], "{name} offset {off:#x}: ON != OFF");
                assert_eq!(got_on[i], want, "{name} offset {off:#x}: ON != expected");
            }
            ran += 1;
        }
        assert!(ran > 0, "neither hardware nor WARP ran");
    }

    /// `LARP_EXCHANGE_OPT=1` reduces barriers in split-wave64 compute shaders (`exchange_halves_2`
    /// and dedicated LDS slots with CFG-proven trailing barrier elimination) and produces
    /// bit-identical results across 2 console waves (128 threads, upper-half active, lower-half
    /// active, neither-half active, and unguarded reads) on hardware GPU and WARP (when supported).
    #[test]
    fn exchange_opt_matches_default_split_wave64() {
        let mut body = Vec::new();
        // v2 = v0 + 7; v3 = v0 << 2 (byte offset per thread)
        body.push(0x25 << 25 | 2 << 17 | (128 + 7)); // v_add_nc_u32 v2, 7, v0
        body.push(0x1A << 25 | 3 << 17 | (128 + 2)); // v_lshlrev_b32 v3, 2, v0
        // Trigger split-wave64 `exchange` (`crosses = true`) via `v_mbcnt_lo_u32_b32 v5, -1, 0`.
        body.extend_from_slice(&[0xD400_0000 | 0x365 << 16 | 5, 193 | (128 << 9)]);
        // Guarded upper-half read (only lane 40 in wave 0 active; none in wave 1):
        body.push(v_cmp_eq_v0(40));
        body.push(s_and_saveexec_vcc64(20));
        body.push(vop1(0x02, 22, vgpr(0))); // v_readfirstlane_b32 s22, v0 (guarded, upper half)
        body.push(vop1(0x02, 23, vgpr(2))); // v_readfirstlane_b32 s23, v2 (guarded, upper half)
        body.push(s_or_exec64(20));
        // Guarded lower-half read (only lane 5 in wave 0 active; none in wave 1):
        body.push(v_cmp_eq_v0(5));
        body.push(s_and_saveexec_vcc64(26));
        body.push(vop1(0x02, 25, vgpr(0))); // v_readfirstlane_b32 s25, v0 (guarded, lower half)
        body.push(s_or_exec64(26));
        // Unguarded first-lane read (lane 0 -> 0 in wave 0, 64 in wave 1):
        body.push(vop1(0x02, 24, vgpr(0))); // v_readfirstlane_b32 s24, v0
        // Pack s22 | (s23 << 8) | (s24 << 16) | (s25 << 24) into v4 and store to UAV[v0]:
        body.push(0x8000_0000 | 0x1E << 23 | 23 << 16 | (128 + 8) << 8 | 23);
        body.push(0x8000_0000 | 0x1E << 23 | 24 << 16 | (128 + 16) << 8 | 24);
        body.push(0x8000_0000 | 0x1E << 23 | 25 << 16 | (128 + 24) << 8 | 25);
        body.push(0x8000_0000 | 0x10 << 23 | 22 << 16 | 23 << 8 | 22);
        body.push(0x8000_0000 | 0x10 << 23 | 22 << 16 | 24 << 8 | 22);
        body.push(0x8000_0000 | 0x10 << 23 | 22 << 16 | 25 << 8 | 22);
        body.push(vop1(0x01, 4, sgpr(22)));
        // buffer_store_dword v4, v3, s[8:11], 0 offen offset:4 (skip dword 0 written by epilogue)
        body.extend_from_slice(&[
            0x38 << 26 | 0x1C << 18 | 1 << 12 | 4,
            0x80 << 24 | (8 >> 2) << 16 | 4 << 8 | 3,
        ]);

        let compile = |on: bool| -> (HostShader, Vec<String>) {
            let was_w32 = lower::TEST_HOST_WAVE32.replace(Some(true));
            let was_opt = super::super::TEST_EXCHANGE_OPT.replace(Some(on));
            let res = super::super::shader::recording(|| build_cs_with(&body, false, [128, 1, 1], true, true));
            super::super::TEST_EXCHANGE_OPT.set(was_opt);
            lower::TEST_HOST_WAVE32.set(was_w32);
            res
        };
        let (shader_off, ops_off) = compile(false);
        let (shader_on, ops_on) = compile(true);
        let b_off = ops_off.iter().filter(|o| o.as_str() == "barrier").count();
        let b_on = ops_on.iter().filter(|o| o.as_str() == "barrier").count();
        assert!(b_on < b_off, "exchange_opt should emit fewer barriers ({b_off} -> {b_on})");

        let run_one = |host: &Host, shader: &HostShader| -> Result<Vec<u32>, String> {
            let (root, pso) = host.compute_pipeline(shader)?;
            let device = &host.device;
            // SAFETY: D3D12 calls on live objects with valid descriptions; waited before readback.
            unsafe {
                let queue: ID3D12CommandQueue = device
                    .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                        Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                        ..Default::default()
                    })
                    .map_err(|e| e.to_string())?;
                let alloc: ID3D12CommandAllocator =
                    device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).map_err(|e| e.to_string())?;
                let list: ID3D12GraphicsCommandList =
                    device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).map_err(|e| e.to_string())?;
                let target = buffer(device, 1024, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                let tables = buffer(device, 256, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
                let zeros = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
                let back = buffer(device, 1024, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
                {
                    let mut p = std::ptr::null_mut();
                    tables.Map(0, None, Some(&mut p)).map_err(|e| e.to_string())?;
                    std::ptr::write_bytes(p.cast::<u8>(), 0, 256);
                    p.cast::<u32>().add(0).write(0);
                    tables.Unmap(0, None);
                }
                let heap: ID3D12DescriptorHeap = device
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                        NumDescriptors: 8,
                        Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                        NodeMask: 0,
                    })
                    .map_err(|e| e.to_string())?;
                let cpu = heap.GetCPUDescriptorHandleForHeapStart();
                let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_UAV {
                            FirstElement: 0,
                            NumElements: 256,
                            Flags: D3D12_BUFFER_UAV_FLAG_RAW,
                            ..Default::default()
                        },
                    },
                };
                device.CreateUnorderedAccessView(&target, None, Some(&uav), cpu);

                list.SetDescriptorHeaps(&[Some(heap.clone())]);
                list.SetComputeRootSignature(&root);
                list.SetPipelineState(&pso);
                let mut views: Vec<(u8, u8)> = shader
                    .root_cbvs
                    .iter()
                    .map(|&r| (r, 0))
                    .chain(shader.root_srvs.iter().map(|&r| (r, 1)))
                    .chain(shader.root_uavs.iter().map(|&r| (r, 2)))
                    .collect();
                views.sort_unstable();
                views.dedup();
                let zero_va = zeros.GetGPUVirtualAddress();
                for (i, &(slot, kind)) in views.iter().enumerate() {
                    let p = 1 + i as u32;
                    if kind == 1 && slot == super::super::SLOT_TABLES {
                        list.SetComputeRootShaderResourceView(p, tables.GetGPUVirtualAddress());
                    } else if kind == 1 {
                        list.SetComputeRootShaderResourceView(p, zero_va);
                    } else if kind == 0 {
                        list.SetComputeRootConstantBufferView(p, zero_va);
                    } else {
                        list.SetComputeRootUnorderedAccessView(p, target.GetGPUVirtualAddress());
                    }
                }
                let dwords = shader.user_data_dwords().max(1) as usize;
                let ud = vec![0u32; dwords];
                list.SetComputeRoot32BitConstants(0, ud.len() as u32, ud.as_ptr().cast(), 0);
                list.Dispatch(1, 1, 1);
                list.ResourceBarrier(&[transition(
                    &target,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                    D3D12_RESOURCE_STATE_COPY_SOURCE,
                )]);
                list.CopyBufferRegion(&back, 0, &target, 4, 512);
                list.Close().map_err(|e| e.to_string())?;
                queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
                let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(|e| e.to_string())?;
                queue.Signal(&fence, 1).map_err(|e| e.to_string())?;
                while fence.GetCompletedValue() < 1 {
                    std::thread::yield_now();
                }
                let mut rp = std::ptr::null_mut();
                back.Map(0, None, Some(&mut rp)).map_err(|e| e.to_string())?;
                let mut out = vec![0u32; 128];
                std::ptr::copy_nonoverlapping(rp.cast::<u32>(), out.as_mut_ptr(), 128);
                back.Unmap(0, None);
                Ok(out)
            }
        };

        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let want_w0 = 40u32 | (47u32 << 8) | (5u32 << 24);
        let want_w1 = 64u32 | (71u32 << 8) | (64u32 << 16) | (64u32 << 24);
        let mut ran = 0;
        for (name, warp) in [("hardware", false), ("WARP", true)] {
            let Ok(host) = device(warp) else { continue };
            let got_off = match run_one(&host, &shader_off) {
                Ok(v) => v,
                Err(_) if warp => continue, // WARP may reject pinned WaveSize=32
                Err(e) => panic!("{name} run OFF: {e}"),
            };
            let got_on = run_one(&host, &shader_on).expect("run ON");
            for t in 0..128 {
                let want = if t < 64 { want_w0 } else { want_w1 };
                assert_eq!(got_on[t], got_off[t], "{name} thread {t}: ON != OFF");
                assert_eq!(got_on[t], want, "{name} thread {t}: ON={:#010x} != want={want:#010x}", got_on[t]);
            }
            ran += 1;
        }
        assert!(ran > 0, "neither hardware nor WARP ran");
    }
    /// `LARP_CS_CONST_ROOTS` on the card: a program reads 16 bytes at byte 16 and a dword at
    /// byte 300 of the constant view at its table's entry 0 (a raw view of the first 256 bytes of
    /// a buffer whose dword i holds 0x1000 + i) and stores dwords 5 and 6 and the far one through
    /// the unordered view at entry 1. Translated without the switch it reads the constants
    /// through the raw view; with it through the root constant buffer bound where the host binds
    /// it (`larp-gpu` `constroots::place`: the view's first byte, 16 rows to read). Both store
    /// 0x1005, 0x1006 and 0: the dword past the view reads 0 either way.
    #[test]
    fn a_constant_view_reads_the_same_through_a_root_constant_buffer() {
        const fn smem(op: u32, dst: u8, base: u8, byte: u32) -> [u32; 2] {
            [0x3D << 26 | op << 18 | (dst as u32) << 6 | (base as u32 >> 1), 125 << 25 | byte]
        }
        let mut words = vec![s_mov_b32(5, 0x80)];
        words.extend_from_slice(&s_load_dwordx4(8, 4));
        words.extend_from_slice(&smem(0x02, 16, 4, 32)); // s_load_dwordx4 s[16:19], s[4:5], 32
        words.extend_from_slice(&smem(10, 12, 8, 16)); // s_buffer_load_dwordx4 s[12:15], s[8:11], 16
        words.extend_from_slice(&smem(8, 20, 8, 300)); // s_buffer_load_dword s20, s[8:11], 300
        words.extend([vop1(0x001, 1, 13), vop1(0x001, 2, 20), vop1(0x001, 3, 14)]);
        words.extend_from_slice(&buffer_store_dword(1, 16, 0));
        words.extend_from_slice(&buffer_store_dword(2, 16, 4));
        words.extend_from_slice(&buffer_store_dword(3, 16, 8));
        words.push(S_ENDPGM);
        let used = |at: u32, kind| UsedResource { kind, root: RootType::Table, table_offset_dwords: at, lower_bound: at / 8, stride: 0, dwords: 4, user_data: 4, slot: 1 };
        let native = NativeProgram {
            stage: HwStage::Cs,
            wave64: false,
            vgprs: 8,
            layout: vec![
                RootParam { root: RootType::Constants, table_offset_dwords: 0, sgprs: 4, base_register: 0, user_data: 0, slot: 0 },
                RootParam { root: RootType::Table, table_offset_dwords: 0, sgprs: 1, base_register: 0, user_data: 4, slot: 1 },
            ],
            used: vec![used(0, ResourceType::Cbv), used(8, ResourceType::Uav)],
            io: StageIo::Cs(ComputeIo { rsrc2: 5 << 1, threads: [1, 1, 1] }),
            code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
            postfx: Vec::new(),
        };
        let translate = |on: bool| {
            super::super::TEST_CONST_ROOTS.set(Some(on));
            let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
            let st = structure::structure(&p).expect("structure");
            let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
            let io = io::raise(&p, &native).expect("io::raise");
            let c = crate::dxbc::Container { digest: [0; 16], version: (0, 0), size: 0, parts: Vec::new(), raw: &[] };
            let shader = super::super::emit(&c, &native, &p, &st, &io, &res).expect("emit");
            super::super::TEST_CONST_ROOTS.set(None);
            if let Ok(mut v) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
                let mut copy = shader.dxil.clone();
                v.validate(&mut copy).expect("DXIL validation failed");
            }
            shader
        };
        let (off, on) = (translate(false), translate(true));
        assert!(off.const_roots.is_empty());
        assert_eq!(on.const_roots.len(), 1);
        let run = |host: &Host, shader: &HostShader| -> Result<Vec<u32>, String> {
            let (root, pso) = host.compute_pipeline(shader)?;
            let device = &host.device;
            // SAFETY: D3D12 calls on live objects with valid descriptions; the list's resources
            // outlive its execution (waited for below).
            unsafe {
                let queue: ID3D12CommandQueue = device
                    .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
                    .map_err(|e| e.to_string())?;
                let alloc: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).map_err(|e| e.to_string())?;
                let list: ID3D12GraphicsCommandList =
                    device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None).map_err(|e| e.to_string())?;
                let target = buffer(device, 256, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
                let zeros = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
                let back = buffer(device, 256, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST);
                // the constants: 64 KiB, dword i = 0x1000 + i (the view shows the first 256 bytes)
                let consts = buffer(device, 1 << 16, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
                let mut p = std::ptr::null_mut();
                consts.Map(0, None, Some(&mut p)).map_err(|e| e.to_string())?;
                for i in 0..(1u32 << 14) {
                    p.cast::<u32>().add(i as usize).write(0x1000 + i);
                }
                consts.Unmap(0, None);
                let heap: ID3D12DescriptorHeap = device
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                        NumDescriptors: 2,
                        Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                        NodeMask: 0,
                    })
                    .map_err(|e| e.to_string())?;
                let samplers: ID3D12DescriptorHeap = device
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER,
                        NumDescriptors: 1,
                        Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                        NodeMask: 0,
                    })
                    .map_err(|e| e.to_string())?;
                let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
                let cpu = heap.GetCPUDescriptorHandleForHeapStart();
                let srv = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_SRV { FirstElement: 0, NumElements: 64, StructureByteStride: 0, Flags: D3D12_BUFFER_SRV_FLAG_RAW },
                    },
                };
                device.CreateShaderResourceView(&consts, Some(&srv), cpu);
                let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: DXGI_FORMAT_R32_TYPELESS,
                    ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_UAV { FirstElement: 0, NumElements: 64, Flags: D3D12_BUFFER_UAV_FLAG_RAW, ..Default::default() },
                    },
                };
                device.CreateUnorderedAccessView(&target, None, Some(&uav), D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + step });
                // the table's list: entry 0 the constants' raw view (slot 0), entry 1 the target's (slot 1)
                let lists = buffer(device, 256, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ);
                let mut p = std::ptr::null_mut();
                lists.Map(0, None, Some(&mut p)).map_err(|e| e.to_string())?;
                std::ptr::write_bytes(p.cast::<u8>(), 0, 256);
                p.cast::<u32>().add(1).write(1);
                lists.Unmap(0, None);
                list.SetDescriptorHeaps(&[Some(heap.clone()), Some(samplers.clone())]);
                list.SetComputeRootSignature(&root);
                list.SetPipelineState(&pso);
                let mut views: Vec<(u8, u8)> = shader
                    .root_cbvs
                    .iter()
                    .map(|&r| (r, 0))
                    .chain(shader.root_srvs.iter().map(|&r| (r, 1)))
                    .chain(shader.root_uavs.iter().map(|&r| (r, 2)))
                    .collect();
                views.sort_unstable();
                views.dedup();
                let zero_va = zeros.GetGPUVirtualAddress();
                let mut scratch = Vec::new();
                for (k, &(slot, kind)) in views.iter().enumerate() {
                    let param = 1 + k as u32;
                    match kind {
                        0 => list.SetComputeRootConstantBufferView(param, zero_va),
                        1 if slot == super::super::SLOT_TABLES => list.SetComputeRootShaderResourceView(param, lists.GetGPUVirtualAddress()),
                        1 => list.SetComputeRootShaderResourceView(param, zero_va),
                        _ => {
                            let b = buffer(device, 1 << 16, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COMMON);
                            list.SetComputeRootUnorderedAccessView(param, b.GetGPUVirtualAddress());
                            scratch.push(b);
                        }
                    }
                }
                // (the root constant buffers follow the views, `root_signature_blob`)
                for (k, _) in shader.const_roots.iter().enumerate() {
                    list.SetComputeRootConstantBufferView(1 + (views.len() + k) as u32, consts.GetGPUVirtualAddress());
                }
                let dwords = shader.user_data_dwords().max(1) as usize;
                let mut ud = vec![0u32; dwords];
                for u in &shader.user_data {
                    ud[u.index as usize] = match (u.root, u.slot) {
                        (RootType::Constants, 0) | (RootType::Table, 1) => 0,
                        // the view's first byte bound, 256 bytes of it: no rows to skip, 16 to read
                        (RootType::Other(super::super::USER_CONST_ROOT), 0) => 16 << 4,
                        other => return Err(format!("unexpected user data {other:?}")),
                    };
                }
                list.SetComputeRoot32BitConstants(0, ud.len() as u32, ud.as_ptr().cast(), 0);
                list.Dispatch(1, 1, 1);
                list.ResourceBarrier(&[transition(&target, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                list.CopyBufferRegion(&back, 0, &target, 0, 256);
                list.Close().map_err(|e| e.to_string())?;
                queue.ExecuteCommandLists(&[Some(list.cast().map_err(|e| e.to_string())?)]);
                let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(|e| e.to_string())?;
                queue.Signal(&fence, 1).map_err(|e| e.to_string())?;
                let start = std::time::Instant::now();
                while fence.GetCompletedValue() < 1 {
                    if let Err(e) = device.GetDeviceRemovedReason() {
                        return Err(format!("device removed: {e}"));
                    }
                    if start.elapsed().as_secs() > 60 {
                        return Err("the dispatch did not complete".to_owned());
                    }
                    std::thread::yield_now();
                }
                let mut p = std::ptr::null_mut();
                back.Map(0, None, Some(&mut p)).map_err(|e| e.to_string())?;
                let out = std::slice::from_raw_parts(p.cast::<u32>(), 3).to_vec();
                back.Unmap(0, None);
                Ok(out)
            }
        };
        let _one = super::super::host::GPU_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut ran = 0;
        for (name, warp) in [("hardware", false), ("WARP", true)] {
            let Ok(host) = device(warp) else { continue };
            let got_off = match run(&host, &off) {
                Ok(v) => v,
                Err(e) if warp => {
                    eprintln!("{name}: {e}");
                    continue;
                }
                Err(e) => panic!("{name} without the switch: {e}"),
            };
            let got_on = run(&host, &on).expect("with the switch");
            assert_eq!(got_off, vec![0x1005, 0, 0x1006], "{name} without the switch");
            assert_eq!(got_on, got_off, "{name}: with the switch");
            ran += 1;
        }
        assert!(ran > 0, "neither hardware nor WARP ran");
    }
}

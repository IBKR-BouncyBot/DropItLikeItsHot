//! `LARP_MESH_PRUNE_OUTPUTS` (off unless `1`; read by larp-gpu where it pairs a mesh program
//! with its pixel program): a mesh program's arbitrary outputs that the pixel program it is
//! drawn with does not declare are left out of its translation, per vertex and per primitive.
//!
//! D3D12 caps a mesh program's outputs at 32 KiB ([`super::container::MESH_OUTPUT_LIMIT`]:
//! every output scalar times the maxima rounded up to 32). Some of the title's mesh programs
//! write 65 to 71 scalars a vertex for 128 vertices, past the cap even at their lane count;
//! the translation passes them to the driver as they are (`mesh_prologue`). Drawn with a pixel
//! program that reads fewer of them, the rest are dead: left out, the program may fit.
//!
//! What stays: every system value (position, clip and cull distances, the render target and
//! viewport index), and every arbitrary element whose semantic (name, case aside, and index)
//! the pixel program reads (`by_reads`) or declares; without a pixel program, none of them.
//! The kept elements keep their rows and columns, a store to a left-out element is not made,
//! and everything else is the program as without it. The pair's kept list is the
//! translation's key ([`MeshKeep::key`]).
//!
//! D3D12 refuses a pipeline whose pixel program declares an input the mesh program does not
//! write, read or not (`linkage_of_a_pixel_input_the_mesh_program_left_out`): kept by what the
//! pixel program reads, the pixel program is translated for the pair too, without the arbitrary
//! inputs it declares and does not read ([`with_pixel_inputs_kept`]; its translation reads none
//! of them, so nothing else changes). The title's pixel programs declare every output of the
//! mesh programs they are drawn with, and read fewer.

use std::cell::RefCell;
use std::collections::BTreeSet;

use super::container::{MESH_OUTPUT_LIMIT, SigElement, mesh_output_bytes};
use crate::dxbc::{Container, FourCC};
use crate::native::StageIo;
use crate::ShaderError;

/// The arbitrary outputs a mesh program keeps: (semantic name in upper case, index).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MeshKeep {
    names: BTreeSet<(String, u32)>,
}

impl MeshKeep {
    /// The arbitrary outputs `names` (semantic name, index; case aside).
    pub fn of<'a>(names: impl IntoIterator<Item = (&'a str, u32)>) -> Self {
        MeshKeep { names: names.into_iter().map(|(n, i)| (n.to_ascii_uppercase(), i)).collect() }
    }

    fn keeps(&self, e: &SigElement) -> bool {
        e.kind != 0 || self.names.contains(&(e.name.to_ascii_uppercase(), e.index))
    }

    /// The kept elements as text, one `NAME<index>` after another in order: part of the
    /// shader cache's key of the pair's translation.
    pub fn key(&self) -> String {
        self.names.iter().map(|(n, i)| format!("{n}{i};")).collect()
    }
}

/// A mesh program's outputs with and without what its pixel program does not declare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeshPrune {
    pub keep: MeshKeep,
    /// Output scalars a vertex, before and after.
    pub vertex_scalars: (u64, u64),
    /// Output scalars a primitive, before and after.
    pub primitive_scalars: (u64, u64),
    /// The outputs' bytes as the validator measures them at the maxima the translation
    /// declares (the lane count where the declared maxima do not fit), before and after.
    pub bytes: (u64, u64),
    /// Within D3D12's 32 KiB, before and after.
    pub native: (bool, bool),
    /// Kept by reads, where the pixel program declares an arbitrary input it does not read:
    /// the inputs it keeps (the ones it reads; [`with_pixel_inputs_kept`]).
    pub pixel_keep: Option<MeshKeep>,
}

impl MeshPrune {
    /// Whether anything is left out.
    pub fn leaves_out(&self) -> bool {
        self.vertex_scalars.0 != self.vertex_scalars.1 || self.primitive_scalars.0 != self.primitive_scalars.1
    }
}

thread_local! {
    static KEEP: RefCell<Option<MeshKeep>> = const { RefCell::new(None) };
    static PIXEL_KEEP: RefCell<Option<MeshKeep>> = const { RefCell::new(None) };
}

/// Runs `f` (a translation) with pixel programs declaring only `keep`'s arbitrary inputs (and
/// every system value). An input the program reads and `keep` leaves out fails the translation.
pub fn with_pixel_inputs_kept<R>(keep: &MeshKeep, f: impl FnOnce() -> R) -> R {
    let was = PIXEL_KEEP.with(|k| k.replace(Some(keep.clone())));
    let r = f();
    PIXEL_KEEP.with(|k| *k.borrow_mut() = was);
    r
}

/// A pixel program's inputs as [`with_pixel_inputs_kept`] has them kept (all outside it).
pub(super) fn retain_inputs(elements: &mut Vec<SigElement>) {
    PIXEL_KEEP.with(|k| {
        if let Some(keep) = &*k.borrow() {
            elements.retain(|e| keep.keeps(e));
        }
    });
}

/// Runs `f` (a translation) with mesh programs keeping only `keep`'s arbitrary outputs.
pub fn with_mesh_outputs_kept<R>(keep: &MeshKeep, f: impl FnOnce() -> R) -> R {
    let was = KEEP.with(|k| k.replace(Some(keep.clone())));
    let r = f();
    KEEP.with(|k| *k.borrow_mut() = was);
    r
}

/// A mesh program's elements as [`with_mesh_outputs_kept`] has them kept (all of them outside it).
pub(super) fn retain(elements: &mut Vec<SigElement>) {
    KEEP.with(|k| {
        if let Some(keep) = &*k.borrow() {
            elements.retain(|e| keep.keeps(e));
        }
    });
}

/// The maxima the translation declares (`mesh_prologue`): the declared ones where the outputs
/// fit, else the lane count; and the outputs' bytes at them.
fn declared_bytes(vertex: &[SigElement], primitive: &[SigElement], threads: u32, max_vertices: u32, max_primitives: u32) -> u64 {
    let at = |v, p| mesh_output_bytes(vertex, primitive, v, p);
    let declared = at(max_vertices, max_primitives);
    if declared <= MESH_OUTPUT_LIMIT { declared } else { at(max_vertices.min(threads), max_primitives.min(threads)) }
}

/// [`mesh_prune`] of the signatures; `pixel_inputs`' `usage` is what the pixel program reads.
pub(super) fn plan_of(
    vertex: &[SigElement],
    primitive: &[SigElement],
    (threads, max_vertices, max_primitives): (u32, u32, u32),
    pixel_inputs: &[SigElement],
    by_reads: bool,
) -> MeshPrune {
    let name = |e: &SigElement| (e.name.to_ascii_uppercase(), e.index);
    let declared: BTreeSet<(String, u32)> =
        pixel_inputs.iter().filter(|e| !by_reads || e.usage != 0).map(name).collect();
    let pixel_keep = (by_reads && pixel_inputs.iter().any(|e| e.kind == 0 && e.usage == 0)).then(|| MeshKeep {
        names: pixel_inputs.iter().filter(|e| e.kind == 0 && e.usage != 0).map(name).collect(),
    });
    let mut keep = MeshKeep::default();
    for e in vertex.iter().chain(primitive).filter(|e| e.kind == 0) {
        let name = (e.name.to_ascii_uppercase(), e.index);
        if declared.contains(&name) {
            keep.names.insert(name);
        }
    }
    let kept = |els: &[SigElement]| els.iter().filter(|e| keep.keeps(e)).cloned().collect::<Vec<_>>();
    let (v2, p2) = (kept(vertex), kept(primitive));
    let scalars = |els: &[SigElement]| els.iter().map(|e| u64::from(e.cols)).sum::<u64>();
    let before = declared_bytes(vertex, primitive, threads, max_vertices, max_primitives);
    let after = declared_bytes(&v2, &p2, threads, max_vertices, max_primitives);
    MeshPrune {
        keep,
        vertex_scalars: (scalars(vertex), scalars(&v2)),
        primitive_scalars: (scalars(primitive), scalars(&p2)),
        bytes: (before, after),
        native: (before <= MESH_OUTPUT_LIMIT, after <= MESH_OUTPUT_LIMIT),
        pixel_keep,
    }
}

/// What [`with_mesh_outputs_kept`] would leave out of the mesh program of console container
/// `mesh` drawn with the pixel program whose host container (its translation, or its
/// replacement: what the pipeline runs) is `pixel` (`None`: a pipeline without one), keeping
/// what that one reads (`by_reads`: its input signature's read mask; then the pixel program is
/// pruned too, [`MeshPrune::pixel_keep`]) or what it declares; an error when `mesh` is no mesh
/// program. ([`MeshPrune::leaves_out`]: whether it leaves anything out.)
pub fn mesh_prune(mesh: &[u8], pixel: Option<&[u8]>, by_reads: bool) -> Result<MeshPrune, ShaderError> {
    mesh_prune_as(mesh, pixel, by_reads)
}

fn mesh_prune_as(mesh: &[u8], pixel: Option<&[u8]>, reads: bool) -> Result<MeshPrune, ShaderError> {
    let c = Container::parse(mesh)?;
    let native = super::translated_program(&c)?;
    let StageIo::Ms(ms) = &native.io else {
        return Err(ShaderError::Malformed("no mesh program"));
    };
    let sig = |c: &Container, fourcc| -> Result<Vec<SigElement>, ShaderError> {
        c.part(fourcc).map_or(Ok(Vec::new()), |p| super::signature(p.data))
    };
    let vertex = sig(&c, FourCC::OSG1)?;
    let mut primitive = sig(&c, FourCC::PSG1)?;
    // (as `emit_program` has them: no primitive id or cull flag)
    primitive.retain(|e| !matches!(e.kind, 10 | 30));
    let inputs = match pixel {
        Some(p) => {
            let c = Container::parse(p)?;
            let mut inputs = sig(&c, FourCC::ISG1)?;
            if let Some(part) = c.part(FourCC::ISG1) {
                // (the element's read mask, byte 25 of its 32-byte row, in the part's order)
                let base = crate::dxbc::u32_at(part.data, 4)? as usize;
                for (i, e) in inputs.iter_mut().enumerate() {
                    e.usage = part.data.get(base + 32 * i + 25).copied().unwrap_or(0xF);
                }
            }
            inputs
        }
        None => Vec::new(),
    };
    Ok(plan_of(&vertex, &primitive, (ms.threads, ms.max_vertices, ms.max_primitives), &inputs, reads))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(name: &str, index: u32, kind: u8, row: u32, cols: u8) -> SigElement {
        SigElement {
            name: name.into(),
            index,
            kind,
            comp: 9,
            interp: 2,
            row: Some(row),
            col: 0,
            cols,
            usage: 0,
            half: false,
        }
    }

    /// 128 vertices of position + 17 rows of four (72 scalars): 36,864 bytes, past 32 KiB even
    /// at the lane count. A pixel program declaring 8 of the rows (one of them in lower case)
    /// leaves 36 scalars: 18,432 bytes, native.
    #[test]
    fn a_pixel_program_reading_fewer_rows_brings_an_oversize_mesh_program_under_the_cap() {
        let mut vertex = vec![el("SV_Position", 0, 3, 0, 4)];
        vertex.extend((0..17).map(|i| el("TEXCOORD", i, 0, i + 1, 4)));
        let mut inputs = vec![el("SV_Position", 0, 3, 0, 4)];
        inputs.extend((0..7).map(|i| el("TEXCOORD", i, 0, i + 1, 4)));
        inputs.push(el("texcoord", 12, 0, 13, 4));
        let p = plan_of(&vertex, &[], (128, 128, 128), &inputs, false);
        assert!(p.leaves_out());
        assert_eq!(p.vertex_scalars, (72, 36));
        assert_eq!(p.bytes, (36_864, 18_432));
        assert_eq!(p.native, (false, true));
        assert_eq!(p.keep.key(), "TEXCOORD0;TEXCOORD1;TEXCOORD2;TEXCOORD3;TEXCOORD4;TEXCOORD5;TEXCOORD6;TEXCOORD12;");
        // (rows kept as they were)
        let mut kept = vertex.clone();
        with_mesh_outputs_kept(&p.keep, || retain(&mut kept));
        assert_eq!(kept.iter().map(|e| e.row.unwrap()).collect::<Vec<_>>(), vec![0, 1, 2, 3, 4, 5, 6, 7, 13]);
        // outside it nothing is left out
        let mut all = vertex.clone();
        retain(&mut all);
        assert_eq!(all, vertex);
    }

    /// A pixel program declaring every output leaves nothing out; none at all (depth only)
    /// leaves only the system values, per primitive too.
    #[test]
    fn nothing_is_left_out_of_a_pair_that_reads_everything_and_a_depth_pass_keeps_system_values() {
        let vertex = vec![el("SV_Position", 0, 3, 0, 4), el("COLOR", 0, 0, 1, 4), el("SV_ClipDistance", 0, 6, 2, 2)];
        let prims = vec![el("PRIMDATA", 0, 0, 0, 2)];
        let all = vec![el("COLOR", 0, 0, 1, 4), el("PRIMDATA", 0, 0, 2, 2)];
        let p = plan_of(&vertex, &prims, (32, 64, 64), &all, false);
        assert!(!p.leaves_out());
        assert_eq!((p.vertex_scalars, p.primitive_scalars), ((10, 10), (2, 2)));
        let p = plan_of(&vertex, &prims, (32, 64, 64), &[], false);
        assert!(p.leaves_out());
        assert_eq!(p.vertex_scalars, (10, 6));
        assert_eq!(p.primitive_scalars, (2, 0));
        assert_eq!(p.keep.key(), "");
        assert_eq!(p.native, (true, true));
    }

    /// Kept by reads: the mesh program keeps what the pixel program reads, and the pixel
    /// program, which declares more, keeps only that too; a pixel program reading all it
    /// declares is left as it is.
    #[test]
    fn kept_by_reads_the_pixel_program_drops_the_inputs_it_does_not_read() {
        let vertex = vec![el("SV_Position", 0, 3, 0, 4), el("TEXCOORD", 0, 0, 1, 4), el("TEXCOORD", 1, 0, 2, 4)];
        let read = |name, index, row, usage| SigElement { usage, ..el(name, index, 0, row, 4) };
        let inputs = vec![read("TEXCOORD", 0, 1, 0), read("TEXCOORD", 1, 2, 0b11)];
        let declared = plan_of(&vertex, &[], (32, 64, 64), &inputs, false);
        assert!(!declared.leaves_out());
        assert_eq!(declared.pixel_keep, None);
        let p = plan_of(&vertex, &[], (32, 64, 64), &inputs, true);
        assert_eq!(p.vertex_scalars, (12, 8));
        assert_eq!(p.keep, MeshKeep::of([("TEXCOORD", 1)]));
        assert_eq!(p.pixel_keep, Some(MeshKeep::of([("TEXCOORD", 1)])));
        let mut kept = inputs.clone();
        with_pixel_inputs_kept(p.pixel_keep.as_ref().unwrap(), || retain_inputs(&mut kept));
        assert_eq!(kept.iter().map(|e| e.index).collect::<Vec<_>>(), vec![1]);
        let all = vec![read("TEXCOORD", 0, 1, 1), read("TEXCOORD", 1, 2, 1)];
        let p = plan_of(&vertex, &[], (32, 64, 64), &all, true);
        assert!(!p.leaves_out());
        assert_eq!(p.pixel_keep, None);
    }

    /// The console's primitive export gives a corner nine bits of index and its edge flag above
    /// them (GFX10: bits 0-8 and 9, 10-18 and 19, 20-28 and 29). The corner as the translation
    /// reads it (`corner_index_mask`: ten bits, or nine with `LARP_MESH_EDGE_FLAGS`) is never
    /// below the console's index: an index at or past the count (at most 256) is never read as
    /// a vertex below it, with or without its flag, in any corner, whatever the others hold.
    #[test]
    fn a_corner_index_past_the_count_never_wraps_onto_a_vertex() {
        for mask in [super::super::corner_index_mask(), 0x1FF, 0x3FF] {
            assert!(mask == 0x1FF || mask == 0x3FF, "{mask:#x}");
            for index in 0..512u32 {
                for flag in 0..2u32 {
                    for k in 0..3u32 {
                        let others = [0x1FF_u32, 0x3FF, 0][k as usize] << (10 * ((k + 1) % 3));
                        let word = (index | flag << 9) << (10 * k) | others;
                        let read = (word >> (10 * k)) & mask;
                        assert_eq!(read & 0x1FF, index, "{mask:#x}: corner {k} of {word:#010x}");
                        assert!(read >= index, "{mask:#x}: corner {k} of {word:#010x} read as {read}");
                    }
                }
            }
        }
    }

    /// A one-wave mesh program of 32 threads, at most 3 vertices and 1 primitive: each lane's
    /// position and two rows (`TEXCOORD0` row 1, `TEXCOORD1` row 2) from its lane number, and
    /// primitive `(lane, 1, 2)`. Translated as `emit` does it, validated where `dxil.dll` is;
    /// its output signature.
    #[cfg(windows)]
    fn mesh_with_two_rows() -> (Vec<u8>, Vec<SigElement>) {
        let (shader, sig) = mesh_shader_with_two_rows();
        (shader.dxil, sig)
    }

    /// [`mesh_with_two_rows`]'s translation whole.
    #[cfg(windows)]
    fn mesh_shader_with_two_rows() -> (super::super::HostShader, Vec<SigElement>) {
        use super::super::{container, validator};
        use crate::dxbc::Part;
        use crate::native::{HwStage, MeshIo, NativeProgram, Usage, VsOutput};
        use crate::{io, ir, resource, structure};
        let exp = |target: u32, en: u32, done: bool, srcs: [u32; 4]| {
            [
                0xF800_0000 | target << 4 | en | u32::from(done) << 11,
                srcs[0] | srcs[1] << 8 | srcs[2] << 16 | srcs[3] << 24,
            ]
        };
        let vop1 = |op: u32, vdst: u32, src0: u32| 0x7E00_0000 | vdst << 17 | op << 9 | src0;
        let mut words = vec![
            // v_mbcnt_lo_u32_b32 v0, -1, 0
            0xD765_0000,
            193 | 128 << 9,
            // v_cvt_f32_u32 v1, v0; v_mov_b32 v2..v4, v1
            vop1(0x06, 1, 256),
            vop1(0x01, 2, 257),
            vop1(0x01, 3, 257),
            vop1(0x01, 4, 257),
            // v_or_b32 v5, 0x200400, v0 (corners lane, 1, 2)
            0x1C << 25 | 5 << 17 | 255,
            0x0020_0400,
        ];
        words.extend(exp(12, 0xF, true, [1, 2, 3, 4]));
        words.extend(exp(32, 0xF, false, [1, 2, 3, 4]));
        words.extend(exp(33, 0xF, false, [4, 3, 2, 1]));
        words.extend(exp(20, 0x1, true, [5, 0, 0, 0]));
        words.push(0xBF81_0000);
        let row = |row, param| VsOutput { usage: Usage::Generic, row, param, fp16: false, pack2: false };
        let native = NativeProgram {
            stage: HwStage::Ms,
            wave64: false,
            vgprs: 8,
            layout: Vec::new(),
            used: Vec::new(),
            io: crate::native::StageIo::Ms(MeshIo {
                outputs: vec![row(1, 0), row(2, 1)],
                clip_cntl: 0,
                threads: 32,
                max_vertices: 3,
                max_primitives: 1,
                topology: 2,
                lds_bytes: 0,
            }),
            code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
            postfx: Vec::new(),
        };
        let osg = container::signature(
            &[el("SV_Position", 0, 3, 0, 4), el("TEXCOORD", 0, 0, 1, 4), el("TEXCOORD", 1, 0, 2, 4)],
            false,
        );
        let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
        let st = structure::structure(&p).expect("structure");
        let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
        let io = io::raise(&p, &native).expect("io::raise");
        let c = Container {
            digest: [0; 16],
            version: (0, 0),
            size: 0,
            parts: vec![Part { fourcc: FourCC::OSG1, offset: 0, data: &osg }],
            raw: &[],
        };
        let shader = super::super::emit(&c, &native, &p, &st, &io, &res).expect("emit");
        assert_eq!(shader.stage, HwStage::Ms);
        if let Ok(mut v) = validator::Validator::load(validator::Validator::default_path().as_deref()) {
            let mut copy = shader.dxil.clone();
            v.validate(&mut copy).expect("DXIL validation failed");
        }
        let out = Container::parse(&shader.dxil).expect("a container");
        let sig = super::super::signature(out.part(FourCC::OSG1).expect("OSG1").data).expect("OSG1");
        (shader, sig)
    }

    /// Through the lowering: kept, the pair's translation declares only the rows its pixel
    /// program declares (and the position), at their rows, and validates; outside it, the
    /// program has all its rows.
    #[cfg(windows)]
    #[test]
    fn a_mesh_program_translated_for_its_pixel_program_declares_only_what_that_one_reads() {
        let (plain, all) = mesh_with_two_rows();
        assert_eq!(all.iter().map(|e| (e.index, e.row)).collect::<Vec<_>>(), vec![(0, Some(0)), (0, Some(1)), (1, Some(2))]);
        let (pruned, kept) = with_mesh_outputs_kept(&MeshKeep::of([("texcoord", 1)]), mesh_with_two_rows);
        assert_ne!(plain, pruned);
        assert_eq!(kept.iter().map(|e| (e.kind, e.index, e.row)).collect::<Vec<_>>(), vec![(3, 0, Some(0)), (0, 1, Some(2))]);
        let (_, position_only) = with_mesh_outputs_kept(&MeshKeep::default(), mesh_with_two_rows);
        assert_eq!(position_only.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![3]);
        // (and the plain translation again after it: nothing left behind)
        assert_eq!(mesh_with_two_rows().0, plain);
    }

    /// `LARP_MESH_STRICT_TRI`: the primitive's corners compared besides; another program that
    /// validates. Off, the translation is as before the switch.
    #[cfg(windows)]
    #[test]
    fn strict_triangles_add_the_corner_compares_and_validate() {
        let tri = |on: Option<bool>| {
            let was = super::super::TEST_MESH_STRICT_TRI.replace(on);
            let r = mesh_with_two_rows().0;
            super::super::TEST_MESH_STRICT_TRI.set(was);
            r
        };
        let (off, on) = (tri(Some(false)), tri(Some(true)));
        assert_ne!(off, on);
        assert!(on.len() > off.len(), "{} {}", on.len(), off.len());
    }

    /// A pixel program declaring `inputs` (reading none of them) that writes target 0.
    #[cfg(windows)]
    fn pixel_declaring(inputs: Vec<SigElement>) -> super::super::HostShader {
        use super::super::bitcode::{Attr, Term};
        let mut s = super::super::shader::Shader::new(true);
        let b = s.entry;
        for col in 0..4u8 {
            let args = [s.m.i32(0), s.m.i32(0), s.m.i8(col), s.m.f32(0)];
            s.op(b, "storeOutput.f32", Attr::NoUnwind, s.t.void, 5, &args);
        }
        s.inputs = inputs;
        s.outputs = vec![SigElement { usage: 0xF, comp: 9, interp: 0, ..el("SV_Target", 0, 16, 0, 4) }];
        s.m.terminate(b, Term::Ret);
        let mut ps = super::super::host::stub_ps();
        ps.dxil = s.finish();
        ps
    }

    /// D3D12 with a pruned pair: the mesh program without `TEXCOORD0` is made with a pixel
    /// program that declares only `TEXCOORD1`, and refused with one that declares `TEXCOORD0`
    /// too, read or not (none is read here). Why pruning by reads prunes the pixel program too.
    /// `cargo test -p larp-shader --lib linkage -- --ignored`
    #[cfg(windows)]
    #[test]
    #[ignore = "a card with mesh shaders"]
    fn linkage_of_a_pixel_input_the_mesh_program_left_out() {
        let Ok(host) = super::super::host::Host::new() else {
            println!("no host device");
            return;
        };
        let (ms, _) = with_mesh_outputs_kept(&MeshKeep::of([("TEXCOORD", 1)]), mesh_shader_with_two_rows);
        let (full, _) = mesh_shader_with_two_rows();
        let input = |name, index, row| SigElement { interp: 2, ..el(name, index, 0, row, 4) };
        let both = pixel_declaring(vec![input("TEXCOORD", 0, 1), input("TEXCOORD", 1, 2)]);
        let one = pixel_declaring(vec![input("TEXCOORD", 1, 2)]);
        let made = |m, p| host.mesh_pipeline(m, p).map(drop);
        assert_eq!(made(&full, &both), Ok(()), "the plain pair");
        assert_eq!(made(&ms, &one), Ok(()), "both pruned");
        // (the runtime refuses it: "The parameter is incorrect.")
        assert!(made(&ms, &both).is_err(), "the pixel program declares an input the mesh program left out");
    }
}

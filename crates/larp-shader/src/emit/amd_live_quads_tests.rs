//! `LARP_AMD_LIVE_QUADS` (`super::super::AmdLiveQuads`): its `demote` and `leave` parts on a
//! pixel program of our own words, the console's form of a kill in whole-quad mode. A module
//! of its own: `lower.rs` is near the repository's size limit.

use super::super::shader::recording;
use super::super::{AmdLiveQuads, TEST_AMD_LIVE_QUADS};
use super::user_zero_tests::{S_ENDPGM, buffer_store_dword, s_mov_b32, vop1};
use super::{Lowered, Parts, SigElement, lower};
use crate::native::{HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource};
use crate::{io, ir, resource, structure};

const EXEC_LO: u8 = 126;
const VCC_LO: u8 = 106;

/// SOP1 `op sdst, ssrc0`.
const fn sop1(op: u32, sdst: u8, ssrc0: u8) -> u32 {
    0xBE80_0000 | (sdst as u32) << 16 | op << 8 | ssrc0 as u32
}

/// SOP2 `op sdst, ssrc0, ssrc1`.
const fn sop2(op: u32, sdst: u8, ssrc0: u8, ssrc1: u8) -> u32 {
    0x8000_0000 | op << 23 | (sdst as u32) << 16 | (ssrc1 as u32) << 8 | ssrc0 as u32
}

/// VOP2 `op vdst, src0, vsrc1`.
const fn vop2(op: u32, vdst: u8, src0: u16, vsrc1: u8) -> u32 {
    op << 25 | (vdst as u32) << 17 | (vsrc1 as u32) << 9 | (src0 as u32 & 0x1FF)
}

/// VOPC `op vcc_lo, src0, vsrc1`.
const fn vopc(op: u32, src0: u16, vsrc1: u8) -> u32 {
    0x7C00_0000 | op << 17 | (vsrc1 as u32) << 9 | (src0 as u32 & 0x1FF)
}

/// The console's `if (x & 1) discard;` ahead of a UAV store, in a pixel program run in
/// whole-quad mode: the live mask kept from EXEC, the kill clearing the odd columns from it
/// (SCC: some lane lives), EXEC widened to the quads with a live lane, the store under
/// `s_and_saveexec live` with EXEC given back after it, and the end of whole-quad mode
/// (`s_and exec, exec, live`) before the export.
fn kill_store_export() -> Vec<u32> {
    let mut w = vec![s_mov_b32(5, 0x80)]; // s_mov_b32 s5, 0 (the table's high dword)
    // s_load_dwordx4 s[8:11], s[4:5], 0: the UAV's descriptor
    w.extend_from_slice(&[0x3D << 26 | 0x02 << 18 | 8 << 6 | 4 >> 1, 125 << 25]);
    w.push(vop1(0x07, 2, 256)); // v_cvt_u32_f32 v2, v0 (x)
    w.push(vop2(0x1B, 3, 129, 2)); // v_and_b32 v3, 1, v2
    w.push(vopc(0xC5, 128, 3)); // v_cmp_ne_u32 vcc_lo, 0, v3: the odd columns are killed
    w.push(sop1(0x03, 0, EXEC_LO)); // s_mov_b32 s0, exec_lo: the live mask
    w.push(sop1(0x09, EXEC_LO, EXEC_LO)); // s_wqm_b32 exec_lo, exec_lo
    w.push(sop2(0x14, 0, 0, VCC_LO)); // s_andn2_b32 s0, s0, vcc_lo: the kill
    w.push(0xBF80_0000 | 0x04 << 16 | 10); // s_cbranch_scc0 (no lane lives): to the last s_endpgm
    w.push(sop1(0x09, EXEC_LO, 0)); // s_wqm_b32 exec_lo, s0
    w.push(sop1(0x3C, 2, 0)); // s_and_saveexec_b32 s2, s0
    w.extend_from_slice(&buffer_store_dword(2, 8, 0)); // buffer_store_dword v2, s[8:11]
    w.push(s_mov_b32(EXEC_LO, 2)); // s_mov_b32 exec_lo, s2
    w.push(sop2(0x0E, EXEC_LO, EXEC_LO, 0)); // s_and_b32 exec_lo, exec_lo, s0: whole-quad mode ends
    w.push(vop1(0x06, 4, 256 + 2)); // v_cvt_f32_u32 v4, v2
    w.extend_from_slice(&[0xF800_180F, 0x0404_0404]); // exp mrt0 v4, v4, v4, v4 done vm
    w.push(S_ENDPGM);
    w.push(S_ENDPGM);
    w
}

fn native() -> NativeProgram {
    let words = kill_store_export();
    NativeProgram {
        stage: HwStage::Ps,
        wave64: false,
        vgprs: 8,
        layout: vec![RootParam { root: RootType::Table, table_offset_dwords: 0, sgprs: 1, base_register: 0, user_data: 4, slot: 1 }],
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
        // (v0, v1: the pixel's position, POS_X_FLOAT and POS_Y_FLOAT)
        io: StageIo::Ps { inputs: Vec::new(), input_addr: 1 << 8 | 1 << 9, db_shader_control: 0, patches: Vec::new(), rsrc2: 0 },
        code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        postfx: Vec::new(),
    }
}

fn element(name: &str, kind: u8, interp: u8) -> SigElement {
    SigElement { name: name.into(), index: 0, kind, comp: 9, interp, row: Some(0), col: 0, cols: 4, usage: 0, half: false }
}

/// `f` with `LARP_AMD_LIVE_QUADS` read as `asked` (`None`: unset).
fn asked<T>(asked: Option<AmdLiveQuads>, f: impl FnOnce() -> T) -> T {
    let was = TEST_AMD_LIVE_QUADS.replace(Some(asked.unwrap_or_default()));
    let r = f();
    TEST_AMD_LIVE_QUADS.set(was);
    r
}

fn parts(demote: bool, leave: bool) -> Option<AmdLiveQuads> {
    Some(AmdLiveQuads { on: true, heap: false, demote, leave })
}

/// The program's structure and lowering, and the `dx.op` calls the lowering made in order.
fn lowered() -> (structure::Structured, Lowered, Vec<String>) {
    let native = native();
    let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let st = structure::structure(&p).expect("structure");
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
    let io = io::raise(&p, &native).expect("io::raise");
    let (l, ops) = recording(|| {
        lower(&Parts {
            native: &native,
            p: &p,
            st: &st,
            io: &io,
            res: &res,
            inputs: vec![element("SV_Position", 3, 4)],
            outputs: vec![element("SV_Target", 16, 0)],
            prims: Vec::new(),
            mesh_stride: 0,
        })
        .expect("lower ps")
    });
    (st, l, ops)
}

fn count(ops: &[String], name: &str) -> usize {
    ops.iter().filter(|o| *o == name).count()
}

#[test]
fn the_end_of_whole_quad_mode_is_found_only_with_the_leave_part() {
    let p = ir::build(&native().code, false, 8).expect("ir::build");
    let drops = |st: &structure::Structured| -> Vec<&str> { st.drops.keys().map(|&(b, i)| p.blocks[b].insts[i].name()).collect() };
    let on = asked(parts(false, true), || structure::structure(&p)).expect("structure");
    // Only `s_and_b32 exec_lo, exec_lo, s0`: `s_and_saveexec_b32 s2, s0` narrows EXEC to the
    // live lanes too, but `s_mov_b32 exec_lo, s2` widens it again after the store.
    assert_eq!(drops(&on), ["s_and_b32"], "{:?}", on.drops);
    for (what, form) in [("unset", None), ("form", parts(false, false)), ("demote", parts(true, false))] {
        let st = asked(form, || structure::structure(&p)).expect("structure");
        assert!(st.drops.is_empty(), "{what}: {:?}", st.drops);
    }
    // The form whose killed lanes leave at the kill has no live-quad kill to end.
    let left = asked(parts(false, true), || structure::without_live_quads(|| structure::structure(&p))).expect("structure");
    assert!(left.drops.is_empty(), "{:?}", left.drops);
}

#[test]
fn unset_and_the_form_alone_lower_as_before() {
    let (_, unset, unset_ops) = asked(None, lowered);
    let (_, form, form_ops) = asked(parts(false, false), lowered);
    assert_eq!(unset.dxil, form.dxil);
    assert_eq!(unset_ops, form_ops);
    // The live-quad form: the quad asked at the kill, one way out with `discard` for the
    // quads without a live lane, and the export's discard of the killed lanes.
    assert_eq!(count(&unset_ops, "quadReadLaneAt.i32"), 4, "{unset_ops:?}");
}

#[test]
fn killed_lanes_are_demoted_after_the_quads_reads() {
    let (_, unset, before) = asked(None, lowered);
    let (_, demoted, ops) = asked(parts(true, false), lowered);
    assert_ne!(unset.dxil, demoted.dxil);
    assert_eq!(count(&ops, "discard"), count(&before, "discard") + 1, "{ops:?}");
    // At the kill: the four quad reads of the lane's live bit, then the demote, then the store.
    let last_read = ops.iter().rposition(|o| o == "quadReadLaneAt.i32").expect("the quad's reads");
    let demote = ops.iter().position(|o| o == "discard").expect("a discard");
    let store = ops.iter().position(|o| o == "rawBufferStore.i32").expect("the store");
    assert!(last_read < demote && demote < store, "{ops:?}");
}

#[test]
fn killed_lanes_leave_where_whole_quad_mode_ends() {
    let (_, unset, before) = asked(None, lowered);
    let (_, leaving, ops) = asked(parts(false, true), lowered);
    assert_ne!(unset.dxil, leaving.dxil);
    assert_eq!(count(&ops, "discard"), count(&before, "discard") + 1, "{ops:?}");
    // The new way out comes after the store (the s_and_b32 that ends whole-quad mode), ahead
    // of the export.
    let store = ops.iter().position(|o| o == "rawBufferStore.i32").expect("the store");
    let export = ops.iter().position(|o| o.starts_with("storeOutput")).unwrap_or_else(|| panic!("the export: {ops:?}"));
    let added = (store..export).filter(|&n| ops[n] == "discard").any(|n| {
        let mut less = ops.clone();
        less.remove(n);
        less == before
    });
    assert!(added, "one discard more than unset, between the store and the export: {ops:?} / {before:?}");
}

#[test]
fn every_part_together_lowers() {
    let all = Some(AmdLiveQuads { on: true, heap: true, demote: true, leave: true });
    let (st, l, ops) = asked(all, lowered);
    assert_eq!(st.drops.len(), 1);
    assert!(!l.dxil.is_empty());
    let (_, _, before) = asked(None, lowered);
    assert_eq!(count(&ops, "discard"), count(&before, "discard") + 2, "{ops:?}");
}

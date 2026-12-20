//! `LARP_LANE_PAIRS_LDS`: lane pairs (two console lanes to a host thread) for a console wave64
//! compute program with group memory and a group barrier of its own. A module of its own:
//! `lower.rs` is near the repository's size limit.

use super::user_zero_tests::{S_ENDPGM, lower_native};
use super::{Lowered, with_lane_pairs};
use crate::emit::TEST_LANE_PAIRS_LDS;
use crate::native::{ComputeIo, HwStage, NativeProgram, RootParam, RootType, StageIo};

/// One console wave of 64 lanes (a 64 x 1 group) that writes LDS, meets the group at an
/// `s_barrier` and reads LDS back, lowered as lane pairs with the switch as `on` says.
fn lowered(on: bool) -> std::thread::Result<Lowered> {
    let words = [
        0x7E02_0280,             // v_mov_b32 v1, 0
        0x36 << 26 | 0x0D << 18, // ds_write_b32 v1, v1
        1 << 8 | 1,
        0xBF8A_0000,             // s_barrier
        0x36 << 26 | 0x36 << 18, // ds_read_b32 v2, v1
        2 << 24 | 1,
        S_ENDPGM,
    ];
    let native = NativeProgram {
        stage: HwStage::Cs,
        wave64: true,
        vgprs: 16,
        layout: vec![RootParam {
            root: RootType::Constants,
            table_offset_dwords: 0,
            sgprs: 2,
            base_register: 0,
            user_data: 0,
            slot: 0,
        }],
        used: vec![],
        io: StageIo::Cs(ComputeIo { rsrc2: 1 << 15 | 2 << 1, threads: [64, 1, 1] }),
        code: words.into_iter().flat_map(u32::to_le_bytes).collect(),
        postfx: Vec::new(),
    };
    let was = TEST_LANE_PAIRS_LDS.replace(Some(on));
    let lower = || with_lane_pairs(|| lower_native(&native, Vec::new()));
    let lowered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(lower));
    TEST_LANE_PAIRS_LDS.set(was);
    lowered
}

#[test]
fn a_wave64_program_with_group_memory_runs_as_lane_pairs_with_the_switch() {
    assert!(lowered(false).is_err(), "off: refused, as before");
    let on = lowered(true).expect("on: lane pairs");
    assert_eq!(on.wave_size, Some(32), "a host wave of 32 holds the console wave");
    assert_eq!(on.lds_fences, 2, "the write and the read each take a fence");
    if let Ok(mut v) = super::super::validator::Validator::load(super::super::validator::Validator::default_path().as_deref()) {
        let mut copy = on.dxil.clone();
        v.validate(&mut copy).expect("DXIL validation failed");
    }
}

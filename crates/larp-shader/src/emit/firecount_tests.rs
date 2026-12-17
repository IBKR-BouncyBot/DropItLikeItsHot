//! `LARP_FIRE_WALK_COUNT` (`lower/firecount.rs`): a loop of a fire list program counts its
//! walks at its header. A module of its own: `lower.rs` is near the repository's size limit.

use super::firecount::{SLOT_FIRE_COUNTS, TEST_PLACE};
use super::user_zero_tests::{S_ENDPGM, lower_native, s_mov_b32};
use crate::emit::shader::recording;
use crate::native::{ComputeIo, HwStage, NativeProgram, RootParam, RootType, StageIo};

/// A compute program of 64 lanes in one wave whose one loop is not counted to a literal (it
/// goes round until a scalar it adds 1 to meets user-data `s1`), as the fire list walks are
/// not, lowered with the counting program's place `place` (`None`: not counting). The lowered
/// program's root UAVs and the `dx.op` calls it emitted.
fn lowered(place: Option<usize>) -> (Vec<u8>, Vec<String>) {
    let words = [
        s_mov_b32(0, 0x80), // s_mov_b32 s0, 0
        0x8000_8100,        // s_add_u32 s0, s0, 1 (the loop's header, byte 4)
        0xBF07_0100,        // s_cmp_lg_u32 s0, s1
        0xBF85_FFFD,        // s_cbranch_scc1 (back to byte 4)
        S_ENDPGM,
    ];
    let native = NativeProgram {
        stage: HwStage::Cs,
        wave64: false,
        vgprs: 8,
        layout: vec![RootParam {
            root: RootType::Constants,
            table_offset_dwords: 0,
            sgprs: 2,
            base_register: 0,
            user_data: 0,
            slot: 0,
        }],
        used: vec![],
        io: StageIo::Cs(ComputeIo { rsrc2: 2 << 1, threads: [32, 1, 1] }),
        code: words.into_iter().flat_map(u32::to_le_bytes).collect(),
        postfx: Vec::new(),
    };
    let was = TEST_PLACE.replace(Some(place));
    let (lowered, ops) = recording(|| lower_native(&native, Vec::new()));
    TEST_PLACE.set(was);
    (lowered.root_uavs, ops)
}

fn count(ops: &[String], name: &str) -> usize {
    ops.iter().filter(|o| o.starts_with(name)).count()
}

#[test]
fn a_counting_programs_loop_header_adds_its_three_counts() {
    let (uavs, ops) = lowered(Some(2));
    assert!(uavs.contains(&SLOT_FIRE_COUNTS), "{uavs:?}");
    // walks begun, rounds, walks on their last round: a ballot and an add each, in one lane
    // (each add behind a test that its count is not zero); and at the start the lanes there
    assert_eq!(count(&ops, "atomicBinOp"), 4, "{ops:?}");
    assert_eq!(count(&ops, "waveActiveBallot"), 4, "{ops:?}");
    assert_eq!(count(&ops, "waveReadLaneFirst"), 2, "{ops:?}");
}

#[test]
fn a_program_that_does_not_count_is_as_before() {
    let (uavs, ops) = lowered(None);
    assert!(!uavs.contains(&SLOT_FIRE_COUNTS), "{uavs:?}");
    assert_eq!(count(&ops, "atomicBinOp"), 0, "{ops:?}");
    assert_eq!(count(&ops, "waveActiveBallot"), 0, "{ops:?}");
}

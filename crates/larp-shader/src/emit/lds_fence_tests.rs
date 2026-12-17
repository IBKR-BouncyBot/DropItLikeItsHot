//! `by_hash::LDS_WAVE_FENCE` (`LARP_LDS_WAVE_FENCE`): a group-shared memory fence before each LDS
//! access of a listed program whose console wave runs as one host wave. A module of its own:
//! `lower.rs` is near the repository's size limit. The test program is gamingwithhomie/larp
//! `388f3b245`'s.

use super::TEST_HOST_WAVE32;
use super::user_zero_tests::{S_ENDPGM, lower_native};
use crate::emit::by_hash::TEST_LDS_WAVE_FENCE;
use crate::native::{ComputeIo, HwStage, NativeProgram, RootParam, RootType, StageIo};

/// A console program of 32 lanes in a 4 x 8 group (one wave, as
/// `CS_GenerateShadowMasks_Checkerboard_NoHair`) that writes LDS and reads it back with no
/// `s_barrier`, lowered for a host of 32-lane waves with the program listed (`listed`) or not.
fn lowered_fences(listed: bool) -> u32 {
    let words = [
        0x7E02_0280,             // v_mov_b32 v1, 0
        0x36 << 26 | 0x0D << 18, // ds_write_b32 v1, v1
        1 << 8 | 1,
        0x36 << 26 | 0x36 << 18, // ds_read_b32 v2, v1
        2 << 24 | 1,
        S_ENDPGM,
    ];
    let native = NativeProgram {
        stage: HwStage::Cs,
        wave64: false,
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
        io: StageIo::Cs(ComputeIo { rsrc2: 1 << 15 | 2 << 1, threads: [4, 8, 1] }),
        code: words.into_iter().flat_map(u32::to_le_bytes).collect(),
        postfx: Vec::new(),
    };
    let wave = TEST_HOST_WAVE32.replace(Some(true));
    // (no program is being emitted under a hash here: `current_hash` is 0)
    let was = TEST_LDS_WAVE_FENCE.replace(Some(if listed { vec![0] } else { vec![] }));
    let lowered = lower_native(&native, Vec::new());
    TEST_LDS_WAVE_FENCE.set(was);
    TEST_HOST_WAVE32.set(wave);
    lowered.lds_fences
}

#[test]
fn a_listed_unsplit_wave_fences_its_lds_accesses() {
    assert_eq!(lowered_fences(true), 2, "the write and the read each take a fence");
    assert_eq!(lowered_fences(false), 0, "a program not listed takes none");
}

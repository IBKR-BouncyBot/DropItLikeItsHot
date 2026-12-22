//! Allow the tiled sun-shadow classifier to see hair with local shadows Low on game build 1.0.2.1.
//! Based on Pipodi's Frontier #13 and larp-more-better v0.6.3 (see CREDITS.md).
//! The strand draw submits its bounds when bit 28 is set. Only change that draw
//! flag, leaving the shared boot flags and the choice of lamp passes alone.

use crate::hooks::RETAIL_BUILD;

const AT: usize = 0x3b_10a5;
const ORIGINAL: [u8; 35] = [
    0x80, 0x3d, 0x34, 0x9a, 0x9c, 0x08, 0x00, 0x74, 0x1a, 0x8a, 0x0d, 0x75, 0x8b, 0x9a, 0x08, 0x0a,
    0x0d, 0x6e, 0x8b, 0x9a, 0x08, 0x8b, 0x45, 0xf0, 0x0f, 0xb6, 0xc9, 0x83, 0xe1, 0x01, 0xc1, 0xe1,
    0x1c, 0xeb, 0x05,
];
// Reload the original flags into eax, put bit 28 in ecx, then join the
// existing mask and OR at +0x3b10cd. Pad to the third instruction boundary.
const HAIR: [u8; 15] = [
    0x8b, 0x45, 0xf0, 0xb9, 0x00, 0x00, 0x00, 0x10, 0xeb, 0x1e, 0x0f, 0x1f, 0x44, 0x00, 0x00,
];

/// # Safety
/// `base` must hold the mapped image identified by `hash`, before title execution.
pub(super) unsafe fn install(hash: &str, base: usize, size: usize) {
    if !dilih_core::switch::on_once("LARP_HAIR_TILE_SHADOWS") {
        return;
    }
    // SAFETY: the caller supplies the mapped image before startup.
    match unsafe { apply(hash, base, size) } {
        Ok(()) => tracing::info!(
            "LARP_HAIR_TILE_SHADOWS: enabled hair tile submission independently of local shadows"
        ),
        Err(e) => tracing::warn!("LARP_HAIR_TILE_SHADOWS: skipped ({e})"),
    }
}

unsafe fn apply(hash: &str, base: usize, size: usize) -> anyhow::Result<()> {
    anyhow::ensure!(hash == RETAIL_BUILD, "unsupported game build");
    anyhow::ensure!(
        size >= AT + ORIGINAL.len() && base.checked_add(size).is_some(),
        "invalid image range"
    );
    let site = base + AT;
    // SAFETY: in bounds of the mapped retail image. Check the full block
    // including the branch that the new instructions must rejoin.
    let code = unsafe { std::slice::from_raw_parts(site as *const u8, ORIGINAL.len()) };
    anyhow::ensure!(code == ORIGINAL, "unexpected hair draw instructions");
    // SAFETY: three complete instructions at the verified block entry, before
    // any title code runs. The loader rechecks the prefix before writing.
    unsafe { larp_loader::patch(site, &ORIGINAL[..HAIR.len()], &HAIR) }?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_gate_reads_the_three_boot_flags() {
        let target = |start: usize, end: usize| {
            let disp = i32::from_le_bytes(ORIGINAL[start..start + 4].try_into().unwrap());
            (AT + end).checked_add_signed(disp as isize).unwrap()
        };
        assert_eq!(AT, 0x3b_10a5);
        assert_eq!(&ORIGINAL[..2], &[0x80, 0x3d]);
        assert_eq!(target(2, 7), 0x8d7_aae0);
        assert_eq!(&ORIGINAL[6..8], &[0x00, 0x74]);
        assert_eq!(AT + 9 + usize::from(ORIGINAL[8]), 0x3b_10c8);
        assert_eq!(&ORIGINAL[9..11], &[0x8a, 0x0d]);
        assert_eq!(target(11, 15), 0x8d5_9c29);
        assert_eq!(target(17, 21), 0x8d5_9c28);
    }

    #[test]
    fn preserves_other_flags_and_rejoins_original_merge() {
        assert_eq!(HAIR.len(), 7 + 2 + 6);
        assert_eq!(&HAIR[..3], &ORIGINAL[21..24]);
        assert_eq!(&HAIR[..3], &[0x8b, 0x45, 0xf0]);
        assert_eq!(HAIR[3], 0xb9);
        assert_eq!(&HAIR[10..], &[0x0f, 0x1f, 0x44, 0x00, 0x00]);
        assert_eq!(u32::from_le_bytes(HAIR[4..8].try_into().unwrap()), 1 << 28);
        assert_eq!((HAIR[8], ORIGINAL[33]), (0xeb, 0xeb));
        assert_eq!(AT + 10 + usize::from(HAIR[9]), 0x3b_10cd);
        assert_eq!(AT + ORIGINAL.len() + usize::from(ORIGINAL[34]), 0x3b_10cd);
    }

    #[test]
    fn startup_respects_the_opt_in_switch() {
        let mut image = vec![0xcc; AT + ORIGINAL.len()];
        image[AT..].copy_from_slice(&ORIGINAL);
        // SAFETY: this test owns a writable stand-in image. Nothing executes it.
        unsafe { install(RETAIL_BUILD, image.as_mut_ptr() as usize, image.len()) };
        if dilih_core::switch::on("LARP_HAIR_TILE_SHADOWS") {
            assert_eq!(&image[AT..AT + HAIR.len()], &HAIR);
        } else {
            assert_eq!(&image[AT..], &ORIGINAL);
        }
    }

    #[test]
    fn only_a_complete_matching_image_is_changed() {
        let mut image = vec![0xcc; AT + ORIGINAL.len() + 1];
        let base = image.as_mut_ptr() as usize;
        let size = image.len();
        image[AT..AT + ORIGINAL.len()].copy_from_slice(&ORIGINAL);
        // SAFETY: this test owns a writable stand-in image. Nothing executes it.
        unsafe {
            assert!(apply("unknown", base, size).is_err());
            assert!(apply(RETAIL_BUILD, base, size - 2).is_err());
            image[AT + 34] ^= 1;
            assert!(apply(RETAIL_BUILD, base, size).is_err());
            image[AT + 34] ^= 1;
            assert_eq!(&image[AT..size - 1], &ORIGINAL);
            apply(RETAIL_BUILD, base, size).unwrap();
            assert!(apply(RETAIL_BUILD, base, size).is_err());
        }
        assert_eq!(&image[AT..AT + HAIR.len()], &HAIR);
        assert_eq!(&image[AT + HAIR.len()..size - 1], &ORIGINAL[HAIR.len()..]);
        assert_eq!((image[AT - 1], image[size - 1]), (0xcc, 0xcc));
    }
}

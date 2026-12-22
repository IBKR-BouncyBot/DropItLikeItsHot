//! The size of the title's interface plane on a native output (`LARP_UI_PLANE`).
//!
//! The title lays its interface out on a plane of its own size (the video settings'
//! UI plane, forced on by `apps/larp`'s settings cave) while the 3D picture takes the
//! output's shape. With the plane fixed at the 16:9 4K stage on a wider or narrower
//! output, everything the interface places at a world position lands at the right
//! fraction of the wrong shape: markers drift toward the middle, menus and the map
//! keep a 16:9 box, a 16:10 output gets its cutscene bars twice.
//!
//! `LARP_UI_PLANE=output` (off by default) gives the plane the output's shape
//! instead ([`size_for`]): the 4K stage kept whole, the long axis extended. The
//! compositor then draws the plane over the whole output. Off (unset, or any other
//! value): the fixed 3840x2160 plane in its 16:9 place, as before.

use std::sync::OnceLock;

/// The plane the title's interface is authored for, and the fixed plane used
/// with the switch off.
pub const STAGE: (u32, u32) = (3840, 2160);
/// Each side of a plane of the output's shape is a multiple of this: the
/// alignment the title is known to take for its surface sizes (every one of its
/// own display modes is a multiple of 8).
pub const ALIGN: u32 = 8;
/// The largest side a plane may have: the largest texture side.
pub const MOST_SIDE: u32 = 16384;

/// The plane chosen for this run when the switch is on and the plane was given
/// to the title (`apps/larp`), else unset.
static CHOSEN: OnceLock<(u32, u32)> = OnceLock::new();
/// What reads the title's size globals once its device has started (`apps/larp`).
static ON_DEVICE_START: OnceLock<fn()> = OnceLock::new();

/// Whether `LARP_UI_PLANE=output` asks for a plane of the output's shape.
pub fn asked() -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    *ASKED.get_or_init(|| {
        dilih_core::env::var("LARP_UI_PLANE").is_ok_and(|v| v.trim().eq_ignore_ascii_case("output"))
    })
}

/// The plane of `output`'s shape: height 2160 and the width of the output's
/// aspect on an output wider than 16:9, width 3840 and the height of its aspect
/// on a narrower one, [`STAGE`] at exactly 16:9; each side the nearest multiple of
/// [`ALIGN`]. `None` for an empty output or a plane past [`MOST_SIDE`].
pub fn size_for(output: (u32, u32)) -> Option<(u32, u32)> {
    let (w, h) = (u64::from(output.0), u64::from(output.1));
    if w == 0 || h == 0 {
        return None;
    }
    // `long * num / den` to the nearest multiple of ALIGN, in whole numbers.
    let aligned = |long: u64, num: u64, den: u64| {
        let step = u64::from(ALIGN) * den;
        (long * num + step / 2) / step * u64::from(ALIGN)
    };
    let (sw, sh) = (u64::from(STAGE.0), u64::from(STAGE.1));
    let (pw, ph) = match (w * 9).cmp(&(h * 16)) {
        std::cmp::Ordering::Equal => (sw, sh),
        std::cmp::Ordering::Greater => (aligned(sh, w, h), sh),
        std::cmp::Ordering::Less => (sw, aligned(sw, h, w)),
    };
    let most = u64::from(MOST_SIDE);
    (pw <= most && ph <= most).then_some((pw as u32, ph as u32))
}

/// Records the plane given to the title for this run (once; a later call is
/// ignored).
pub fn choose(plane: (u32, u32)) {
    let _ = CHOSEN.set(plane);
}

/// The plane of the output's shape given to the title, or `None`: the switch is
/// off, the output is one of the title's own, or the plane could not be given.
/// The compositor draws it over the whole output; `LARP_WIDE_BARS` and the radar's
/// placement, made for a 16:9 plane, stay out of it.
pub fn chosen() -> Option<(u32, u32)> {
    CHOSEN.get().copied()
}

/// The plane the title is given on any output but 4K: [`chosen`], else [`STAGE`].
pub fn size() -> (u32, u32) {
    chosen().unwrap_or(STAGE)
}

/// How much an interface position taken from the 3D view is off on the screen,
/// across and down: the factor its offset from the screen's middle is scaled by.
/// 1 is right. The interface lays a world point out at the fraction of its plane
/// the 3D projection (the output's shape) gives; `whole` says the plane is drawn
/// over the whole output, else a 16:9 plane is fitted into the output's middle.
pub fn marker_scale(output: (u32, u32), plane: (u32, u32), whole: bool) -> (f32, f32) {
    if whole || output.0 == 0 || output.1 == 0 || plane.0 == 0 || plane.1 == 0 {
        return (1.0, 1.0);
    }
    // The plane fitted inside the output, its shape kept.
    let out = output.0 as f32 / output.1 as f32;
    let of = plane.0 as f32 / plane.1 as f32;
    if out > of {
        (of / out, 1.0)
    } else {
        (1.0, out / of)
    }
}

/// Sets what runs once the title's device has started (the first present of
/// the output's size): `apps/larp`'s log of the title's sizes.
pub fn on_device_start(f: fn()) {
    let _ = ON_DEVICE_START.set(f);
}

/// Called by the presenter at the title's first present of the output's size.
pub fn device_started() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if let Some(f) = ON_DEVICE_START.get() {
        ONCE.call_once(*f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plane_keeps_the_stage_and_takes_the_outputs_shape() {
        assert_eq!(size_for((3440, 1440)), Some((5160, 2160)));
        assert_eq!(size_for((5120, 1440)), Some((7680, 2160)));
        assert_eq!(size_for((2560, 1600)), Some((3840, 2400)));
        assert_eq!(size_for((1920, 1080)), Some(STAGE));
        // The spec's other examples.
        assert_eq!(size_for((2560, 1080)), Some((5120, 2160)));
        assert_eq!(size_for((3840, 1600)), Some((5184, 2160)));
        assert_eq!(size_for((1920, 1200)), Some((3840, 2400)));
        // Every 16:9 size keeps the stage.
        for output in [
            (1280, 720),
            (2560, 1440),
            (3840, 2160),
            (3200, 1800),
            (7680, 4320),
        ] {
            assert_eq!(size_for(output), Some(STAGE), "{output:?}");
        }
    }

    #[test]
    fn every_side_is_aligned_and_the_shape_is_the_outputs() {
        for output in [
            (1600, 896),
            (1360, 768),
            (3440, 1440),
            (3840, 1080),
            (5760, 1080),
            (7680, 1440),
            (2880, 1800),
            (3840, 1200),
            (1280, 800),
            (3200, 2000),
        ] {
            let (w, h) = size_for(output).unwrap();
            assert!(w % ALIGN == 0 && h % ALIGN == 0, "{output:?}: {w}x{h}");
            assert!(
                w >= STAGE.0 && h >= STAGE.1,
                "{output:?}: the stage fits whole"
            );
            assert!(
                w == STAGE.0 || h == STAGE.1,
                "{output:?}: one side is the stage's"
            );
            let (a, b) = (
                output.0 as f64 / output.1 as f64,
                f64::from(w) / f64::from(h),
            );
            assert!(
                (a - b).abs() / a < 0.005,
                "{output:?}: {w}x{h} is not its shape"
            );
        }
    }

    #[test]
    fn no_plane_past_the_largest_side_or_for_nothing() {
        assert_eq!(size_for((16384, 1024)), None);
        assert_eq!(size_for((0, 1440)), None);
        assert_eq!(size_for((3440, 0)), None);
    }

    #[test]
    fn markers_drift_on_the_fixed_plane_and_not_on_the_outputs_shape() {
        let near =
            |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 0.001 && (a.1 - b.1).abs() < 0.001;
        // The fixed 4K plane in its 16:9 place.
        assert!(near(marker_scale((3440, 1440), STAGE, false), (0.744, 1.0)));
        assert!(near(marker_scale((5120, 1440), STAGE, false), (0.5, 1.0)));
        assert!(near(marker_scale((2560, 1600), STAGE, false), (1.0, 0.9)));
        assert!(near(marker_scale((2560, 1440), STAGE, false), (1.0, 1.0)));
        // The plane of the output's shape over the whole output.
        for output in [(3440, 1440), (5120, 1440), (2560, 1600)] {
            assert_eq!(
                marker_scale(output, size_for(output).unwrap(), true),
                (1.0, 1.0)
            );
        }
    }
}

//! `LARP_PREP_TIMES=1` (off; measuring only): where submit-time preparing
//! goes, a line every 30 s.
//!
//! The frame line's "preparing" is one number: the time a submission takes
//! from its first step to its send, on the thread that submits (the title's
//! queue thread, or submit-ahead's worker). This splits it two ways:
//! - by stage of `Host::submit` (`crate::submitzones`' places: the steps,
//!   preludes, flushes, snapshots, the texture, piece and copy-queue sends,
//!   the copies in the card's memory), threads added up;
//! - the steps of each list (`crate::host` `Step`) by kind: title buffer
//!   copies, fills of upload memory by what made them, refreshes and exact
//!   refreshes gathered, work that may write title memory, host work,
//!   shader writes declared.
//!
//! And what is done at a list's close on the recording thread instead
//! (`crate::fillclose`; more of it with `LARP_PREP_AT_CLOSE=1`), by kind,
//! summed over those threads: the ms a frame moved off the submitting
//! thread.
//!
//! Every count is taken only by the 30 s line and divided by the frames of
//! those 30 s (the meter's one-second frame counts added up over the same
//! window), not by the last second's.
//!
//! While on: two clock reads per step (some 14,000 a frame in the world) on
//! the submitting thread. Off: one load per step.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

/// Whether the times are taken (`LARP_PREP_TIMES=1`).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_PREP_TIMES");
        if on {
            tracing::info!("submit-time preparing timed by stage and step kind, a line every 30 s (LARP_PREP_TIMES)");
        }
        on
    })
}

/// A step's kind, for the times.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    /// The title's buffer-region copy (`Step::Copy`).
    CopyRegion,
    /// The title's copy of a whole buffer (`Step::Copy`).
    CopyResource,
    /// A fill for a table's constant view (`Step::Fill`).
    FillTable,
    /// A fill for a root constant view not on 256 bytes.
    FillRoot,
    /// A fill of a block the list handed out to the title.
    FillUpload,
    /// A fill of a texture copy's source footprint.
    FillFootprint,
    /// A refresh gathered into the submission's batch (`Step::Refresh`; its
    /// reads are the flush's, a stage).
    Refresh,
    /// An exact refresh gathered (`Step::Exact`).
    Exact,
    /// Work that may write title memory (`Step::Run`).
    Run,
    /// Work that writes host memory only (`Step::Host`).
    Host,
    /// Host work reading title memory (`Step::HostRead`: rectangles'
    /// vertices expanded).
    HostRead,
    /// Shader writes declared (`Step::GpuWrite`, with its copy's pending
    /// refresh flushed).
    GpuWrite,
}

const KINDS: usize = Kind::GpuWrite as usize + 1;

const ALL: [Kind; KINDS] = [
    Kind::CopyRegion,
    Kind::CopyResource,
    Kind::FillTable,
    Kind::FillRoot,
    Kind::FillUpload,
    Kind::FillFootprint,
    Kind::Refresh,
    Kind::Exact,
    Kind::Run,
    Kind::Host,
    Kind::HostRead,
    Kind::GpuWrite,
];

impl Kind {
    /// The kind of a copy or fill step made by `from`.
    pub(crate) fn of(from: crate::host::StepFrom) -> Kind {
        use crate::host::StepFrom;
        match from {
            StepFrom::CopyRegion => Kind::CopyRegion,
            StepFrom::CopyResource => Kind::CopyResource,
            StepFrom::FillTable => Kind::FillTable,
            StepFrom::FillRoot => Kind::FillRoot,
            StepFrom::FillUpload => Kind::FillUpload,
            StepFrom::FillFootprint => Kind::FillFootprint,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Kind::CopyRegion => "title buffer-region copies",
            Kind::CopyResource => "title whole-buffer copies",
            Kind::FillTable => "fills for table constant views",
            Kind::FillRoot => "fills for root constant views",
            Kind::FillUpload => "fills of upload blocks",
            Kind::FillFootprint => "fills of texture copy footprints",
            Kind::Refresh => "refreshes gathered",
            Kind::Exact => "exact refreshes gathered",
            Kind::Run => "work that may write title memory",
            Kind::Host => "host work",
            Kind::HostRead => "host work reading title memory",
            Kind::GpuWrite => "shader writes declared",
        }
    }
}

/// Since the last line, per kind: steps, nanoseconds, bytes; at the
/// submission ([`AT_SUBMISSION`]) and at the list's close ([`AT_CLOSE`]).
type Counts = [[AtomicU64; 3]; KINDS];

static AT_SUBMISSION: Counts = [const { [const { AtomicU64::new(0) }; 3] }; KINDS];
static AT_CLOSE: Counts = [const { [const { AtomicU64::new(0) }; 3] }; KINDS];

/// A step being timed: counted when it goes.
#[must_use]
pub(crate) struct Timed {
    into: &'static [AtomicU64; 3],
    bytes: u64,
    since: std::time::Instant,
}

impl Timed {
    /// A step of `kind` (moving `bytes`) done by the submission; `None`
    /// while off.
    pub(crate) fn submission(kind: Kind, bytes: usize) -> Option<Timed> {
        Self::of(&AT_SUBMISSION, kind, bytes)
    }

    /// A step of `kind` done at its list's close, on the recording thread.
    pub(crate) fn close(kind: Kind, bytes: usize) -> Option<Timed> {
        Self::of(&AT_CLOSE, kind, bytes)
    }

    fn of(counts: &'static Counts, kind: Kind, bytes: usize) -> Option<Timed> {
        on().then(|| Timed { into: &counts[kind as usize], bytes: bytes as u64, since: std::time::Instant::now() })
    }
}

impl Drop for Timed {
    fn drop(&mut self) {
        self.into[0].fetch_add(1, Relaxed);
        self.into[1].fetch_add(self.since.elapsed().as_nanos() as u64, Relaxed);
        self.into[2].fetch_add(self.bytes, Relaxed);
    }
}

/// The line's window: frames counted so far and when it began.
static WINDOW: Mutex<Option<(std::time::Instant, f64)>> = Mutex::new(None);

/// How long a window is.
const WINDOW_SECS: u64 = 30;

/// The meter's one-second line: `frames` were presented in its second. Every
/// 30 s, the line over the frames of those 30 s.
pub(crate) fn second(frames: f64) {
    if !on() {
        return;
    }
    let (secs, frames) = {
        let mut window = WINDOW.lock().unwrap_or_else(|e| e.into_inner());
        let (since, counted) = window.get_or_insert((std::time::Instant::now(), 0.0));
        *counted += frames;
        if since.elapsed() < std::time::Duration::from_secs(WINDOW_SECS) {
            return;
        }
        let out = (since.elapsed().as_secs_f64(), counted.max(1.0));
        *window = Some((std::time::Instant::now(), 0.0));
        out
    };
    let take = |counts: &Counts| -> [[u64; 3]; KINDS] {
        std::array::from_fn(|k| std::array::from_fn(|i| counts[k][i].swap(0, Relaxed)))
    };
    let stages = crate::submitzones::prep_stages(frames);
    let (text, _) = text(&take(&AT_SUBMISSION), &take(&AT_CLOSE), frames);
    tracing::info!(
        "submit-time preparing (LARP_PREP_TIMES), ms a frame over {frames:.0} frames ({secs:.0} s), threads added up: \
         by stage {stages}; {text}"
    );
}

/// The line's text past the stages, and the ms a frame done at a close: the
/// steps at submission by kind (ms, steps a frame, MB a frame), then those
/// done at their list's close.
fn text(submission: &[[u64; 3]; KINDS], close: &[[u64; 3]; KINDS], frames: f64) -> (String, f64) {
    let part = |counts: &[[u64; 3]; KINDS]| -> (Vec<String>, f64) {
        let mut rows: Vec<(f64, String)> = ALL
            .iter()
            .filter(|&&k| counts[k as usize][0] > 0)
            .map(|&k| {
                let [n, ns, bytes] = counts[k as usize];
                let ms = ns as f64 / 1e6 / frames;
                let mb = bytes as f64 / 1e6 / frames;
                let mb = if bytes > 0 { format!(", {mb:.2} MB") } else { String::new() };
                (ms, format!("{} {ms:.3} ({:.0}{mb})", k.name(), n as f64 / frames))
            })
            .collect();
        rows.sort_by(|a, b| b.0.total_cmp(&a.0));
        // (A fold from 0: an empty sum of floats is -0.)
        let all = rows.iter().fold(0.0, |all, r| all + r.0);
        (rows.into_iter().map(|r| r.1).collect(), all)
    };
    let (at_submission, submitted_ms) = part(submission);
    let (at_close, closed_ms) = part(close);
    let list = |rows: Vec<String>| if rows.is_empty() { "none".to_owned() } else { rows.join(", ") };
    (
        format!(
            "a list's steps at submission {submitted_ms:.3} ms (ms, steps a frame, MB): {}; done at their list's close \
             on the recording threads instead (moved off the submitting thread) {closed_ms:.3} ms: {}",
            list(at_submission),
            list(at_close),
        ),
        closed_ms,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(rows: &[(Kind, [u64; 3])]) -> [[u64; 3]; KINDS] {
        let mut c = [[0u64; 3]; KINDS];
        for &(k, v) in rows {
            c[k as usize] = v;
        }
        c
    }

    #[test]
    fn divides_by_the_windows_frames() {
        // 30 s at 30 fps: 900 frames; 900 ms of fills at the close is 1 ms a frame.
        let close = counts(&[(Kind::FillTable, [9000, 900_000_000, 9_000_000])]);
        let (text, moved) = text(&[[0; 3]; KINDS], &close, 900.0);
        assert!((moved - 1.0).abs() < 1e-9, "{moved}");
        assert!(text.contains("fills for table constant views 1.000 (10, 0.01 MB)"), "{text}");
        assert!(text.contains("a list's steps at submission 0.000 ms (ms, steps a frame, MB): none"), "{text}");
    }

    #[test]
    fn heaviest_kind_first() {
        let submission = counts(&[
            (Kind::Refresh, [1000, 1_000_000, 0]),
            (Kind::GpuWrite, [100, 5_000_000, 0]),
            (Kind::CopyRegion, [10, 2_000_000, 4096]),
        ]);
        let (text, _) = text(&submission, &[[0; 3]; KINDS], 10.0);
        let at = |s: &str| text.find(s).unwrap_or_else(|| panic!("{s} in {text}"));
        assert!(at("shader writes declared") < at("title buffer-region copies"));
        assert!(at("title buffer-region copies") < at("refreshes gathered"));
        // Bytes only where a kind moves any.
        assert!(text.contains("refreshes gathered 0.100 (100)"), "{text}");
        assert!(text.contains("steps at submission 0.800 ms"), "{text}");
    }

    #[test]
    fn every_fill_maker_has_its_kind() {
        use crate::host::StepFrom;
        assert_eq!(Kind::of(StepFrom::FillTable), Kind::FillTable);
        assert_eq!(Kind::of(StepFrom::FillRoot), Kind::FillRoot);
        assert_eq!(Kind::of(StepFrom::FillUpload), Kind::FillUpload);
        assert_eq!(Kind::of(StepFrom::FillFootprint), Kind::FillFootprint);
        assert_eq!(Kind::of(StepFrom::CopyRegion), Kind::CopyRegion);
        assert_eq!(Kind::of(StepFrom::CopyResource), Kind::CopyResource);
    }
}

//! `LARP_PIPELINE_CACHE` (off by default): the seam between the host
//! pipelines held here and the pipeline cache's policy in `dilih-pipeline`
//! (`dilih_pipeline::cache`: the budget by count and memory, the profile by
//! the system's memory, the plan of a release, the counters).
//!
//! The policy is in the dilih crate; what stays here names larp-gpu's own
//! things, which a dilih crate may not depend on: the held pipelines and
//! their use (`make::chunked`), the frame count, the chunks' places, and the
//! host's retirement of the released objects.
//!
//! With the switch, a thread looks every [`EVERY`]: the pipelines a draw or
//! dispatch asked for that are held made, each with the frame it was last
//! used in, go to the policy; those it picks (over the budget, idle for the
//! set minutes, the longest unused first) are released through the chunks'
//! release (`make::chunked`: the object is dropped 300 frames later, through
//! `crate::host::retire`, once no submission can hold it; an ask after that
//! waits for it to be made again from its blob, the draw is not skipped).
//! Never released: one used in the last 300 frames (a list not finished on
//! the card may be bound to it), one the chunks would make ahead again where
//! the player stands (a cell within the pressure release's radius), and,
//! unless `LARP_PIPELINE_CACHE_ALL_KINDS`, compute pipelines, bakes and quad
//! mask variants. Held ones that nothing asked for in this run (compute
//! pipelines made at the menu, ones made ahead) count toward the budget and
//! are not released. At most [`BATCH`] a look.
//!
//! One line a minute, kept by the minimal log (the memory watch's target):
//! held, their bytes (an estimate), released, made again and how long that took.
//! Works with the chunks on or off. `LARP_PIPELINES_CAP` is the older bound
//! by count alone, on the chunks' thread; use one of the two.

use std::collections::VecDeque;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use dilih_pipeline::cache::{Counters, EST_BYTES, Entry, Settings, plan};

/// The looks' spacing, and the line's.
const EVERY: Duration = Duration::from_secs(60);
/// Most released per look (each is one more object the host drops at once later).
const BATCH: usize = 512;

pub(crate) static COUNTERS: Counters = Counters::new();
static SETTINGS: OnceLock<Option<Settings>> = OnceLock::new();

/// Whether the cache is on (after [`start`]; off before).
pub(crate) fn on() -> bool {
    matches!(SETTINGS.get(), Some(Some(_)))
}

/// At the title's first creation of a pipeline (`make::created`): with the
/// switch, the use counters run and the thread starts.
pub(super) fn start() {
    let settings = *SETTINGS.get_or_init(|| Settings::read(crate::cpus::total_ram_gib().unwrap_or(16)));
    let Some(s) = settings else { return };
    super::make::cache_counts();
    tracing::info!(
        max = s.budget.count,
        max_mb = s.budget.bytes >> 20,
        idle_s = s.idle_secs,
        all_kinds = s.all_kinds,
        "LARP_PIPELINE_CACHE: host pipelines held over the budget and idle are released, the longest unused first \
         (made again from their blobs when asked)"
    );
    let spawned = std::thread::Builder::new().name("larp-pipeline-cache".into()).spawn(move || {
        let t0 = Instant::now();
        let mut samples = VecDeque::new();
        loop {
            std::thread::sleep(EVERY);
            look(&s, t0.elapsed().as_secs_f64(), &mut samples);
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "LARP_PIPELINE_CACHE: no thread, nothing is released");
    }
}

/// One look, `now_s` seconds in; `samples`: the frame at each look (seconds, frame).
fn look(s: &Settings, now_s: f64, samples: &mut VecDeque<(f64, u64)>) {
    samples.push_back((now_s, crate::frame::current()));
    while samples.front().is_some_and(|(t, _)| *t < now_s - s.idle_secs as f64 - 120.0) {
        samples.pop_front();
    }
    // Nothing to make one again from without the blobs on disk.
    let cutoff = super::blobs::dir().and_then(|_| super::chunks::pressure::frame_before(samples, now_s, s.idle_secs as f64));
    let (held, released) = super::make::cache_pass(s.all_kinds, &mut |asked, others| {
        let near = super::chunks::near(&asked.iter().map(|h| h.key).collect::<Vec<_>>());
        let mut entries: Vec<Entry> = asked
            .iter()
            .zip(near)
            .map(|(h, near)| Entry { last_used: h.last_used, bytes: EST_BYTES, in_flight: h.in_flight, pinned: h.kind_kept || near })
            .collect();
        // Held with no ask in this run: counted, never released.
        entries.resize(entries.len() + others, Entry { last_used: u64::MAX, bytes: EST_BYTES, in_flight: false, pinned: true });
        let mut picked = cutoff.map_or_else(Vec::new, |cutoff| plan(&entries, s.budget, cutoff));
        picked.truncate(BATCH);
        picked
    });
    super::chunks::forget_ahead(&released);
    let held = (held - released.len()) as u64;
    COUNTERS.looked(held, held * EST_BYTES, released.len() as u64);
    tracing::info!(
        target: "larp_gpu::memwatch",
        "pipeline cache (LARP_PIPELINE_CACHE): {}; budget {} / {} MB, released now {}, not dropped yet {}",
        COUNTERS.line(),
        s.budget.count,
        s.budget.bytes >> 20,
        released.len(),
        super::make::graved(),
    );
}

/// For the memory watch's summary (`chunks::release_note`): empty with the switch off.
pub(super) fn note() -> String {
    if on() { format!("; pipeline cache (LARP_PIPELINE_CACHE): {}", COUNTERS.line()) } else { String::new() }
}

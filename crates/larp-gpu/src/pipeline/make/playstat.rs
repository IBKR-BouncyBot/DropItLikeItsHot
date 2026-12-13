//! With `LARP_CACHE_LISTS_ON_UPDATE` set (`keep` or `trim`): lines for the
//! timing test of a first start after a larp update (docs/SWITCHES.md, The
//! pipeline lists after an update). Once the world is in
//! (`crate::capture::in_world`), how long after the menu's hold; then at 1, 3,
//! 5 and 10 minutes of play what the pipelines cost since: compiled, loaded
//! from blobs, compiled from scratch, made on the title's threads, its waits,
//! draws skipped while made (pop-in). Five lines a run, on a thread of its own.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// The minutes of play a line is written at.
const AT_MINUTES: [u64; 4] = [1, 3, 5, 10];

/// The counters a line reads.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Counts {
    compiled: u64,
    from_blobs: u64,
    from_scratch_in_play: u64,
    made_on_title_threads: u64,
    title_waited_us: u64,
    title_waits_20ms: u64,
    draws_skipped: u64,
}

impl Counts {
    fn now() -> Counts {
        Counts {
            compiled: super::super::blobs::MADE.load(Relaxed),
            from_blobs: super::super::blobs::LOADED.load(Relaxed),
            from_scratch_in_play: super::SCRATCH[0].load(Relaxed),
            made_on_title_threads: super::MADE_HERE.load(Relaxed),
            title_waited_us: super::WAITED_US.load(Relaxed),
            title_waits_20ms: super::WAITS_LONG.load(Relaxed),
            draws_skipped: super::SKIPPED.load(Relaxed),
        }
    }

    /// What came since `earlier`.
    fn since(self, earlier: Counts) -> Counts {
        Counts {
            compiled: self.compiled.saturating_sub(earlier.compiled),
            from_blobs: self.from_blobs.saturating_sub(earlier.from_blobs),
            from_scratch_in_play: self.from_scratch_in_play.saturating_sub(earlier.from_scratch_in_play),
            made_on_title_threads: self.made_on_title_threads.saturating_sub(earlier.made_on_title_threads),
            title_waited_us: self.title_waited_us.saturating_sub(earlier.title_waited_us),
            title_waits_20ms: self.title_waits_20ms.saturating_sub(earlier.title_waits_20ms),
            draws_skipped: self.draws_skipped.saturating_sub(earlier.draws_skipped),
        }
    }
}

/// Starts the lines' thread, once, at the end of the menu's hold.
pub(super) fn start() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if !super::super::listkey::set() || STARTED.swap(true, Relaxed) {
        return;
    }
    let spawned = std::thread::Builder::new().name("larp-play-pipelines".into()).spawn(|| {
        let held_end = Instant::now();
        while !crate::capture::in_world() {
            if held_end.elapsed() >= Duration::from_secs(1800) {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let entered = Instant::now();
        let at = Counts::now();
        tracing::info!(
            s_after_the_hold = format_args!("{:.1}", held_end.elapsed().as_secs_f64()),
            compiled = at.compiled,
            from_blobs = at.from_blobs,
            still_queued = super::WAITING.load(Relaxed),
            "pipelines in play: the world is in"
        );
        for minutes in AT_MINUTES {
            let due = entered + Duration::from_secs(minutes * 60);
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            let d = Counts::now().since(at);
            tracing::info!(
                minutes,
                compiled = d.compiled,
                from_blobs = d.from_blobs,
                compiled_from_scratch_in_play = d.from_scratch_in_play,
                made_on_title_threads = d.made_on_title_threads,
                title_waited_ms = d.title_waited_us / 1000,
                title_waits_of_20ms_or_more = d.title_waits_20ms,
                draws_skipped_while_made = d.draws_skipped,
                still_queued = super::WAITING.load(Relaxed),
                "pipelines in play: since the world came in"
            );
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "pipelines in play: no thread for the timing lines");
    }
}

#[cfg(test)]
mod tests {
    use super::Counts;

    #[test]
    fn since_counts_what_came_after() {
        let a = Counts { compiled: 10, from_blobs: 5, draws_skipped: 3, ..Counts::default() };
        let b = Counts { compiled: 25, from_blobs: 5, draws_skipped: 2, title_waited_us: 7_000, ..Counts::default() };
        let d = b.since(a);
        assert_eq!(d.compiled, 15);
        assert_eq!(d.from_blobs, 0);
        assert_eq!(d.draws_skipped, 0, "never below zero");
        assert_eq!(d.title_waited_us, 7_000);
    }
}

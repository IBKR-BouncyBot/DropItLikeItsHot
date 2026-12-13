//! Frame generation's waits that timed out, for the crash line of a device removal (issue #351).
//! Streamline's frame generation logs "Wait on gpu fence timed out" and "Pacer flush has timed
//! out" when the card stops finishing its work; seen shortly before a removal, they mark it a hang
//! (the card stopped responding first) rather than a fault, even without DRED's breadcrumbs.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();
/// Milliseconds from [`START`] (plus one) of the last timed-out wait; 0: none yet.
static LAST_MS: AtomicU64 = AtomicU64::new(0);
/// The timed-out waits so far.
static COUNT: AtomicU32 = AtomicU32::new(0);

/// A timed-out wait this long before a removal marks it.
const WITHIN_MS: u64 = 60_000;

fn now_ms() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// Whether Streamline's log line `text` says one of frame generation's waits timed out.
fn timed_out(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    text.contains("timed out") && (text.contains("fence") || text.contains("pacer") || text.contains("flush"))
}

/// A warning or error line of Streamline's (either path's): noted if it is a timed-out wait.
pub(crate) fn note(text: &str) {
    if timed_out(text) {
        LAST_MS.store(now_ms(), Relaxed);
        COUNT.fetch_add(1, Relaxed);
    }
}

/// For a removal's crash line: the mark, if frame generation's waits timed out shortly before.
pub(crate) fn mark() -> Option<String> {
    mark_at(LAST_MS.load(Relaxed), COUNT.load(Relaxed), now_ms())
}

fn mark_at(last: u64, count: u32, now: u64) -> Option<String> {
    let before = now.checked_sub(last).filter(|&b| last != 0 && b <= WITHIN_MS)?;
    Some(format!(
        "the card stopped responding before the removal (frame generation waits timed out first: {count} of them, \
         the last {:.1} s before)",
        before as f64 / 1000.0
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streamlines_timed_out_waits_mark_a_removal_shortly_after() {
        assert!(timed_out("[17:50:25][sl.dlss_g] Wait on gpu fence timed out after 500ms"));
        assert!(timed_out("Pacer flush has timed out"));
        assert!(!timed_out("Wait on gpu fence took 3 ms"));
        assert!(!timed_out("request timed out for the network"));
        assert_eq!(mark_at(0, 0, 5_000), None, "none seen");
        assert_eq!(
            mark_at(1_000, 6, 5_600).as_deref(),
            Some(
                "the card stopped responding before the removal (frame generation waits timed out first: 6 of them, \
                 the last 4.6 s before)"
            )
        );
        assert_eq!(mark_at(1_000, 6, 1_000 + WITHIN_MS + 1), None, "long before");
    }
}

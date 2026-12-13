//! `LARP_COPY_BATCH_BARRIERS=1` (off by default): the wait after a copy of
//! the layer's ([`super::Wait::CopyAfter`], [`super::Wait::BufferCopyAfter`],
//! copy stage to all work) is held in Loom's buffer of the list
//! (`super::loom`) instead of recorded. When the next thing on the list is
//! the wait before another copy of the layer's (all work to the copy stage),
//! the two become one barrier from the copy stage to the copy stage (copy
//! reads and writes on both sides); anything else (a title barrier, work, the
//! list's close) records the held wait first, with Loom's buffer, as it does
//! for the title's. Needs Loom's buffering (on by default with
//! `LARP_SYNC_AFTER_COMPUTE`).
//!
//! The Atlas package's Loom C56 (its upload pool, C54, is 1.4's own
//! `LARP_UPLOAD_POOL`).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::{ACCESS_COPY_DEST, ACCESS_COPY_SOURCE, Global, SYNC_COPY};

/// The barrier the two waits become.
pub(super) const BETWEEN: Global =
    Global { sync: [SYNC_COPY, SYNC_COPY], access: [ACCESS_COPY_SOURCE | ACCESS_COPY_DEST; 2] };

/// Held waits, and those that became one with the next copy's.
static HELD: AtomicU64 = AtomicU64::new(0);
static JOINED: AtomicU64 = AtomicU64::new(0);

/// Whether `LARP_COPY_BATCH_BARRIERS` is on (`1` or `on`); logged once.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_COPY_BATCH_BARRIERS");
        if on {
            tracing::info!(
                "LARP_COPY_BATCH_BARRIERS (off by default): the wait after a copy of ours held, back-to-back copies share one copy-to-copy barrier (Atlas C56)"
            );
        }
        on
    })
}

pub(super) fn held() {
    HELD.fetch_add(1, Relaxed);
}

pub(super) fn joined() {
    JOINED.fetch_add(1, Relaxed);
}

/// The counts per frame over the last 30 s at most (`frames`: since the last call).
pub(crate) fn report(frames: f64) {
    if !on() {
        return;
    }
    static SPAN: std::sync::Mutex<Option<(std::time::Instant, f64)>> = std::sync::Mutex::new(None);
    let mut span = SPAN.lock().unwrap_or_else(|e| e.into_inner());
    let (since, total) = span.get_or_insert_with(|| (std::time::Instant::now(), 0.0));
    *total += frames;
    if since.elapsed().as_secs() < 30 {
        return;
    }
    let f = total.max(1.0);
    let (held, joined) = (HELD.swap(0, Relaxed) as f64 / f, JOINED.swap(0, Relaxed) as f64 / f);
    tracing::info!(
        "LARP_COPY_BATCH_BARRIERS per frame over the last 30 s: waits after copies held {held:.1}, joined with the next copy's {joined:.1}"
    );
    *span = None;
}

#[cfg(test)]
mod tests {
    use super::super::Wait;
    use super::BETWEEN;

    #[test]
    fn the_joined_barrier_is_within_both_waits() {
        // Before: what the wait after a copy waits for; after: what the wait before one makes wait.
        let after = Wait::CopyAfter.global_for(false, false);
        let before = Wait::CopyBefore.global_for(false, false);
        assert_eq!(BETWEEN.sync[0], after.sync[0]);
        assert_eq!(BETWEEN.sync[1], before.sync[1]);
        assert!(BETWEEN.global_takes());
    }
}

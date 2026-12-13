//! `LARP_HOLD_LARGEST_FIRST=1` (off unless set): while the title is held at its
//! menu, the workers take the queued pipelines compute first and of each kind
//! the largest programs first, whatever order they were queued in.
//!
//! The listed pipelines are queued that way already (`listed`, uwutaube's
//! PR #261: in a simulation of 8 workers over 150 compute programs, largest
//! first ended at 20.1 s, the list's order at 22.1 s). The title's own
//! creations are queued as it makes them, and on a start with no list (a
//! fresh install, or lists left behind) that is every one the hold waits for:
//! its 2,682 compute pipelines, in the title's order, so a long compile (up to
//! 34 s) can start last and hold the menu alone at the end. Only the order
//! changes; the same pipelines are made, by the same workers.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};

use super::{Pending, QUEUED};

/// Whether the switch is on (read once; said once when it is).
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_HOLD_LARGEST_FIRST");
        if on {
            tracing::info!(
                "pipelines: at the menu the queued ones are made compute first, the largest first (LARP_HOLD_LARGEST_FIRST)"
            );
        }
        on
    })
}

/// What orders a pipeline: compute before graphics, then the size of its programs.
fn rank(p: &Pending) -> (bool, usize) {
    (p.computes(), p.shaders.iter().map(|s| s.container.len()).sum())
}

/// Takes the first-ranked pipeline still queued from `q` ([`rank`]; the
/// earliest of equals), dropping the entries that are queued no more (asked
/// for, claimed or made since).
pub(super) fn take_largest(q: &mut VecDeque<Arc<Pending>>) -> Option<Arc<Pending>> {
    q.retain(|p| p.queue_state.load(Ordering::Relaxed) == QUEUED);
    let mut best: Option<(usize, (bool, usize))> = None;
    for (i, p) in q.iter().enumerate() {
        let r = rank(p);
        if best.is_none_or(|(_, b)| r > b) {
            best = Some((i, r));
        }
    }
    q.remove(best?.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pending(stage: &'static str, bytes: &[u8]) -> Arc<Pending> {
        let p = Arc::new(Pending::new(vec![crate::pipeline::shader(stage, bytes)], None));
        p.queue_state.store(QUEUED, Ordering::Relaxed);
        p
    }

    #[test]
    fn compute_first_then_the_largest() {
        let small_compute = pending("compute", b"holdorder test: compute, small");
        let large_compute = pending("compute", b"holdorder test: compute, the largest program of them");
        let large_pixel = pending("pixel", b"holdorder test: pixel, larger than any compute program here at all");
        let gone = pending("compute", b"holdorder test: compute, the largest program of them all, made already");
        gone.queue_state.store(super::super::MAKING, Ordering::Relaxed);
        let mut q: VecDeque<_> =
            [&large_pixel, &small_compute, &gone, &large_compute].into_iter().cloned().collect();
        let order: Vec<_> = std::iter::from_fn(|| take_largest(&mut q)).collect();
        assert_eq!(order.len(), 3, "the entry no longer queued is dropped");
        assert!(Arc::ptr_eq(&order[0], &large_compute));
        assert!(Arc::ptr_eq(&order[1], &small_compute));
        assert!(Arc::ptr_eq(&order[2], &large_pixel));
    }
}

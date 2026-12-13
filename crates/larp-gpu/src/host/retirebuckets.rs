//! `LARP_RETIRE_BUCKETS=1` (off by default): the objects let go while a
//! submission may still use them wait in one bucket per submission number
//! instead of one list ([`super::retire`], [`super::retire_release`]). The
//! title's threads read the number before they take the lock, so arrival
//! order is nearly but not quite sorted; the list is taken whole and split
//! on every [`super::bury`] (each submission) with the lock held, while
//! title threads wait to retire. Here a push goes to the newest bucket (or
//! one of its own) and a drain takes only the finished buckets from the
//! front. Entries leave in submission order, ties in arrival order; emptied
//! buckets are kept for reuse (at most [`RetirementQueue::SPARE`]).
//!
//! The Atlas package's C11 (after Darner's retirement buckets, Darner #274).
//! With it on, the objects line says the drains' lock hold and the retiring
//! threads' lock waits.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use super::{ReleaseEntry, Retired};

/// Whether `LARP_RETIRE_BUCKETS` is on (`1` or `on`); logged once.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_RETIRE_BUCKETS");
        if on {
            tracing::info!(
                "LARP_RETIRE_BUCKETS (off by default): retired objects wait in one bucket per submission (Atlas C11)"
            );
        }
        on
    })
}

/// Retired objects by the submission number they wait for.
pub(super) struct RetirementQueue<T> {
    buckets: std::collections::BTreeMap<u64, Vec<T>>,
    spare: Vec<Vec<T>>,
    len: usize,
}

impl<T> RetirementQueue<T> {
    const SPARE: usize = 64;

    const fn new() -> Self {
        Self { buckets: std::collections::BTreeMap::new(), spare: Vec::new(), len: 0 }
    }

    fn push(&mut self, at: u64, object: T) {
        self.len += 1;
        // Most pushes are for the newest number.
        if let Some(mut last) = self.buckets.last_entry()
            && *last.key() == at
        {
            last.get_mut().push(object);
            return;
        }
        let spare = &mut self.spare;
        self.buckets.entry(at).or_insert_with(|| spare.pop().unwrap_or_default()).push(object);
    }

    fn len(&self) -> usize {
        self.len
    }

    /// Moves the entries waiting for submissions up to `finished` to `done`,
    /// in submission order, without dropping them here.
    fn take_ready(&mut self, finished: u64, done: &mut Vec<(u64, T)>) {
        while let Some(first) = self.buckets.first_entry() {
            if *first.key() > finished {
                break;
            }
            let (at, mut bucket) = first.remove_entry();
            self.len -= bucket.len();
            done.extend(bucket.drain(..).map(|object| (at, object)));
            if self.spare.len() < Self::SPARE {
                self.spare.push(bucket);
            }
        }
    }
}

type Release = (usize, Box<dyn std::any::Any + Send>);
static RETIRED: Mutex<RetirementQueue<Retired>> = Mutex::new(RetirementQueue::new());
static RELEASE: Mutex<RetirementQueue<Release>> = Mutex::new(RetirementQueue::new());

/// The drains' lock hold (calls, sum, most, ns) and the retiring threads'
/// lock waits (count, sum, most, ns), since the last objects line.
static BURY: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static WAIT: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn count_time(a: &[AtomicU64; 3], since: std::time::Instant) {
    let ns = u64::try_from(since.elapsed().as_nanos()).unwrap_or(u64::MAX);
    a[0].fetch_add(1, Ordering::Relaxed);
    a[1].fetch_add(ns, Ordering::Relaxed);
    a[2].fetch_max(ns, Ordering::Relaxed);
}

/// [`super::retire`]'s wait, in its bucket.
pub(super) fn retire(at: u64, object: Retired) {
    let asked = std::time::Instant::now();
    let mut q = RETIRED.lock().unwrap_or_else(|e| e.into_inner());
    count_time(&WAIT, asked);
    q.push(at, object);
}

/// [`super::retire_release`]'s wait, in its bucket.
pub(super) fn retire_release(at: u64, bytes: usize, object: Box<dyn std::any::Any + Send>) {
    let asked = std::time::Instant::now();
    let mut q = RELEASE.lock().unwrap_or_else(|e| e.into_inner());
    count_time(&WAIT, asked);
    q.push(at, (bytes, object));
}

/// [`super::bury`]'s drain: the plain objects up to `finished` dropped here
/// (after the locks), the release-only ones given back for the reaper.
pub(super) fn take(finished: u64) -> Vec<ReleaseEntry> {
    let began = std::time::Instant::now();
    let mut done = Vec::new();
    RETIRED.lock().unwrap_or_else(|e| e.into_inner()).take_ready(finished, &mut done);
    let mut release = Vec::new();
    RELEASE.lock().unwrap_or_else(|e| e.into_inner()).take_ready(finished, &mut release);
    // (The locks' hold, not the drops: those are the same either way.)
    count_time(&BURY, began);
    drop(done);
    release.into_iter().map(|(at, (bytes, object))| (at, bytes, object)).collect()
}

/// Objects waiting in the buckets.
pub(super) fn waiting() -> usize {
    RETIRED.lock().unwrap_or_else(|e| e.into_inner()).len() + RELEASE.lock().unwrap_or_else(|e| e.into_inner()).len()
}

/// The objects line's cost part, when on.
pub(super) fn line() {
    if !on() {
        return;
    }
    let [b, w] = [&BURY, &WAIT].map(|a| a.each_ref().map(|x| x.swap(0, Ordering::Relaxed)));
    tracing::info!(
        bury_calls = b[0],
        bury_us_mean = format_args!("{:.1}", b[1] as f64 / 1e3 / b[0].max(1) as f64),
        bury_us_most = format_args!("{:.1}", b[2] as f64 / 1e3),
        retire_lock_waits = w[0],
        retire_wait_ns_mean = format_args!("{:.0}", w[1] as f64 / w[0].max(1) as f64),
        retire_wait_us_most = format_args!("{:.1}", w[2] as f64 / 1e3),
        "host retirement buckets since the last line (LARP_RETIRE_BUCKETS)"
    );
}

#[cfg(test)]
mod tests {
    use super::RetirementQueue;

    #[test]
    fn leaves_in_submission_order_ties_in_arrival_order() {
        let mut q = RetirementQueue::new();
        for (at, v) in [(5, 'a'), (5, 'b'), (3, 'c'), (6, 'd'), (5, 'e'), (4, 'f')] {
            q.push(at, v);
        }
        assert_eq!(q.len(), 6);
        let mut done = Vec::new();
        q.take_ready(5, &mut done);
        assert_eq!(done, vec![(3, 'c'), (4, 'f'), (5, 'a'), (5, 'b'), (5, 'e')]);
        assert_eq!(q.len(), 1);
        done.clear();
        q.take_ready(5, &mut done);
        assert!(done.is_empty());
        q.take_ready(6, &mut done);
        assert_eq!(done, vec![(6, 'd')]);
        assert_eq!(q.len(), 0);
    }

    #[test]
    fn nothing_before_its_submission_finished() {
        let mut q = RetirementQueue::new();
        q.push(10, 1);
        let mut done = Vec::new();
        q.take_ready(9, &mut done);
        assert!(done.is_empty());
        assert_eq!(q.len(), 1);
    }

    #[test]
    fn emptied_buckets_are_reused_up_to_the_cap() {
        let mut q = RetirementQueue::new();
        for at in 0..200 {
            q.push(at, at);
        }
        let mut done = Vec::new();
        q.take_ready(199, &mut done);
        assert_eq!(done.len(), 200);
        assert_eq!(q.spare.len(), RetirementQueue::<u64>::SPARE);
        q.push(500, 1);
        assert_eq!(q.spare.len(), RetirementQueue::<u64>::SPARE - 1);
    }
}

//! `LARP_RT_TLAS_EXACT=1` (off by default; issue #444, the AMD "device removed" in and after
//! the top-level builds on RX 6700 XT / 6900 XT): a top level names a bottom level only where the
//! card has the structure's bytes in place when the top level's build runs, on whichever host
//! queue each was sent. It brings `LARP_RT_BLAS_VALID` ([`super::valid`]) with it and adds:
//!
//! - **The keep rule across queues** ([`verdict`]). An entry of a top level's table is kept if
//!   its bottom level's newest full write (a build, rehydrate or copy) was recorded earlier on
//!   the top level's own host list, or was on a list submitted before it on the same host
//!   queue, or on the other host queue behind a wait the top level's queue honours; else it is
//!   held at its last built place or dropped (address 0), as `LARP_RT_BLAS_VALID` does. A write
//!   submitted on the other queue gets that wait at the top level's submission ([`want`]).
//! - **Queue waits for structure memory** ([`need`]). A host submission whose lists write
//!   structures (builds, updates, rehydrates, copies) goes behind the other host queue's last
//!   submission that read or wrote structures; one that only reads them (a trace, a bind of a
//!   top level) goes behind the other queue's last that wrote them. Without it a bottom level
//!   written by a compute-queue list could be read by a top-level build on the graphics queue
//!   while it is written, or rewritten in place under a trace still running there.
//! - **A global barrier before every top-level build call**: all shader stages, builds and
//!   copies before it, the builds after (`D3D12_RESOURCE_UAV_BARRIER` on no resource, or an
//!   enhanced global barrier), whatever `LARP_RT_PARALLEL_BUILDS`, `LARP_RT_FEWER_BARRIERS` or
//!   `LARP_RT_NARROW_BARRIERS` say: a bottom level written by an earlier call, or by an earlier
//!   list of the same host submission, is complete before a top level reads it. Calls never
//!   overlap the work before them (`LARP_RT_PARALLEL_BUILDS` is not used), and a structure copy
//!   gets a global barrier before it too.
//! - **Refusals end the entry.** A copy or build call that finds no host list to record on ends
//!   the map entries at its destinations, as every other refusal does, so no top level names a
//!   structure whose write never happened.
//! - **Memory kept until the card is done.** A bottom level's record that ends (the title's free,
//!   streamed memory taken back, a refusal) or moves (a rehydrate into a new range) keeps its
//!   buffer, slab range, span and copy of positions for `valid::HOLD_FRAMES` frames and then
//!   behind every submission in flight, so a top level recorded before and run after still finds
//!   it backed.
//!
//! A line once a minute counts what it did ([`log`]), a warning when it held, dropped, waited
//! or ended something.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use super::valid::{ListKey, Mark};

/// `LARP_RT_TLAS_EXACT` (off by default). Read once, said once when on.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = dilih_core::switch::on("LARP_RT_TLAS_EXACT");
        if on {
            tracing::info!(
                "host ray tracing: LARP_RT_TLAS_EXACT=1: top levels name only bottom levels written earlier on their list \
                 or on one submitted before on a queue they wait for (LARP_RT_BLAS_VALID with it), structure work on one \
                 host queue goes behind the other's, a global barrier before every top-level build, refusals end their \
                 entries, ended structures' memory kept until the card is done; a line once a minute"
            );
        }
        on
    })
}

/// Where a structure write's list was sent: the host queue, and the fence value signalled behind
/// its submission (0 while that submission is being prepared).
#[derive(Debug)]
pub(crate) struct Sent {
    queue: usize,
    fence: Arc<AtomicU64>,
}

impl Sent {
    pub(crate) fn at(&self) -> (usize, u64) {
        (self.queue, self.fence.load(Ordering::Acquire))
    }
}

/// The submission being prepared on this thread (`crate::host`'s, under its lock): its queue,
/// the fence value it will have, and the furthest of the other queue's fence values the top
/// levels' checks asked for.
struct Now {
    queue: usize,
    fence: Arc<AtomicU64>,
    want: u64,
}

thread_local! {
    static NOW: RefCell<Option<Now>> = const { RefCell::new(None) };
}

/// A host submission to `queue` begins its lists' steps.
pub(crate) fn begin(queue: usize) {
    NOW.with(|n| *n.borrow_mut() = Some(Now { queue, fence: Arc::new(AtomicU64::new(0)), want: 0 }));
}

/// Where a mark set now is sent ([`Mark::submit`]); `None` with the switch off or outside a
/// submission.
pub(crate) fn current() -> Option<Sent> {
    if !on() {
        return None;
    }
    NOW.with(|n| n.borrow().as_ref().map(|n| Sent { queue: n.queue, fence: n.fence.clone() }))
}

/// The host queue of the submission being prepared on this thread.
fn this_queue() -> Option<usize> {
    NOW.with(|n| n.borrow().as_ref().map(|n| n.queue))
}

/// A top level's check asks the submission being prepared to go behind the other queue's fence
/// value `fence`.
fn want(fence: u64) {
    NOW.with(|n| {
        if let Some(n) = n.borrow_mut().as_mut() {
            n.want = n.want.max(fence);
        }
    });
}

/// [`LAST`]'s places: the last submission that wrote structures, and the last that read or
/// wrote them.
const W: usize = 0;
const R: usize = 1;
/// By host queue, the fence values behind the last submissions that wrote ([`W`]) and touched
/// ([`R`]) structure memory.
static LAST: [[AtomicU64; 2]; 2] = [const { [const { AtomicU64::new(0) }; 2] }; 2];

/// The other queue's fence value a submission goes behind: one that writes structures behind the
/// other's last that touched them (`other[R]`, which counts its writes too), one that only reads
/// them behind its last that wrote them (`other[W]`); 0 for none.
pub(crate) fn need(writes: bool, reads: bool, other: [u64; 2]) -> u64 {
    if writes {
        other[W].max(other[R])
    } else if reads {
        other[W]
    } else {
        0
    }
}

/// The other queue's fence value the submission being prepared on `queue` goes behind
/// ([`need`], and what its top levels' checks asked for).
pub(crate) fn wanted(queue: usize, writes: bool, reads: bool) -> u64 {
    let o = crate::queues::other(queue);
    let other = [LAST[o][W].load(Ordering::Acquire), LAST[o][R].load(Ordering::Acquire)];
    let checks = NOW.with(|n| n.borrow().as_ref().map_or(0, |n| n.want));
    if checks > 0 {
        E[E_ENTRY_WAITS_ASKED].fetch_add(1, Ordering::Relaxed);
    }
    need(writes, reads, other).max(checks)
}

/// Whether the wait [`wanted`] asked for was put on the queue (it was not when the queue waited
/// that far already, or the other queue's fence had reached it), for a submission that writes.
pub(crate) fn waited(added: bool, writes: bool) {
    if added {
        E[if writes { E_WAITS_WRITE } else { E_WAITS_READ }].fetch_add(1, Ordering::Relaxed);
    }
}

/// The submission on `queue` was sent, its fence signalled with `fence` behind it: its marks
/// learn the value, and it is the queue's last that wrote or touched structures.
pub(crate) fn sent(queue: usize, fence: u64, writes: bool, reads: bool) {
    NOW.with(|n| {
        if let Some(n) = n.borrow_mut().take() {
            n.fence.store(fence, Ordering::Release);
        }
    });
    if writes {
        LAST[queue][W].fetch_max(fence, Ordering::AcqRel);
    }
    if writes || reads {
        LAST[queue][R].fetch_max(fence, Ordering::AcqRel);
    }
}

/// What a top level does with an entry at its submission ([`verdict`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// The bottom level is built when the top level runs.
    Keep,
    /// Built once the top level's queue waits for the other queue's fence value: kept, with the
    /// wait.
    Wait(u64),
    /// Not built by then: held at the last built place, or dropped.
    Unbuilt,
}

/// A bottom level's newest full write, as [`verdict`] reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Written {
    /// Its list's steps have run (its list submitted, or being submitted).
    pub(crate) submitted: bool,
    /// The list it was recorded on.
    pub(crate) on: ListKey,
    /// Where its list was sent (queue, fence value; 0 while the submission is prepared).
    pub(crate) sent: Option<(usize, u64)>,
}

impl Written {
    pub(crate) fn of(m: &Mark) -> Written {
        Written { submitted: m.submitted(), on: m.on(), sent: m.sent() }
    }
}

/// The keep rule: an entry whose bottom level's newest full write is `w` (`None`: known built)
/// for a top level recorded on the list `top`, submitted on host queue `queue`, whose queue
/// honours the other queue's fence up to `honoured` (waited for, or reached) already.
///
/// - earlier on the same list: kept;
/// - not submitted (a list submitted after the top level's, or never): unbuilt;
/// - submitted on the same queue (an earlier submission, or this one: its lists run in order),
///   or with no queue known (submitted before the tracking): kept;
/// - submitted on the other queue: kept if the top level's queue already honours its fence
///   value, else kept behind a wait for it.
pub(crate) fn verdict(w: Option<Written>, top: ListKey, queue: usize, honoured: u64) -> Verdict {
    let Some(w) = w else { return Verdict::Keep };
    if top != (0, 0) && w.on == top {
        return Verdict::Keep;
    }
    if !w.submitted {
        return Verdict::Unbuilt;
    }
    match w.sent {
        None => Verdict::Keep,
        Some((q, _)) if q == queue => Verdict::Keep,
        // (the same submission: one queue)
        Some((_, 0)) => Verdict::Keep,
        Some((_, fence)) if fence <= honoured => Verdict::Keep,
        Some((_, fence)) => Verdict::Wait(fence),
    }
}

/// At a top level's submission (on the list `top`), the entries `LARP_RT_BLAS_VALID` checked
/// there whose place was built by then, by their newest full write `marks`: those written on the
/// other queue make the submission wait for it ([`want`]), counted.
pub(crate) fn checked(marks: impl Iterator<Item = Arc<Mark>>, top: ListKey) {
    let Some(queue) = this_queue() else { return };
    for m in marks {
        if let Verdict::Wait(fence) = verdict(Some(Written::of(&m)), top, queue, 0) {
            want(fence);
            E[E_ENTRY_WAITS].fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// A submission's checked entries: built by then, held at the last built place, dropped.
pub(crate) fn decided(built: u64, held: u64, dropped: u64) {
    E[E_CHECKED].fetch_add(built + held + dropped, Ordering::Relaxed);
    E[E_HELD].fetch_add(held, Ordering::Relaxed);
    E[E_DROPPED].fetch_add(dropped, Ordering::Relaxed);
}

/// A call with top levels got the global barrier before its builds.
pub(crate) fn top_barrier() {
    E[E_TOP_BARRIERS].fetch_add(1, Ordering::Relaxed);
}

/// A structure copy got a global barrier before it.
pub(crate) fn copy_barrier() {
    E[E_COPY_BARRIERS].fetch_add(1, Ordering::Relaxed);
}

/// `n` map entries ended because their write found no host list to be recorded on.
pub(crate) fn ended_unrecorded(n: u64) {
    E[E_ENDED].fetch_add(n, Ordering::Relaxed);
}

/// The memory of a bottom level's record that ended or moved is kept past it: `thing`, kept
/// `valid::HOLD_FRAMES` frames and then behind the submissions in flight. Takes no other lock:
/// called under the map's.
pub(crate) fn keep(thing: Box<dyn std::any::Any + Send>) {
    super::valid::bury_quiet(thing);
    E[E_KEPT].fetch_add(1, Ordering::Relaxed);
}

const E_CHECKED: usize = 0;
const E_HELD: usize = 1;
const E_DROPPED: usize = 2;
const E_ENTRY_WAITS: usize = 3;
const E_ENTRY_WAITS_ASKED: usize = 4;
const E_WAITS_READ: usize = 5;
const E_WAITS_WRITE: usize = 6;
const E_TOP_BARRIERS: usize = 7;
const E_COPY_BARRIERS: usize = 8;
const E_ENDED: usize = 9;
const E_KEPT: usize = 10;
const COUNTS: usize = 11;
static E: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

/// Whether a minute's counts `e` show it acted on something: an entry held or dropped, a queue
/// wait put in, an entry ended for a write never recorded. (The barriers are there every call.)
fn fired(e: &[u64]) -> bool {
    [E_HELD, E_DROPPED, E_ENTRY_WAITS, E_WAITS_READ, E_WAITS_WRITE, E_ENDED].iter().any(|&i| e[i] != 0)
}

/// Once a minute while on: the counts since the last line.
pub(crate) fn log() {
    if !on() {
        return;
    }
    static LAST_LINE: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    {
        let mut last = LAST_LINE.lock().unwrap_or_else(|e| e.into_inner());
        let now = std::time::Instant::now();
        match *last {
            None => {
                *last = Some(now);
                return;
            }
            Some(at) if now.duration_since(at).as_secs() < 60 => return,
            Some(_) => *last = Some(now),
        }
    }
    let e: Vec<u64> = E.iter().map(|c| c.swap(0, Ordering::Relaxed)).collect();
    let line = format!(
        "LARP_RT_TLAS_EXACT in the last minute: top-level entries checked at their submission {}, of them held at the \
         last built place (newest full write on a list not submitted by then) {}, dropped (nothing built) {}; entries \
         whose newest write was sent on the other host queue {} (submissions asking a wait for them {}); host queue \
         waits put in: for a submission reading structures behind the other queue's writes {}, for one writing \
         structures behind the other queue's reads and writes {}; global barriers before top-level build calls {}, \
         before structure copies {}; map entries ended for a write with no host list {}; ended or moved bottom levels' \
         memory kept until the card is done {}",
        e[E_CHECKED],
        e[E_HELD],
        e[E_DROPPED],
        e[E_ENTRY_WAITS],
        e[E_ENTRY_WAITS_ASKED],
        e[E_WAITS_READ],
        e[E_WAITS_WRITE],
        e[E_TOP_BARRIERS],
        e[E_COPY_BARRIERS],
        e[E_ENDED],
        e[E_KEPT],
    );
    if fired(&e) {
        tracing::warn!("{line}");
    } else {
        tracing::info!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRAPHICS: usize = 0;
    const COMPUTE: usize = 1;
    const TOP: ListKey = (0x1000, 7);
    const OTHER: ListKey = (0x2000, 3);

    fn w(submitted: bool, on: ListKey, sent: Option<(usize, u64)>) -> Option<Written> {
        Some(Written { submitted, on, sent })
    }

    #[test]
    fn a_write_earlier_on_the_same_list_is_kept() {
        // (before its submission, at the recording: the list runs the write first)
        assert_eq!(verdict(w(false, TOP, None), TOP, GRAPHICS, 0), Verdict::Keep);
        // (at the submission, the same submission)
        assert_eq!(verdict(w(true, TOP, Some((GRAPHICS, 0))), TOP, GRAPHICS, 0), Verdict::Keep);
        // (a list with no key finds nothing of its own)
        assert_eq!(verdict(w(false, (0, 0), None), (0, 0), GRAPHICS, 0), Verdict::Unbuilt);
    }

    #[test]
    fn a_write_on_a_list_not_submitted_is_unbuilt() {
        assert_eq!(verdict(w(false, OTHER, None), TOP, GRAPHICS, 0), Verdict::Unbuilt);
        // (the same host list after a reset is another recording)
        assert_eq!(verdict(w(false, (0x1000, 8), None), TOP, GRAPHICS, 0), Verdict::Unbuilt);
    }

    #[test]
    fn a_write_submitted_before_on_the_same_queue_is_kept() {
        assert_eq!(verdict(w(true, OTHER, Some((GRAPHICS, 41))), TOP, GRAPHICS, 0), Verdict::Keep);
        assert_eq!(verdict(w(true, OTHER, Some((COMPUTE, 9))), TOP, COMPUTE, 0), Verdict::Keep);
        // (earlier in the same submission: its lists run in order)
        assert_eq!(verdict(w(true, OTHER, Some((GRAPHICS, 0))), TOP, GRAPHICS, 0), Verdict::Keep);
    }

    #[test]
    fn a_write_on_the_other_queue_is_kept_behind_a_wait() {
        assert_eq!(verdict(w(true, OTHER, Some((COMPUTE, 12))), TOP, GRAPHICS, 0), Verdict::Wait(12));
        assert_eq!(verdict(w(true, OTHER, Some((GRAPHICS, 30))), TOP, COMPUTE, 29), Verdict::Wait(30));
        // (the top level's queue waits that far already, or the other queue's fence reached it)
        assert_eq!(verdict(w(true, OTHER, Some((COMPUTE, 12))), TOP, GRAPHICS, 12), Verdict::Keep);
        assert_eq!(verdict(w(true, OTHER, Some((COMPUTE, 12))), TOP, GRAPHICS, 40), Verdict::Keep);
    }

    #[test]
    fn a_write_known_built_or_sent_untracked_is_kept() {
        assert_eq!(verdict(None, TOP, GRAPHICS, 0), Verdict::Keep);
        assert_eq!(verdict(w(true, (0, 0), None), TOP, GRAPHICS, 0), Verdict::Keep);
        assert_eq!(verdict(Some(Written::of(&Mark::done())), TOP, COMPUTE, 0), Verdict::Keep);
    }

    #[test]
    fn structure_work_goes_behind_the_other_queues_conflicting_work() {
        // [the other queue's last write, its last read or write]
        let other = [10, 25];
        assert_eq!(need(true, true, other), 25, "a writer behind the other's reads and writes");
        assert_eq!(need(true, false, other), 25);
        assert_eq!(need(false, true, other), 10, "a reader behind the other's writes only");
        assert_eq!(need(false, false, other), 0, "no structure work: no wait");
        assert_eq!(need(false, true, [0, 25]), 0, "reads after reads need nothing");
    }

    #[test]
    fn a_submission_learns_its_fence_and_the_queue_remembers_it() {
        // (one thread: the submission's own state; `LAST` is process-wide, so only raised here)
        begin(GRAPHICS);
        let Some(_) = NOW.with(|n| n.borrow().as_ref().map(|n| n.queue)) else { panic!("begun") };
        want(5);
        want(3);
        assert_eq!(NOW.with(|n| n.borrow().as_ref().map(|n| n.want)), Some(5));
        let fence = NOW.with(|n| n.borrow().as_ref().map(|n| n.fence.clone())).expect("begun");
        sent(GRAPHICS, 1_000_000, true, true);
        assert_eq!(fence.load(Ordering::Acquire), 1_000_000);
        assert!(NOW.with(|n| n.borrow().is_none()));
        assert!(LAST[GRAPHICS][W].load(Ordering::Acquire) >= 1_000_000);
        assert!(LAST[GRAPHICS][R].load(Ordering::Acquire) >= 1_000_000);
        // A reader on the compute queue now goes behind that write.
        assert!(wanted(COMPUTE, false, true) >= 1_000_000);
    }

    #[test]
    fn the_line_warns_only_when_it_acted() {
        let mut e = vec![0u64; COUNTS];
        e[E_CHECKED] = 40;
        e[E_TOP_BARRIERS] = 300;
        e[E_KEPT] = 12;
        assert!(!fired(&e));
        e[E_WAITS_READ] = 1;
        assert!(fired(&e));
    }
}

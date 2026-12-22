//! `LARP_RT_BLAS_VALID=1` (off by default; issue #444, the AMD "device removed" in the top-level
//! builds and the traces after them): a top level's instances name only bottom levels whose
//! bytes are a built structure when the card runs the top level's build, and the memory they
//! lie in stays theirs while any work that may still trace them can run.
//!
//! The layer's record of a structure ([`super::Structure`]) is made when its build is
//! *recorded*; the card runs it when its list is *submitted*, and the title records its lists
//! on several threads (and the layer translates deferred lists on its own). A top level's
//! instance pass reads the bottom levels' table as the records stood at its recording
//! ([`super::live`]), so it could name a bottom level whose only build is on a list submitted
//! after the top level's, or never submitted: the top level then reads memory that holds no
//! structure (a fresh range, a chunk of a reserved block mapped anew, a slab range another
//! structure had). NVIDIA's cards pass over that; AMD's follow the addresses and fault or hang.
//! With the switch:
//!
//! - **Marks.** Every write of a bottom level the layer records (a build, an update, a
//!   rehydrate, a copy) has a [`Mark`], set when the list it is on is submitted (a step of that
//!   list, in order with the others: a list submitted earlier on the queue runs earlier). A
//!   record's [`Track`] says which marks make its place a built structure: a full write at the
//!   place, or any earlier one there (the old bytes stand until the new write runs); an update
//!   alone does not (it updates what is there). A write at another place (a rehydrate into a
//!   new slab range) keeps the last place that was built, and what holds its memory, as the
//!   record's prior [`Version`].
//! - **The table at the submission.** The top level's table is patched in its upload memory
//!   when its list is submitted ([`decide`]): an entry whose place is not built by then names
//!   the prior version where there is one (held: the top level reads the structure it read
//!   before), else no structure (dropped: address 0, an inactive instance, as for a bottom
//!   level with no host structure). The instance pass also makes an instance with mask 0, or a
//!   transform that is not finite, inactive.
//! - **Traces.** A top level's writes are marked too: a program bound to a top level whose place
//!   no write submitted, or recorded on its own list, has built yet (its first build on a list
//!   not submitted before it) is bound the empty top level instead (`super::structure`), as the
//!   heap slots already wait for a top level's first build.
//! - **Lifetime.** A top level's record holds what its bottom levels lie in ([`super::Holds`]);
//!   a list recorded before the top level's build and run after it traces that build's
//!   instances while holding only an older record's. So a top level's holds go
//!   [`HOLD_FRAMES`] frames after its record is replaced or ends, and then behind every
//!   submission in flight ([`bury`], [`exhume`]).
//! - **Order.** Builds of bottom levels never overlap earlier work on their list
//!   (`LARP_RT_PARALLEL_BUILDS` is not used for them), the barrier before them waits for every
//!   shader stage (a pixel shader's ray query reads the structure an update writes), the bottom
//!   levels of a call go before its top levels with a barrier between (as `LARP_RT_TLAS_GUARD`),
//!   and a top-level update is a full build (an update may not change which instances are
//!   inactive, and the table can).
//!
//! A line once a minute counts what it did ([`log`]).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// `LARP_RT_BLAS_VALID` (off by default), or `LARP_RT_TLAS_EXACT` ([`super::exact`], which
/// builds on it). Read once, said once when on.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = dilih_core::switch::on("LARP_RT_BLAS_VALID") || super::exact::on();
        if on {
            tracing::info!(
                "host ray tracing: LARP_RT_BLAS_VALID=1: top levels name only bottom levels built when they run (else the last \
                 built place, else none), their memory is held {HOLD_FRAMES} frames past the top level's record, bottom-level \
                 builds wait for every shader stage, top-level updates are full builds; a line once a minute"
            );
        }
        on
    })
}

/// The list a write was recorded on: the host list's address and its number since its reset
/// (`HostList::id`).
pub(crate) type ListKey = (usize, u64);

/// A write of a structure recorded on a list: set when that list is submitted. With
/// `LARP_RT_TLAS_EXACT` it also says where it was sent ([`super::exact::Sent`]).
#[derive(Debug, Default)]
pub(crate) struct Mark(AtomicBool, ListKey, OnceLock<super::exact::Sent>);

impl Mark {
    /// One recorded on the list `on`, not submitted yet.
    pub(crate) fn new(on: ListKey) -> Arc<Mark> {
        Arc::new(Mark(AtomicBool::new(false), on, OnceLock::new()))
    }

    /// One that has run (or stands for a structure known built).
    pub(crate) fn done() -> Arc<Mark> {
        Arc::new(Mark(AtomicBool::new(true), (0, 0), OnceLock::new()))
    }

    pub(crate) fn submitted(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    /// Its list is being submitted (a step of the list): with `LARP_RT_TLAS_EXACT`, the
    /// submission's host queue and fence are noted first.
    pub(crate) fn submit(&self) {
        if let Some(sent) = super::exact::current() {
            let _ = self.2.set(sent);
        }
        self.0.store(true, Ordering::Release);
    }

    /// The list it was recorded on.
    pub(crate) fn on(&self) -> ListKey {
        self.1
    }

    /// Where it was sent (`LARP_RT_TLAS_EXACT`): the host queue and the fence value behind its
    /// submission (0 while that submission is being prepared); `None` before its submission or
    /// with the switch off.
    pub(crate) fn sent(&self) -> Option<(usize, u64)> {
        self.2.get().map(super::exact::Sent::at)
    }
}

/// A place of a bottom level that was built: its card address and what keeps its memory.
pub(crate) struct Version<K> {
    pub(crate) gpu: u64,
    pub(crate) keep: K,
}

/// What a write at a bottom level's place is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Write {
    /// A full build, rehydrate or copy: the place holds a built structure once it has run.
    Full,
    /// An update in place: it needs the structure there.
    Update,
}

/// The most marks a place keeps while none is submitted (the newest kept).
const MOST_MARKS: usize = 8;

/// A bottom level record's marks ([`Write`], [`Mark`]).
pub(crate) struct Track<K> {
    /// The full writes at the record's place since it became its place, oldest first: the
    /// place holds a built structure once any of them is submitted. One mark once one is.
    here: Vec<Arc<Mark>>,
    /// The last other place that was built, while this one is not (let go once it is).
    prior: Mutex<Option<Arc<Version<K>>>>,
}

/// Which address a top level's entry for a bottom level names when the top level runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    /// The record's place: built.
    Here,
    /// The prior place (`Version::gpu`): the newest place not built yet.
    Held(u64),
    /// None: nothing built at either.
    Unbuilt,
}

impl<K> Track<K> {
    /// A record whose place is known built (a structure moved there after its copy ran, or one
    /// recorded before the switch's tracking).
    pub(crate) fn built() -> Track<K> {
        Track { here: vec![Mark::done()], prior: Mutex::new(None) }
    }

    fn prior_now(&self) -> Option<Arc<Version<K>>> {
        self.prior.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The first submitted mark of the place, if any.
    fn submitted_here(&self) -> Option<&Arc<Mark>> {
        self.here.iter().find(|m| m.submitted())
    }

    /// Whether the place holds a built structure now (a submitted write there).
    pub(crate) fn built_here(&self) -> bool {
        self.submitted_here().is_some()
    }

    /// The newest submitted full write at the place, if any: the one a reader on another queue
    /// goes behind (an older one may be overwritten by it while the reader runs).
    pub(crate) fn built_by(&self) -> Option<Arc<Mark>> {
        self.here.iter().rev().find(|m| m.submitted()).cloned()
    }

    /// Whether work recorded on the list `on` from now finds the place built: a write there
    /// submitted, or one recorded on that list before (it runs first, behind its barrier).
    pub(crate) fn usable_on(&self, on: ListKey) -> bool {
        self.built_here() || (on != (0, 0) && self.here.iter().any(|m| m.1 == on))
    }

    /// What a top level running after the writes submitted so far names; a prior version no
    /// longer needed is let go.
    pub(crate) fn pick(&self) -> Pick {
        if self.built_here() {
            self.prior.lock().unwrap_or_else(|e| e.into_inner()).take();
            return Pick::Here;
        }
        match self.prior_now() {
            Some(p) => Pick::Held(p.gpu),
            None => Pick::Unbuilt,
        }
    }

    /// The prior version, while the place is not built.
    pub(crate) fn prior(&self) -> Option<Arc<Version<K>>> {
        if self.built_here() { None } else { self.prior_now() }
    }

    /// The record after `write`, marked `mark`, is recorded at card address `gpu` over the
    /// record `old` (its track, its card address, what keeps its memory); `old` `None`: a place
    /// with no bottom level record (new, or given back since).
    pub(crate) fn next(old: Option<(&Track<K>, u64, K)>, gpu: u64, write: Write, mark: Arc<Mark>) -> Track<K> {
        let Some((t, old_gpu, keep)) = old else {
            // (an update with no structure is made a full build before it is recorded)
            return Track { here: vec![mark], prior: Mutex::new(None) };
        };
        if old_gpu == gpu {
            // In place: the old bytes stand until this write runs.
            if let Some(m) = t.submitted_here() {
                return Track { here: vec![m.clone()], prior: Mutex::new(None) };
            }
            let mut here = t.here.clone();
            if write == Write::Full {
                here.push(mark);
            }
            if here.len() > MOST_MARKS {
                here.drain(..here.len() - MOST_MARKS);
            }
            return Track { here, prior: Mutex::new(t.prior_now()) };
        }
        // Moved: the old place, if built, is the one to name until the new one is.
        let prior = if t.built_here() { Some(Arc::new(Version { gpu: old_gpu, keep })) } else { t.prior_now() };
        Track { here: vec![mark], prior: Mutex::new(prior) }
    }
}

/// An entry of a top level's table whose bottom level was not built when the top level was
/// recorded: checked again at its list's submission ([`decide`]).
pub(crate) struct Check<K> {
    /// The entry's index in the table.
    pub(crate) index: u32,
    /// The bottom level's name (the address instances give).
    pub(crate) name: u64,
    pub(crate) track: Arc<Track<K>>,
}

/// What the submission writes for an entry: its card address and its copy's offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Patch {
    pub(crate) index: u32,
    pub(crate) gpu: u64,
    pub(crate) offset: u32,
}

/// The entries of one table checked at a submission, by what they name then.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Decided {
    pub(crate) patches: Vec<Patch>,
    /// Built by the submission (left as recorded).
    pub(crate) built: u64,
    /// The names of the bottom levels held at their prior place, and of those dropped.
    pub(crate) held: Vec<u64>,
    pub(crate) dropped: Vec<u64>,
}

/// The patches of `checks` at their list's submission: nothing for a place built by then, the
/// prior place's address and copy offset (`offset_of`) for one held, address 0 and `none` for
/// one dropped.
pub(crate) fn decide<K>(checks: &[Check<K>], none: u32, offset_of: impl Fn(&Version<K>) -> u32) -> Decided {
    let mut d = Decided::default();
    for c in checks {
        match c.track.pick() {
            Pick::Here => d.built += 1,
            Pick::Held(gpu) => {
                let offset = c.track.prior().map_or(none, |p| offset_of(&p));
                d.patches.push(Patch { index: c.index, gpu, offset });
                d.held.push(c.name);
            }
            Pick::Unbuilt => {
                d.patches.push(Patch { index: c.index, gpu: 0, offset: none });
                d.dropped.push(c.name);
            }
        }
    }
    d.held.sort_unstable();
    d.dropped.sort_unstable();
    d
}

/// Frames a top level's holds stay after its record is replaced or ends, before they go
/// behind the submissions then in flight.
pub(crate) const HOLD_FRAMES: u64 = 4;

/// What [`bury`] keeps: by the frame it was buried at.
type Buried = (u64, Box<dyn std::any::Any + Send>);
static BURIED: Mutex<VecDeque<Buried>> = Mutex::new(VecDeque::new());

/// Whether a thing buried at frame `at` may go at frame `now`.
fn due(at: u64, now: u64) -> bool {
    now >= at.saturating_add(HOLD_FRAMES)
}

/// Keeps `thing` (a replaced or ended top level's holds) [`HOLD_FRAMES`] frames. Takes no other
/// lock: called under the map's.
pub(crate) fn bury(thing: Box<dyn std::any::Any + Send>) {
    bury_quiet(thing);
    V[V_BURIED].fetch_add(1, Ordering::Relaxed);
}

/// [`bury`], not counted in this switch's line (`LARP_RT_TLAS_EXACT`'s kept memory).
pub(crate) fn bury_quiet(thing: Box<dyn std::any::Any + Send>) {
    let now = crate::frame::current();
    BURIED.lock().unwrap_or_else(|e| e.into_inner()).push_back((now, thing));
}

/// The things buried long enough go behind the submissions in flight (`crate::host::retire`).
/// Called with no lock of `crate::rt` held.
pub(crate) fn exhume() {
    let now = crate::frame::current();
    let gone: Vec<Box<dyn std::any::Any + Send>> = {
        let mut b = BURIED.lock().unwrap_or_else(|e| e.into_inner());
        let n = b.iter().take_while(|(at, _)| due(*at, now)).count();
        b.drain(..n).map(|(_, t)| t).collect()
    };
    if !gone.is_empty() {
        crate::host::retire(gone);
    }
}

const V_TOPS: usize = 0;
const V_TOPS_CHECKED: usize = 1;
const V_BUILT: usize = 2;
const V_HELD: usize = 3;
const V_DROPPED: usize = 4;
const V_HELD_INSTANCES: usize = 5;
const V_DROPPED_INSTANCES: usize = 6;
const V_TOP_UPDATES: usize = 7;
const V_SAMPLED: usize = 8;
const V_MASK0: usize = 9;
const V_NONFINITE: usize = 10;
const V_BURIED: usize = 11;
const V_UNREAD: usize = 12;
const V_TOP_EMPTY: usize = 13;
static V: [AtomicU64; 14] = [const { AtomicU64::new(0) }; 14];

/// A top level's instance pass was recorded; `checked`: with entries to check at its submission.
pub(crate) fn top_recorded(checked: bool) {
    V[V_TOPS].fetch_add(1, Ordering::Relaxed);
    if checked {
        V[V_TOPS_CHECKED].fetch_add(1, Ordering::Relaxed);
    }
}

/// A trace was bound the empty top level in place of one whose first build is not submitted.
pub(crate) fn top_unbuilt_bound() {
    V[V_TOP_EMPTY].fetch_add(1, Ordering::Relaxed);
}

/// A title top-level update was made a full build.
pub(crate) fn top_update_rebuilt() {
    V[V_TOP_UPDATES].fetch_add(1, Ordering::Relaxed);
}

/// A submission's [`Decided`] counted, with the instances (the title's 64-byte descriptions at
/// `instances`, `count` of them) that name a bottom level held or dropped.
pub(crate) fn decided(d: &Decided, instances: Option<(u64, u32)>) {
    V[V_BUILT].fetch_add(d.built, Ordering::Relaxed);
    V[V_HELD].fetch_add(d.held.len() as u64, Ordering::Relaxed);
    V[V_DROPPED].fetch_add(d.dropped.len() as u64, Ordering::Relaxed);
    if d.held.is_empty() && d.dropped.is_empty() {
        return;
    }
    let Some(descs) = instances.and_then(|(at, count)| read_instances(at, count)) else {
        V[V_UNREAD].fetch_add(1, Ordering::Relaxed);
        return;
    };
    let (held, dropped) = named(&descs, &d.held, &d.dropped);
    V[V_HELD_INSTANCES].fetch_add(held, Ordering::Relaxed);
    V[V_DROPPED_INSTANCES].fetch_add(dropped, Ordering::Relaxed);
}

/// The instances of `descs` naming a bottom level in `held`, and in `dropped` (both sorted).
fn named(descs: &[[u32; 16]], held: &[u64], dropped: &[u64]) -> (u64, u64) {
    let (mut h, mut d) = (0, 0);
    for x in descs {
        let name = u64::from(x[14]) | u64::from(x[15]) << 32;
        if name == 0 {
            continue;
        }
        if held.binary_search(&name).is_ok() {
            h += 1;
        } else if dropped.binary_search(&name).is_ok() {
            d += 1;
        }
    }
    (h, d)
}

/// The title's instance descriptions at `at`, `count` of them (at most 65536), as title memory
/// holds them now; `None` where not readable.
fn read_instances(at: u64, count: u32) -> Option<Vec<[u32; 16]>> {
    if at == 0 || count == 0 {
        return None;
    }
    let mut d = vec![[0u32; 16]; count.min(1 << 16) as usize];
    // SAFETY: plain data of that many bytes.
    let bytes = unsafe { std::slice::from_raw_parts_mut(d.as_mut_ptr().cast::<u8>(), d.len() * 64) };
    crate::host::read_title(at as *const u8, bytes).then_some(d)
}

/// The next time (µs, `crate::host::now_us`) a top level's instances are sampled.
static NEXT_SAMPLE: AtomicU64 = AtomicU64::new(0);
/// Instances sampled every this many µs: one top level's.
const SAMPLE_US: u64 = 5_000_000;

/// Once every [`SAMPLE_US`], the instances of a top level being recorded (`instances`, as for
/// [`decided`]) counted: those with mask 0 and those with a transform that is not finite (the
/// instance pass makes both inactive).
pub(crate) fn sample(instances: Option<(u64, u32)>) {
    let now = crate::host::now_us();
    let next = NEXT_SAMPLE.load(Ordering::Relaxed);
    if now < next || NEXT_SAMPLE.compare_exchange(next, now + SAMPLE_US, Ordering::Relaxed, Ordering::Relaxed).is_err() {
        return;
    }
    let Some(descs) = instances.and_then(|(at, count)| read_instances(at, count)) else { return };
    let (mask0, nonfinite) = inactive(&descs);
    V[V_SAMPLED].fetch_add(descs.len() as u64, Ordering::Relaxed);
    V[V_MASK0].fetch_add(mask0, Ordering::Relaxed);
    V[V_NONFINITE].fetch_add(nonfinite, Ordering::Relaxed);
}

/// The instances of `descs` naming a bottom level with mask 0, and with a transform not finite.
fn inactive(descs: &[[u32; 16]]) -> (u64, u64) {
    let (mut mask0, mut nonfinite) = (0, 0);
    for x in descs.iter().filter(|x| x[14] != 0 || x[15] != 0) {
        if x[12] >> 24 == 0 {
            mask0 += 1;
        } else if x[..12].iter().any(|&w| !f32::from_bits(w).is_finite()) {
            nonfinite += 1;
        }
    }
    (mask0, nonfinite)
}

/// The instance pass's flag for [`on`]: instances with mask 0 or a transform not finite made
/// inactive.
pub(crate) const PASS_INACTIVE: u32 = 1;

/// Called every report (5 s): buried things that are due go, and once a minute (with the switch
/// on) the line.
pub(crate) fn log() {
    if !on() {
        return;
    }
    exhume();
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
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
    let v: Vec<u64> = V.iter().map(|c| c.swap(0, Ordering::Relaxed)).collect();
    let buried_now = BURIED.lock().unwrap_or_else(|e| e.into_inner()).len();
    let line = format!(
        "LARP_RT_BLAS_VALID in the last minute: top levels recorded {}, of them naming bottom levels not built at their \
         recording {}; at their submission those bottom levels were built by then {}, held at the last place built {} \
         (instances naming them {}), dropped, nothing built (instances naming them {} made inactive) {}; submissions \
         whose instances were not readable {}; traces bound the empty top level in place of one not built yet {}; \
         title top-level updates made full builds {}; instances sampled {}, with mask 0 {}, with a transform not finite \
         {} (both made inactive); top levels' holds kept past their record {} (now {buried_now})",
        v[V_TOPS],
        v[V_TOPS_CHECKED],
        v[V_BUILT],
        v[V_HELD],
        v[V_HELD_INSTANCES],
        v[V_DROPPED_INSTANCES],
        v[V_DROPPED],
        v[V_UNREAD],
        v[V_TOP_EMPTY],
        v[V_TOP_UPDATES],
        v[V_SAMPLED],
        v[V_MASK0],
        v[V_NONFINITE],
        v[V_BURIED],
    );
    // (a warning when it caught something, so a minimal log shows it too)
    if fired(&v) {
        tracing::warn!("{line}");
    } else {
        tracing::info!("{line}");
    }
}

/// Whether a minute's counts `v` caught something: a bottom level held or dropped, a trace
/// given the empty top level, or an instance with a transform not finite.
fn fired(v: &[u64]) -> bool {
    [V_HELD, V_DROPPED, V_TOP_EMPTY, V_NONFINITE].iter().any(|&i| v[i] != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    type T = Track<&'static str>;

    fn fresh(gpu: u64, m: &Arc<Mark>) -> T {
        Track::next(None, gpu, Write::Full, m.clone())
    }

    #[test]
    fn a_fresh_place_is_named_only_once_its_build_is_submitted() {
        let m = Mark::new((1, 1));
        let t = fresh(0x1000, &m);
        assert_eq!(t.pick(), Pick::Unbuilt);
        m.submit();
        assert_eq!(t.pick(), Pick::Here);
    }

    #[test]
    fn an_update_in_place_over_a_built_structure_keeps_it_named() {
        let base = Mark::new((1, 1));
        base.submit();
        let t0 = fresh(0x1000, &base);
        let up = Mark::new((1, 1));
        let t1 = Track::next(Some((&t0, 0x1000, "block")), 0x1000, Write::Update, up.clone());
        // (the update not submitted: the top level reads the structure before or after it)
        assert_eq!(t1.pick(), Pick::Here);
    }

    #[test]
    fn an_update_over_a_structure_never_built_does_not_make_it_built() {
        let base = Mark::new((1, 1));
        let t0 = fresh(0x1000, &base);
        let up = Mark::new((1, 1));
        let t1 = Track::next(Some((&t0, 0x1000, "block")), 0x1000, Write::Update, up.clone());
        up.submit();
        assert_eq!(t1.pick(), Pick::Unbuilt);
        base.submit();
        assert_eq!(t1.pick(), Pick::Here);
    }

    #[test]
    fn a_full_build_in_place_counts_as_soon_as_it_or_an_earlier_one_is_submitted() {
        let base = Mark::new((1, 1));
        let t0 = fresh(0x1000, &base);
        let again = Mark::new((1, 1));
        let t1 = Track::next(Some((&t0, 0x1000, "block")), 0x1000, Write::Full, again.clone());
        assert_eq!(t1.pick(), Pick::Unbuilt);
        again.submit();
        assert_eq!(t1.pick(), Pick::Here);
    }

    #[test]
    fn a_move_holds_the_last_built_place_until_the_new_one_is_submitted() {
        let base = Mark::new((1, 1));
        base.submit();
        let t0 = fresh(0x1000, &base);
        let moved = Mark::new((1, 1));
        let t1 = Track::next(Some((&t0, 0x1000, "old range")), 0x2000, Write::Full, moved.clone());
        assert_eq!(t1.pick(), Pick::Held(0x1000));
        assert_eq!(t1.prior().map(|p| p.keep), Some("old range"));
        // A second move before either is built still holds the place that was built.
        let moved2 = Mark::new((1, 1));
        let t2 = Track::next(Some((&t1, 0x2000, "middle range")), 0x3000, Write::Full, moved2.clone());
        assert_eq!(t2.pick(), Pick::Held(0x1000));
        moved2.submit();
        assert_eq!(t2.pick(), Pick::Here);
        // (the prior is let go once the place is built)
        assert!(t2.prior().is_none());
    }

    #[test]
    fn a_move_from_a_place_never_built_has_nothing_to_hold() {
        let t0 = fresh(0x1000, &Mark::new((1, 1)));
        let t1 = Track::next(Some((&t0, 0x1000, "old")), 0x2000, Write::Full, Mark::new((1, 1)));
        assert_eq!(t1.pick(), Pick::Unbuilt);
    }

    #[test]
    fn a_top_level_is_usable_on_its_own_list_before_its_submission() {
        let m = Mark::new((7, 3));
        let t = fresh(0x1000, &m);
        assert!(t.usable_on((7, 3)));
        assert!(!t.usable_on((7, 4)) && !t.usable_on((8, 3)));
        m.submit();
        assert!(t.usable_on((8, 3)));
    }

    #[test]
    fn a_record_known_built_is_named() {
        let t: T = Track::built();
        assert_eq!(t.pick(), Pick::Here);
        let up = Mark::new((1, 1));
        let t1 = Track::next(Some((&t, 0x1000, "b")), 0x1000, Write::Update, up);
        assert_eq!(t1.pick(), Pick::Here);
    }

    #[test]
    fn a_place_keeps_at_most_its_newest_marks() {
        let mut t = fresh(0x1000, &Mark::new((1, 1)));
        let mut last = Mark::new((1, 1));
        for _ in 0..20 {
            last = Mark::new((1, 1));
            t = Track::next(Some((&t, 0x1000, "b")), 0x1000, Write::Full, last.clone());
        }
        assert_eq!(t.here.len(), MOST_MARKS);
        last.submit();
        assert_eq!(t.pick(), Pick::Here);
    }

    #[test]
    fn the_submission_patches_held_and_dropped_entries_only() {
        let built = Mark::new((1, 1));
        built.submit();
        let t_built = Arc::new(fresh(0x1000, &built));
        let t_unbuilt: Arc<T> = Arc::new(fresh(0x2000, &Mark::new((1, 1))));
        let base = Mark::new((1, 1));
        base.submit();
        let t0 = fresh(0x3000, &base);
        let t_held = Arc::new(Track::next(Some((&t0, 0x3000, "old")), 0x4000, Write::Full, Mark::new((1, 1))));
        let checks = vec![
            Check { index: 0, name: 0xa, track: t_built },
            Check { index: 1, name: 0xc, track: t_unbuilt },
            Check { index: 2, name: 0xb, track: t_held },
        ];
        let d = decide(&checks, u32::MAX, |v| if v.keep == "old" { 64 } else { 0 });
        assert_eq!(d.built, 1);
        assert_eq!(
            d.patches,
            vec![Patch { index: 1, gpu: 0, offset: u32::MAX }, Patch { index: 2, gpu: 0x3000, offset: 64 }]
        );
        assert_eq!(d.held, vec![0xb]);
        assert_eq!(d.dropped, vec![0xc]);
    }

    #[test]
    fn instances_are_counted_by_the_bottom_level_they_name() {
        let desc = |name: u64, mask: u32, x: f32| {
            let mut d = [0u32; 16];
            d[0] = x.to_bits();
            d[12] = mask << 24;
            d[14] = name as u32;
            d[15] = (name >> 32) as u32;
            d
        };
        let descs = [
            desc(0x1_0000_0100, 0xff, 1.0),
            desc(0x200, 0xff, 1.0),
            desc(0x200, 0, 1.0),
            desc(0, 0, 1.0),
            desc(0x300, 0xff, f32::NAN),
        ];
        assert_eq!(named(&descs, &[0x1_0000_0100], &[0x200]), (1, 2));
        assert_eq!(inactive(&descs), (1, 1));
    }

    #[test]
    fn the_line_warns_only_when_it_caught_something() {
        let mut v = vec![0u64; V.len()];
        v[V_TOPS] = 300;
        v[V_BUILT] = 12;
        v[V_MASK0] = 40;
        assert!(!fired(&v));
        v[V_DROPPED] = 1;
        assert!(fired(&v));
    }

    #[test]
    fn buried_holds_go_after_their_frames() {
        assert!(!due(10, 10));
        assert!(!due(10, 10 + HOLD_FRAMES - 1));
        assert!(due(10, 10 + HOLD_FRAMES));
        // (no overflow near the end of the count)
        assert!(!due(u64::MAX - HOLD_FRAMES, u64::MAX - 1));
    }
}

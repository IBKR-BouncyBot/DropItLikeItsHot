//! `LARP_THIN_PRIORITY` (with `LARP_DEFER_LISTS`; off by default): the
//! priority of the threads that translate written-down lists.
//!
//! Off, a translating thread is placed as the layer's other frame threads
//! (`crate::host::frame_thread`): with `LARP_RECORD_SIDE` it takes the
//! title's recording threads' priority, so while it translates a list that
//! nothing waits for yet it can push a thread of the title's off a
//! processor, and the title's frame waits for that thread.
//!
//! - `demand`: a translating thread runs at normal priority, and only while
//!   a thread waits for the recording it is translating (a submission of
//!   that list, or a call outside the stream) is it raised to the priority
//!   it was placed at (at least above normal); when that recording is done
//!   it goes back to normal. The idea is vodka's translator priority
//!   inheritance (skuza-oss/vodka, `LARP_THIN_PRIORITY=demand`, its #2091;
//!   GPL-3.0-or-later), written anew for this tree's threads.
//! - `normal`: always normal priority, never raised (an arm to compare).
//!
//! The raise and the return to normal are made under the slot's lock, so a
//! thread that finishes its recording while a waiter raises it cannot be
//! left raised: whichever comes second sees what the first did.

use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// What `LARP_THIN_PRIORITY` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    /// Unset or anything else: placed as the other frame threads.
    Off,
    /// `demand`: normal, raised while a thread waits for its recording.
    Demand,
    /// `normal`: normal, never raised.
    Normal,
}

/// [`Mode`] from the switch's value (trimmed, any case; off unless a word it
/// takes).
pub(super) fn mode_from(value: Option<&str>) -> Mode {
    // (`demand` by default since 1.5 RC5: unset or empty is `demand`)
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        None | Some("" | "demand") => Mode::Demand,
        Some("normal") => Mode::Normal,
        _ => Mode::Off,
    }
}

/// The switch's mode, read once (logged once when not off).
pub(super) fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let asked = dilih_core::env::var("LARP_THIN_PRIORITY").ok();
        let mode = mode_from(asked.as_deref());
        // (Another word is warned of at the start by the switch registry.)
        match mode {
            Mode::Off => {}
            Mode::Demand => tracing::info!(
                "deferred lists: translating threads run at normal priority and are raised while a thread waits \
                 for the list they translate (LARP_THIN_PRIORITY=demand)"
            ),
            Mode::Normal => {
                tracing::info!("deferred lists: translating threads run at normal priority (LARP_THIN_PRIORITY=normal)")
            }
        }
        mode
    })
}

/// Windows' thread priority levels used here.
pub(super) const NORMAL: i32 = 0;
pub(super) const ABOVE_NORMAL: i32 = 1;

/// What a translating thread's slot holds.
struct Ctrl {
    /// A handle of the thread's own (0: no thread in the slot).
    handle: usize,
    /// The recording it translates now (its `Arc`'s address; 0: none).
    running: usize,
    /// Raised now.
    raised: bool,
    /// The level it is raised to.
    peak: i32,
}

/// One translating thread's slot.
pub(super) struct Slot {
    ctrl: Mutex<Ctrl>,
}

impl Slot {
    pub(super) const fn new() -> Self {
        Slot { ctrl: Mutex::new(Ctrl { handle: 0, running: 0, raised: false, peak: ABOVE_NORMAL }) }
    }

    fn ctrl(&self) -> std::sync::MutexGuard<'_, Ctrl> {
        self.ctrl.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The thread `handle` is this slot's, raised to `peak` when asked.
    pub(super) fn register(&self, handle: usize, peak: i32) {
        let mut c = self.ctrl();
        c.handle = handle;
        c.peak = peak;
        c.running = 0;
        c.raised = false;
    }

    /// The slot's thread begins to translate `recording`.
    pub(super) fn begin(&self, recording: usize) {
        self.ctrl().running = recording;
    }

    /// The slot's thread is done with its recording: back to normal if it
    /// was raised (`set`: the thread's handle and the level; whether it was
    /// set). Whether it was raised.
    pub(super) fn end(&self, set: &mut dyn FnMut(usize, i32) -> bool) -> bool {
        let mut c = self.ctrl();
        c.running = 0;
        let was = c.raised;
        if was {
            set(c.handle, NORMAL);
            c.raised = false;
        }
        was
    }
}

/// What a raise found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Raise {
    /// The thread translating the recording was raised now.
    Raised,
    /// It was raised already.
    Already,
    /// No translating thread has the recording (it waits for one, or is
    /// done, or a thread not ours translates it).
    NotRunning,
    /// Its thread was found, and setting its priority failed.
    Failed,
}

/// Raises the thread of `slots` that translates `recording`, if one does
/// (`set` as for [`Slot::end`]).
pub(super) fn raise(slots: &[Slot], recording: usize, set: &mut dyn FnMut(usize, i32) -> bool) -> Raise {
    if recording == 0 {
        return Raise::NotRunning;
    }
    for slot in slots {
        let mut c = slot.ctrl();
        if c.running != recording || c.handle == 0 {
            continue;
        }
        if c.raised {
            return Raise::Already;
        }
        if !set(c.handle, c.peak) {
            return Raise::Failed;
        }
        c.raised = true;
        return Raise::Raised;
    }
    Raise::NotRunning
}

/// The level a thread placed at `placed` is raised to: that, but at least
/// above normal (`None`: its level could not be read).
pub(super) fn peak_for(placed: Option<i32>) -> i32 {
    placed.map_or(ABOVE_NORMAL, |p| p.clamp(ABOVE_NORMAL, 2))
}

/// The translating threads' slots (`super::MOST_THREADS`).
pub(super) static SLOTS: [Slot; super::MOST_THREADS] = [const { Slot::new() }; super::MOST_THREADS];

/// Counts since the start: raised, found raised already, found running
/// nowhere, failed, and the threads lowered after a raise.
static COUNTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
const C_RAISED: usize = 0;
const C_ALREADY: usize = 1;
const C_NOWHERE: usize = 2;
const C_FAILED: usize = 3;
const C_LOWERED: usize = 4;

/// The Windows side: setting a thread's priority by its handle.
#[cfg(windows)]
fn set_os(handle: usize, level: i32) -> bool {
    use windows_sys::Win32::System::Threading::SetThreadPriority;
    if handle == 0 {
        return false;
    }
    // SAFETY: a handle this module duplicated for a translating thread, kept for the run.
    unsafe { SetThreadPriority(handle as _, level) != 0 }
}

#[cfg(not(windows))]
fn set_os(_handle: usize, _level: i32) -> bool {
    false
}

/// On a translating thread as it starts, after it was placed as the other
/// frame threads: with `demand` its slot `index` gets a handle of the
/// thread's own and the level it was placed at, and the thread goes to
/// normal priority; with `normal` it only goes to normal. Off: nothing.
pub(super) fn thread_starts(index: usize) {
    let mode = mode();
    if mode == Mode::Off {
        return;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::DuplicateHandle;
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcess, GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_QUERY_LIMITED_INFORMATION,
            THREAD_SET_INFORMATION,
        };
        use windows_sys::Win32::System::WindowsProgramming::THREAD_PRIORITY_ERROR_RETURN;
        // SAFETY: the pseudo-handle of the calling thread, used on it.
        let placed = unsafe { GetThreadPriority(GetCurrentThread()) };
        let placed = (placed != THREAD_PRIORITY_ERROR_RETURN as i32).then_some(placed);
        if mode == Mode::Demand
            && let Some(slot) = SLOTS.get(index)
        {
            let mut handle = std::ptr::null_mut();
            // SAFETY: pseudo-handles of this process and thread; the duplicate is ours, kept
            // for the run (the thread never ends).
            let ok = unsafe {
                let process = GetCurrentProcess();
                DuplicateHandle(
                    process,
                    GetCurrentThread(),
                    process,
                    &mut handle,
                    THREAD_SET_INFORMATION | THREAD_QUERY_LIMITED_INFORMATION,
                    0,
                    0,
                )
            };
            if ok != 0 {
                slot.register(handle as usize, peak_for(placed));
            } else {
                tracing::warn!(index, "deferred lists: a translating thread has no handle to raise it; it stays at normal");
            }
        }
        // SAFETY: as above.
        if unsafe { SetThreadPriority(GetCurrentThread(), NORMAL) } == 0 {
            tracing::warn!(index, "deferred lists: a translating thread could not go to normal priority");
        }
    }
    #[cfg(not(windows))]
    let _ = index;
}

/// While a translating thread (slot `index`) translates `recording`: with
/// `demand` the slot names it, and at the end the thread goes back to
/// normal if a waiter raised it.
pub(super) struct Running(Option<usize>);

pub(super) fn running(index: usize, recording: usize) -> Running {
    if mode() != Mode::Demand {
        return Running(None);
    }
    match SLOTS.get(index) {
        Some(slot) => {
            slot.begin(recording);
            Running(Some(index))
        }
        None => Running(None),
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(slot) = self.0.and_then(|i| SLOTS.get(i))
            && slot.end(&mut set_os)
        {
            COUNTS[C_LOWERED].fetch_add(1, Relaxed);
        }
    }
}

/// A thread is about to wait for `recording` (its `Arc`'s address): with
/// `demand`, the translating thread that has it is raised.
pub(super) fn waiting_for(recording: usize) {
    if mode() != Mode::Demand {
        return;
    }
    let counted = match raise(&SLOTS, recording, &mut set_os) {
        Raise::Raised => C_RAISED,
        Raise::Already => C_ALREADY,
        Raise::NotRunning => C_NOWHERE,
        Raise::Failed => C_FAILED,
    };
    COUNTS[counted].fetch_add(1, Relaxed);
}

/// Every 60 s, from a translating thread: the counts, with `demand`.
pub(super) fn report() {
    if mode() != Mode::Demand {
        return;
    }
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    static NEXT_S: AtomicU64 = AtomicU64::new(60);
    let now = START.get_or_init(std::time::Instant::now).elapsed().as_secs();
    let next = NEXT_S.load(Relaxed);
    if now < next || NEXT_S.compare_exchange(next, now + 60, Relaxed, Relaxed).is_err() {
        return;
    }
    let c = |i: usize| COUNTS[i].load(Relaxed);
    tracing::info!(
        raised = c(C_RAISED),
        already = c(C_ALREADY),
        not_running = c(C_NOWHERE),
        failed = c(C_FAILED),
        lowered = c(C_LOWERED),
        "deferred lists (LARP_THIN_PRIORITY=demand) since the start: translating threads raised for a waiting thread, \
         found raised already, the waited-for list on no thread of ours, raises that failed, threads back to normal"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `demand` by default since 1.5 RC5 (unset or empty); off for `off` and any other word.
    #[test]
    fn the_priority_policy_is_demand_by_default() {
        for v in [Some("0"), Some("off"), Some("1"), Some("on"), Some("above"), Some("yes")] {
            assert_eq!(mode_from(v), Mode::Off, "{v:?}");
        }
        assert_eq!(mode_from(None), Mode::Demand);
        assert_eq!(mode_from(Some("")), Mode::Demand);
        assert_eq!(mode_from(Some("demand")), Mode::Demand);
        assert_eq!(mode_from(Some(" Demand ")), Mode::Demand);
        assert_eq!(mode_from(Some("NORMAL")), Mode::Normal);
    }

    /// A thread is raised to at least above normal, and never past highest.
    #[test]
    fn the_raise_is_above_normal_at_least() {
        assert_eq!(peak_for(None), ABOVE_NORMAL);
        assert_eq!(peak_for(Some(NORMAL)), ABOVE_NORMAL);
        assert_eq!(peak_for(Some(-2)), ABOVE_NORMAL);
        assert_eq!(peak_for(Some(2)), 2);
        assert_eq!(peak_for(Some(15)), 2);
    }

    fn slots(n: usize) -> Vec<Slot> {
        (0..n).map(|_| Slot::new()).collect()
    }

    /// Only the thread that translates the recording waited for is raised,
    /// once, to its own level; when it is done it goes back to normal.
    #[test]
    fn the_thread_with_the_waited_for_list_is_raised_until_it_is_done() {
        let s = slots(3);
        s[0].register(10, 2);
        s[1].register(11, ABOVE_NORMAL);
        s[2].register(12, 2);
        s[0].begin(0xa0);
        s[1].begin(0xb0);
        let mut calls = Vec::new();
        let mut set = |h: usize, l: i32| {
            calls.push((h, l));
            true
        };
        assert_eq!(raise(&s, 0xb0, &mut set), Raise::Raised);
        assert_eq!(raise(&s, 0xb0, &mut set), Raise::Already);
        assert_eq!(raise(&s, 0xc0, &mut set), Raise::NotRunning);
        assert_eq!(raise(&s, 0, &mut set), Raise::NotRunning);
        assert!(!s[0].end(&mut set), "never raised: left as it is");
        assert!(s[1].end(&mut set));
        assert_eq!(calls, vec![(11, ABOVE_NORMAL), (11, NORMAL)]);
        // Done: a later wait for that recording raises nothing.
        assert_eq!(raise(&s, 0xb0, &mut |_, _| panic!("no thread has it")), Raise::NotRunning);
    }

    /// A slot with no thread is never raised, and a failed raise leaves the
    /// slot as it was, so the end sets nothing back.
    #[test]
    fn no_thread_or_a_failed_raise_changes_nothing() {
        let s = slots(2);
        s[0].begin(0xa0);
        assert_eq!(raise(&s, 0xa0, &mut |_, _| panic!("no handle")), Raise::NotRunning);
        s[1].register(7, 2);
        s[1].begin(0xa1);
        assert_eq!(raise(&s, 0xa1, &mut |_, _| false), Raise::Failed);
        assert!(!s[1].end(&mut |_, _| panic!("was not raised")));
    }

    /// Raises from other threads while the slot's thread begins and ends its
    /// recordings: every raise that took is followed by exactly one return to
    /// normal, and the slot ends at normal.
    #[test]
    fn raises_racing_the_end_never_leave_a_thread_raised() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicI32, AtomicU64};
        let s: Arc<Vec<Slot>> = Arc::new(slots(1));
        s[0].register(1, 2);
        let level = Arc::new(AtomicI32::new(NORMAL));
        let (ups, downs) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let raisers: Vec<_> = (0..3)
            .map(|_| {
                let (s, level, ups) = (s.clone(), level.clone(), ups.clone());
                std::thread::spawn(move || {
                    for k in 0..20_000usize {
                        let mut set = |_: usize, l: i32| {
                            level.store(l, Relaxed);
                            true
                        };
                        if raise(&s, 1 + k % 4, &mut set) == Raise::Raised {
                            ups.fetch_add(1, Relaxed);
                        }
                    }
                })
            })
            .collect();
        for k in 0..20_000usize {
            s[0].begin(1 + k % 4);
            let mut set = |_: usize, l: i32| {
                level.store(l, Relaxed);
                true
            };
            if s[0].end(&mut set) {
                downs.fetch_add(1, Relaxed);
            }
        }
        for r in raisers {
            r.join().unwrap();
        }
        assert_eq!(ups.load(Relaxed), downs.load(Relaxed));
        assert_eq!(level.load(Relaxed), NORMAL);
    }
}

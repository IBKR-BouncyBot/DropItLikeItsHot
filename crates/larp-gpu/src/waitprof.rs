//! `LARP_WAIT_PROFILE=1` (off by default): what the title's threads wait
//! for, by the place in the title that waits, so that the waits on the
//! frame's path can be told from the rest (the architecture study's "fence-
//! wait profiler", Part 4).
//!
//! Four kinds of wait are seen:
//!
//! - **a wait on a handle** (`WaitForSingleObject(Ex)`, hooked in
//!   `larp-hle`'s waits module with the caller's return address): a
//!   **fence event** when the handle was last given to a fence's
//!   `SetEventOnCompletion` ([`asked`]), with how many values ahead of the
//!   fence it asked and, once [`set`] set it, whether the card had finished
//!   the work before the layer set the fence (the relay's share: from the
//!   relay seeing the card's fence pass to the title fence's value, see
//!   [`relay_landing`]); else **another handle** (a semaphore, event or
//!   thread of the title's own);
//! - **a frame event**: the device's wait for the origin or another frame
//!   event (`crate::frame`'s `wait`);
//! - **a `Sleep` loop** (`crate::framewaits::title_sleep`): passes of one
//!   loop are `Sleep` calls from one place on one thread less than 100 µs
//!   apart; a loop is a **memory poll on the fence** when at least 80% of
//!   its exits come within 200 µs of a fence being set (the share of exits
//!   with a set during the loop's last sleep is given too: a `Sleep(1)` or
//!   `Sleep(2)` poll wakes later than 200 µs after the set it waited for);
//! - **`GetCompletedValue` polls**, counted by caller.
//!
//! Every 5 s (the meter's report, over the frames of those 5 s) one line
//! gives, per place and kind, the calls and the milliseconds waited a frame.
//! The cost when on: two clock reads and a short lock per wait (a few dozen
//! a frame), one atomic per `GetCompletedValue`, thread-local work per
//! `Sleep`. When off: one cached flag read per hook.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// Whether the profiler is on (`LARP_WAIT_PROFILE`, read once).
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_WAIT_PROFILE");
        if on {
            tracing::info!("LARP_WAIT_PROFILE=1: the title's waits are profiled by place (a line every 5 s)");
        }
        on
    })
}

/// The first look at the clock here.
fn first() -> Instant {
    static FIRST: OnceLock<Instant> = OnceLock::new();
    *FIRST.get_or_init(Instant::now)
}

/// Nanoseconds since [`first`] (never 0).
fn now() -> u64 {
    ns_at(Instant::now())
}

/// `at` in [`now`]'s nanoseconds.
fn ns_at(at: Instant) -> u64 {
    at.saturating_duration_since(first()).as_nanos() as u64 + 1
}

/// Where the title's main image is mapped, for the places of polls
/// (`larp-hle` sets it with its own).
static IMAGE: AtomicUsize = AtomicUsize::new(0);

/// The title's main image is mapped at `base`.
pub fn set_title_image(base: usize) {
    IMAGE.store(base, Relaxed);
}

/// The place of a return address: its offset in the title's image, or the
/// address itself where it is not past the image's start.
fn place_of(caller: usize) -> usize {
    caller.checked_sub(IMAGE.load(Relaxed)).unwrap_or(caller)
}

/// When the newest fence was set ([`now`]; 0: none yet).
static LAST_SET: AtomicU64 = AtomicU64::new(0);

/// A fence event asked for: when, how many values ahead of the fence, and
/// once set, when and the relay's share (ns; `None`: not set by the relay).
#[derive(Clone, Copy)]
struct Ask {
    lag: u64,
    set_at: u64,
    relay_ns: Option<u64>,
}

/// The kinds of wait, for the report.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    FenceEvent,
    OtherHandle,
    FrameEvent,
}

/// Sums of one (place, kind) since the last report.
#[derive(Default, Clone, Copy)]
struct Sums {
    calls: u64,
    ns: u64,
    /// Fence events: those whose ask was found, the values ahead summed.
    asks: u64,
    lag: u64,
    /// Fence events set by the relay, and their relay shares summed (ns).
    by_relay: u64,
    relay_ns: u64,
}

/// A loop of `Sleep` calls, since the last report: loops ended, their
/// nanoseconds from the first sleep's call to the last one's return, the
/// sleeps, exits within 200 µs of a fence set, exits with a set during the
/// last sleep (or 200 µs before it), the most milliseconds asked.
#[derive(Default, Clone, Copy)]
struct Loops {
    loops: u64,
    ns: u64,
    sleeps: u64,
    near: u64,
    during: u64,
    most_ms: u32,
}

/// Fence sets since the last report: all, by the relay, the relay's share
/// summed (ns).
static SETS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

#[derive(Default)]
struct State {
    asks: HashMap<usize, Ask>,
    waits: HashMap<(usize, Kind), Sums>,
    loops: HashMap<usize, Loops>,
    polls: HashMap<usize, u64>,
}

fn state() -> std::sync::MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// An exit this close after a fence set is the title seeing the value.
const NEAR_NS: u64 = 200_000;

thread_local! {
    /// On the relay thread while it lands what the card has run: when it
    /// saw the card's fence pass ([`relay_landing`]).
    static RELAY_SEEN: Cell<u64> = const { Cell::new(0) };
    /// This thread's `Sleep` loop: place key, when its first sleep was
    /// called, when its last sleep was called and returned, and the newest
    /// fence set as of that return; its sleeps; the most ms asked.
    static LOOP: Cell<Option<(usize, u64, u64, u64, u64, u64, u32)>> = const { Cell::new(None) };
}

/// The relay is about to land what the card has run (it has just seen the
/// card's fence pass): fences set until the guard drops count the time
/// since as the relay's share.
pub(crate) fn relay_landing() -> RelayLanding {
    if on() {
        RELAY_SEEN.set(now());
    }
    RelayLanding
}

/// See [`relay_landing`].
pub(crate) struct RelayLanding;

impl Drop for RelayLanding {
    fn drop(&mut self) {
        RELAY_SEEN.set(0);
    }
}

/// The title gave `event` to `SetEventOnCompletion` of a fence at `current`
/// for `value` (`reached`: the fence had it already, the event is set at
/// once).
pub(crate) fn asked(event: usize, value: u64, current: u64, reached: bool) {
    if !on() || event == 0 {
        return;
    }
    note_ask(event, value, current, reached.then(now));
}

/// [`asked`]'s record (`set_at`: when the event was set, if it was at once).
fn note_ask(event: usize, value: u64, current: u64, set_at: Option<u64>) {
    let ask = Ask { lag: value.saturating_sub(current), set_at: set_at.unwrap_or(0), relay_ns: None };
    state().asks.insert(event, ask);
}

/// A fence is being set; `events` are the events it is about to set
/// (called before they are, so that a woken waiter finds its answer).
pub(crate) fn set(events: &[usize]) {
    if !on() {
        return;
    }
    let at = now();
    LAST_SET.store(at, Relaxed);
    let seen = RELAY_SEEN.get();
    let relay_ns = (seen != 0).then(|| at.saturating_sub(seen));
    SETS[0].fetch_add(1, Relaxed);
    if let Some(ns) = relay_ns {
        SETS[1].fetch_add(1, Relaxed);
        SETS[2].fetch_add(ns, Relaxed);
    }
    note_set(events, at, relay_ns);
}

/// [`set`]'s record of the events set at `at`.
fn note_set(events: &[usize], at: u64, relay_ns: Option<u64>) {
    if events.is_empty() {
        return;
    }
    let mut state = state();
    for event in events {
        let ask = state.asks.entry(*event).or_insert(Ask { lag: 0, set_at: 0, relay_ns: None });
        ask.set_at = at;
        ask.relay_ns = relay_ns;
    }
}

/// `GetCompletedValue` called from `caller` (a return address).
pub(crate) fn polled(caller: usize) {
    if on() {
        *state().polls.entry(place_of(caller)).or_default() += 1;
    }
}

/// The title waits on `handle` from `place` (an offset in its image), and
/// `wait` makes the wait.
pub fn title_wait(place: usize, handle: usize, wait: impl FnOnce() -> u32) -> u32 {
    if !on() {
        return wait();
    }
    let began = now();
    let result = wait();
    note_wait(place, handle, now() - began);
    result
}

/// [`title_wait`]'s record of a wait of `ns` on `handle` from `place`.
fn note_wait(place: usize, handle: usize, ns: u64) {
    let mut state = state();
    let ask = state.asks.get(&handle).copied();
    let kind = if ask.is_some() { Kind::FenceEvent } else { Kind::OtherHandle };
    let sums = state.waits.entry((place, kind)).or_default();
    sums.calls += 1;
    sums.ns += ns;
    if let Some(ask) = ask
        && ask.set_at != 0
    {
        sums.asks += 1;
        sums.lag += ask.lag;
        if let Some(ns) = ask.relay_ns {
            sums.by_relay += 1;
            sums.relay_ns += ns;
        }
        // Answered: the next ask of the event starts afresh.
        state.asks.remove(&handle);
    }
}

/// A frame-event wait being timed ([`frame_event`]).
pub(crate) struct FrameWait(Option<(bool, u64)>);

/// The title waits for a frame event (`origin`: the origin event).
pub(crate) fn frame_event(origin: bool) -> FrameWait {
    FrameWait(on().then(|| (origin, now())))
}

impl Drop for FrameWait {
    fn drop(&mut self) {
        let Some((origin, began)) = self.0 else { return };
        let ns = now() - began;
        let mut state = state();
        let sums = state.waits.entry((usize::from(origin), Kind::FrameEvent)).or_default();
        sums.calls += 1;
        sums.ns += ns;
    }
}

/// The title's `Sleep(ms)` from the place `key` was called at `began` and
/// returned at `returned` (`Instant`s; see `crate::framewaits`).
pub(crate) fn slept(key: usize, ms: u32, began: Instant, returned: Instant) {
    if !on() {
        return;
    }
    let (began, returned) = (ns_at(began), ns_at(returned));
    let newest_set = LAST_SET.load(Relaxed);
    let next = match LOOP.get() {
        Some((k, first, _, last_ret, _, sleeps, most)) if k == key && began.saturating_sub(last_ret) < LOOP_GAP_NS => {
            (k, first, began, returned, newest_set, sleeps + 1, most.max(ms))
        }
        previous => {
            if let Some(previous) = previous {
                end_loop(previous);
            }
            (key, began, began, returned, newest_set, 1, ms)
        }
    };
    LOOP.set(Some(next));
}

/// Two `Sleep` calls from one place less than this apart are one loop's
/// (as `crate::framewaits`' `LOOP_GAP`).
const LOOP_GAP_NS: u64 = 100_000;

/// A loop of [`LOOP`]'s ended at its last sleep's return.
fn end_loop((key, first, last_began, last_ret, newest_set, sleeps, most): (usize, u64, u64, u64, u64, u64, u32)) {
    let near = newest_set != 0 && last_ret.saturating_sub(newest_set) <= NEAR_NS;
    let during = newest_set != 0 && newest_set + NEAR_NS >= last_began;
    let mut state = state();
    let loops = state.loops.entry(key).or_default();
    loops.loops += 1;
    loops.ns += last_ret.saturating_sub(first);
    loops.sleeps += sleeps;
    loops.near += u64::from(near);
    loops.during += u64::from(during);
    loops.most_ms = loops.most_ms.max(most);
}

/// The share of `part` in `all`, in percent.
fn pct(part: u64, all: u64) -> f64 {
    part as f64 * 100.0 / all.max(1) as f64
}

/// A place's text: `+0x...`, its offset in the title's image.
fn place_text(offset: usize) -> String {
    format!("+{offset:#x}")
}

/// The report, `frames` being the frames since the last one (the meter's
/// 5 s).
pub(crate) fn report(frames: f64) {
    if !on() {
        return;
    }
    let frames = frames.max(1.0);
    let (waits, loops, polls) = {
        let mut state = state();
        (std::mem::take(&mut state.waits), std::mem::take(&mut state.loops), std::mem::take(&mut state.polls))
    };
    let [sets, by_relay, relay_ns] = SETS.each_ref().map(|c| c.swap(0, Relaxed));
    let ms = |ns: u64| ns as f64 / 1e6 / frames;
    let mut waits: Vec<((usize, Kind), Sums)> = waits.into_iter().collect();
    waits.sort_by_key(|w| std::cmp::Reverse(w.1.ns));
    let waits: Vec<String> = waits
        .iter()
        .take(16)
        .map(|&((place, kind), s)| {
            let head = match kind {
                Kind::FrameEvent => {
                    format!("frame event ({})", if place == 1 { "origin" } else { "another" })
                }
                Kind::FenceEvent => format!("{} fence event", place_text(place)),
                Kind::OtherHandle => format!("{} other handle (semaphore, event or thread)", place_text(place)),
            };
            let mut text = format!("{head} {:.1} calls {:.3} ms", s.calls as f64 / frames, ms(s.ns));
            if kind == Kind::FenceEvent && s.asks > 0 {
                text += &format!(
                    " (asked {:.1} values ahead; set by the relay in {:.0}%, {:.3} ms after it saw the card finish)",
                    s.lag as f64 / s.asks as f64,
                    pct(s.by_relay, s.asks),
                    s.relay_ns as f64 / 1e6 / s.by_relay.max(1) as f64,
                );
            }
            text
        })
        .collect();
    let mut loops: Vec<(usize, Loops)> = loops.into_iter().collect();
    loops.sort_by_key(|l| std::cmp::Reverse(l.1.ns));
    let loops: Vec<String> = loops
        .iter()
        .take(12)
        .map(|&(key, l)| {
            let near = pct(l.near, l.loops);
            let during = pct(l.during, l.loops);
            let class = if near >= 80.0 {
                "memory poll on the fence"
            } else if during >= 80.0 {
                "memory poll on the fence (woken later than 200 µs)"
            } else {
                "other"
            };
            format!(
                "{} Sleep({}) {:.1} loops {:.3} ms ({:.1} sleeps a loop), exits within 200 µs of a fence set {near:.0}%, \
                 with a set during the last sleep {during:.0}%: {class}",
                place_text(key.saturating_sub(1)),
                l.most_ms,
                l.loops as f64 / frames,
                ms(l.ns),
                l.sleeps as f64 / l.loops.max(1) as f64,
            )
        })
        .collect();
    let mut polls: Vec<(usize, u64)> = polls.into_iter().collect();
    polls.sort_by_key(|p| std::cmp::Reverse(p.1));
    let polls: Vec<String> =
        polls.iter().take(8).map(|&(place, n)| format!("{} {:.1}", place_text(place), n as f64 / frames)).collect();
    if waits.is_empty() && loops.is_empty() && polls.is_empty() && sets == 0 {
        return;
    }
    tracing::info!(
        "the title's waits (LARP_WAIT_PROFILE), per frame over {frames:.0} frames, by the place in the title that waited \
         (calls, ms waited a frame; threads added up): handles and frame events: {}; Sleep loops: {}; GetCompletedValue \
         polls a frame: {}; fence sets {:.1} a frame, {:.1} by the relay ({:.3} ms on average after it saw the card finish)",
        if waits.is_empty() { "none".to_owned() } else { waits.join("; ") },
        if loops.is_empty() { "none".to_owned() } else { loops.join("; ") },
        if polls.is_empty() { "none".to_owned() } else { polls.join("; ") },
        sets as f64 / frames,
        by_relay as f64 / frames,
        relay_ns as f64 / 1e6 / by_relay.max(1) as f64,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loop_exit_is_near_a_fence_set_within_200_us() {
        // (key, first, last_began, last_ret, newest_set, sleeps, most)
        let before = state().loops.remove(&77);
        assert!(before.is_none());
        end_loop((77, 1_000, 5_000_000, 5_100_000, 4_950_000, 40, 0));
        end_loop((77, 1_000, 5_000_000, 5_100_000, 1_000_000, 40, 0));
        end_loop((77, 1_000, 5_000_000, 7_000_000, 5_500_000, 2, 2));
        let l = state().loops.remove(&77).unwrap_or_default();
        assert_eq!((l.loops, l.sleeps, l.most_ms), (3, 82, 2));
        // The first: 150 µs after the set. The third: the set came during a 2 ms sleep, 1.5 ms before its return.
        assert_eq!((l.near, l.during), (1, 2));
    }

    #[test]
    fn a_wait_on_an_event_a_fence_was_given_is_a_fence_event() {
        let (place, event, other) = (0xabc_0000, 0x5150_0001, 0x5150_0002);
        note_ask(event, 12, 9, None);
        note_set(&[event], 1_000, Some(400_000));
        note_wait(place, event, 2_000_000);
        // Answered: the same event without a new ask is another handle's wait.
        note_wait(place, event, 1_000);
        note_wait(place, other, 3_000);
        // Asked when the fence had the value: answered at once, not by the relay.
        note_ask(event, 20, 20, Some(5));
        note_wait(place, event, 10);
        let mut state = state();
        let fence = state.waits.remove(&(place, Kind::FenceEvent)).unwrap_or_default();
        let other = state.waits.remove(&(place, Kind::OtherHandle)).unwrap_or_default();
        assert_eq!((fence.calls, fence.ns, fence.asks, fence.lag), (2, 2_000_010, 2, 3));
        assert_eq!((fence.by_relay, fence.relay_ns), (1, 400_000));
        assert_eq!((other.calls, other.ns), (2, 4_000));
        assert!(!state.asks.contains_key(&event));
    }

    #[test]
    fn places_are_offsets_in_the_title_image() {
        IMAGE.store(0x1_4000_0000, Relaxed);
        assert_eq!(place_of(0x1_4000_1234), 0x1234);
        assert_eq!(place_of(0x1000), 0x1000);
        IMAGE.store(0, Relaxed);
    }
}

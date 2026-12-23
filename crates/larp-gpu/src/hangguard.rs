//! `LARP_HANG_GUARD` (off by default; issue #444: on RX 6700 XT / 6900 XT the device is removed
//! with `DXGI_ERROR_DEVICE_HUNG` at world load, every in-flight submission on the graphics host
//! queue, page faults at several addresses).
//!
//! Two guards against work that reads what nothing has written yet:
//!
//! - **wait** (`crate::queue`'s present): a title queue that still stands at a wait for a memory
//!   value at a present is no longer run on at once, every queue's whole line forced in the
//!   order of the list of waiting queues (a consumer part could then go to the card before the
//!   part of another queue that writes what it reads). The present first looks again at the
//!   values for up to `LARP_HANG_GUARD_MS` (default 100 ms), each pass running what they let
//!   run in order; then what still stands is passed one wait at a time, a wait no held part of
//!   another queue writes first (the CPU's gate word), the oldest otherwise, each forced part
//!   behind everything sent to both host queues so far, and a normal pass after each, so a part
//!   a forced one lets run goes before the waits behind it.
//! - **clamp** (`crate::draw`'s indirect execution): while a wait was passed unmet at one of the
//!   last [`HOT_FRAMES`] presents (the window in which a part can run before what it reads was
//!   written), every indirect execution's records go through the clamp (`crate::indirect::bound`),
//!   as after a refused program's dispatch was dropped (`crate::indirect::guard`): counts above
//!   2^23 vertices an instance or 65,535 mesh groups (all-ones slots nothing wrote) run empty,
//!   dispatches are capped, and a list's work has a budget. By default the title's records run
//!   as made. `clamp-all`: every execution, always (no wait part).
//!
//! The clamp is dear: each one is a compute dispatch of its own in the middle of the list's
//! draws (its pipeline and root signature set, the title's pipeline and roots set again after
//! it) and a global barrier from its write to the execution's argument fetch, which drains the
//! card, for each of the title's indirect executions (about 1,200 a frame). Batching cannot
//! help: each clamp must stand between the title's barrier that orders the record's write and
//! the execution, and the list is recorded in its order. Hence the window: with no wait passed
//! unmet it costs one load per execution.
//!
//! `1`/`on`: both; `wait`, `clamp`, `clamp-all`: one. A line every 5 s with the frame meter's
//! (kept in the minimal log): presents that stood at a value, met while waiting or not, the
//! waits passed unmet (and of those, ones a held part would have written), indirect
//! executions clamped.
//! With the switch off the waits passed unmet are still counted, and said in that line while
//! there are any (the first 12 lines).

use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::Relaxed};

/// What the switch turns on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    Wait,
    Clamp,
    Both,
    /// Every indirect execution clamped, always.
    ClampAll,
}

/// `LARP_HANG_GUARD`'s value as a [`Mode`] (trimmed, any case).
pub(crate) fn parse(value: Option<&str>) -> Mode {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true" | "yes" | "both") => Mode::Both,
        Some("wait" | "waits") => Mode::Wait,
        Some("clamp") => Mode::Clamp,
        Some("clamp-all" | "clampall") => Mode::ClampAll,
        _ => Mode::Off,
    }
}

/// The switch, read once (said once when on).
pub(crate) fn mode() -> Mode {
    static MODE: AtomicU8 = AtomicU8::new(u8::MAX);
    match MODE.load(Relaxed) {
        0 => return Mode::Off,
        1 => return Mode::Wait,
        2 => return Mode::Clamp,
        3 => return Mode::Both,
        4 => return Mode::ClampAll,
        _ => {}
    }
    let mode = parse(dilih_core::env::var("LARP_HANG_GUARD").ok().as_deref());
    let code = match mode {
        Mode::Off => 0,
        Mode::Wait => 1,
        Mode::Clamp => 2,
        Mode::Both => 3,
        Mode::ClampAll => 4,
    };
    if MODE.swap(code, Relaxed) == u8::MAX && mode != Mode::Off {
        tracing::warn!(
            ?mode,
            wait_ms = budget().as_millis() as u64,
            "LARP_HANG_GUARD (#444): {}{}",
            if waits_in(mode) {
                "at a present, queues standing at a memory value are looked at again for up to wait_ms, then passed \
                 one wait at a time in order (a wait no held part writes first); "
            } else {
                ""
            },
            match mode {
                Mode::ClampAll => "every indirect execution's records are bounded by the clamp",
                Mode::Clamp | Mode::Both => {
                    "indirect executions' records are bounded by the clamp while a wait was passed unmet at one of the \
                     last 120 presents"
                }
                Mode::Off | Mode::Wait => "",
            }
        );
    }
    mode
}

fn waits_in(mode: Mode) -> bool {
    matches!(mode, Mode::Wait | Mode::Both)
}

fn clamps_in(mode: Mode) -> bool {
    matches!(mode, Mode::Clamp | Mode::Both | Mode::ClampAll)
}

/// Whether the present honours the queues' memory-value waits in order.
pub(crate) fn waits() -> bool {
    waits_in(mode())
}

/// The presents after one at which a wait was passed unmet during which indirect executions
/// are clamped (`clamp`, `1`): about 2 s at 60 frames a second.
pub(crate) const HOT_FRAMES: u64 = 120;

/// The present (`crate::queue::presented`) at which a wait was last passed unmet, plus one
/// (0: never).
static FORCED_AT: AtomicU64 = AtomicU64::new(0);

/// Whether an indirect execution recorded now is clamped: `clamp-all` always; `clamp` and `1`
/// while a wait was passed unmet at one of the last [`HOT_FRAMES`] presents.
pub(crate) fn clamps() -> bool {
    let mode = mode();
    clamps_in(mode) && (mode == Mode::ClampAll || hot(FORCED_AT.load(Relaxed), crate::queue::presented()))
}

/// Whether present `now` is within [`HOT_FRAMES`] of `forced_at` (the present of a wait passed
/// unmet, plus one; 0: none).
fn hot(forced_at: u64, now: u64) -> bool {
    forced_at != 0 && now.saturating_add(1).saturating_sub(forced_at) <= HOT_FRAMES
}

/// The most the present looks again at the values queues stand at: `LARP_HANG_GUARD_MS`
/// (0..=2000, default 100).
pub(crate) fn budget() -> std::time::Duration {
    static MS: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let ms = *MS.get_or_init(|| budget_from(dilih_core::switch::num::<u64>("LARP_HANG_GUARD_MS")));
    std::time::Duration::from_millis(ms)
}

fn budget_from(ms: Option<u64>) -> u64 {
    ms.unwrap_or(100).min(2000)
}

/// A wait a queue stands at, one of those the present may pass ([`pick`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Standing {
    /// Whether a part another queue holds would write what it waits for.
    pub(crate) written_by_held: bool,
    /// When the part behind it was given to its queue.
    pub(crate) since: std::time::Instant,
}

/// Which of the waits queues stand at goes first: one no held part writes (its writer is the
/// CPU, or nothing yet), the oldest of them; else (they wait for each other) the oldest. With
/// whether the one picked would have been written by a held part.
pub(crate) fn pick(standing: &[Standing]) -> Option<(usize, bool)> {
    let oldest = |root: bool| {
        standing
            .iter()
            .enumerate()
            .filter(|(_, s)| s.written_by_held != root)
            .min_by_key(|(_, s)| s.since)
            .map(|(i, s)| (i, s.written_by_held))
    };
    oldest(true).or_else(|| oldest(false))
}

/// Whether two byte ranges (start, length) share a byte.
pub(crate) fn overlaps((a, a_len): (usize, usize), (b, b_len): (usize, usize)) -> bool {
    a_len > 0 && b_len > 0 && a < b.saturating_add(b_len) && b < a.saturating_add(a_len)
}

/// Counters since the last line: presents that stood at an unmet value after their first pass,
/// of those the ones met within the budget, microseconds waited, waits passed unmet (any mode),
/// of those ones a held part would have written, indirect executions clamped by the guard.
static STOOD: AtomicU64 = AtomicU64::new(0);
static MET: AtomicU64 = AtomicU64::new(0);
static WAITED_US: AtomicU64 = AtomicU64::new(0);
static FORCED: AtomicU64 = AtomicU64::new(0);
static FORCED_WRITTEN: AtomicU64 = AtomicU64::new(0);
static CLAMPED: AtomicU64 = AtomicU64::new(0);
/// The same, for the whole run.
static FORCED_RUN: AtomicU64 = AtomicU64::new(0);

/// A present stood at an unmet value (`met`: it was met within the budget) and waited this long.
pub(crate) fn stood(met: bool, waited: std::time::Duration) {
    STOOD.fetch_add(1, Relaxed);
    MET.fetch_add(u64::from(met), Relaxed);
    WAITED_US.fetch_add(waited.as_micros() as u64, Relaxed);
}

/// A wait was passed unmet at a present (`written`: a part another queue held would have
/// written its value).
pub(crate) fn forced(written: bool) {
    FORCED_AT.store(crate::queue::presented() + 1, Relaxed);
    FORCED.fetch_add(1, Relaxed);
    FORCED_RUN.fetch_add(1, Relaxed);
    FORCED_WRITTEN.fetch_add(u64::from(written), Relaxed);
}

/// An indirect execution's records were clamped because of the guard.
pub(crate) fn clamped() {
    CLAMPED.fetch_add(1, Relaxed);
}

/// The 5 s line (with the frame meter's; `frames` in those 5 s). Said always with the switch
/// on; off, while waits are passed unmet (the first 12 such lines).
pub(crate) fn line(frames: f64) {
    let [stood, met, waited_us, forced, written, clamped] =
        [&STOOD, &MET, &WAITED_US, &FORCED, &FORCED_WRITTEN, &CLAMPED].map(|c| c.swap(0, Relaxed));
    let mode = mode();
    if mode == Mode::Off {
        static SAID: AtomicU64 = AtomicU64::new(0);
        if forced == 0 || SAID.fetch_add(1, Relaxed) >= 12 {
            return;
        }
    }
    tracing::info!(
        target: "larp_gpu::host::meter",
        "hang guard (LARP_HANG_GUARD={}): in 5 s ({:.0} frames) presents standing at a memory value {stood}, met \
         while waiting {met}, waited {:.1} ms in all; waits passed unmet {forced} (of them a held part's to write \
         {written}; {} in the run); indirect executions clamped {clamped}",
        match mode {
            Mode::Off => "off",
            Mode::Wait => "wait",
            Mode::Clamp => "clamp",
            Mode::Both => "1",
            Mode::ClampAll => "clamp-all",
        },
        frames,
        waited_us as f64 / 1e3,
        FORCED_RUN.load(Relaxed),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_reads_its_words() {
        assert_eq!(parse(None), Mode::Off);
        assert_eq!(parse(Some("0")), Mode::Off);
        assert_eq!(parse(Some("off")), Mode::Off);
        assert_eq!(parse(Some(" 1 ")), Mode::Both);
        assert_eq!(parse(Some("ON")), Mode::Both);
        assert_eq!(parse(Some("wait")), Mode::Wait);
        assert_eq!(parse(Some("Clamp")), Mode::Clamp);
        assert_eq!(parse(Some("clamp-all")), Mode::ClampAll);
        assert!(!waits_in(Mode::ClampAll) && clamps_in(Mode::ClampAll));
        assert!(waits_in(Mode::Both) && clamps_in(Mode::Both));
        assert!(waits_in(Mode::Wait) && !clamps_in(Mode::Wait));
        assert!(!waits_in(Mode::Clamp) && clamps_in(Mode::Clamp));
        assert!(!waits_in(Mode::Off) && !clamps_in(Mode::Off));
    }

    #[test]
    fn the_budget_defaults_to_100_ms_and_is_capped() {
        assert_eq!(budget_from(None), 100);
        assert_eq!(budget_from(Some(0)), 0);
        assert_eq!(budget_from(Some(250)), 250);
        assert_eq!(budget_from(Some(60_000)), 2000);
    }

    #[test]
    fn the_clamp_window_is_the_presents_after_a_wait_passed_unmet() {
        assert!(!hot(0, 0));
        assert!(!hot(0, 5000));
        // Passed at present 10 (stored as 11).
        assert!(hot(11, 10));
        assert!(hot(11, 10 + HOT_FRAMES));
        assert!(!hot(11, 11 + HOT_FRAMES));
    }

    #[test]
    fn ranges_overlap_by_a_shared_byte() {
        assert!(overlaps((100, 8), (104, 4)));
        assert!(overlaps((104, 4), (100, 8)));
        assert!(overlaps((100, 4), (103, 4)));
        assert!(!overlaps((100, 4), (104, 4)));
        assert!(!overlaps((104, 4), (100, 4)));
        assert!(!overlaps((100, 0), (100, 4)));
        assert!(overlaps((usize::MAX - 3, 4), (usize::MAX - 1, 8)));
    }

    #[test]
    fn a_wait_no_held_part_writes_goes_first_then_the_oldest() {
        let t0 = std::time::Instant::now();
        let at = |ms: u64| t0 + std::time::Duration::from_millis(ms);
        let s = |written_by_held: bool, ms: u64| Standing { written_by_held, since: at(ms) };
        assert_eq!(pick(&[]), None);
        // The oldest is written by a held part: the younger root goes first.
        assert_eq!(pick(&[s(true, 0), s(false, 5), s(false, 3)]), Some((2, false)));
        // All wait for each other: the oldest.
        assert_eq!(pick(&[s(true, 4), s(true, 1), s(true, 9)]), Some((1, true)));
        assert_eq!(pick(&[s(false, 7)]), Some((0, false)));
    }
}

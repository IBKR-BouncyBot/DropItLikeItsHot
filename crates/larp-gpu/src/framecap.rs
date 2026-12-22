//! The layer's pictures-shown cap and frame pacing.
//!
//! `frame_cap` (settings.ini, F10's Display page; `LARP_FRAME_CAP`): `off`
//! (the default), `auto` (just
//! under the monitor's refresh, `refresh - refresh * refresh / 3600`: 240 Hz
//! 224, 144 Hz 138.24, 120 Hz 116, so a screen of variable refresh stays in
//! its range), or a number of pictures a second (30 to 360). The cap counts
//! what the screen shows: with frame generation the game's own frames are
//! held to the cap over the pictures shown for each. The presents are held
//! to it here ([`pace`]): sleep to 0.25 ms short of the time, then yield
//! (`LARP_SHORT_SPIN=0`: sleep to 1.5 ms short, then spin, as up to 1.2.4).
//! It holds with either frame pacing.
//!
//! `frame_pacing` (`LARP_FRAME_PACING`), 1.4 (owner: "smooth shouldn't be fps
//! limited and cap should be"):
//!
//! - `off` (the default since dilih-stable 1.4.1, owner): no frame-rate cap and
//!   no smoothing. The title's cap is put at [`UNCAPPED_FPS`] as with smooth,
//!   and each frame is presented as soon as it is ready.
//! - `cap`: the game's frames are held to the frame-rate cap (`frame_rate`:
//!   the title's own interval and the layer's frame clock, `crate::frame`, at
//!   even steps of it). What the benches run.
//! - `smooth` (the default from the 1.3 playtest to 1.4): no frame-rate cap. The title's cap is put at the
//!   highest it takes (`larp_hle::settings`, [`UNCAPPED_FPS`]), so the game
//!   runs as fast as it can, and only a frame that comes out clearly quicker
//!   than the game's last ones is held a little before its present
//!   ([`smooth_hold`]: to 0.92 of the median of the last 31 frames, by at most
//!   a tenth of that median). The median follows the game's own frame time
//!   (the pacing's waits taken off), so it comes down within half a second of
//!   a heavy scene and follows the game as it gets faster. Up to 1.3 smooth
//!   held every frame to about the slowest tenth of the last 120 (and 3 %
//!   more) under the frame-rate cap as well, so with room to spare it still
//!   held frames below the cap (#341), and it came down from a heavy scene
//!   over half a minute.
//!   Since rc8's pacing rework (owner, #433; `LARP_SMOOTH_CAP`, on by default): a
//!   `frame_rate` the player set (not default, and not the shipped 60 unless by
//!   `LARP_FRAME_RATE`) is given to the title with smooth
//!   too, so its own limiter holds the game at it and smooth's hold works under
//!   it (`larp_hle::settings`); left at default, smooth stays uncapped.
//!
//! Smooth pacing follows the frames the layer presents itself (no frame
//! generation, or Streamline's and Skodar's, whose pacing then spreads the
//! held frame's pictures); with the layer's own frame generation (NGX, FSR,
//! MVFG) its pacer spreads the pictures over the title's frame time itself
//! (`crate::dlssfg`) and only the pictures-shown cap holds here. Neither
//! frame generation needs a frame-rate cap: both measure the title's frames.
//!
//! From cuddlyblanket/larp-frontier (70710131f, 9eda4bcbe, 3e28436d7,
//! b5214a66d). Theirs gives the cap to Reflex's own limit where Reflex is
//! on; here the presents are always paced.
//! shortcut: no Reflex frame limit (it waits before the game's tick, no
//! latency added); give `cap_interval_us` to NVAPI/Streamline if the cap
//! leaves A/B tests with a latency cost.

use std::collections::VecDeque;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The monitor's refresh now (`crate::monitor`'s, else the primary one's),
/// Hz (0: not known).
fn refresh_hz() -> u32 {
    use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    let device: Option<Vec<u16>> = crate::monitor::chosen_device().map(|d| d.encode_utf16().chain(std::iter::once(0)).collect());
    let name = device.as_ref().map_or(windows::core::PCWSTR::null(), |d| windows::core::PCWSTR(d.as_ptr()));
    // SAFETY: a structure of the size it names; a NUL-ended device name, or
    // none: the primary display's current settings.
    let ok = unsafe { EnumDisplaySettingsW(name, ENUM_CURRENT_SETTINGS, &mut mode) };
    // (0 and 1 are "the hardware's default".)
    if ok.as_bool() && mode.dmDisplayFrequency > 1 { mode.dmDisplayFrequency } else { 0 }
}

/// `refresh - refresh * (refresh / 3600)`.
fn under_refresh(refresh: f64) -> f64 {
    refresh - refresh * (refresh / 3600.0)
}

/// What a `frame_cap` text asks for: `None` off, `Some(None)` auto, else a
/// number of pictures a second; `Err` for a text it does not take.
fn parse_cap(text: &str) -> Result<Option<Option<f64>>, ()> {
    match text.trim().to_ascii_lowercase().as_str() {
        "" | "off" | "0" | "none" => Ok(None),
        "auto" => Ok(Some(None)),
        n => match n.parse::<f64>() {
            Ok(cap) if (30.0..=360.0).contains(&cap) => Ok(Some(Some(cap))),
            _ => Err(()),
        },
    }
}

/// The settings file's choices (`larp_hle::settings`), given at its load,
/// before the first present; the variables win.
static ASKED_CAP: Mutex<Option<String>> = Mutex::new(None);
/// The file's `frame_pacing`: off by default since dilih-stable 1.4.1 (owner; smooth from the
/// 1.3 playtest to 1.4).
static ASKED_PACING: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(Pacing::Off as u8);

/// What `frame_pacing` asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pacing {
    /// The game's frames held to the frame-rate cap.
    Cap,
    /// No frame-rate cap; a frame clearly quicker than the last ones held a little.
    Smooth,
    /// No frame-rate cap and no smoothing.
    Off,
}

impl Pacing {
    /// `LARP_FRAME_PACING`'s text: `cap`, `off`, else smooth (any other text was smooth up to 1.4).
    fn of_env(text: &str) -> Pacing {
        match text.trim().to_ascii_lowercase().as_str() {
            "cap" => Pacing::Cap,
            "off" => Pacing::Off,
            _ => Pacing::Smooth,
        }
    }
}

/// The settings file's `frame_cap`, as its text (`None`: off).
pub fn ask_cap(text: Option<String>) {
    *ASKED_CAP.lock().unwrap_or_else(|e| e.into_inner()) = text;
}

/// The settings file's `frame_pacing`.
pub fn ask_pacing(pacing: Pacing) {
    ASKED_PACING.store(pacing as u8, Relaxed);
}

/// The cap in pictures shown a second (0: none), found once.
fn cap_fps() -> f64 {
    static CAP: OnceLock<f64> = OnceLock::new();
    *CAP.get_or_init(|| {
        let asked = dilih_core::env::var("LARP_FRAME_CAP")
            .ok()
            .or_else(|| ASKED_CAP.lock().unwrap_or_else(|e| e.into_inner()).clone())
            .unwrap_or_default();
        match parse_cap(&asked) {
            Ok(None) => 0.0,
            Ok(Some(None)) => match refresh_hz() {
                0 => {
                    tracing::warn!("frame cap: auto, but the monitor's refresh is not known; no cap");
                    0.0
                }
                hz => {
                    let cap = under_refresh(f64::from(hz));
                    tracing::info!(refresh_hz = hz, cap = format_args!("{cap:.2}"), "frame cap: auto, just under the monitor's refresh");
                    cap
                }
            },
            Ok(Some(Some(cap))) => {
                tracing::info!(cap, "frame cap: pictures shown a second");
                cap
            }
            Err(()) => {
                tracing::warn!(value = asked.trim(), "frame cap: off, auto or 30 to 360 (LARP_FRAME_CAP); no cap");
                0.0
            }
        }
    })
}

/// The frame-rate cap the title is given with smooth or no pacing (`larp_hle::settings`): the highest
/// `frame_rate` takes, so its frame clock never holds the game (`crate::frame`: 3.3 ms steps).
pub const UNCAPPED_FPS: u32 = 300;

/// The frame pacing asked for (`LARP_FRAME_PACING`, else the file's), read once.
pub fn pacing() -> Pacing {
    static PACING: OnceLock<Pacing> = OnceLock::new();
    *PACING.get_or_init(|| {
        let pacing = match dilih_core::env::var("LARP_FRAME_PACING") {
            Ok(v) => Pacing::of_env(&v),
            Err(_) => match ASKED_PACING.load(Relaxed) {
                0 => Pacing::Cap,
                1 => Pacing::Smooth,
                _ => Pacing::Off,
            },
        };
        match pacing {
            Pacing::Off => tracing::info!("frame pacing: off, no frame-rate cap and no smoothing"),
            Pacing::Smooth => {
                tracing::info!("frame pacing: smooth, no frame-rate cap; a frame clearly quicker than the last ones is held a little")
            }
            Pacing::Cap => tracing::info!("frame pacing: cap, the game's frames held to the frame-rate cap"),
        }
        pacing
    })
}

/// Whether the title's frame-rate cap is left unused (pacing off or smooth): then it is put at
/// [`UNCAPPED_FPS`] (`larp_hle::settings`).
pub fn uncapped() -> bool {
    pacing() != Pacing::Cap
}

/// The pictures the screen shows for each of the game's frames now.
fn shown_each() -> u32 {
    if crate::dlssfg::running().is_some() { crate::dlssfg::generated_each() + 1 } else { 1 }
}

/// The pictures-shown cap's least time between the game's frames, microseconds (0: none), for a
/// cap of `cap` pictures a second (0: none) and `shown_each` pictures a frame. Smooth pacing adds
/// none: it never waits for an interval.
fn cap_interval_us(cap: f64, shown_each: u32) -> u32 {
    if cap <= 0.0 { 0 } else { (1_000_000.0 * f64::from(shown_each.max(1)) / cap).round() as u32 }
}

/// When the present after one due at `next` (none yet) may go, `now`, at
/// steps of `step`: at `next`, or now where that is past by more than a
/// step (a load, a hitch: the steps start again from now). The next one is
/// due a step after it, so the presents come at even steps of the cap.
fn cap_due(next: Option<Instant>, now: Instant, step: Duration) -> Instant {
    match next {
        Some(due) if due + step > now => due,
        _ => now,
    }
}

/// Smooth pacing: the frames it looks at, the game's last [`SMOOTH_FRAMES`].
const SMOOTH_FRAMES: usize = 31;
/// Smooth pacing holds nothing before it has this many frames.
const SMOOTH_FIRST: usize = 8;
/// A frame quicker than this part of the median is held, to it.
const SMOOTH_TO: f64 = 0.92;
/// The most a frame is held, as a part of the median.
const SMOOTH_MOST: f64 = 0.10;
/// Frames slower than this (loads, hitches) are left out, microseconds.
const SMOOTH_LOAD_US: u32 = 250_000;

/// How long smooth pacing holds a frame the game made in `own` microseconds
/// (its waits taken off), the median of its last frames being `median`: up
/// to [`SMOOTH_TO`] of the median where the frame is quicker, by at most
/// [`SMOOTH_MOST`] of it; else nothing.
fn smooth_hold(own: u32, median: u32) -> u32 {
    let to = (f64::from(median) * SMOOTH_TO) as u32;
    let most = (f64::from(median) * SMOOTH_MOST) as u32;
    to.saturating_sub(own).min(most)
}

/// Smooth pacing's look at the game's last frames.
struct Smoother {
    /// The game's own time of its last frames, microseconds, oldest first.
    recent: VecDeque<u32>,
}

impl Smoother {
    const fn new() -> Smoother {
        Smoother { recent: VecDeque::new() }
    }

    /// The median of the last frames (`None`: too few yet).
    fn median(&self) -> Option<u32> {
        if self.recent.len() < SMOOTH_FIRST {
            return None;
        }
        let mut sorted: Vec<u32> = self.recent.iter().copied().collect();
        sorted.sort_unstable();
        Some(sorted[sorted.len() / 2])
    }

    /// The game made a frame in `own` microseconds: how long to hold its
    /// present ([`smooth_hold`] against the frames before it), microseconds.
    fn frame(&mut self, own: u32) -> u32 {
        let hold = self.median().map_or(0, |median| smooth_hold(own, median));
        if own <= SMOOTH_LOAD_US {
            if self.recent.len() == SMOOTH_FRAMES {
                self.recent.pop_front();
            }
            self.recent.push_back(own);
        }
        hold
    }
}

/// The time [`pace`] waited since the game's last frame, microseconds: taken off
/// that frame's time, so smooth pacing follows the game's own frame time and not
/// its own holds (measuring them ratcheted the 1.2.4 limit up to the 20 fps floor,
/// with or without frame generation: a player's report on 1.2.4.2).
static WAITED_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Waits until `due` (from `now`), counted in [`WAITED_US`].
fn wait(due: Instant, now: Instant) {
    if due <= now {
        return;
    }
    if crate::perf_flags::short_spin() {
        crate::perf_flags::wait_until(due);
    } else {
        let coarse = Duration::from_micros(1500);
        if due - now > coarse {
            std::thread::sleep(due - now - coarse);
        }
        while Instant::now() < due {
            std::hint::spin_loop();
        }
    }
    WAITED_US.fetch_add(Instant::now().saturating_duration_since(now).as_micros().min(u128::from(u32::MAX)) as u64, Relaxed);
}

/// Before a present: holds it as smooth pacing and the pictures-shown cap ask.
/// `all_pictures`: the present is all of a game frame's pictures
/// (Streamline's or Skodar's swap chain with frame generation), else one
/// picture. `game_frame`: the present ends one of the game's frames (the
/// layer's own present of it, not a generated picture's).
pub(crate) fn pace(all_pictures: bool, game_frame: bool) {
    let smooth = game_frame && pacing() == Pacing::Smooth;
    let cap = cap_fps();
    if cap <= 0.0 && !smooth {
        return;
    }
    let _zone = larp_tracy::zone!("frame cap: wait");
    if smooth {
        static LAST_GAME: Mutex<Option<Instant>> = Mutex::new(None);
        static SMOOTHER: Mutex<Smoother> = Mutex::new(Smoother::new());
        let now = Instant::now();
        let waited = Duration::from_micros(WAITED_US.swap(0, Relaxed));
        if let Some(last) = LAST_GAME.lock().unwrap_or_else(|e| e.into_inner()).replace(now) {
            let own = (now - last).saturating_sub(waited).as_micros().min(u128::from(u32::MAX)) as u32;
            let hold = SMOOTHER.lock().unwrap_or_else(|e| e.into_inner()).frame(own);
            if hold > 0 {
                wait(now + Duration::from_micros(u64::from(hold)), now);
            }
        }
    }
    let each = shown_each();
    let frame = cap_interval_us(cap, each);
    let interval = u64::from(if all_pictures { frame } else { frame / each.max(1) });
    if interval == 0 {
        return;
    }
    static NEXT: Mutex<Option<Instant>> = Mutex::new(None);
    let mut next = NEXT.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let step = Duration::from_micros(interval);
    let due = cap_due(*next, now, step);
    wait(due, now);
    *next = Some(due + step);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_is_just_under_the_refresh() {
        assert!((under_refresh(240.0) - 224.0).abs() < 1e-9);
        assert!((under_refresh(144.0) - 138.24).abs() < 1e-9);
        assert!((under_refresh(120.0) - 116.0).abs() < 1e-9);
        assert!((under_refresh(60.0) - 59.0).abs() < 1e-9);
    }

    #[test]
    fn pacing_texts() {
        assert_eq!(Pacing::of_env("cap"), Pacing::Cap);
        assert_eq!(Pacing::of_env(" Off "), Pacing::Off);
        assert_eq!(Pacing::of_env("smooth"), Pacing::Smooth);
        assert_eq!(Pacing::of_env("1"), Pacing::Smooth, "any other text: smooth, as up to 1.4");
        assert_eq!(ASKED_PACING.load(Relaxed), Pacing::Off as u8, "off by default");
    }

    #[test]
    fn cap_texts() {
        assert_eq!(parse_cap("off"), Ok(None));
        assert_eq!(parse_cap(""), Ok(None));
        assert_eq!(parse_cap(" Auto "), Ok(Some(None)));
        assert_eq!(parse_cap("141"), Ok(Some(Some(141.0))));
        assert_eq!(parse_cap("10"), Err(()));
        assert_eq!(parse_cap("fast"), Err(()));
    }

    /// The holds smooth pacing gives a fresh run of frames of these own times, microseconds.
    fn holds(frames: impl IntoIterator<Item = u32>) -> Vec<u32> {
        let mut s = Smoother::new();
        frames.into_iter().map(|own| s.frame(own)).collect()
    }

    /// `n` frame times around `mean` microseconds, up to `spread` of it either way (a fixed
    /// pseudo-random series).
    fn uneven(n: usize, mean: u32, spread: f64) -> Vec<u32> {
        let mut x: u64 = 0x2545_f491_4f6c_dd1d;
        (0..n)
            .map(|_| {
                x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                let u = (x >> 11) as f64 / (1u64 << 53) as f64;
                (f64::from(mean) * (1.0 + spread * (2.0 * u - 1.0))) as u32
            })
            .collect()
    }

    #[test]
    fn smooth_never_waits_for_a_cap_interval() {
        // Even frames at any rate: nothing held, so nothing holds them at 30, 40 or 60
        // (#341: with room to spare, 1.3's smooth held frames below a cap of 30).
        for us in [4_000, 7_000, 10_000, 16_667, 22_000, 25_000, 33_333, 48_000] {
            assert!(holds(std::iter::repeat_n(us, 300)).iter().all(|&h| h == 0), "{us}");
        }
        // Frames 3 % either way are not held either.
        for mean in [8_000, 12_000, 22_000] {
            assert!(holds(uneven(600, mean, 0.035)).iter().all(|&h| h == 0), "{mean}");
        }
        // Uneven frames at 45 fps (16 to 31 ms): a held frame comes out at most at 0.92 of the
        // median (of frames of 31 ms at most), never at the 33.3 ms of a cap of 30.
        let frames = uneven(600, 22_000, 0.4);
        let held = holds(frames.iter().copied());
        assert!(held.iter().any(|&h| h > 0));
        assert!(frames.iter().zip(&held).filter(|(_, h)| **h > 0).all(|(f, h)| f + h <= 30_800 * 92 / 100));
    }

    #[test]
    fn smooth_holds_little() {
        // A frame much quicker than the median: held a tenth of the median at most.
        assert_eq!(smooth_hold(1_000, 20_000), 2_000);
        // A little quicker: to 0.92 of the median.
        assert_eq!(smooth_hold(18_000, 20_000), 400);
        // Within 8 % of it, or slower: nothing.
        assert_eq!(smooth_hold(18_400, 20_000), 0);
        assert_eq!(smooth_hold(19_000, 20_000), 0);
        assert_eq!(smooth_hold(40_000, 20_000), 0);
        // Nothing before it has seen a few frames.
        assert!(holds([20_000; SMOOTH_FIRST].into_iter().chain([1_000])).iter().take(SMOOTH_FIRST).all(|&h| h == 0));
        // Very uneven frames (10 to 30 ms): each hold within a tenth of the median, a few %
        // of the time in all.
        let frames = uneven(2_000, 20_000, 0.5);
        let held = holds(frames.iter().copied());
        assert!(held.iter().all(|&h| h <= 3_000), "{:?}", held.iter().max());
        let cost = held.iter().map(|&h| f64::from(h)).sum::<f64>() / frames.iter().map(|&f| f64::from(f)).sum::<f64>();
        assert!(cost < 0.05, "{cost}");
        // Steady frames, 10 % either way: held well under 1 % of the time.
        let frames = uneven(2_000, 16_667, 0.1);
        let held = holds(frames.iter().copied());
        let cost = held.iter().map(|&h| f64::from(h)).sum::<f64>() / frames.iter().map(|&f| f64::from(f)).sum::<f64>();
        assert!(cost < 0.01, "{cost}");
        // A load or hitch (over 250 ms) is left out of the median.
        let mut s = Smoother::new();
        for _ in 0..SMOOTH_FRAMES {
            s.frame(20_000);
        }
        s.frame(900_000);
        assert_eq!(s.median(), Some(20_000));
    }

    #[test]
    fn smooth_comes_down_within_half_a_second_of_a_heavy_scene() {
        // A menu at 48 ms, then the world at 16 ms: held a tenth of 48 ms for at most 16
        // frames (a third of a second), then not at all (1.3: ~48 ms for ~30 s).
        let held = holds(std::iter::repeat_n(48_000, 300).chain(std::iter::repeat_n(16_000, 300)));
        let after = &held[300..];
        assert!(after[..SMOOTH_FRAMES / 2 + 1].iter().all(|&h| h <= 4_800), "{after:?}");
        assert!(after[SMOOTH_FRAMES / 2 + 1..].iter().all(|&h| h == 0), "{after:?}");
        // Over those 300 frames, under 2 % of their time.
        let held_us: u32 = after.iter().sum();
        assert!(held_us < after.len() as u32 * 16_000 / 50, "{held_us}");
    }

    #[test]
    fn smooth_follows_the_game_as_it_gets_faster() {
        let mut s = Smoother::new();
        for _ in 0..100 {
            s.frame(20_000);
        }
        for _ in 0..=SMOOTH_FRAMES / 2 {
            s.frame(10_000);
        }
        assert_eq!(s.median(), Some(10_000));
        // Speeding up half a percent every frame (30 ms to 10 ms over 220 frames): the median
        // stays within a few frames of the game, and nothing is held.
        let mut s = Smoother::new();
        let mut us = 30_000.0f64;
        while us > 10_000.0 {
            assert_eq!(s.frame(us as u32), 0, "{us}");
            us *= 0.995;
        }
        assert!(s.median().is_some_and(|m| f64::from(m) < us * 1.1), "{:?} {us}", s.median());
    }

    #[test]
    fn cap_holds_its_interval() {
        assert_eq!(cap_interval_us(60.0, 1), 16_667);
        assert_eq!(cap_interval_us(30.0, 1), 33_333);
        // With frame generation the game's frames over the pictures shown for each.
        assert_eq!(cap_interval_us(60.0, 2), 33_333);
        assert_eq!(cap_interval_us(0.0, 2), 0);
        // A game far quicker than the cap: the presents go at even steps of it.
        let step = Duration::from_micros(16_667);
        let t0 = Instant::now();
        let mut next = None;
        let mut now = t0;
        let mut dues = Vec::new();
        for _ in 0..10 {
            let due = cap_due(next, now, step);
            dues.push(due);
            next = Some(due + step);
            // The present waited until `due`; the game's next frame is ready 2 ms later.
            now = due.max(now) + Duration::from_millis(2);
        }
        for (n, due) in dues.iter().enumerate() {
            assert_eq!(*due, t0 + step * n as u32);
        }
        // A frame a little late: it goes at once (its time is past) and the steps keep their place.
        let late = t0 + step * 10 + Duration::from_millis(5);
        assert_eq!(cap_due(next, late, step), t0 + step * 10);
        // Behind by more than a step (a load): from now.
        let loaded = t0 + step * 30;
        assert_eq!(cap_due(next, loaded, step), loaded);
    }
}

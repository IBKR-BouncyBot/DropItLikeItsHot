//! From native-truekeys (Night6767's fork of FiveNine/truekeys, MIT; github.com/Night6767/native-truekeys),
//! adapted to larp frontier's tree.
//!
//! Native keyboard and mouse (`apps/larp` `native_input`, `LARP_NATIVE_INPUT=1`):
//! shared state between `apps/larp`'s `native_input` module and `larp-hle`'s
//! `gameinput` / `mouselook` hooks so keys and mouse clicks reach the game
//! natively instead of through the stand-in gamepad.

// Ported whole: some of its parts (research reports, a pad fallback) are not called here.
#![allow(dead_code)]

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, PoisonError};

/// GameInput pad buttons now read natively from their keys, plus the bits
/// below.
pub static NATIVE_BUTTONS: AtomicU32 = AtomicU32::new(0);
/// Left trigger, right trigger (the mouse buttons native), left stick (WASD native).
pub const NATIVE_LT: u32 = 0x1_0000;
pub const NATIVE_RT: u32 = 0x2_0000;
pub const NATIVE_LEFT_STICK: u32 = 0x4_0000;

static DX: AtomicI32 = AtomicI32::new(0);
static DY: AtomicI32 = AtomicI32::new(0);
static TL_DX: AtomicI32 = AtomicI32::new(0);
static TL_DY: AtomicI32 = AtomicI32::new(0);
static TL_WHEEL: AtomicI32 = AtomicI32::new(0);
static MENU_SCROLL: AtomicI32 = AtomicI32::new(0);
static WHEEL_HELD: AtomicBool = AtomicBool::new(false);
static WHEEL: Mutex<(f32, f32)> = Mutex::new((0.0, 0.0));

/// Native input is on (`LARP_NATIVE_INPUT=1`): the keyboard's stand-in pad is
/// then off entirely (no key or click presses a pretend controller button), so
/// what native input misses shows as missing.
pub fn enabled() -> bool {
    static ON: LazyLock<bool> =
        LazyLock::new(|| dilih_core::switch::on("LARP_NATIVE_INPUT"));
    *ON
}

/// A controller and the keyboard and mouse play together (`LARP_MIX_INPUTS`, on; issue #402): with
/// mouse and keyboard on, a pad's buttons, triggers and sticks all still reach the game. Off (`0`):
/// as 1.5 RC7 (at most 64 key-and-pad sources, the mouse's pointing over a pushed pad stick).
pub fn mix_inputs() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| dilih_core::switch::on("LARP_MIX_INPUTS"));
    *ON
}

/// With [`mix_inputs`]: a pushed pad stick (`pad`, past its dead zone: [`pad_stick`]'s) over the
/// mouse's pointing or a stick of the keys (`other`); a pad at rest leaves `other` as it is.
pub fn pad_over(pad: [f32; 2], other: [f32; 2]) -> [f32; 2] {
    if pad == [0.0; 2] { other } else { pad }
}

/// The mouse camera goes through the game's look actions (`LARP_NATIVE_CAMERA=1`); `mouselook` then
/// only observes and disables the game's look acceleration. Off by default again (8 Dec): the
/// frame generation flicker it was made for came from smooth frame pacing, not the 1:1 look, and
/// the 1:1 look feels better.
pub fn native_camera() -> bool {
    static ON: LazyLock<bool> =
        LazyLock::new(|| dilih_core::switch::on("LARP_NATIVE_CAMERA"));
    *ON
}

/// The mouse's look speed set in F10 (Bindings, f32 bits; 0: the start's, bindings.ini's).
static LOOK_SPEED: AtomicU32 = AtomicU32::new(0);

/// The look speed F10 set this run, if it did.
pub fn look_speed() -> Option<f32> {
    let v = f32::from_bits(LOOK_SPEED.load(Relaxed));
    (v > 0.0).then_some(v)
}

/// F10 sets the look speed (a multiplier, 1.000 the default): at once, for both cameras.
pub fn set_look_speed(v: f32) {
    LOOK_SPEED.store(v.to_bits(), Relaxed);
    crate::mouselook::set_sensitivity_multiplier(v);
}

/// Whether the mouse fed the camera anything at its last feed (native camera), for the turn cap's
/// check that the look block holds a turn, not a heading (`crate::mouselook`).
static FED_DX: AtomicI32 = AtomicI32::new(0);
static FED_DY: AtomicI32 = AtomicI32::new(0);

/// The mouse counts the native camera fed at its last feed.
pub fn note_fed(dx: i32, dy: i32) {
    FED_DX.store(dx, Relaxed);
    FED_DY.store(dy, Relaxed);
}

pub(crate) fn fed() -> bool {
    FED_DX.load(Relaxed) != 0 || FED_DY.load(Relaxed) != 0
}

/// The share `part` (0 to 1) of the last feed that the turn cap held back, given to the next
/// feeds: a fast flick turns the whole way, spread over frames, instead of being cut short.
#[allow(dead_code)] // the turn cap no longer carries (absolute since 9 Dec)
pub(crate) fn carry(part: f32) {
    let part = part.clamp(0.0, 1.0);
    let dx = (FED_DX.load(Relaxed) as f32 * part).round() as i32;
    let dy = (FED_DY.load(Relaxed) as f32 * part).round() as i32;
    DX.fetch_add(dx, Relaxed);
    DY.fetch_add(dy, Relaxed);
}

/// Called from `mouselook` on every relative `WM_INPUT` mouse packet.
pub(crate) fn on_raw_motion(dx: i32, dy: i32, captured: bool) {
    TL_DX.fetch_add(dx, Relaxed);
    TL_DY.fetch_add(dy, Relaxed);
    if captured {
        DX.fetch_add(dx, Relaxed);
        DY.fetch_add(dy, Relaxed);
    }
}

/// Called from `gameinput::mnk` on `WM_MOUSEWHEEL` (both captured and in menus).
pub(crate) fn on_wheel(delta: i32) {
    TL_WHEEL.fetch_add(delta, Relaxed);
    MENU_SCROLL.fetch_add(delta, Relaxed);
}

/// The weapon wheel's pointing from the mouse while `held` (unit length);
/// `None` when not held or the mouse is not captured.
pub fn wheel(held: bool) -> Option<(f32, f32)> {
    if !mouse_captured() {
        WHEEL_HELD.store(false, Relaxed);
        return None;
    }
    let was = WHEEL_HELD.swap(held, Relaxed);
    held.then(|| {
        let mut at = WHEEL.lock().unwrap_or_else(PoisonError::into_inner);
        if !was {
            *at = (0.0, 0.0);
            DX.store(0, Relaxed);
            DY.store(0, Relaxed);
        }
        // An artificial stick that stays on its rim: the mouse turns it round (hot-wiring's
        // circles, the wheel's slots) and a move back toward the middle does not pull it back
        // through it, as the plain sum (clamped to the circle) did. It starts in the middle and
        // leaves it with the first clear move.
        let (dx, dy) = (DX.swap(0, Relaxed) as f32 / 120.0, -(DY.swap(0, Relaxed) as f32) / 120.0);
        let (x, y) = (at.0 + dx, at.1 + dy);
        let length = x.hypot(y);
        if at.0.hypot(at.1) < 0.999 && length < 0.05 {
            *at = (x, y);
            return *at;
        }
        if length > 0.0 {
            *at = (x / length, y / length);
        }
        *at
    })
}

/// Whether the game holds the mouse (play, not a menu): native mouse buttons
/// are fed only then; in menus the clicks stay the menu's.
pub fn mouse_captured() -> bool {
    crate::mouselook::captured()
}

/// Scroll wheel notches since the last call (up positive, 120 units per notch).
pub fn menu_scroll_notches() -> i32 {
    let mut d = MENU_SCROLL.load(Relaxed);
    loop {
        let notches = d / 120;
        if notches == 0 {
            return 0;
        }
        match MENU_SCROLL.compare_exchange(d, d - notches * 120, Relaxed, Relaxed) {
            Ok(_) => return notches,
            Err(now) => d = now,
        }
    }
}

/// Mouse counts since the last call for the native camera (0 in menus / while the
/// weapon wheel is held).
pub fn camera_delta() -> (i32, i32) {
    if !mouse_captured() || WHEEL_HELD.load(Relaxed) {
        return (0, 0);
    }
    (DX.swap(0, Relaxed), DY.swap(0, Relaxed))
}

/// Raw mouse counts and wheel delta since the last call (input timeline).
pub fn timeline_mouse() -> (i32, i32, i32) {
    (TL_DX.swap(0, Relaxed), TL_DY.swap(0, Relaxed), TL_WHEEL.swap(0, Relaxed))
}

/// The camera look block's processed heading / pitch at the last look call, and the count.
pub fn look_out() -> (f32, f32, u32) {
    crate::mouselook::look_out()
}

/// The camera look block the look function last filled (0 before the first call).
pub fn look_block() -> u64 {
    crate::mouselook::look_block()
}

/// The active look block's zoom scale (`block + 0x20`, ~1.0 on foot, ~0.5 in binoculars).
pub fn look_zoom() -> f32 {
    crate::mouselook::look_zoom()
}

// --- larp-dilih: the pads under native keyboard and mouse (controller support kept) ---
// Not in larp-frontier: frontier's native input gives the keys the pad entries' second sources, and with it
// on a pad's sticks (issue 240), R2 (1.3 RC4) and buttons whose entries took keys no longer reached the game.
// larp-dilih's fix from 1.3 carried over: `native_input` feeds these sources the pads' values too.

/// The host pads' sticks as the title gets them (left x, y, right x, y; + right, + up), from
/// `gameinput`'s poll. Native input's sources took the sticks' place in the game's mappings
/// (`native_input::patch_seconds`: movement, camera, menus, aircraft axes), so the pad's
/// sticks reach the game only through what `native_input` feeds those sources (issue 240:
/// before 1.3 nothing, and a controller's sticks did nothing with native input on).
static PAD_STICKS: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
/// The largest pad stick value offered to the game's sources since the last diagnostic line.
static PAD_FED_PEAK: AtomicU32 = AtomicU32::new(0);
/// A resting stick's drift stays below this (XInput's left dead zone, 7849 / 32767): the
/// game's own dead zone applied to the pad's source, not to these.
const PAD_DEAD_ZONE: f32 = 0.24;

pub(crate) fn set_pad_sticks(sticks: [f32; 4]) {
    for (slot, v) in PAD_STICKS.iter().zip(sticks) {
        slot.store(v.to_bits(), Relaxed);
    }
}

/// The mouse as the menus' right stick (`gameinput::mnk`, `LARP_MENU_STICK_MOUSE`; x, y, + right,
/// + up), at rest while it is not.
static MENU_STICK: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

pub(crate) fn set_menu_stick(stick: [f32; 2]) {
    for (slot, v) in MENU_STICK.iter().zip(stick) {
        slot.store(v.to_bits(), Relaxed);
    }
}

/// The host pads' left or right stick for native input's sources, in this game's signs
/// (+ right, + down), past a radial dead zone; at rest with `LARP_NATIVE_PAD_STICKS=0`. The right
/// one has the menus' mouse stick added (`LARP_MENU_STICK_MOUSE`, after the dead zone: the mouse
/// has no drift).
pub fn pad_stick(right: bool) -> [f32; 2] {
    let menu = if right {
        let [x, y] = [0, 1].map(|i| f32::from_bits(MENU_STICK[i].load(Relaxed)));
        [x, -y]
    } else {
        [0.0; 2]
    };
    let stick = pads_stick(right);
    if menu == [0.0; 2] {
        return stick;
    }
    [(stick[0] + menu[0]).clamp(-1.0, 1.0), (stick[1] + menu[1]).clamp(-1.0, 1.0)]
}

fn pads_stick(right: bool) -> [f32; 2] {
    static ON: LazyLock<bool> = LazyLock::new(|| dilih_core::switch::on("LARP_NATIVE_PAD_STICKS"));
    if !*ON {
        return [0.0; 2];
    }
    let at = if right { 2 } else { 0 };
    let [x, y] = [at, at + 1].map(|i| f32::from_bits(PAD_STICKS[i].load(Relaxed)));
    let stick = dead_zone(x, -y);
    let peak = stick[0].abs().max(stick[1].abs());
    PAD_FED_PEAK.fetch_max(peak.to_bits(), Relaxed); // non-negative floats order as their bits
    stick
}

/// The peak [`pad_stick`] gave since the last call.
pub(crate) fn take_pad_fed_peak() -> f32 {
    f32::from_bits(PAD_FED_PEAK.swap(0, Relaxed))
}

/// The host pads' triggers (left, right; 0 to 1) as the title gets them, from `gameinput`'s poll.
/// Native input puts the mouse buttons into the game's trigger entries as their SECOND source
/// (`native_input::patch_seconds`: threshold and stage mappings, such as on-foot INPUT_ATTACK on
/// R2), and such an entry then stopped hearing the pad's own trigger (1.3 RC4 owner report: R2 did
/// not shoot on a DualShock 4 while L2, whose aim mapping only gets an entry added, aimed). That
/// second source now carries the pad's trigger too ([`pad_trigger`]).
static PAD_TRIGGERS: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
/// The largest pad trigger value offered to the game's sources since the last diagnostic line.
static PAD_TRIGGER_FED_PEAK: AtomicU32 = AtomicU32::new(0);
/// A resting trigger's noise stays below this.
const TRIGGER_DEAD_ZONE: f32 = 0.05;

pub(crate) fn set_pad_triggers(triggers: [f32; 2]) {
    for (slot, v) in PAD_TRIGGERS.iter().zip(triggers) {
        slot.store(v.to_bits(), Relaxed);
    }
}

/// The host pads' left or right trigger for native input's sources (0 to 1, a resting trigger's
/// noise 0); 0 with `LARP_NATIVE_PAD_TRIGGERS=0`.
pub fn pad_trigger(right: bool) -> f32 {
    static ON: LazyLock<bool> = LazyLock::new(|| dilih_core::switch::on("LARP_NATIVE_PAD_TRIGGERS"));
    if !*ON {
        return 0.0;
    }
    let v = f32::from_bits(PAD_TRIGGERS[usize::from(right)].load(Relaxed));
    let v = if v.is_nan() || v < TRIGGER_DEAD_ZONE { 0.0 } else { v.min(1.0) };
    PAD_TRIGGER_FED_PEAK.fetch_max(v.to_bits(), Relaxed); // non-negative floats order as their bits
    v
}

/// The peak [`pad_trigger`] gave since the last call.
pub(crate) fn take_pad_trigger_fed_peak() -> f32 {
    f32::from_bits(PAD_TRIGGER_FED_PEAK.swap(0, Relaxed))
}

/// The title's pad buttons (GameInput bits: the host pads' and the stand-in's), from `gameinput`'s poll. Native
/// input puts an action's keys into the game's pad button entries as their SECOND source
/// (`native_input::button_combo_source`), as it did the mouse buttons into the triggers' (1.3 RC4: such an entry
/// no longer heard the pad's R2); that second source carries the pad's button too.
static PAD_BUTTONS: AtomicU32 = AtomicU32::new(0);

pub(crate) fn set_pad_buttons(buttons: u32) {
    PAD_BUTTONS.store(buttons, Relaxed);
}

/// Whether the title's pad holds `bit`; never with `LARP_NATIVE_PAD_BUTTONS=0`.
pub fn pad_button(bit: u32) -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| dilih_core::switch::on("LARP_NATIVE_PAD_BUTTONS"));
    *ON && PAD_BUTTONS.load(Relaxed) & bit != 0
}

/// A radial dead zone, the rest scaled back to 0..1 (direction kept).
fn dead_zone(x: f32, y: f32) -> [f32; 2] {
    let r = x.hypot(y);
    if r.is_nan() || r <= PAD_DEAD_ZONE {
        return [0.0; 2];
    }
    let k = ((r - PAD_DEAD_ZONE) / (1.0 - PAD_DEAD_ZONE)).min(1.0) / r;
    [x * k, y * k]
}

#[cfg(test)]
mod pad_stick_tests {
    #[test]
    fn drift_is_rest_and_a_full_push_stays_full() {
        assert_eq!(super::dead_zone(0.2, -0.1), [0.0, 0.0]);
        assert_eq!(super::dead_zone(1.0, 0.0), [1.0, 0.0]);
        let [x, y] = super::dead_zone(0.0, -0.62);
        assert!(x == 0.0 && (y + 0.5).abs() < 1e-6, "half way past the dead zone, sign kept: {y}");
        super::set_pad_sticks([0.0, 1.0, 0.0, 0.0]);
        assert_eq!(super::pad_stick(false), [0.0, -1.0], "pushed up is - in the game's signs");
        assert_eq!(super::pad_stick(true), [0.0, 0.0]);
        // The menus' mouse stick (+ up) joins the right stick in the game's signs (+ down).
        super::set_menu_stick([0.5, 0.5]);
        assert_eq!(super::pad_stick(true), [0.5, -0.5]);
        assert_eq!(super::pad_stick(false), [0.0, -1.0], "the left stick is the pad's alone");
        super::set_menu_stick([0.0; 2]);
        assert_eq!(super::pad_stick(true), [0.0, 0.0]);
        assert_eq!(super::take_pad_fed_peak(), 1.0);
    }

    #[test]
    fn a_pushed_pad_stick_wins_over_the_mouse_and_a_resting_one_never_does() {
        let mouse = [0.6, -0.8];
        assert_eq!(super::pad_over([0.0; 2], mouse), mouse, "a pad at rest: the mouse's pointing stays");
        assert_eq!(super::pad_over([-0.3, 0.0], mouse), [-0.3, 0.0], "a pushed pad: the pad's");
        assert_eq!(super::pad_over([0.0; 2], [0.0; 2]), [0.0; 2]);
        // pad_stick's dead zone is what makes a resting stick read [0, 0].
        assert_eq!(super::dead_zone(0.1, -0.15), [0.0; 2]);
    }

    #[test]
    fn a_pad_trigger_is_offered_past_its_noise() {
        super::set_pad_triggers([0.02, 0.8]);
        assert_eq!(super::pad_trigger(false), 0.0, "a resting trigger's noise is rest");
        assert_eq!(super::pad_trigger(true), 0.8);
        assert_eq!(super::take_pad_trigger_fed_peak(), 0.8);
        super::set_pad_triggers([0.0, 0.0]);
        assert_eq!(super::pad_trigger(true), 0.0);
    }
}

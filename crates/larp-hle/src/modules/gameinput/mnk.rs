//! Mouse and keyboard as a pad, from `bindings.ini` (`LARP_MNK_BINDINGS`,
//! the file's path; unset or a file that does not read: off). Ported from
//! Darner's `mnk.rs` (v2026.12.04.01): keys and mouse buttons press the
//! pad's buttons, triggers and left stick as the file binds them; the
//! mouse's motion is the right stick (the cursor kept at the window's
//! centre and hidden while the game window has the focus); each wheel notch
//! is a short press of `WheelUp` or `WheelDown`.
//!
//! Keys are read from the keyboard state the poll already has, so the F10
//! menu, which takes the keys while open, takes these too; the mouse's look
//! rests while it is open.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

use super::menumouse::UiMode;
use crate::vehicle::Seat;
use super::{
    A, B, DOWN, KeyState, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER, RIGHT_STICK, UP,
    VIEW, X, Y,
};

/// The settings menu (F10) takes the input: the mouse rests and the cursor
/// is left free. Set by the poll (`menu_input`).
pub(super) static MENU_OPEN: AtomicBool = AtomicBool::new(false);

/// Whether `vk` names a mouse button (`Mouse1`..`Mouse5` are the virtual
/// keys 1, 2, 4, 5 and 6).
fn is_mouse_button(vk: u8) -> bool {
    matches!(vk, 1..=6)
}

/// The mouse buttons the window's message loop has seen down, a bit per
/// virtual key: a press the 8 ms poll races with is still seen, and a
/// release is the real button-up.
static LATCHED: AtomicU32 = AtomicU32::new(0);

fn latched(vk: u8) -> bool {
    LATCHED.load(Relaxed) & (1 << vk) != 0
}

/// Forgets every button: the focus is gone, so no button-up is coming.
pub(crate) fn forget_buttons() {
    LATCHED.store(0, Relaxed);
}

/// A mouse message from the window's loop. Returns whether it was a button's.
pub(crate) fn note_button(message: u32, wparam: usize) -> bool {
    let (vk, held) = match message {
        wm::WM_LBUTTONDOWN => (1u8, true),
        wm::WM_LBUTTONUP => (1u8, false),
        wm::WM_RBUTTONDOWN => (2, true),
        wm::WM_RBUTTONUP => (2, false),
        wm::WM_MBUTTONDOWN => (4, true),
        wm::WM_MBUTTONUP => (4, false),
        // The high word of `wparam`: XBUTTON1 is Mouse4, XBUTTON2 Mouse5.
        wm::WM_XBUTTONDOWN | wm::WM_XBUTTONUP => {
            let which = ((wparam >> 16) & 0xffff) as u16;
            (if which == 2 { 6 } else { 5 }, message == wm::WM_XBUTTONDOWN)
        }
        _ => return false,
    };
    if held {
        LATCHED.fetch_or(1 << vk, Relaxed);
    } else {
        LATCHED.fetch_and(!(1 << vk), Relaxed);
    }
    true
}

const BUTTONS: &[(&str, u32)] = &[
    ("A", A),
    ("B", B),
    ("X", X),
    ("Y", Y),
    ("LB", LEFT_SHOULDER),
    ("RB", RIGHT_SHOULDER),
    ("LS", LEFT_STICK),
    ("RS", RIGHT_STICK),
    ("Menu", MENU),
    ("View", VIEW),
    ("DpadUp", UP),
    ("DpadDown", DOWN),
    ("DpadLeft", LEFT),
    ("DpadRight", RIGHT),
];
/// The triggers, the left stick's four ways and the right stick's (look,
/// beside the mouse).
const AXES: [&str; 10] =
    ["LT", "RT", "MoveLeft", "MoveRight", "MoveDown", "MoveUp", "LookLeft", "LookRight", "LookDown", "LookUp"];

/// The wheel as two pseudo virtual keys (0x0E and 0x0F are unassigned).
const WHEEL_UP: u8 = 0x0E;
const WHEEL_DOWN: u8 = 0x0F;
/// One notch, as `WM_MOUSEWHEEL` counts.
const WHEEL_DELTA: i32 = 120;
/// A notch presses its key this long, then lets go this long.
const WHEEL_PULSE_MS: u64 = 70;
const WHEEL_GAP_MS: u64 = 40;
/// Notches waiting, at most.
const WHEEL_QUEUE_MAX: usize = 16;

/// Wheel deltas as presses: each whole notch one short press, one after
/// another.
#[derive(Default)]
struct Wheel {
    /// Delta short of a whole notch.
    rest: i32,
    queue: VecDeque<u8>,
    /// The key being pressed, and until when (ms).
    now: Option<(u8, u64)>,
    /// No new press before this (ms).
    free_at: u64,
}

impl Wheel {
    /// A delta (positive: up); a turn the other way drops what was left.
    fn scroll(&mut self, delta: i32) {
        if delta != 0 && self.rest != 0 && (delta < 0) != (self.rest < 0) {
            self.rest = 0;
        }
        self.rest = self.rest.saturating_add(delta);
        let key = if self.rest > 0 { WHEEL_UP } else { WHEEL_DOWN };
        let n = (self.rest / WHEEL_DELTA).unsigned_abs() as usize;
        self.rest %= WHEEL_DELTA;
        for _ in 0..n {
            if self.queue.len() < WHEEL_QUEUE_MAX {
                self.queue.push_back(key);
            }
        }
    }

    /// The pseudo key pressed at `ms`, if any.
    fn poll(&mut self, ms: u64) -> Option<u8> {
        if let Some((key, until)) = self.now {
            if ms < until {
                return Some(key);
            }
            self.now = None;
            self.free_at = until + WHEEL_GAP_MS;
        }
        if ms >= self.free_at
            && let Some(key) = self.queue.pop_front()
        {
            self.now = Some((key, ms + WHEEL_PULSE_MS));
            return Some(key);
        }
        None
    }
}

fn wheel() -> MutexGuard<'static, Wheel> {
    static WHEEL: OnceLock<Mutex<Wheel>> = OnceLock::new();
    WHEEL.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// A `WM_MOUSEWHEEL` delta from the window procedure: counted while mouse
/// and keyboard is on, the window has the focus and F10 is closed.
pub(crate) fn wheel_scroll(hwnd: HWND, delta: i32) {
    if enabled() && !MENU_OPEN.load(Relaxed) && !larp_gpu::cursor_free() && unsafe { wm::GetForegroundWindow() } == hwnd {
        wheel().scroll(delta);
    }
}

/// The native look's settings (`crate::mouselook`): `NativeAim` (1, or 0
/// for the right stick only), `AimSensitivity` (radians per mouse count,
/// unset: 0.0015), `InvertY` (0 or 1) and `MenuMouse` (1, or 0 for the
/// pad's way on menus and the map).
#[derive(Clone, Copy, Debug)]
pub(crate) struct AimSettings {
    pub native: bool,
    pub sensitivity: Option<f32>,
    pub invert_y: bool,
    pub menus: bool,
}

impl Default for AimSettings {
    fn default() -> Self {
        Self { native: true, sensitivity: None, invert_y: false, menus: true }
    }
}

/// The native look's settings; `None` while mouse and keyboard is off.
pub(crate) fn aim_settings() -> Option<AimSettings> {
    config().map(|b| b.aim)
}

fn flag(input: &str) -> Option<bool> {
    match input.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

struct Bindings {
    buttons: Vec<(u8, u32)>,
    /// The keys that hold the pad's shoulder (LB, RB) on the title's menus under native input
    /// ([`menu_shoulders`]): the `LB` / `RB` lines' and the tab actions' by name.
    shoulders: Vec<(u8, u32)>,
    axes: [Vec<u8>; 10],
    sensitivity: f32,
    /// Keys that sprint: the left stick clicked as the player starts moving with one held.
    sprint: Vec<u8>,
    sprint_mode: SprintMode,
    /// Keys that, while held, make the mouse a stick (`StickMouse`): for the title's stick
    /// gestures (hot-wiring and hijacking a car turn both sticks in circles), which the 1:1
    /// look cannot give. The mouse is then the right stick, and the left stick too
    /// (`StickMouseBoth`, on) while no move key is held.
    stick_mouse: Vec<u8>,
    stick_both: bool,
    /// Some line binds Alt (either side): Alt is then not free for the menus' stick
    /// (`LARP_MENU_STICK_MOUSE`), whose key it is when no `StickMouse` key is bound.
    alt_bound: bool,
    aim: AimSettings,
    /// The lines that did not read (`line N: text`), left out.
    skipped: Vec<String>,
    /// `VehicleKeys` (1, or 0 for the bindings as they are everywhere): in
    /// the driver's seat the move keys are the throttle and brake and the
    /// mouse's trigger keys the shoulders; flying, the look keys pitch and
    /// roll and the side keys yaw ([`seat_pad`]).
    vehicle_keys: bool,
}

fn key(name: &str) -> Option<u8> {
    let name = name.trim().to_ascii_uppercase();
    if name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric() {
        return Some(name.as_bytes()[0]);
    }
    if let Some(hex) = name.strip_prefix("0X") {
        return u8::from_str_radix(hex, 16).ok().filter(|v| *v > 0 && *v < 255);
    }
    // F1 to F24 (0x70..), and the number pad's digits (0x60..), as the launcher records them.
    if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=24).contains(n)) {
        return Some(0x6F + n);
    }
    if let Some(n) = name.strip_prefix("NUM").and_then(|n| n.parse::<u8>().ok()).filter(|n| *n <= 9) {
        return Some(0x60 + n);
    }
    Some(match name.as_str() {
        "MOUSE1" => 1,
        "MOUSE2" => 2,
        "MOUSE3" => 4,
        "MOUSE4" => 5,
        "MOUSE5" => 6,
        "WHEELUP" => WHEEL_UP,
        "WHEELDOWN" => WHEEL_DOWN,
        "BACKSPACE" => 8,
        "TAB" => 9,
        "ENTER" => 13,
        "SHIFT" => 16,
        "CTRL" => 17,
        "ALT" => 18,
        "ESC" => 27,
        "SPACE" => 32,
        "LEFT" => 37,
        "UP" => 38,
        "RIGHT" => 39,
        "DOWN" => 40,
        "CAPS" | "CAPSLOCK" => 0x14,
        "PGUP" => 0x21,
        "PGDN" => 0x22,
        "END" => 0x23,
        "HOME" => 0x24,
        "INS" => 0x2D,
        "DEL" => 0x2E,
        "LSHIFT" => 0xA0,
        "RSHIFT" => 0xA1,
        "LCTRL" => 0xA2,
        "RCTRL" => 0xA3,
        "LALT" => 0xA4,
        "RALT" => 0xA5,
        _ => return None,
    })
}

#[cfg(test)]
#[test]
fn every_key_name_the_launcher_writes_is_its_virtual_key() {
    for (name, vk) in [
        ("W", 0x57u8),
        ("7", 0x37),
        ("f1", 0x70),
        ("F12", 0x7B),
        ("F24", 0x87),
        ("Num0", 0x60),
        ("Num9", 0x69),
        ("Caps", 0x14),
        ("PgUp", 0x21),
        ("PgDn", 0x22),
        ("End", 0x23),
        ("Home", 0x24),
        ("Ins", 0x2D),
        ("Del", 0x2E),
        ("LShift", 0xA0),
        ("RShift", 0xA1),
        ("LCtrl", 0xA2),
        ("RCtrl", 0xA3),
        ("LAlt", 0xA4),
        ("RAlt", 0xA5),
        ("Shift", 0x10),
        ("Mouse4", 5),
        ("WheelDown", WHEEL_DOWN),
        ("0xBA", 0xBA),
    ] {
        assert_eq!(key(name), Some(vk), "{name}");
    }
    for bad in ["F0", "F25", "Num10", "Mouse6", "0x00", "Shft"] {
        assert_eq!(key(bad), None, "{bad}");
    }
}

#[test]
fn caps_lock_reads_by_both_of_its_names() {
    assert_eq!(key("CapsLock"), Some(0x14));
    assert_eq!(key("caps"), Some(0x14));
}

/// The stick's look speed at `Sensitivity = 1.000`.
const DEFAULT_STICK_SPEED: f32 = 0.045;

/// One line of the file (`n` its number) into `b`; `Err`: it does not read (`line N: text`).
fn bind_line(b: &mut Bindings, look_scale: &mut f32, n: usize, line: &str) -> Result<(), String> {
    let err = || format!("line {n}: {line}");
    let (out, input) = line.split_once('=').ok_or_else(err)?;
    let out = out.trim();
    // Native input's lines (by action name, axes, aliases): read by native_input, not here.
    let upper = out.to_ascii_uppercase();
    if upper.starts_with("INPUT_") || upper.starts_with("AXIS ") || upper.starts_with("ALIAS ") || upper == "TURNCAP" || upper == "MOUSEPOINTING" || upper == "AIMEDSENSITIVITY" {
        b.alt_bound |= input.split(',').filter_map(key).any(is_alt);
        if let Some(bit) = tab_shoulder(&upper) {
            let keys = input.split('@').next().unwrap_or("");
            b.shoulders.extend(keys.split(',').filter_map(key).map(|k| (k, bit)));
        }
        return Ok(());
    }
    if out.eq_ignore_ascii_case("Sensitivity") {
        // A multiplier of the default look speed, 1.000 the default. A value under 0.2 is
        // one of the files written before (the stick's speed itself, 0.045 its default).
        let v = input.trim().parse::<f32>().ok().filter(|s| s.is_finite() && *s > 0.0).ok_or_else(err)?;
        *look_scale = if v < 0.2 { v / DEFAULT_STICK_SPEED } else { v };
        b.sensitivity = DEFAULT_STICK_SPEED * *look_scale;
        return Ok(());
    }
    if out.eq_ignore_ascii_case("AimSensitivity") {
        b.aim.sensitivity = Some(
            input.trim().parse::<f32>().ok().filter(|s| s.is_finite() && *s > 0.0).ok_or_else(err)?,
        );
        return Ok(());
    }
    if out.eq_ignore_ascii_case("NativeAim") {
        b.aim.native = flag(input).ok_or_else(err)?;
        return Ok(());
    }
    if out.eq_ignore_ascii_case("MenuMouse") {
        b.aim.menus = flag(input).ok_or_else(err)?;
        return Ok(());
    }
    if out.eq_ignore_ascii_case("SprintMode") {
        b.sprint_mode = SprintMode::parse(input).ok_or_else(err)?;
        return Ok(());
    }
    if out.eq_ignore_ascii_case("StickMouseBoth") {
        b.stick_both = flag(input).ok_or_else(err)?;
        return Ok(());
    }
    if out.eq_ignore_ascii_case("VehicleKeys") {
        b.vehicle_keys = flag(input).ok_or_else(err)?;
        return Ok(());
    }
    if out.eq_ignore_ascii_case("InvertY") {
        b.aim.invert_y = flag(input).ok_or_else(err)?;
        return Ok(());
    }
    let keys = input.split(',').map(|k| key(k).ok_or_else(err)).collect::<Result<Vec<_>, _>>()?;
    if !out.eq_ignore_ascii_case("StickMouse") {
        b.alt_bound |= keys.iter().copied().any(is_alt);
    }
    if out.eq_ignore_ascii_case("StickMouse") {
        b.stick_mouse.extend(keys);
        return Ok(());
    }
    if out.eq_ignore_ascii_case("Sprint") {
        b.sprint.extend(keys);
    } else if let Some((_, bit)) = BUTTONS.iter().find(|(name, _)| name.eq_ignore_ascii_case(out)) {
        if matches!(*bit, LEFT_SHOULDER | RIGHT_SHOULDER) {
            b.shoulders.extend(keys.iter().map(|&k| (k, *bit)));
        }
        b.buttons.extend(keys.into_iter().map(|k| (k, *bit)));
    } else {
        let index = AXES.iter().position(|s| s.eq_ignore_ascii_case(out)).ok_or_else(err)?;
        b.axes[index].extend(keys);
    }
    Ok(())
}

fn parse(file: &str) -> Result<Bindings, String> {
    let mut look_scale = 1.0f32;
    let mut b = Bindings {
        buttons: Vec::new(),
        shoulders: Vec::new(),
        axes: Default::default(),
        sensitivity: DEFAULT_STICK_SPEED,
        sprint: Vec::new(),
        sprint_mode: SprintMode::default(),
        stick_mouse: Vec::new(),
        stick_both: false,
        alt_bound: false,
        aim: AimSettings::default(),
        vehicle_keys: true,
        skipped: Vec::new(),
    };
    // A byte-order mark (Notepad, PowerShell 5's `Set-Content -Encoding utf8`) is no binding
    // (from iceboerg00's 4.5.1).
    let file = file.strip_prefix('\u{feff}').unwrap_or(file);
    for (i, line) in file.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        // A line that does not read is left out and said in the log; the others still bind (#414: one
        // such line turned the keyboard and the mouse off as a whole).
        if let Err(e) = bind_line(&mut b, &mut look_scale, i + 1, line) {
            b.skipped.push(e);
        }
    }
    // Nothing bound at all: not one of these files (an older version's controls.ini, say).
    if !b.skipped.is_empty() && b.buttons.is_empty() && b.axes.iter().all(Vec::is_empty) {
        return Err(b.skipped.swap_remove(0));
    }
    // The 1:1 look scales by it too, unless AimSensitivity names its own radians per count.
    if b.aim.sensitivity.is_none() && (look_scale - 1.0).abs() > f32::EPSILON {
        b.aim.sensitivity = Some(crate::mouselook::DEFAULT_SENS * look_scale);
    }
    Ok(b)
}

/// The bindings, read once (`LARP_MNK_BINDINGS`); `None`: off.
fn config() -> Option<&'static Bindings> {
    static CONFIG: OnceLock<Option<Bindings>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let file = dilih_core::env::var_os("LARP_MNK_BINDINGS")?;
            match std::fs::read_to_string(&file).map_err(|e| e.to_string()).and_then(|s| parse(&s)) {
                Ok(b) => {
                    for line in &b.skipped {
                        tracing::warn!("mouse and keyboard: bindings.ini, {line}: does not read, left out");
                    }
                    tracing::info!(
                        file = %std::path::Path::new(&file).display(),
                        buttons = b.buttons.len(),
                        sensitivity = b.sensitivity,
                        sprint = ?b.sprint_mode,
                        "mouse and keyboard: on, as bindings.ini binds them"
                    );
                    Some(b)
                }
                Err(e) => {
                    tracing::warn!("mouse and keyboard: off, bindings.ini does not read: {e}");
                    None
                }
            }
        })
        .as_ref()
}

/// The pad shoulder a by-name tab line stands for (its keys switch menu tabs as LB / RB do).
fn tab_shoulder(upper_name: &str) -> Option<u32> {
    match upper_name {
        "INPUT_GAME_MENU_TAB_LEFT" | "INPUT_FRONTEND_LB" => Some(LEFT_SHOULDER),
        "INPUT_GAME_MENU_TAB_RIGHT" | "INPUT_FRONTEND_RB" => Some(RIGHT_SHOULDER),
        _ => None,
    }
}

/// Native input: the stand-in pad's shoulders the keys hold now (set each poll by [`sample`]).
static MENU_SHOULDERS: AtomicU32 = AtomicU32::new(0);

/// Native input leaves the stand-in pad empty (the game reads the keys itself), but some menus
/// (the home wardrobe's tabs) read the pad's LB / RB themselves, not the controls the keys reach:
/// on the title's menus the shoulder keys also hold the stand-in pad's LB / RB, for as long as they
/// are held. Never in the world: there a shoulder key's by-name lines (`INPUT_PARACHUTE_BRAKE_LEFT =
/// none, Q`) would get the pad button's actions back.
pub(super) fn menu_shoulders() -> u32 {
    MENU_SHOULDERS.load(Relaxed)
}

fn shoulders_held(b: &Bindings, ui: UiMode, held: impl Fn(u8) -> bool) -> u32 {
    if ui != UiMode::Menu {
        return 0;
    }
    b.shoulders.iter().filter(|(vk, _)| held(*vk)).fold(0, |v, (_, bit)| v | bit)
}

/// The keys `bindings.ini` binds to each pad control, first choice first, for the key-cap prompts
/// (`larp_game::prompts::use_bound_keys`): a prompt then shows the key the player presses (F for
/// Y, Interact), not the stand-in pad's. The sprint keys come first for the left stick (they click
/// it); the wheel has no cap and is passed over there. `None` with mouse and keyboard off.
pub(crate) fn prompt_keys() -> Option<Vec<(larp_core::pad::PadControl, Vec<u8>)>> {
    use larp_core::pad::PadControl as P;
    let b = config()?;
    let button = |name: &str| -> Vec<u8> {
        let bit = BUTTONS.iter().find(|(n, _)| *n == name).map(|(_, bit)| *bit);
        b.buttons.iter().filter(|(_, at)| Some(*at) == bit).map(|(vk, _)| *vk).collect()
    };
    let axis = |name: &str| -> Vec<u8> {
        AXES.iter().position(|n| *n == name).map(|i| b.axes[i].clone()).unwrap_or_default()
    };
    let mut left_stick = b.sprint.clone();
    left_stick.extend(button("LS"));
    Some(vec![
        (P::A, button("A")),
        (P::B, button("B")),
        (P::X, button("X")),
        (P::Y, button("Y")),
        (P::LeftShoulder, button("LB")),
        (P::RightShoulder, button("RB")),
        (P::LeftStick, left_stick),
        (P::RightStick, button("RS")),
        (P::Menu, button("Menu")),
        (P::View, button("View")),
        (P::Up, button("DpadUp")),
        (P::Down, button("DpadDown")),
        (P::Left, button("DpadLeft")),
        (P::Right, button("DpadRight")),
        (P::LeftTrigger, axis("LT")),
        (P::RightTrigger, axis("RT")),
        (P::LeftStickUp, axis("MoveUp")),
        (P::LeftStickDown, axis("MoveDown")),
        (P::LeftStickLeft, axis("MoveLeft")),
        (P::LeftStickRight, axis("MoveRight")),
        (P::RightStickUp, axis("LookUp")),
        (P::RightStickDown, axis("LookDown")),
        (P::RightStickLeft, axis("LookLeft")),
        (P::RightStickRight, axis("LookRight")),
    ])
}

pub(crate) fn enabled() -> bool {
    config().is_some()
}

fn is_alt(vk: u8) -> bool {
    matches!(vk, 0x12 | 0xA4 | 0xA5)
}

/// Whether the bound key `bound` is `vk` as the poll reports it (Shift, Ctrl and Alt by side).
fn same_key(bound: u8, vk: u8) -> bool {
    bound == vk
        || match bound {
            0x10 => matches!(vk, 0xA0 | 0xA1),
            0x11 => matches!(vk, 0xA2 | 0xA3),
            0x12 => matches!(vk, 0xA4 | 0xA5),
            _ => false,
        }
}

/// Whether `vk` is one of the move keys `b` binds (`MoveUp`, `MoveDown`, `MoveLeft`, `MoveRight`,
/// `Sprint`).
fn binds_movement(b: &Bindings, vk: u8) -> bool {
    b.axes[2..6].iter().flatten().chain(&b.sprint).any(|&k| same_key(k, vk))
}

/// The move keys, as the poll reports keys: bindings.ini's, W, A, S and D without it. A key held
/// as a menu closes is never parked when it is one (`keyhold`, `LARP_KEY_QUARANTINE`).
pub(super) fn movement_key(vk: u8) -> bool {
    match config() {
        Some(b) => binds_movement(b, vk),
        None => matches!(vk, b'W' | b'A' | b'S' | b'D'),
    }
}

/// `LARP_MENU_STICK_MOUSE` (off by default; 1/on/true/yes on): on the title's menus (not the map,
/// not F10), while the `StickMouse` key is held (Alt when bindings.ini binds no `StickMouse` key and
/// Alt is bound to nothing else), the mouse is the right stick (Photo Studio's camera angle and
/// the like). The cursor stays where it was, hidden, until the key is let go. After suren1013's
/// PR #342 (its Alt+mouse menu stick, GPL-3.0-or-later).
fn menu_stick_mouse() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = dilih_core::switch::on("LARP_MENU_STICK_MOUSE");
        if on {
            tracing::info!("mouse: on the menus the StickMouse key (else Alt) makes the mouse the right stick (LARP_MENU_STICK_MOUSE)");
        }
        on
    })
}

/// The keys that make the mouse the menus' stick: `StickMouse`'s, else Alt when nothing else binds it.
fn menu_stick_keys(b: &Bindings) -> Vec<u8> {
    if !b.stick_mouse.is_empty() {
        b.stick_mouse.clone()
    } else if b.alt_bound {
        Vec::new()
    } else {
        vec![0x12]
    }
}

/// Whether the mouse is the right stick on a menu now: the switch on, a menu (not the map; F10
/// reads as none), its key held (`key_held`), the pointer not freed with F2.
fn menu_stick_wanted(on: bool, ui: UiMode, key_held: bool, free: bool) -> bool {
    on && ui == UiMode::Menu && key_held && !free
}

/// Alt+Tab and Alt+Enter are Windows' and the window's, not the stick's: an Alt-only stick key
/// counts only while neither has been pressed since Alt went down.
#[derive(Default)]
struct AltGuard {
    system: bool,
}

impl AltGuard {
    /// `alt` held now, `combo` Tab or Enter held now; whether Alt counts.
    fn step(&mut self, alt: bool, combo: bool) -> bool {
        if !alt {
            self.system = false;
            return false;
        }
        self.system |= combo;
        !self.system
    }
}

/// The mouse is the menus' stick now (`LARP_MENU_STICK_MOUSE`): the cursor is hidden.
static MENU_STICK: AtomicBool = AtomicBool::new(false);

/// The cursor's motion from `anchor` (where it was when the menus' stick began), and the cursor put
/// back there; `[0, 0]` the first time (the anchor taken) and without the focus.
fn pin(hwnd: HWND, anchor: &mut Option<POINT>) -> [i32; 2] {
    let mut cursor = POINT { x: 0, y: 0 };
    // SAFETY: plain Win32 queries and a cursor move on our own window's behalf.
    unsafe {
        if wm::GetForegroundWindow() != hwnd || wm::GetCursorPos(&mut cursor) == 0 {
            return [0, 0];
        }
        let Some(at) = *anchor else {
            *anchor = Some(cursor);
            return [0, 0];
        };
        let delta = [cursor.x - at.x, cursor.y - at.y];
        if delta != [0, 0] && wm::SetCursorPos(at.x, at.y) == 0 {
            return [0, 0];
        }
        delta
    }
}

/// The cursor is hidden: mouse and keyboard on, F10 closed, the cursor held
/// at the window's centre for the look.
pub(crate) fn hides_cursor() -> bool {
    enabled() && !MENU_OPEN.load(Relaxed) && (crate::mouselook::captured() || mouse().centered)
}

#[derive(Default)]
struct Mouse {
    window: usize,
    velocity: [f32; 2],
    stick: [f32; 2],
    last: Option<Instant>,
    last_motion: Option<Instant>,
    centered: bool,
    /// The weapon wheel's pointer (`LARP_WHEEL_POINTER`), at rest while it is off or the wheel shut.
    pointer: WheelPointer,
    /// Where the cursor stays while the mouse is the menus' stick (`LARP_MENU_STICK_MOUSE`).
    anchor: Option<POINT>,
}

/// `LARP_WHEEL_POINTER` (off by default; `1` on, or a number: the counts from the middle to the rim):
/// on the weapon wheel the mouse is a pointer that keeps where it was moved to between polls, the
/// sum of its motion held inside the circle, instead of a stick that drops back to the middle 40 ms
/// after the mouse stops (which jumps the selection). It starts in the middle each time the wheel
/// opens. From suren1013's PR #342 (its `radial.rs`, GPL-3.0-or-later).
fn wheel_pointer_radius() -> Option<f32> {
    static RADIUS: OnceLock<Option<f32>> = OnceLock::new();
    *RADIUS.get_or_init(|| {
        let value = dilih_core::env::var("LARP_WHEEL_POINTER").ok()?;
        let radius = wheel_pointer_setting(&value);
        tracing::info!(?radius, "mouse: the weapon wheel's pointer keeps its place between polls (LARP_WHEEL_POINTER)");
        radius
    })
}

/// Mouse counts from the wheel's middle to its rim at `LARP_WHEEL_POINTER=1`.
const WHEEL_POINTER_RADIUS: f32 = 60.0;

/// `LARP_WHEEL_POINTER`'s value as a radius: `1`/`on` the default, a number of counts (8 to 2000)
/// its own; anything else off.
fn wheel_pointer_setting(value: &str) -> Option<f32> {
    match flag(value) {
        Some(on) => on.then_some(WHEEL_POINTER_RADIUS),
        None => value.trim().parse::<f32>().ok().filter(|r| (8.0..=2000.0).contains(r)),
    }
}

/// The weapon wheel's pointer (`LARP_WHEEL_POINTER`): a position summed from the mouse's motion,
/// held inside the unit circle, kept between polls.
#[derive(Default)]
struct WheelPointer {
    /// The wheel has been pointed at since it opened.
    on: bool,
    /// Where it points (x right, y up; length at most 1).
    at: [f32; 2],
}

impl WheelPointer {
    /// One poll on the wheel: `delta` the cursor's displacement (x right, y down), `radius` the
    /// counts to the rim. The first poll after the wheel opens starts in the middle (counts
    /// from before it are not the wheel's).
    fn point(&mut self, delta: [i32; 2], radius: f32) -> [f32; 2] {
        if !self.on {
            *self = WheelPointer { on: true, at: [0.0; 2] };
            return self.at;
        }
        self.at[0] += delta[0] as f32 / radius;
        self.at[1] -= delta[1] as f32 / radius;
        let length = self.at[0].hypot(self.at[1]);
        if length > 1.0 {
            self.at = self.at.map(|v| v / length);
        }
        self.at
    }
}

fn mouse() -> MutexGuard<'static, Mouse> {
    static STATE: OnceLock<Mutex<Mouse>> = OnceLock::new();
    STATE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// The cursor's displacement from the client area's centre, and the cursor
/// put back there; `None` without the focus, or with the cursor outside
/// the client area before the look has it.
fn recenter(hwnd: HWND, centered: bool) -> Option<[i32; 2]> {
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let mut cursor = POINT { x: 0, y: 0 };
    // SAFETY: plain Win32 queries on a window of this process.
    unsafe {
        if wm::GetClientRect(hwnd, &mut rect) == 0 || rect.right <= 0 || rect.bottom <= 0 {
            return None;
        }
        let mut top_left = POINT { x: 0, y: 0 };
        let mut bottom_right = POINT { x: rect.right, y: rect.bottom };
        if windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut top_left) == 0
            || windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut bottom_right) == 0
            || wm::GetCursorPos(&mut cursor) == 0
            || wm::GetForegroundWindow() != hwnd
        {
            return None;
        }
        // Not pulled from the title bar or outside before the look has it.
        if !centered
            && (cursor.x < top_left.x || cursor.x >= bottom_right.x || cursor.y < top_left.y || cursor.y >= bottom_right.y)
        {
            return None;
        }
        let center = POINT {
            x: top_left.x + (bottom_right.x - top_left.x) / 2,
            y: top_left.y + (bottom_right.y - top_left.y) / 2,
        };
        let delta = [cursor.x - center.x, cursor.y - center.y];
        if delta != [0, 0] && wm::SetCursorPos(center.x, center.y) == 0 {
            return None;
        }
        Some(delta)
    }
}

impl Mouse {
    fn update_look(&mut self, delta: [i32; 2], now: Instant, elapsed: Duration, sensitivity: f32) {
        if delta != [0, 0] {
            self.last_motion = Some(now);
        }
        if self.last_motion.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(40)) {
            self.velocity = [0.0; 2];
            self.stick = [0.0; 2];
            return;
        }
        let seconds = elapsed.as_secs_f32().max(0.001);
        let weight = 1.0 - (-seconds / 0.020).exp();
        // Velocity filtered before it is limited: clamping bursts first
        // loses motion at low frame rates.
        for (v, d) in self.velocity.iter_mut().zip([delta[0] as f32, -(delta[1] as f32)]) {
            let target = d * sensitivity * 0.008 / seconds;
            *v += weight * (target - *v);
        }
        let length = self.velocity[0].hypot(self.velocity[1]);
        if length <= 0.001 {
            self.stick = [0.0; 2];
        } else {
            // Small movements past the controller's dead zone, direction kept.
            let gain = (0.24 + 0.76 * length.min(1.0)) / length;
            self.stick = self.velocity.map(|v| v * gain);
        }
    }
}

/// The pad mouse and keyboard make now, `keys` the keyboard's held keys as
/// the poll has them; `None` while off.
pub(super) fn sample(keys: &[KeyState]) -> Option<PadState> {
    let b = config()?;
    let mut m = mouse();
    // SAFETY: plain Win32 queries.
    let hwnd = unsafe { wm::GetForegroundWindow() };
    let mut pid = 0;
    unsafe { wm::GetWindowThreadProcessId(hwnd, &mut pid) };
    let ours = !hwnd.is_null() && pid == std::process::id();
    if MENU_OPEN.load(Relaxed) || !ours {
        crate::mouselook::set_captured(hwnd, false);
        // The F10 menu over the game: the pointer stays in the window (`LARP_MOUSE_CONFINE`).
        crate::mouselook::confine(hwnd, ours && !larp_gpu::cursor_free());
        *m = Mouse::default();
        *wheel() = Wheel::default();
        MENU_STICK.store(false, Relaxed);
        MENU_SHOULDERS.store(0, Relaxed);
        crate::native::set_menu_stick([0.0; 2]);
        return Some(PadState::default());
    }
    if m.window != hwnd as usize {
        *m = Mouse { window: hwnd as usize, ..Default::default() };
    }
    // GIMZZY: F2 freed the pointer: the mouse is not the game's at all (no look, no buttons, no wheel);
    // the keyboard still plays.
    let free = larp_gpu::cursor_free();
    if free {
        crate::mouselook::set_captured(hwnd, false);
        *m = Mouse { window: hwnd as usize, ..Default::default() };
        *wheel() = Wheel::default();
    }
    // The title's look takes the mouse 1:1 in the world; on its menus the
    // cursor is free, and on the weapon wheel the mouse is the stick.
    let native = !free && crate::mouselook::installed() && crate::mouselook::menu_or_paused().is_none();
    crate::mouselook::set_captured(hwnd, native);
    // In the game's menus and map too, while the window has the focus (`LARP_MOUSE_CONFINE`).
    crate::mouselook::confine(hwnd, !free);
    let ui = crate::mouselook::ui_mode();
    // `LARP_MENU_STICK_MOUSE`: its key held on a menu, the mouse is the right stick.
    let menu_stick = menu_stick_mouse() && {
        static ALT: Mutex<AltGuard> = Mutex::new(AltGuard { system: false });
        let keys_for = menu_stick_keys(b);
        let alt_only = !keys_for.is_empty() && keys_for.iter().copied().all(is_alt);
        let down = keys_for.iter().copied().any(|vk| {
            if is_mouse_button(vk) {
                // SAFETY: a plain Win32 query.
                unsafe { GetAsyncKeyState(vk.into()) < 0 }
            } else {
                key_held(keys, vk)
            }
        });
        let down = if alt_only {
            let combo = key_held(keys, 0x09) || key_held(keys, 0x0D);
            ALT.lock().unwrap_or_else(|e| e.into_inner()).step(down, combo)
        } else {
            down
        };
        menu_stick_wanted(true, ui, down, free)
    };
    if MENU_STICK.swap(menu_stick, Relaxed) != menu_stick {
        tracing::info!(on = menu_stick, "mouse: the menus' stick (LARP_MENU_STICK_MOUSE)");
    }
    if !menu_stick {
        m.anchor = None;
    }
    // `StickMouse` held: the mouse is a stick, as on the weapon wheel (the look takes no counts).
    // (Native keyboard and mouse has the title's own pointing for these: not here.)
    let stick_mode = native
        && !crate::native::enabled()
        && b.stick_mouse.iter().copied().any(|vk| {
            if is_mouse_button(vk) {
                // SAFETY: a plain Win32 query.
                unsafe { GetAsyncKeyState(vk.into()) < 0 }
            } else {
                key_held(keys, vk)
            }
        });
    crate::mouselook::set_stick_mode(stick_mode);
    let native = native && !crate::mouselook::radial_wheel_active() && !stick_mode;
    // `LARP_WHEEL_POINTER`: on the weapon wheel, with the keys and mouse used last (a pad's stick
    // points alone), the mouse is a pointer that stays put; anywhere else it rests.
    let pointer = wheel_pointer_radius()
        .filter(|_| !native && !free && !stick_mode && larp_core::pad::keyboard_last() && crate::mouselook::radial_wheel_active());
    if pointer.is_none() {
        m.pointer = WheelPointer::default();
    }
    let now = Instant::now();
    let elapsed = m.last.map_or(Duration::from_millis(8), |last| now.duration_since(last));
    if native {
        m.velocity = [0.0; 2];
        m.stick = [0.0; 2];
        m.centered = false;
        m.last = Some(now);
    } else if free {
        // Nothing from the mouse.
    } else if menu_stick {
        // The menus' stick: the cursor's motion, the cursor kept where it was.
        if elapsed >= Duration::from_millis(8) {
            let delta = pin(hwnd, &mut m.anchor);
            m.update_look(delta, now, elapsed, b.sensitivity);
            m.last = Some(now);
        }
    } else if crate::mouselook::installed() && !crate::mouselook::captured() {
        // A menu: the cursor is the title's and the player's, not the look's.
        *m = Mouse { window: hwnd as usize, ..Default::default() };
    } else if elapsed >= Duration::from_millis(8) {
        let displacement = recenter(hwnd, m.centered);
        let delta = if m.centered { displacement.unwrap_or_default() } else { [0, 0] };
        m.centered = displacement.is_some();
        match pointer {
            Some(radius) => m.stick = m.pointer.point(delta, radius),
            None => m.update_look(delta, now, elapsed, b.sensitivity),
        }
        m.last = Some(now);
    }
    // The mouse buttons held now, a bit per virtual key.
    // SAFETY: plain Win32 queries.
    let physical = [1u8, 2, 4, 5, 6]
        .into_iter()
        .filter(|vk| !free && unsafe { GetAsyncKeyState((*vk).into()) } < 0)
        .fold(0u32, |v, vk| v | 1 << vk);
    // On the title's menus and map the mouse is theirs (`menumouse`): its
    // buttons and wheel are not the bindings'. Back in the world, a button
    // still held from a menu's click does nothing until let go.
    // Native input's menus read the right stick from its sources (`crate::native::pad_stick`).
    crate::native::set_menu_stick(if menu_stick { m.stick } else { [0.0; 2] });
    let was_ui = UI_WAS_ON.swap(ui != UiMode::None, Relaxed);
    if ui != UiMode::None && !was_ui {
        forget_buttons();
        *wheel() = Wheel::default();
    } else if ui == UiMode::None && was_ui {
        SWALLOWED.store(physical, Relaxed);
        forget_buttons();
    }
    let swallowed = SWALLOWED.fetch_and(physical, Relaxed) & physical;
    let ui_pad = super::menumouse::pad(ui, physical);
    static START: OnceLock<Instant> = OnceLock::new();
    let ms = now.duration_since(*START.get_or_init(|| now)).as_millis() as u64;
    let wheel_key = wheel().poll(ms);
    let held = |vk: u8| match vk {
        _ if ui != UiMode::None && (is_mouse_button(vk) || vk == WHEEL_UP || vk == WHEEL_DOWN) => false,
        WHEEL_UP | WHEEL_DOWN => wheel_key == Some(vk),
        _ if is_mouse_button(vk) => swallowed & (1 << vk) == 0 && (latched(vk) || physical & (1 << vk) != 0),
        _ => key_held(keys, vk),
    };
    MENU_SHOULDERS.store(shoulders_held(b, ui, held), Relaxed);
    let axes = b.axes.each_ref().map(|keys| u8::from(keys.iter().copied().any(held)) as f32);
    let moving = axes[2..6].iter().any(|a| *a != 0.0);
    // Where the player sits (`crate::vehicle`): in a vehicle the left stick's
    // click is the horn or the undercarriage, not a sprint.
    let seat = if b.vehicle_keys && ui == UiMode::None { crate::vehicle::seat() } else { Seat::None };
    let sprint_wanted = ui == UiMode::None && seat == Seat::None && moving && b.sprint.iter().copied().any(held);
    let sprint_buttons = lock_sprint().step(sprint_wanted, now, b.sprint_mode);
    let buttons = b.buttons.iter().filter(|(vk, _)| held(*vk)).fold(ui_pad.buttons, |v, (_, bit)| v | bit) | sprint_buttons;
    let pad = PadState {
        buttons,
        left_trigger: axes[0].max(ui_pad.left_trigger),
        right_trigger: axes[1].max(ui_pad.right_trigger),
        left_x: axes[3] - axes[2],
        left_y: axes[5] - axes[4],
        // The look keys over the mouse while one is held.
        right_x: if axes[7] - axes[6] != 0.0 { axes[7] - axes[6] } else { m.stick[0] },
        right_y: if axes[9] - axes[8] != 0.0 { axes[9] - axes[8] } else { m.stick[1] },
    };
    let mut pad = seat_pad(pad, seat, b, &axes, &held, m.stick);
    if stick_mode {
        // Both sticks for the title's stick gestures: the mouse is the right stick, and the
        // left too while no move key is held (the move keys roll it through eight directions).
        pad.right_x = m.stick[0];
        pad.right_y = m.stick[1];
        if b.stick_both && !moving {
            pad.left_x = m.stick[0];
            pad.left_y = m.stick[1];
        } else {
            pad.left_x = axes[3] - axes[2];
            pad.left_y = axes[5] - axes[4];
        }
    }
    Some(pad)
}

/// The pad as the seat wants it (`VehicleKeys`, as in Darner's and this
/// fork's earlier mouse and keyboard, for GTA VI's vehicle layout: throttle
/// RT, brake LT, shoot RB): driving, the move keys up and down are the
/// throttle and brake (the left stick steers only), and the mouse's trigger
/// keys press the shoulders (fire RB, the other LB); flying, the move keys
/// up and down are the throttle, the side keys yaw (X, B), the look keys
/// pitch and roll on the left stick, and the mouse looks. On foot and as a
/// passenger the pad is as the bindings make it.
fn seat_pad(mut pad: PadState, seat: Seat, b: &Bindings, axes: &[f32; 10], held: &dyn Fn(u8) -> bool, stick: [f32; 2]) -> PadState {
    if !matches!(seat, Seat::Driver | Seat::AircraftPilot) {
        return pad;
    }
    let by_mouse = |keys: &[u8]| keys.iter().copied().any(|vk| is_mouse_button(vk) && held(vk));
    let by_keys = |keys: &[u8]| f32::from(u8::from(keys.iter().copied().any(|vk| !is_mouse_button(vk) && held(vk))));
    if by_mouse(&b.axes[1]) {
        pad.buttons |= RIGHT_SHOULDER;
    }
    if by_mouse(&b.axes[0]) {
        pad.buttons |= LEFT_SHOULDER;
    }
    // (axes: 0 LT, 1 RT, 2..6 MoveLeft, MoveRight, MoveDown, MoveUp, 6..10 LookLeft, LookRight, LookDown, LookUp)
    pad.right_trigger = by_keys(&b.axes[1]).max(axes[5]);
    pad.left_trigger = by_keys(&b.axes[0]).max(axes[4]);
    pad.left_y = 0.0;
    if seat == Seat::AircraftPilot {
        if axes[2] != 0.0 {
            pad.buttons |= X;
        }
        if axes[3] != 0.0 {
            pad.buttons |= B;
        }
        pad.left_x = axes[7] - axes[6];
        pad.left_y = axes[9] - axes[8];
        pad.right_x = stick[0];
        pad.right_y = stick[1];
    }
    pad
}


/// Whether `vk` is held in `keys`. The poll reports Shift, Ctrl and Alt by
/// side only (`0xA0`..=`0xA5`, as devices do), so their generic keys
/// (`0x10`..=`0x12`, the names Shift, Ctrl and Alt) are either side's.
fn key_held(keys: &[KeyState], vk: u8) -> bool {
    let sides = match vk {
        0x10 => [0xA0, 0xA1],
        0x11 => [0xA2, 0xA3],
        0x12 => [0xA4, 0xA5],
        _ => [vk, vk],
    };
    keys.iter().any(|k| sides.contains(&k.virtual_key))
}

/// A sprint click starts this long after the player starts moving (the
/// stick already pushed when the game sees it in), and holds this long.
const SPRINT_DELAY: Duration = Duration::from_millis(60);
const SPRINT_CLICK: Duration = Duration::from_millis(120);
/// `double`: the stick let go this long between its two clicks.
const SPRINT_GAP: Duration = Duration::from_millis(110);
/// `tap`: A pressed this long, then let go this long, over and over.
const SPRINT_TAP_ON: Duration = Duration::from_millis(70);
const SPRINT_TAP_OFF: Duration = Duration::from_millis(90);

/// How the pad sprints (`SprintMode` in bindings.ini).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SprintMode {
    /// The left stick clicked once as the player starts moving.
    #[default]
    Click,
    /// The left stick held in while moving.
    HoldLs,
    /// A tapped over and over while moving (the series' usual way).
    TapA,
    /// A held while moving.
    HoldA,
    /// The left stick clicked twice as the player starts moving: GTA VI's
    /// Default layout runs at the first click and sprints at the second.
    Double,
}

impl SprintMode {
    fn parse(s: &str) -> Option<Self> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "click" => Self::Click,
            "hold" | "holdls" => Self::HoldLs,
            "tap" | "tapa" => Self::TapA,
            "holda" => Self::HoldA,
            "double" | "twice" => Self::Double,
            _ => return None,
        })
    }
}

/// Sprint as the pad does it, while the player moves with a sprint key held
/// (never standing still, where the stick's click is another action).
#[derive(Default)]
struct Sprint {
    /// Since when sprint has been wanted.
    since: Option<Instant>,
}

impl Sprint {
    /// The pad buttons sprint presses now.
    fn step(&mut self, wanted: bool, now: Instant, mode: SprintMode) -> u32 {
        if !wanted {
            self.since = None;
            return 0;
        }
        let since = *self.since.get_or_insert(now);
        let t = now.duration_since(since);
        match mode {
            SprintMode::Click => {
                if t >= SPRINT_DELAY && t < SPRINT_DELAY + SPRINT_CLICK {
                    LEFT_STICK
                } else {
                    0
                }
            }
            SprintMode::Double => {
                let second = SPRINT_DELAY + SPRINT_CLICK + SPRINT_GAP;
                if (t >= SPRINT_DELAY && t < SPRINT_DELAY + SPRINT_CLICK) || (t >= second && t < second + SPRINT_CLICK) {
                    LEFT_STICK
                } else {
                    0
                }
            }
            SprintMode::HoldLs => LEFT_STICK,
            SprintMode::HoldA => A,
            SprintMode::TapA => {
                let period = (SPRINT_TAP_ON + SPRINT_TAP_OFF).as_micros();
                if t.as_micros() % period < SPRINT_TAP_ON.as_micros() { A } else { 0 }
            }
        }
    }
}

fn lock_sprint() -> MutexGuard<'static, Sprint> {
    static SPRINT: OnceLock<Mutex<Sprint>> = OnceLock::new();
    SPRINT.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// The mouse was the menus' at the last poll.
static UI_WAS_ON: AtomicBool = AtomicBool::new(false);
/// Mouse buttons held since a menu let the mouse go: ignored until let go.
static SWALLOWED: AtomicU32 = AtomicU32::new(0);

/// The `hide_cursor` option (F10, Picture; Skodar's, for screenshots and clips; larp-dilih's, not an
/// input setting): no cursor over the game's window at all times, in its menus, its map and F10 too.
pub(crate) static HIDE_CURSOR: AtomicBool = AtomicBool::new(false);

/// The windows' message handler (`larp_gpu::on_window_input`): mouse
/// buttons and the wheel noted, the buttons forgotten with the focus, and
/// the cursor hidden over the client area while the look holds it. Every
/// message but a hidden cursor's goes on to the window as before.
pub(crate) fn window_message(hwnd: *mut std::ffi::c_void, message: u32, wparam: usize, lparam: isize) -> Option<isize> {
    // F10's key capture keeps a short tap while it listens; the message still goes on.
    crate::settings::note_window_message(message, wparam, lparam);
    if message == wm::WM_SETCURSOR && (lparam & 0xFFFF) as u32 == wm::HTCLIENT && HIDE_CURSOR.load(Relaxed) {
        // SAFETY: a plain Win32 call on the window's thread.
        unsafe { wm::SetCursor(std::ptr::null_mut()) };
        return Some(1);
    }
    // A pad in use and the window fullscreen: no cursor (`padcursor`).
    if let Some(answer) = super::padcursor::window_message(hwnd, message, lparam) {
        return Some(answer);
    }
    // Without bindings.ini: the keyboard and mouse of `LARP_CONTROLS` (`mouse`).
    if !enabled() {
        return super::mouse::handle_window_message(hwnd, message, wparam, lparam).then_some(0);
    }
    crate::mouselook::window_message(hwnd, message, lparam);
    // Native keyboard and mouse (`crate::native`): the wheel's notches and the world map's mouse
    // (cursor, drag, zoom, a click's waypoint) are its own.
    let native = crate::native::enabled();
    if native {
        match message {
            wm::WM_MOUSEWHEEL => crate::native::on_wheel(i32::from((wparam >> 16) as u16 as i16)),
            wm::WM_KILLFOCUS => crate::mapmouse::on_focus_lost(),
            _ => {}
        }
        crate::mapmouse::on_message(hwnd as HWND, message, wparam, lparam);
    }
    // The title's menus and map: the cursor shows and is theirs.
    let ui = crate::mouselook::ui_mode();
    if ui != UiMode::None {
        match message {
            wm::WM_SETCURSOR if (lparam & 0xFFFF) as u32 == wm::HTCLIENT => {
                // The menus' stick (`LARP_MENU_STICK_MOUSE`): no cursor while the mouse turns it.
                let cursor = if MENU_STICK.load(Relaxed) {
                    std::ptr::null_mut()
                } else {
                    // SAFETY: a system cursor.
                    unsafe { wm::LoadCursorW(std::ptr::null_mut(), wm::IDC_ARROW) }
                };
                // SAFETY: a plain Win32 call on the window's thread.
                unsafe { wm::SetCursor(cursor) };
                return Some(1);
            }
            wm::WM_KILLFOCUS => forget_buttons(),
            // Native: its own menu pointer and map mouse, not the pad's way (`menumouse`).
            _ if native => {}
            _ => {
                super::menumouse::window_message(ui, hwnd, message, wparam, lparam);
            }
        }
        return None;
    }
    match message {
        wm::WM_MOUSEWHEEL => wheel_scroll(hwnd, i32::from((wparam >> 16) as u16 as i16)),
        wm::WM_KILLFOCUS => forget_buttons(),
        wm::WM_SETCURSOR if (lparam & 0xFFFF) as u32 == wm::HTCLIENT && hides_cursor() => {
            // SAFETY: a plain Win32 call on the window's thread.
            unsafe { wm::SetCursor(std::ptr::null_mut()) };
            return Some(1);
        }
        _ => {
            note_button(message, wparam);
        }
    }
    None
}

#[cfg(test)]
mod wheel_pointer_tests {
    use super::{WHEEL_POINTER_RADIUS, WheelPointer, wheel_pointer_setting};

    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4
    }

    #[test]
    fn the_switch_reads_on_off_and_a_radius() {
        for on in ["1", "on", " true "] {
            assert_eq!(wheel_pointer_setting(on), Some(WHEEL_POINTER_RADIUS), "{on}");
        }
        for off in ["0", "off", "", "fast", "4", "5000", "NaN", "-60"] {
            assert_eq!(wheel_pointer_setting(off), None, "{off}");
        }
        assert_eq!(wheel_pointer_setting("120"), Some(120.0));
    }

    #[test]
    fn the_first_poll_starts_in_the_middle_and_drops_earlier_counts() {
        let mut p = WheelPointer::default();
        assert_eq!(p.point([500, -300], 60.0), [0.0; 2]);
    }

    #[test]
    fn motion_adds_up_and_holds_when_the_mouse_stops() {
        let mut p = WheelPointer::default();
        p.point([0, 0], 60.0);
        assert!(close(p.point([30, 0], 60.0), [0.5, 0.0]));
        // Screen y is down; the stick's is up.
        assert!(close(p.point([0, 30], 60.0), [0.5, -0.5]));
        // Polls with no motion (well past the old 40 ms) keep it where it is.
        for _ in 0..100 {
            assert!(close(p.point([0, 0], 60.0), [0.5, -0.5]));
        }
    }

    #[test]
    fn the_sum_does_not_depend_on_how_polls_split_it() {
        let (mut a, mut b) = (WheelPointer::default(), WheelPointer::default());
        a.point([0, 0], 60.0);
        b.point([0, 0], 60.0);
        let one = a.point([30, -24], 60.0);
        let mut split = [0.0; 2];
        for _ in 0..6 {
            split = b.point([5, -4], 60.0);
        }
        assert!(close(one, split), "{one:?} {split:?}");
    }

    #[test]
    fn it_is_held_inside_the_circle_and_comes_back_from_the_rim() {
        let mut p = WheelPointer::default();
        p.point([0, 0], 60.0);
        let v = p.point([1000, -1000], 60.0);
        assert!((v[0].hypot(v[1]) - 1.0).abs() < 1e-4, "{v:?}");
        assert!(close(v, [std::f32::consts::FRAC_1_SQRT_2; 2]));
        // A move back toward the middle comes off the rim at once (no motion stored past it).
        let back = p.point([-30, 0], 60.0);
        assert!(back[0] < v[0] && back[0].hypot(back[1]) < 1.0, "{back:?}");
    }

    #[test]
    fn a_reset_starts_the_next_wheel_in_the_middle() {
        let mut p = WheelPointer::default();
        p.point([0, 0], 60.0);
        p.point([60, 0], 60.0);
        // The wheel shut (the poll puts it back at rest).
        p = WheelPointer::default();
        assert_eq!(p.point([90, 90], 60.0), [0.0; 2]);
        assert!(close(p.point([0, -30], 60.0), [0.0, 0.5]));
    }

    #[test]
    fn a_larger_radius_needs_more_motion() {
        let mut p = WheelPointer::default();
        p.point([0, 0], 120.0);
        assert!(close(p.point([60, 0], 120.0), [0.5, 0.0]));
    }
}

#[cfg(test)]
mod menu_stick_and_move_keys_tests {
    use super::{AltGuard, LEFT_SHOULDER, RIGHT_SHOULDER, UiMode, binds_movement, menu_stick_keys, menu_stick_wanted, parse, shoulders_held};

    const DEFAULT: &str = include_str!("bindings.txt");

    #[test]
    fn a_line_that_does_not_read_is_left_out_and_the_rest_binds() {
        let b = parse("A = Space\nLS = Shft\nnonsense\nMenuMouse = maybe\nY = E, Caps").unwrap();
        assert_eq!(b.buttons.iter().map(|(k, _)| *k).collect::<Vec<_>>(), vec![0x20, b'E', 0x14]);
        assert_eq!(b.skipped, ["line 2: LS = Shft", "line 3: nonsense", "line 4: MenuMouse = maybe"]);
        assert!(parse(DEFAULT).unwrap().skipped.is_empty());
        // An older version's controls.ini binds nothing: still refused, with its first such line.
        assert_eq!(parse("preset = 6\n\n[mouse]\nsensitivity = 1\n").err().as_deref(), Some("line 1: preset = 6"));
    }

    #[test]
    fn the_default_files_move_keys_are_wasd_and_nothing_else() {
        let b = parse(DEFAULT).expect("the default bindings read");
        for vk in *b"WASD" {
            assert!(binds_movement(&b, vk), "{}", vk as char);
        }
        // Space, Enter, Esc, E, Tab, Shift (LS, not Sprint) are not move keys.
        for vk in [0x20u8, 0x0D, 0x1B, b'E', 0x09, 0xA0] {
            assert!(!binds_movement(&b, vk), "{vk:#x}");
        }
    }

    #[test]
    fn move_and_sprint_keys_by_side() {
        let b = parse("MoveUp = Up\nMoveDown = Down\nMoveLeft = Left\nMoveRight = Right\nSprint = Shift\nA = Space").unwrap();
        for vk in [0x26u8, 0x28, 0x25, 0x27, 0xA0, 0xA1] {
            assert!(binds_movement(&b, vk), "{vk:#x}");
        }
        assert!(!binds_movement(&b, 0x20) && !binds_movement(&b, b'W'));
    }

    #[test]
    fn the_menus_stick_only_on_a_menu_with_its_key_held_and_the_switch_on() {
        assert!(menu_stick_wanted(true, UiMode::Menu, true, false));
        assert!(!menu_stick_wanted(false, UiMode::Menu, true, false), "switch off");
        assert!(!menu_stick_wanted(true, UiMode::Menu, false, false), "key not held");
        assert!(!menu_stick_wanted(true, UiMode::Map, true, false), "the map keeps its pointer");
        assert!(!menu_stick_wanted(true, UiMode::None, true, false), "the world (and F10)");
        assert!(!menu_stick_wanted(true, UiMode::Menu, true, true), "F2 freed the pointer");
    }

    #[test]
    fn its_key_is_stick_mouse_else_a_free_alt() {
        // The default file binds no StickMouse and no Alt: Alt.
        let b = parse(DEFAULT).unwrap();
        assert_eq!(menu_stick_keys(&b), vec![0x12]);
        let b = parse("StickMouse = Mouse5\nA = Space").unwrap();
        assert_eq!(menu_stick_keys(&b), vec![6]);
        // Alt taken by a pad button or a native action line: no key at all.
        assert!(menu_stick_keys(&parse("A = LAlt").unwrap()).is_empty());
        assert!(menu_stick_keys(&parse("INPUT_DUCK = Alt").unwrap()).is_empty());
        // StickMouse itself may be Alt.
        assert_eq!(menu_stick_keys(&parse("StickMouse = Alt").unwrap()), vec![0x12]);
    }

    #[test]
    fn shoulder_keys_hold_the_pads_shoulders_on_menus_only() {
        let b = parse(DEFAULT).unwrap();
        let tab = |vk: u8| vk == 0x09;
        assert_eq!(shoulders_held(&b, UiMode::Menu, tab), LEFT_SHOULDER, "Tab held: LB held");
        assert_eq!(shoulders_held(&b, UiMode::Menu, |vk| vk == b'Q'), RIGHT_SHOULDER, "Q held: RB held");
        assert_eq!(shoulders_held(&b, UiMode::Menu, |_| false), 0, "let go: let go");
        assert_eq!(shoulders_held(&b, UiMode::None, tab), 0, "the world: the keys alone");
        assert_eq!(shoulders_held(&b, UiMode::Map, tab), 0, "the map: the keys alone");
        // Only the shoulder keys: Space (A), Esc (Menu), E (Y) press nothing.
        assert_eq!(shoulders_held(&b, UiMode::Menu, |vk| matches!(vk, 0x20 | 0x1B | b'E')), 0);
        // The tab actions' own keys by name, "none" and "@ context" left out.
        let b = parse("LB = Tab\nINPUT_GAME_MENU_TAB_LEFT = none, 1\nINPUT_FRONTEND_RB = 2 @ INPUT_JUMP\nINPUT_RELOAD = R").unwrap();
        assert_eq!(shoulders_held(&b, UiMode::Menu, |vk| vk == b'1'), LEFT_SHOULDER);
        assert_eq!(shoulders_held(&b, UiMode::Menu, |vk| vk == b'2'), RIGHT_SHOULDER);
        assert_eq!(shoulders_held(&b, UiMode::Menu, |vk| vk == b'R'), 0, "another action's key");
    }

    #[test]
    fn alt_tab_and_alt_enter_are_not_the_stick_until_alt_is_let_go() {
        let mut g = AltGuard::default();
        assert!(g.step(true, false), "Alt alone");
        assert!(!g.step(true, true), "Alt+Tab");
        assert!(!g.step(true, false), "Tab let go, Alt still down from Alt+Tab");
        assert!(!g.step(false, false), "Alt let go");
        assert!(g.step(true, false), "Alt pressed again");
    }
}

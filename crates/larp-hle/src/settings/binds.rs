//! The settings menu's Bindings page (F10): the keyboard and mouse bindings of
//! `bindings.ini` (`LARP_MNK_BINDINGS`, written by the launcher's Controls tab), shown and
//! rebound in the game. A row's keys are replaced by the next key or mouse button pressed and
//! written to the file at once (the rest of the file as it was); they are read at the game's
//! next start. The controller's buttons are the game's own: its sub-tab only says where aim
//! assist and the like are set.

use std::path::PathBuf;
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64};

/// The note on both sub-tabs.
pub(super) const NOTE: &str = "Please use the game menu to disable/control aim assist etc.";

/// Lines of the file that are settings, not bindings.
const NOT_BINDINGS: [&str; 14] = [
    "Sensitivity", "InvertY", "NativeAim", "MenuMouse", "Scheme", "VehicleKeys", "StickMouseBoth", "AimSensitivity", "SprintMode", "Sprint", "TurnCap",
    "MousePointing", "AimedSensitivity", "Acceleration",
];

/// The controller rows' names: the button and what it does in GTA VI's Default control scheme (on
/// foot; in a vehicle after "car:"), as the launcher's Controls tab has them.
const PAD_NAMES: [(&str, &str); 22] = [
    ("MoveUp", "Move forward (car: steer)"),
    ("MoveDown", "Move back (car: steer)"),
    ("MoveLeft", "Move left (car: steer)"),
    ("MoveRight", "Move right (car: steer)"),
    ("A", "A / Cross: jump, climb (car: handbrake)"),
    ("B", "B / Circle: crouch (car: headlights)"),
    ("X", "X / Square: melee"),
    ("Y", "Y / Triangle: interact, enter (car: exit)"),
    ("RT", "RT / R2: shoot (car: accelerate)"),
    ("LT", "LT / L2: aim (car: brake, reverse)"),
    ("RB", "RB / R1: cover (car: shoot)"),
    ("LB", "LB / L1: weapon wheel, holster (car: aim)"),
    ("LS", "LS click: run, twice: sprint (car: horn)"),
    ("RS", "RS click: look behind"),
    ("View", "View / Touchpad: map"),
    ("Menu", "Menu / Options: pause"),
    ("DpadUp", "D-pad up: phone"),
    ("DpadDown", "D-pad down: objective, minimap"),
    ("DpadLeft", "D-pad left: radio (car: left signal)"),
    ("DpadRight", "D-pad right: detonate (car: right signal)"),
    ("LookUp", "Right stick up (camera; hijacking)"),
    ("LookDown", "Right stick down (camera; hijacking)"),
];

/// The Classic control scheme's differences (bindings.ini `# Scheme = classic`).
const CLASSIC_NAMES: [(&str, &str); 4] = [
    ("A", "A / Cross: run, sprint (car: handbrake)"),
    ("X", "X / Square: jump, climb"),
    ("B", "B / Circle: melee (car: headlights)"),
    ("LS", "LS click: crouch (car: horn)"),
];

/// Actions whose game names say little, by what they do.
const ACTION_NAMES: [(&str, &str); 12] = [
    ("INPUT_RELOAD", "Reload"),
    ("INPUT_SWITCH_SHOULDER", "Aim over the other shoulder"),
    ("INPUT_QUICK_THROW_AIM", "Quick throw"),
    ("INPUT_DETONATE", "Detonate"),
    ("INPUT_NEXT_CAMERA", "Camera view"),
    ("INPUT_SWITCH_CAMERA", "Camera view (vehicle)"),
    ("INPUT_DIVE", "Dive"),
    ("INPUT_VEH_HANDBRAKE", "Vehicle: handbrake"),
    ("INPUT_VEH_HEADLIGHT_NEXT", "Vehicle: headlights"),
    ("INPUT_VEH_PREV_RADIO", "Vehicle: previous radio station"),
    ("INPUT_VEH_NEXT_RADIO", "Vehicle: next radio station"),
    ("INPUT_MAP_MENU_ACCEPT", "Map: set waypoint"),
];

/// One binding line of the file.
#[derive(Clone)]
pub(super) struct Binding {
    /// Its line in the file.
    line: usize,
    /// The name on the left of `=` (a controller row or `INPUT_...`).
    pub(super) key: String,
    pub(super) label: String,
    /// The keys on the right of `=`, as written.
    pub(super) value: String,
}

impl Binding {
    /// A binding with no line of a file (the page's tests).
    #[cfg(test)]
    pub(super) fn for_test(key: &str, value: &str) -> Self {
        Binding { line: usize::MAX, key: key.to_owned(), label: key.to_owned(), value: value.to_owned() }
    }
}

/// The file's path, if mouse and keyboard has one.
fn path() -> Option<PathBuf> {
    dilih_core::env::var_os("LARP_MNK_BINDINGS").filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn read_lines() -> Option<(Vec<String>, bool)> {
    let text = std::fs::read_to_string(path()?).ok()?;
    let crlf = text.contains("\r\n");
    Some((text.replace("\r\n", "\n").split('\n').map(str::to_owned).collect(), crlf))
}

fn label_of(key: &str, classic: bool, aliases: &[(String, String)]) -> String {
    let find = |list: &[(&str, &str)]| list.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, n)| (*n).to_owned());
    if classic && let Some(n) = find(&CLASSIC_NAMES) {
        return n;
    }
    if let Some(n) = find(&PAD_NAMES).or_else(|| find(&ACTION_NAMES)) {
        return n;
    }
    // A hashed action with an `Alias` line takes the alias's name (weapon slots).
    let named = aliases.iter().find(|(_, hash)| hash.eq_ignore_ascii_case(key)).map_or(key, |(name, _)| name.as_str());
    let bare = named.trim_start_matches("INPUT_");
    if bare.starts_with("0x") || bare.starts_with("0X") {
        return format!("Unnamed action {bare}");
    }
    // INPUT_VEH_CAR_ATTACK -> Vehicle: car attack; INPUT_SELECT_WEAPON_MELEE -> Select weapon melee
    let (prefix, rest) = match bare.split_once('_') {
        Some(("VEH", rest)) => ("Vehicle: ", rest),
        _ => ("", bare),
    };
    let words = rest.to_ascii_lowercase().replace('_', " ");
    let mut c = words.chars();
    let words: String = c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect());
    format!("{prefix}{words}")
}

/// The row of the mouse's look speed (bindings.ini `Sensitivity`), first on the page.
pub(super) const SENSITIVITY: &str = "Sensitivity";

/// bindings.ini's `Sensitivity` (a multiplier, 1.000 the default; a value under 0.2 is an older
/// file's stick speed, 0.045 its 1.000).
pub(super) fn sensitivity() -> f32 {
    let Some((lines, _)) = read_lines() else { return 1.0 };
    lines
        .iter()
        .filter_map(|l| l.split('#').next()?.split_once('='))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case(SENSITIVITY))
        .and_then(|(_, v)| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .map_or(1.0, |v| if v < 0.2 { v / 0.045 } else { v })
}

/// The row of the sensitivity when aimed in (bindings.ini `AimedSensitivity`, a multiplier of the
/// look's; 1.00 the default), second.
pub(super) const AIMED: &str = "AimedSensitivity";

/// `AimedSensitivity` set to `v`: at once and in the file.
pub(super) fn set_aimed(v: f32) -> Result<String, String> {
    let value = format!("{v:.2}");
    write_setting(AIMED, &value)?;
    crate::mouselook::set_aim_scale(v);
    tracing::info!(aimed_sensitivity = %value, "settings menu: the sensitivity when aimed in changed (at once; bindings.ini)");
    Ok(value)
}

/// The row of the turn speed cap (bindings.ini `TurnCap`, degrees a frame; 0, none, the default), third.
pub(super) const TURN_CAP: &str = "TurnCap";

/// Line `key = value` written (replaced, or added after the comments at the top).
fn write_setting(key: &str, value: &str) -> Result<(), String> {
    let (mut lines, crlf) = read_lines().ok_or("bindings.ini could not be read")?;
    let at = lines.iter().position(|l| l.split('#').next().and_then(|l| l.split_once('=')).is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key)));
    match at {
        Some(i) => lines[i] = format!("{key} = {value}"),
        None => {
            let i = lines.iter().position(|l| !l.trim_start().starts_with('#')).unwrap_or(lines.len());
            lines.insert(i, format!("{key} = {value}"));
        }
    }
    std::fs::write(path().ok_or("no bindings.ini")?, lines.join(if crlf { "\r\n" } else { "\n" })).map_err(|e| format!("bindings.ini not written: {e}"))
}

/// `Sensitivity` set to `v`: at once and in the file.
pub(super) fn set_sensitivity(v: f32) -> Result<String, String> {
    let value = format!("{v:.2}");
    write_setting(SENSITIVITY, &value)?;
    crate::native::set_look_speed(v);
    tracing::info!(sensitivity = %value, "settings menu: mouse sensitivity changed (at once; bindings.ini)");
    Ok(value)
}

/// `TurnCap` set to `deg` (0 none): at once and in the file.
pub(super) fn set_turn_cap(deg: f32) -> Result<String, String> {
    let value = format!("{deg:.1}");
    write_setting(TURN_CAP, &value)?;
    crate::mouselook::set_turn_cap(deg);
    tracing::info!(degrees_a_frame = %value, "settings menu: the mouse's turn cap changed (at once; bindings.ini)");
    Ok(value)
}

/// How a number row shows its value.
pub(super) fn shown(key: &str, value: &str) -> String {
    if key == TURN_CAP {
        if value.trim() == "0" { "off (0)".into() } else { format!("{value} degrees a frame") }
    } else {
        // The context an action's mapping is made in (`@ INPUT_X`) is the file's business, not the player's.
        value.split('@').next().unwrap_or(value).trim().to_owned()
    }
}

/// The file's bindings, in its order: the mouse's sensitivity first, the controller rows, then
/// actions by name.
pub(super) fn load() -> Vec<Binding> {
    let Some((lines, _)) = read_lines() else { return Vec::new() };
    let speed = crate::native::look_speed().unwrap_or_else(sensitivity);
    let cap = crate::mouselook::turn_cap_degrees();
    let mut out = vec![
        Binding { line: usize::MAX, key: SENSITIVITY.into(), label: "Mouse sensitivity".into(), value: format!("{speed:.2}") },
        Binding {
            line: usize::MAX,
            key: AIMED.into(),
            label: "Mouse sensitivity when aimed in".into(),
            value: format!("{:.2}", crate::mouselook::aimed_multiplier()),
        },
        Binding { line: usize::MAX, key: TURN_CAP.into(), label: "Turn speed cap".into(), value: format!("{cap:.0}") },
    ];
    // The control scheme the file was written for, and its weapon slots' names.
    let classic = lines.iter().any(|l| {
        let t = l.trim_start_matches('#').trim();
        t.split_once('=').is_some_and(|(k, v)| k.trim().eq_ignore_ascii_case("Scheme") && v.trim().eq_ignore_ascii_case("classic"))
    });
    let aliases: Vec<(String, String)> = lines
        .iter()
        .filter_map(|l| l.split('#').next()?.trim().strip_prefix("Alias ")?.split_once('='))
        .map(|(name, hash)| (name.trim().to_owned(), hash.trim().to_owned()))
        .collect();
    for (i, l) in lines.iter().enumerate() {
        let t = l.split('#').next().unwrap_or("").trim();
        let Some((k, v)) = t.split_once('=') else { continue };
        let k = k.trim();
        if k.is_empty() || k.contains(' ') || NOT_BINDINGS.iter().any(|n| n.eq_ignore_ascii_case(k)) {
            continue;
        }
        let mut label = label_of(k, classic, &aliases);
        // A weapon slot the file names only by its hash: by the number key it is on.
        if label.contains("0x") || label.contains("0X") {
            let key = v.split('@').next().unwrap_or("").trim();
            if key.len() == 1 && key.as_bytes()[0].is_ascii_digit() {
                label = format!("Weapon slot {key}");
            }
        }
        out.push(Binding { line: i, key: k.to_owned(), label, value: v.trim().to_owned() });
    }
    out
}

/// Whether there is a file to bind in.
pub(super) fn available() -> bool {
    path().is_some()
}

/// `b` bound to the key named `name` alone (an action's leading `none`, which takes the
/// controller button's keys off it, kept): the file's line rewritten at once. The binding's new
/// value, or why not.
pub(super) fn rebind(b: &Binding, name: &str) -> Result<String, String> {
    let (mut lines, crlf) = read_lines().ok_or("bindings.ini could not be read")?;
    let line = lines.get_mut(b.line).ok_or("bindings.ini changed: reopen the menu")?;
    let (left, right) = line.split_once('=').ok_or("bindings.ini changed: reopen the menu")?;
    if !left.trim().eq_ignore_ascii_case(&b.key) {
        return Err("bindings.ini changed: reopen the menu".into());
    }
    // A comment after the keys stays.
    let (keys, comment) = match right.split_once('#') {
        Some((k, c)) => (k, format!(" #{c}")),
        None => (right, String::new()),
    };
    let keep_none = keys.trim().to_ascii_lowercase().starts_with("none");
    // `@ INPUT_X` (made in another action's context) stays after the key.
    let context = keys.split_once('@').map(|(_, c)| format!(" @ {}", c.trim())).unwrap_or_default();
    let value = format!("{}{name}{context}", if keep_none { "none, " } else { "" });
    *line = format!("{} = {value}{comment}", left.trim_end());
    let text = lines.join(if crlf { "\r\n" } else { "\n" });
    std::fs::write(path().ok_or("no bindings.ini")?, text).map_err(|e| format!("bindings.ini not written: {e}"))?;
    tracing::info!(binding = %b.key, keys = %value, "settings menu: a binding changed in bindings.ini (taken at the next start)");
    Ok(value)
}

/// The name bindings.ini knows `vk` by (the launcher's names; `0x..` otherwise).
pub(super) fn key_name(vk: u8) -> String {
    match vk {
        1 => "Mouse1".into(),
        2 => "Mouse2".into(),
        4 => "Mouse3".into(),
        5 => "Mouse4".into(),
        6 => "Mouse5".into(),
        8 => "Backspace".into(),
        9 => "Tab".into(),
        13 => "Enter".into(),
        0x10 => "Shift".into(),
        0x11 => "Ctrl".into(),
        0x12 => "Alt".into(),
        0x14 => "Caps".into(),
        0x20 => "Space".into(),
        0x21 => "PgUp".into(),
        0x22 => "PgDn".into(),
        0x23 => "End".into(),
        0x24 => "Home".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0x2D => "Ins".into(),
        0x2E => "Del".into(),
        0x30..=0x39 | 0x41..=0x5A => char::from(vk).to_string(),
        0x60..=0x69 => format!("Num{}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0xA0 => "LShift".into(),
        0xA1 => "RShift".into(),
        0xA2 => "LCtrl".into(),
        0xA3 => "RCtrl".into(),
        0xA4 => "LAlt".into(),
        0xA5 => "RAlt".into(),
        _ => format!("0x{vk:02X}"),
    }
}

/// Waiting for a key: the keys held when it began (they must be let go first), then the first
/// key or mouse button pressed. Escape cancels (it cannot be bound here); F10 is the menu's.
///
/// Since 1.4 (`LARP_BIND_CAPTURE`, unset; `old` for the way before): it arms once the keys held when
/// it began (Enter, which began it, always among them) are let go, not once every key is, and the
/// first fresh press the window's messages show while it listens is kept ([`Taps`]), so a tap shorter
/// than a poll is not missed. The idea from suren1013's PR #342.
pub(super) struct Capture {
    armed: bool,
    /// The way before (`LARP_BIND_CAPTURE=old`): armed by an empty poll, keys by polls only.
    old: bool,
    /// The keys held when it began, Enter always (empty the old way).
    start: Vec<u8>,
    taps: &'static Taps,
}

pub(super) enum Captured {
    Waiting,
    Cancelled,
    Key(u8),
}

/// `LARP_BIND_CAPTURE=old`: F10's key capture the way before 1.4 ([`Capture`]).
fn capture_old() -> bool {
    static OLD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OLD.get_or_init(|| {
        let old = dilih_core::env::var("LARP_BIND_CAPTURE").is_ok_and(|v| v.trim().eq_ignore_ascii_case("old"));
        tracing::info!(
            old,
            "settings menu: a binding's key capture {} (LARP_BIND_CAPTURE)",
            if old { "waits for every key let go and reads keys by poll" } else { "arms when the starting key is let go and keeps a short tap" }
        );
        old
    })
}

/// The keys and mouse buttons held now.
fn held_now() -> Vec<u8> {
    (1u8..=0xFE).filter(|&vk| down(vk)).collect()
}

/// Keys the capture never binds: F10 (the menu's), the side Shift/Ctrl/Alt (the plain ones are
/// what the launcher writes), the Windows and menu keys, the IME's, Cancel, the reserved ones.
fn never_bound(vk: u8) -> bool {
    matches!(vk, 0x79 | 0xA0..=0xA5 | 0x5B | 0x5C | 0x5D | 0x15..=0x19 | 0x03 | 0x07 | 0x0A..=0x0C | 0x0E | 0x0F)
}

/// The key `held` names: any but a modifier first, else Shift, Ctrl or Alt.
fn pick(held: &[u8]) -> Option<u8> {
    held.iter()
        .copied()
        .find(|&vk| !never_bound(vk) && !matches!(vk, 0x10..=0x12))
        .or_else(|| held.iter().copied().find(|&vk| matches!(vk, 0x10..=0x12)))
}

impl Capture {
    pub(super) fn new() -> Self {
        Self::begin(capture_old(), held_now(), &TAPS)
    }

    /// A capture that begins with `held` down, noting the window's presses in `taps` (unless `old`).
    fn begin(old: bool, held: Vec<u8>, taps: &'static Taps) -> Self {
        if old {
            return Capture { armed: false, old, start: Vec::new(), taps };
        }
        let mut start = held;
        // Enter began it; its press may still be on its way to the window when this begins.
        if !start.contains(&0x0D) {
            start.push(0x0D);
        }
        taps.begin(&start);
        Capture { armed: false, old, start, taps }
    }

    /// One look at the keyboard and mouse buttons.
    pub(super) fn poll(&mut self) -> Captured {
        if self.old {
            return self.poll_old();
        }
        let held = held_now();
        self.poll_with(&held)
    }

    /// One poll with `held` down: a kept tap first, then (armed) the keys held.
    fn poll_with(&mut self, held: &[u8]) -> Captured {
        if let Some(vk) = self.taps.take() {
            return if vk == 0x1B { Captured::Cancelled } else { Captured::Key(vk) };
        }
        if !self.armed {
            // The keys held when it began let go (now, or a let-go the window saw).
            if self.start.iter().any(|&vk| held.contains(&vk) && !self.taps.released(vk)) {
                return Captured::Waiting;
            }
            self.armed = true;
        }
        if held.contains(&0x1B) {
            return Captured::Cancelled;
        }
        pick(held).map_or(Captured::Waiting, Captured::Key)
    }

    /// The way before 1.4 (`LARP_BIND_CAPTURE=old`).
    fn poll_old(&mut self) -> Captured {
        let held: Vec<u8> = (1u8..=0xFE).filter(|&vk| down(vk)).collect();
        if !self.armed {
            // Everything let go since the press that began it (Enter, A).
            if held.is_empty() {
                self.armed = true;
            }
            return Captured::Waiting;
        }
        if held.contains(&0x1B) {
            return Captured::Cancelled;
        }
        // The side's own Shift/Ctrl/Alt name a key only where the plain one is not bound;
        // the plain ones are what the launcher writes.
        let pick = held
            .iter()
            .copied()
            .filter(|&vk| !matches!(vk, 0x79 | 0xA0..=0xA5 | 0x5B | 0x5C | 0x5D | 0x15..=0x19 | 0x03 | 0x07 | 0x0A..=0x0C | 0x0E | 0x0F))
            .find(|&vk| vk != 0x10 && vk != 0x11 && vk != 0x12)
            .or_else(|| held.iter().copied().find(|&vk| matches!(vk, 0x10..=0x12)));
        match pick {
            Some(vk) => Captured::Key(vk),
            None => Captured::Waiting,
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        if !self.old {
            self.taps.end();
        }
    }
}

/// The presses the window's messages show while a capture listens (the window's thread notes them,
/// the menu's poll takes them). Only noted: every message goes on to the window as before.
pub(super) struct Taps {
    listening: AtomicBool,
    /// The first fresh press since it began: its virtual key, 0 none.
    first: AtomicU8,
    /// The keys held when it began, a bit each: their presses count only after a let-go is seen
    /// (the press that began it can reach the window after it began).
    stale: [AtomicU64; 4],
    /// Keys the window saw let go since it began, a bit each.
    released: [AtomicU64; 4],
}

/// The one [`Taps`] F10's capture uses.
pub(super) static TAPS: Taps = Taps::new();

fn bit(set: &[AtomicU64; 4], vk: u8) -> bool {
    set[usize::from(vk >> 6)].load(Relaxed) & (1 << (vk & 63)) != 0
}

fn set_bit(set: &[AtomicU64; 4], vk: u8) {
    set[usize::from(vk >> 6)].fetch_or(1 << (vk & 63), Relaxed);
}

impl Taps {
    pub(super) const fn new() -> Self {
        Taps {
            listening: AtomicBool::new(false),
            first: AtomicU8::new(0),
            stale: [const { AtomicU64::new(0) }; 4],
            released: [const { AtomicU64::new(0) }; 4],
        }
    }

    /// Listening begins with `held` down.
    fn begin(&self, held: &[u8]) {
        self.listening.store(false, Relaxed);
        self.first.store(0, Relaxed);
        for (stale, released) in self.stale.iter().zip(&self.released) {
            stale.store(0, Relaxed);
            released.store(0, Relaxed);
        }
        for &vk in held {
            set_bit(&self.stale, vk);
        }
        self.listening.store(true, Release);
    }

    fn end(&self) {
        self.listening.store(false, Relaxed);
        self.first.store(0, Relaxed);
    }

    /// The press kept, taken.
    fn take(&self) -> Option<u8> {
        Some(self.first.swap(0, Relaxed)).filter(|&vk| vk != 0)
    }

    /// Whether the window saw `vk` let go since listening began.
    fn released(&self, vk: u8) -> bool {
        bit(&self.released, vk)
    }

    /// A window message (any thread): a key's or mouse button's press or let-go, noted while
    /// listening. Nothing is taken from the window.
    pub(super) fn note(&self, message: u32, wparam: usize, lparam: isize) {
        use windows_sys::Win32::UI::WindowsAndMessaging as wm;
        if !self.listening.load(Acquire) {
            return;
        }
        let (vk, down) = match message {
            // Bit 30: the key was already down (a repeat), not a press.
            wm::WM_KEYDOWN | wm::WM_SYSKEYDOWN if lparam & (1 << 30) != 0 => return,
            wm::WM_KEYDOWN | wm::WM_SYSKEYDOWN => (wparam as u8, true),
            wm::WM_KEYUP | wm::WM_SYSKEYUP => (wparam as u8, false),
            wm::WM_LBUTTONDOWN => (1, true),
            wm::WM_LBUTTONUP => (1, false),
            wm::WM_RBUTTONDOWN => (2, true),
            wm::WM_RBUTTONUP => (2, false),
            wm::WM_MBUTTONDOWN => (4, true),
            wm::WM_MBUTTONUP => (4, false),
            // The high word of `wparam`: XBUTTON1 is Mouse4, XBUTTON2 Mouse5.
            wm::WM_XBUTTONDOWN | wm::WM_XBUTTONUP => {
                (if (wparam >> 16) & 0xffff == 2 { 6 } else { 5 }, message == wm::WM_XBUTTONDOWN)
            }
            _ => return,
        };
        if vk == 0 {
            return;
        }
        if !down {
            set_bit(&self.released, vk);
            return;
        }
        if never_bound(vk) || (bit(&self.stale, vk) && !bit(&self.released, vk)) {
            return;
        }
        let _ = self.first.compare_exchange(0, vk, Relaxed, Relaxed);
    }
}

/// A number typed with the keyboard (the top row's digits or the number pad's, a point, Backspace),
/// Enter to set it, Escape to leave it.
pub(super) struct Typing {
    text: String,
    was: [bool; 256],
    armed: bool,
}

pub(super) enum Typed {
    Editing,
    Cancelled,
    /// Enter: the number, or none if the text is not one.
    Done(Option<f32>),
}

impl Typing {
    pub(super) fn new() -> Self {
        Typing { text: String::new(), was: [false; 256], armed: false }
    }

    pub(super) fn text(&self) -> &str {
        &self.text
    }

    pub(super) fn poll(&mut self) -> Typed {
        let mut now = [false; 256];
        for vk in 1u8..=0xFE {
            now[usize::from(vk)] = down(vk);
        }
        if !self.armed {
            // The Enter or A that began it let go first.
            if !now.iter().any(|&d| d) {
                self.armed = true;
            }
            self.was = now;
            return Typed::Editing;
        }
        let pressed = |vk: u8| now[usize::from(vk)] && !self.was[usize::from(vk)];
        let mut out = Typed::Editing;
        if pressed(0x1B) {
            out = Typed::Cancelled;
        } else if pressed(0x0D) {
            out = Typed::Done(self.text.trim().parse::<f32>().ok().filter(|v| v.is_finite() && *v >= 0.0));
        } else if pressed(0x08) {
            self.text.pop();
        } else {
            for vk in (0x30u8..=0x39).chain(0x60..=0x69) {
                if pressed(vk) && self.text.len() < 6 {
                    self.text.push(char::from(b'0' + if vk >= 0x60 { vk - 0x60 } else { vk - 0x30 }));
                }
            }
            // The point: the main keyboard's (0xBE) or the number pad's (0x6E); a comma too.
            if (pressed(0xBE) || pressed(0x6E) || pressed(0xBC)) && !self.text.contains('.') && self.text.len() < 6 {
                self.text.push('.');
            }
        }
        self.was = now;
        out
    }
}

#[cfg(windows)]
fn down(vk: u8) -> bool {
    // SAFETY: a plain query.
    unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(i32::from(vk)) < 0 }
}

#[cfg(not(windows))]
fn down(_vk: u8) -> bool {
    false
}

/// `Acceleration` set to `a` (0 none): at once and in the file. For larp-frontier's pause-menu
/// Keyboard & Mouse screen, which needs its `bbc_mods` (not in this tree): not called here yet.
#[allow(dead_code)]
pub(super) fn set_acceleration(a: f32) -> Result<String, String> {
    let value = format!("{a:.2}");
    write_setting("Acceleration", &value)?;
    crate::mouselook::set_acceleration(a);
    tracing::info!(acceleration = %value, "settings menu: mouse acceleration changed (at once; bindings.ini)");
    Ok(value)
}

/// `InvertY` set: at once and in the file (as [`set_acceleration`]: not called here yet).
#[allow(dead_code)]
pub(super) fn set_invert(on: bool) -> Result<(), String> {
    write_setting("InvertY", if on { "1" } else { "0" })?;
    crate::mouselook::set_invert_y(on);
    Ok(())
}

#[cfg(test)]
mod capture_tests {
    use super::{Capture, Captured, Taps};
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;

    const ENTER: u8 = 0x0D;
    const ESC: u8 = 0x1B;
    const K: u8 = b'K';
    const W: u8 = b'W';

    /// Each test its own taps (the tests run at once).
    fn taps() -> &'static Taps {
        Box::leak(Box::new(Taps::new()))
    }

    fn key_down(t: &Taps, vk: u8) {
        t.note(wm::WM_KEYDOWN, usize::from(vk), 1);
    }

    fn key_repeat(t: &Taps, vk: u8) {
        t.note(wm::WM_KEYDOWN, usize::from(vk), 1 | (1 << 30));
    }

    fn key_up(t: &Taps, vk: u8) {
        t.note(wm::WM_KEYUP, usize::from(vk), 1 | (1 << 30) | (1 << 31));
    }

    fn key(c: Captured) -> Option<u8> {
        match c {
            Captured::Key(vk) => Some(vk),
            _ => None,
        }
    }

    fn waiting(c: &Captured) -> bool {
        matches!(c, Captured::Waiting)
    }

    #[test]
    fn it_waits_while_the_starting_key_is_held() {
        let t = taps();
        let mut c = Capture::begin(false, vec![ENTER], t);
        assert!(waiting(&c.poll_with(&[ENTER])));
        assert!(waiting(&c.poll_with(&[ENTER])));
        assert!(waiting(&c.poll_with(&[])), "armed, nothing pressed yet");
        assert_eq!(key(c.poll_with(&[K])), Some(K));
    }

    #[test]
    fn it_arms_on_the_starting_keys_release_with_another_key_still_held() {
        // The old way waited for an empty poll: K pressed before Enter was let go was missed.
        let t = taps();
        let mut c = Capture::begin(false, vec![ENTER], t);
        assert!(waiting(&c.poll_with(&[ENTER, K])));
        assert_eq!(key(c.poll_with(&[K])), Some(K));
    }

    #[test]
    fn a_key_held_since_the_start_holds_arming_until_let_go() {
        let t = taps();
        let mut c = Capture::begin(false, vec![ENTER, W], t);
        assert!(waiting(&c.poll_with(&[W])), "W held since the start");
        assert!(waiting(&c.poll_with(&[])));
        assert_eq!(key(c.poll_with(&[W])), Some(W), "pressed again: bound");
    }

    #[test]
    fn a_tap_between_polls_is_kept() {
        let t = taps();
        let mut c = Capture::begin(false, vec![ENTER], t);
        assert!(waiting(&c.poll_with(&[ENTER])));
        key_up(t, ENTER);
        // K pressed and let go before the next poll: the poll sees nothing held.
        key_down(t, K);
        key_up(t, K);
        assert_eq!(key(c.poll_with(&[])), Some(K));
    }

    #[test]
    fn only_the_first_tap_is_kept() {
        let t = taps();
        let mut c = Capture::begin(false, vec![ENTER], t);
        key_down(t, K);
        key_down(t, W);
        assert_eq!(key(c.poll_with(&[ENTER])), Some(K), "even before Enter is let go");
        assert!(waiting(&c.poll_with(&[ENTER])), "W was not kept");
    }

    #[test]
    fn the_starting_press_arriving_late_is_not_bound() {
        // Enter's own key-down can reach the window after the poll that began the capture.
        let t = taps();
        let mut c = Capture::begin(false, vec![], t);
        key_down(t, ENTER);
        assert!(waiting(&c.poll_with(&[ENTER])));
        key_up(t, ENTER);
        assert!(waiting(&c.poll_with(&[])));
        // A new press of Enter after its let-go: bound.
        key_down(t, ENTER);
        assert_eq!(key(c.poll_with(&[])), Some(ENTER));
    }

    #[test]
    fn repeats_are_not_presses() {
        let t = taps();
        let mut c = Capture::begin(false, vec![ENTER], t);
        key_repeat(t, K);
        assert!(waiting(&c.poll_with(&[ENTER])));
    }

    #[test]
    fn escape_cancels_tapped_or_held() {
        let t = taps();
        let mut c = Capture::begin(false, vec![ENTER], t);
        key_down(t, ESC);
        assert!(matches!(c.poll_with(&[ENTER]), Captured::Cancelled));
        let mut c = Capture::begin(false, vec![ENTER], t);
        assert!(waiting(&c.poll_with(&[])));
        assert!(matches!(c.poll_with(&[ESC]), Captured::Cancelled));
    }

    #[test]
    fn f10_windows_keys_and_side_modifiers_are_not_kept() {
        let t = taps();
        let mut c = Capture::begin(false, vec![ENTER], t);
        for vk in [0x79u8, 0x5B, 0x5C, 0xA0, 0xA3] {
            key_down(t, vk);
        }
        assert!(waiting(&c.poll_with(&[ENTER])));
        // The plain Shift from a message (the window names it so) is.
        key_down(t, 0x10);
        assert_eq!(key(c.poll_with(&[ENTER])), Some(0x10));
    }

    #[test]
    fn a_mouse_click_between_polls_is_kept() {
        let t = taps();
        let mut c = Capture::begin(false, vec![ENTER], t);
        t.note(wm::WM_XBUTTONDOWN, 2 << 16, 0);
        assert_eq!(key(c.poll_with(&[])), Some(6), "Mouse5");
        let mut c = Capture::begin(false, vec![ENTER], t);
        t.note(wm::WM_LBUTTONDOWN, 1, 0);
        assert_eq!(key(c.poll_with(&[])), Some(1), "Mouse1");
    }

    #[test]
    fn nothing_is_noted_unless_listening() {
        let t = taps();
        key_down(t, K);
        assert_eq!(t.take(), None);
        let c = Capture::begin(false, vec![ENTER], t);
        drop(c);
        key_down(t, K);
        assert_eq!(t.take(), None, "the capture ended");
    }

    #[test]
    fn a_new_capture_forgets_the_last_ones_taps() {
        let t = taps();
        let c = Capture::begin(false, vec![ENTER], t);
        key_down(t, K);
        drop(c);
        let mut c = Capture::begin(false, vec![ENTER], t);
        assert!(waiting(&c.poll_with(&[ENTER])));
    }

    #[test]
    fn the_old_way_notes_nothing_from_the_window() {
        let t = taps();
        let _c = Capture::begin(true, vec![ENTER], t);
        key_down(t, K);
        assert_eq!(t.take(), None);
    }

    #[test]
    fn pick_prefers_a_key_over_a_modifier() {
        assert_eq!(super::pick(&[0x10, K]), Some(K));
        assert_eq!(super::pick(&[0xA0, 0x10]), Some(0x10));
        assert_eq!(super::pick(&[0x79]), None);
    }
}

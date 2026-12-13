//! `LARP_NATIVE_MINIGAME_POINTING=1` (off by default): the mouse points the right stick (held
//! position, as `MousePointing` actions do: `super::pointing_active`) while the game has handed
//! the right stick to a minigame, found from the controls themselves, without holding Alt and
//! without the minigame's action named in bindings.ini (#314: the safe's dial).
//!
//! After skuza-oss/vodka 0.5.5 (8c65543, `native_actions.rs`; GPL-3.0-or-later): a control's
//! resolved enabled bit is bit 1 of its byte `+0x158` (set by `0x1401d66b0`, `or byte
//! [rcx+0x158], 2`; cleared by `0x1401d6790`, `and byte [rcx+0x158], 0xfd`, e.g. the scripts'
//! `DISABLE_CONTROL_ACTION`). The right stick is a minigame's when, with the mouse captured in
//! the world:
//! - a mapping of one of the known minigame stick actions ([`MINIGAME`]) under `RIGHT_X` or
//!   `RIGHT_Y` is active (`+0x41 == 1`) and its control enabled; or
//! - a camera look mapping ([`CAMERA_LOOK`]) there is active but its control disabled, none is
//!   active and enabled, and another right-stick mapping is active and enabled (the script turned
//!   the camera off and gave the stick to something else).
//!
//! The vodka version also took a right stick with no camera mapping active at all, and a longer
//! list of minigame names; neither is here (a context whose camera action has another name, a
//! vehicle's, would read as a minigame). Read-only: `super::copy` reads, the mapping list again
//! every 2 s, the states every 100 ms.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use super::{
    CONTROL_SIZE, CONTROLS_COUNT, RIGHT_X, RIGHT_Y, SOURCES_CAP, action_hash, copy, rd_u32, rd_u64,
};

/// The control's flags byte and its enabled bit.
const FLAGS: u64 = 0x158;
const ENABLED: u8 = 0x02;

/// Minigame actions that read the right stick as a position (vodka's six of GTA V's names, the
/// first two the hot-wiring ring's, seen here: `super::pointing_hashes`' note).
const MINIGAME: [&str; 6] = [
    "INPUT_LOCKPICK_RIGHT_LR",
    "INPUT_LOCKPICK_RIGHT_UD",
    "INPUT_MINIGAME_FISHING_RIGHT_AXIS_X",
    "INPUT_MINIGAME_FISHING_RIGHT_AXIS_Y",
    "INPUT_MINIGAME_ROTATE_RIGHT_STICK_X",
    "INPUT_MINIGAME_ROTATE_RIGHT_STICK_Y",
];

/// The camera's look actions on the right stick (on foot, aimed, in vehicles).
const CAMERA_LOOK: [&str; 16] = [
    "INPUT_LOOK_LR",
    "INPUT_LOOK_UD",
    "INPUT_LOOK_UP_ONLY",
    "INPUT_LOOK_DOWN_ONLY",
    "INPUT_LOOK_LEFT_ONLY",
    "INPUT_LOOK_RIGHT_ONLY",
    "INPUT_VEH_LOOK_LR",
    "INPUT_VEH_LOOK_UD",
    "INPUT_VEH_GUN_LR",
    "INPUT_VEH_GUN_UD",
    "INPUT_VEH_TURRET_LR",
    "INPUT_VEH_TURRET_UD",
    "INPUT_VEH_SUB_TURN_LR",
    "INPUT_VEH_SUB_PITCH_UD",
    "INPUT_AIM_LOOK_LR",
    "INPUT_AIM_LOOK_UD",
];

/// `LARP_NATIVE_MINIGAME_POINTING=1`, read once.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_NATIVE_MINIGAME_POINTING");
        if on {
            tracing::info!("native input: the mouse points the right stick while a minigame has it (LARP_NATIVE_MINIGAME_POINTING)");
        }
        on
    })
}

/// What a right-stick mapping is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Minigame,
    Camera,
    Other,
}

/// The right stick's mappings: (mapping, control index, its hash, what it is), and the controls'
/// array they index.
#[derive(Default)]
struct Mappings {
    list: Vec<(u64, u16, u32, Kind)>,
    controls: u64,
    count: usize,
}

/// One mapping's state now: (active, its control enabled).
type State = (bool, bool);

/// The right stick is a minigame's by the rule above: `states` each mapping's kind and state.
/// The mapping it was found by (its index in `states`).
fn minigame_of(states: &[(Kind, State)]) -> Option<usize> {
    let live = |s: &State| s.0 && s.1;
    if let Some(i) = states
        .iter()
        .position(|(k, s)| *k == Kind::Minigame && live(s))
    {
        return Some(i);
    }
    let camera_live = states.iter().any(|(k, s)| *k == Kind::Camera && live(s));
    let camera_disabled = states
        .iter()
        .any(|(k, s)| *k == Kind::Camera && s.0 && !s.1);
    if camera_live || !camera_disabled {
        return None;
    }
    states
        .iter()
        .position(|(k, s)| *k == Kind::Other && live(s))
}

/// The right stick's mappings as the game lists them now.
fn read_mappings(base: u64) -> Option<Mappings> {
    let h = copy(base + CONTROLS_COUNT as u64, 12)?;
    let (count, controls) = (rd_u32(&h, 0) as usize, rd_u64(&h, 4));
    if count == 0 || count >= 100_000 {
        return None;
    }
    let hashes = |names: &[&str]| names.iter().map(|n| action_hash(n)).collect::<Vec<u32>>();
    let (minigame, camera) = (hashes(&MINIGAME), hashes(&CAMERA_LOOK));
    let s = copy(base + SOURCES_CAP as u64, 16)?;
    let (groups, gptr) = (rd_u32(&s, 0) as usize & 0x0fff_ffff, rd_u64(&s, 8));
    let m = (groups > 0 && groups < 4096)
        .then(|| copy(gptr, groups * 0x790))
        .flatten()?;
    let mut list = Vec::new();
    for g in 0..groups {
        let blk = &m[g * 0x790..(g + 1) * 0x790];
        for j in 0..16 {
            let r = &blk[0x10 + j * 0x78..0x10 + (j + 1) * 0x78];
            if blk[j] >= 0x80 || !matches!(rd_u32(r, 0), RIGHT_X | RIGHT_Y) {
                continue;
            }
            for (n, p) in [
                (rd_u32(r, 0xc) as usize, rd_u64(r, 0x10)),
                (rd_u32(r, 0x1c) as usize, rd_u64(r, 0x20)),
            ] {
                if n == 0 || n > 256 {
                    continue;
                }
                let Some(l) = copy(p, n * 8) else { continue };
                for q in 0..n {
                    let mapping = rd_u64(&l, q * 8);
                    let Some(mb) = copy(mapping + 0x18, 2) else {
                        continue;
                    };
                    let ctl = u16::from_le_bytes([mb[0], mb[1]]);
                    if usize::from(ctl) >= count
                        || list.iter().any(|x: &(u64, u16, u32, Kind)| x.0 == mapping)
                    {
                        continue;
                    }
                    let Some(hb) = copy(
                        controls + (usize::from(ctl) * CONTROL_SIZE) as u64 + 0x128,
                        4,
                    ) else {
                        continue;
                    };
                    let hash = rd_u32(&hb, 0);
                    let kind = if minigame.contains(&hash) {
                        Kind::Minigame
                    } else if camera.contains(&hash) {
                        Kind::Camera
                    } else {
                        Kind::Other
                    };
                    list.push((mapping, ctl, hash, kind));
                }
            }
        }
    }
    Some(Mappings {
        list,
        controls,
        count,
    })
}

/// A mapping's state now, `None` if it no longer reads as that control's.
fn state_of(maps: &Mappings, mapping: u64, ctl: u16) -> Option<State> {
    let b = copy(mapping + 0x18, 0x30)?;
    if u16::from_le_bytes([b[0], b[1]]) != ctl || usize::from(ctl) >= maps.count {
        return None;
    }
    let flags = copy(
        maps.controls + (usize::from(ctl) * CONTROL_SIZE) as u64 + FLAGS,
        1,
    )?;
    Some((b[0x29] == 1, flags[0] & ENABLED != 0))
}

/// Whether the right stick is a minigame's now (each frame from `super::feed_wheel`; looked at
/// every 100 ms, the mappings found again every 2 s). Always false unless [`on`].
pub(super) fn active(base: u64) -> bool {
    static MAPS: Mutex<Option<(u64, Mappings)>> = Mutex::new(None);
    static LOOKED: AtomicU64 = AtomicU64::new(0);
    static ACTIVE: AtomicBool = AtomicBool::new(false);
    static EPOCH: OnceLock<std::time::Instant> = OnceLock::new();
    if !on() || base == 0 {
        return false;
    }
    if !crate::native::mouse_captured() {
        ACTIVE.store(false, Ordering::Relaxed);
        return false;
    }
    let now = EPOCH
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis() as u64
        + 1;
    let last = LOOKED.load(Ordering::Relaxed);
    if last != 0 && now.saturating_sub(last) < 100 {
        return ACTIVE.load(Ordering::Relaxed);
    }
    LOOKED.store(now, Ordering::Relaxed);
    let mut maps = MAPS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if maps
        .as_ref()
        .is_none_or(|(at, _)| now.saturating_sub(*at) >= 2000)
    {
        *maps = read_mappings(base).map(|m| (now, m));
    }
    let found = maps.as_ref().and_then(|(_, m)| {
        let states: Vec<(Kind, State)> = m
            .list
            .iter()
            .map(|&(mapping, ctl, _, kind)| {
                (kind, state_of(m, mapping, ctl).unwrap_or((false, false)))
            })
            .collect();
        minigame_of(&states).map(|i| m.list[i].2)
    });
    let is = found.is_some();
    if ACTIVE.swap(is, Ordering::Relaxed) != is {
        tracing::info!(
            on = is,
            control = format_args!("{:#010x}", found.unwrap_or(0)),
            "native input: the right stick is a minigame's (LARP_NATIVE_MINIGAME_POINTING): the mouse points it"
        );
    }
    is
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: State = (true, true);
    const OFF: State = (false, true);
    const DISABLED: State = (true, false);

    #[test]
    fn a_known_minigame_action_live_is_a_minigame() {
        assert_eq!(
            minigame_of(&[(Kind::Camera, ON), (Kind::Minigame, ON)]),
            Some(1)
        );
        assert_eq!(
            minigame_of(&[(Kind::Minigame, DISABLED), (Kind::Camera, ON)]),
            None
        );
        assert_eq!(minigame_of(&[(Kind::Minigame, OFF)]), None);
    }

    #[test]
    fn the_camera_turned_off_by_the_script_with_another_stick_action_live_is_a_minigame() {
        // Play: the camera's look live.
        assert_eq!(minigame_of(&[(Kind::Camera, ON), (Kind::Other, ON)]), None);
        // The look disabled, another right-stick action live: the dial.
        assert_eq!(
            minigame_of(&[
                (Kind::Camera, DISABLED),
                (Kind::Camera, OFF),
                (Kind::Other, ON)
            ]),
            Some(2)
        );
        // The look disabled and nothing else live (a cut-scene).
        assert_eq!(
            minigame_of(&[(Kind::Camera, DISABLED), (Kind::Other, OFF)]),
            None
        );
        // No camera mapping active at all (another context, a vehicle's look by another name): not taken.
        assert_eq!(minigame_of(&[(Kind::Camera, OFF), (Kind::Other, ON)]), None);
        assert_eq!(minigame_of(&[(Kind::Other, ON)]), None);
        // One look disabled, another live: play.
        assert_eq!(
            minigame_of(&[
                (Kind::Camera, DISABLED),
                (Kind::Camera, ON),
                (Kind::Other, ON)
            ]),
            None
        );
    }

    #[test]
    fn the_names_hash_as_the_game_names_them() {
        // The hot-wiring ring's right stick (super::pointing_hashes' note).
        assert_eq!(action_hash(MINIGAME[0]), 0xbd20_44f6);
        assert_eq!(action_hash(MINIGAME[1]), 0x1aaa_e62a);
        assert_eq!(action_hash(MINIGAME[4]), 0x39ce_21f8);
    }
}

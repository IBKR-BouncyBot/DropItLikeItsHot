//! The crowd and traffic density options (`crowd_density`, `traffic_density`; F10's World page,
//! `LARP_CROWD_DENSITY`, `LARP_TRAFFIC_DENSITY`): the title's population density getters
//! (`larp_game::hooks::Population`) return an `f32` in `xmm0`, and `apps/larp` `hooks.rs`
//! `population` detours them to multiply it by [`CROWD`] or [`TRAFFIC`] on its way back. From
//! vodka by skuza-oss (225e47f, GPL-3.0-or-later): its getters, its scales and its rule that a
//! group whose hooks were not all placed stays at 1.
//!
//! Ours: the hooks are placed only when a density under 100% is asked at the start (100% places
//! nothing, as before); from then on a change in F10 takes effect at once. Held to 25-100%, so
//! the people pool's active share (vodka's separate cap, held to 1) is the crowd's scale too.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// The lowest share offered (the menu's first choice; a variable below it is raised to it).
pub const LOWEST: f32 = 0.25;

/// What F10 says of a row whose hooks this run did not place.
pub const RESTART: &str = "a density under 100% places its hook at the start";

/// The scales the hooks multiply by, as `f32` bits: read by the detours' `vmulss` straight from
/// here, so 1.0 (the title's own) until a group's hooks are all placed.
pub static CROWD: AtomicU32 = AtomicU32::new(ONE);
pub static TRAFFIC: AtomicU32 = AtomicU32::new(ONE);

const ONE: u32 = 1.0_f32.to_bits();

/// What is asked (the file's or the variable's value, then F10's), as `f32` bits.
static ASKED_CROWD: AtomicU32 = AtomicU32::new(ONE);
static ASKED_TRAFFIC: AtomicU32 = AtomicU32::new(ONE);
/// The start tried to place the hooks ([`placing`]).
static TRIED: AtomicBool = AtomicBool::new(false);
static CROWD_HOOKED: AtomicBool = AtomicBool::new(false);
static TRAFFIC_HOOKED: AtomicBool = AtomicBool::new(false);

/// A share as it is applied: 25% to 100%; `None` or not a number is the title's own.
fn held(scale: Option<f32>) -> f32 {
    match scale {
        Some(v) if v.is_finite() => v.clamp(LOWEST, 1.0),
        _ => 1.0,
    }
}

fn load(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Acquire))
}

/// The hooks' scales from what is asked and which groups are hooked.
fn sync() {
    let crowd = if CROWD_HOOKED.load(Ordering::Acquire) { load(&ASKED_CROWD) } else { 1.0 };
    let traffic = if TRAFFIC_HOOKED.load(Ordering::Acquire) { load(&ASKED_TRAFFIC) } else { 1.0 };
    CROWD.store(crowd.to_bits(), Ordering::Release);
    TRAFFIC.store(traffic.to_bits(), Ordering::Release);
}

/// The crowd density asked (`None`: the game's own).
pub fn set_crowd(scale: Option<f32>) {
    ASKED_CROWD.store(held(scale).to_bits(), Ordering::Release);
    sync();
}

/// The traffic density asked (`None`: the game's own).
pub fn set_traffic(scale: Option<f32>) {
    ASKED_TRAFFIC.store(held(scale).to_bits(), Ordering::Release);
    sync();
}

/// The crowd density asked.
pub fn crowd() -> f32 {
    load(&ASKED_CROWD)
}

/// The traffic density asked.
pub fn traffic() -> f32 {
    load(&ASKED_TRAFFIC)
}

/// Whether the start should place the hooks: a density under 100% is asked. Marks the start as
/// having decided, so F10 says at once or at the next start ([`tried`]).
pub fn placing() -> bool {
    let asked = crowd() < 1.0 || traffic() < 1.0;
    TRIED.store(asked, Ordering::Release);
    asked
}

/// Whether this run tried to place the hooks: F10's rows then take effect at once.
pub fn tried() -> bool {
    TRIED.load(Ordering::Acquire)
}

/// Which groups had every hook placed (`apps/larp` `hooks.rs` `population`); a group that did
/// not stays at the title's own.
pub fn hooked(crowd: bool, traffic: bool) {
    CROWD_HOOKED.store(crowd, Ordering::Release);
    TRAFFIC_HOOKED.store(traffic, Ordering::Release);
    sync();
}

/// F10's line for the crowd row.
pub fn crowd_status() -> String {
    status(CROWD_HOOKED.load(Ordering::Acquire), crowd(), "people")
}

/// F10's line for the traffic row.
pub fn traffic_status() -> String {
    status(TRAFFIC_HOOKED.load(Ordering::Acquire), traffic(), "vehicles")
}

fn status(hooked: bool, asked: f32, what: &str) -> String {
    if !tried() {
        return String::new();
    }
    if hooked {
        format!("The game's {what} at {:.0}% of its own.", asked * 100.0)
    } else {
        format!("Not placed for this build (the log says why): the game's own {what}.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The state is the process's: one test at a time.
    static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn scales() -> (f32, f32) {
        (load(&CROWD), load(&TRAFFIC))
    }

    fn reset() {
        hooked(false, false);
        set_crowd(None);
        set_traffic(None);
        TRIED.store(false, Ordering::Release);
    }

    #[test]
    fn asked_shares_are_held_to_25_to_100_percent() {
        let _l = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        set_crowd(Some(0.1));
        assert_eq!(crowd(), LOWEST);
        set_crowd(Some(1.5));
        assert_eq!(crowd(), 1.0);
        set_crowd(Some(f32::NAN));
        assert_eq!(crowd(), 1.0);
        set_traffic(Some(0.5));
        assert_eq!(traffic(), 0.5);
        set_traffic(Some(f32::INFINITY));
        assert_eq!(traffic(), 1.0);
        reset();
    }

    #[test]
    fn the_hooks_multiply_by_one_until_their_group_is_placed() {
        let _l = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        set_crowd(Some(0.5));
        set_traffic(Some(0.75));
        assert_eq!(scales(), (1.0, 1.0), "nothing placed: the title's own");
        hooked(false, true);
        assert_eq!(scales(), (1.0, 0.75), "the crowd's hooks not all placed: its scale stays 1");
        hooked(true, true);
        assert_eq!(scales(), (0.5, 0.75));
        set_crowd(Some(0.25));
        assert_eq!(scales(), (0.25, 0.75), "F10's change reaches the hooks at once");
        set_crowd(None);
        set_traffic(None);
        assert_eq!(scales(), (1.0, 1.0), "100% multiplies by exactly 1");
        reset();
    }

    #[test]
    fn hooks_are_placed_only_for_a_density_under_100_percent() {
        let _l = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset();
        assert!(!placing(), "the default places nothing");
        assert!(!tried());
        set_crowd(Some(1.0));
        assert!(!placing(), "100% chosen places nothing");
        set_traffic(Some(0.5));
        assert!(placing());
        assert!(tried());
        reset();
    }
}

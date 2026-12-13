//! Native 1:1 mouse aiming for retail b99f876b, ported from Darner's
//! `mousehook.rs` (v2026.12.04.01; RVAs from the preferred base
//! `0x140000000`).
//!
//! `look_pull` (`0x140e4e3d0`) fills the `LookInputBlock` both cameras read
//! (`camOrbitAimRigNode::Update`, `camFirstPersonOrFreeCam::Update`) with
//! their heading and pitch deltas in radians. Its entry is hooked
//! (`larp_loader::callhook`) to take its return; when it returns, the raw
//! mouse counts gathered since (`WM_INPUT`) are scaled by the sensitivity
//! and the camera's own zoom scale (`+0x30`, `+0x34`) and added to its
//! heading (`+0x00`) and pitch (`+0x04`).
//!
//! The mouse is captured (hidden, held in the client area, its counts
//! taken) while the window has the focus, F10 is closed and the title is
//! in the world and not on a pause, frontend, shop or modal screen (its
//! globals, as Darner reads them). The weapon wheel gives the mouse back to
//! the right stick (`gameinput::mnk`).
//!
//! On the title's menus and map the cursor shows and points (Darner's map
//! and fwui hooks, below; the input side is `gameinput::menumouse`): the
//! menu item under it is selected, and the map's cursor follows it, a drag
//! pans the map and the wheel zooms about it. Not ported: the vehicle
//! camera's auto-centre.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use larp_loader::callhook::{self, Regs};

/// The build these offsets are of.
pub const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

const PREFERRED: usize = 0x1_4000_0000;
const LOOK_PULL: usize = 0x00e4_e3d0;
const LOOK_PULL_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53];
/// The engine's millisecond clock (u32), as `look_pull` reads it.
const ENGINE_TIME_MS: usize = 0x0abb_ef40;
const UI_FRONTEND_ACTIVE: usize = 0x0984_8c01;
const USER_PAUSE: usize = 0x0abb_e2e0;
const MENU_PAUSE: usize = 0x0abb_e2e1;
const SYS_PAUSE: usize = 0x0744_6278;
const EXTRA_PAUSE: usize = 0x0745_3ed0;
const UI_MODAL_MGR: usize = 0x09e2_4df8;
const LOCAL_PLAYER: usize = 0x0ab5_6e38;
const UI_HUD_MGR: usize = 0x0999_abd8;
const HUD_STD_STATE_VFN: usize = 0x04df_8430;
/// `joaat` hashes of HUD components.
const HUD_QUICK_SELECT: u32 = 0x2c79_0e9c;
const HUD_PAUSE_MENU: u32 = 0x01c4_6ad2;
const HUD_SHOP_MENU: u32 = 0x4ce0_2008;

/// Radians per mouse count at a zoom scale of 1 (Darner's default).
pub const DEFAULT_SENS: f32 = 0.0015;

/// The 1:1 look's speed from F10 (a multiplier of [`DEFAULT_SENS`]), at once.
pub(crate) fn set_sensitivity_multiplier(v: f32) {
    if SENS_BITS.load(Ordering::Relaxed) != 0 {
        SENS_BITS.store((DEFAULT_SENS * v).to_bits(), Ordering::Relaxed);
    }
}

/// The launcher's mouse sensitivity as a multiplier (bindings.ini `Sensitivity`, 1.000 the
/// default; `AimSensitivity` over [`DEFAULT_SENS`]): native keyboard and mouse's camera speed.
pub fn sensitivity_multiplier() -> f32 {
    crate::modules::gameinput::aim_settings()
        .and_then(|a| a.sensitivity)
        .map(|s| s / DEFAULT_SENS)
        .filter(|m| m.is_finite() && *m > 0.0)
        .unwrap_or(1.0)
}
/// Counts older than this when the look runs again are dropped: the
/// cameras did not run (a map, a cut-scene), and the camera must not jump.
/// 350 ms, not 100 (LarpCeption d2f1ae8 by larpalpatin, via Delusion 2.0.0): a frame or
/// streaming hitch past 100 ms dropped a whole fast swipe, the camera skipping it.
const STALE_US: u64 = 350_000;
/// A second look camera (the orbit and the first-person camera both run while one blends
/// into the other) gets the counts the first took when it runs in the same engine tick (the
/// engine's clock, [`ENGINE_TIME_MS`], unchanged) within [`BLEND_MAX_US`], or within
/// [`BLEND_US`] by the wall clock where the engine's clock reads 0. Before, a wall-clock
/// 1.5 ms alone: a slow frame put the second camera past it, so one camera turned by a fast
/// swipe and the other did not, and the character flicked between them (LarpCeption d2f1ae8).
const BLEND_US: u64 = 2_500;
const BLEND_MAX_US: u64 = 45_000;

static BASE: AtomicUsize = AtomicUsize::new(0);
static AFTER: AtomicUsize = AtomicUsize::new(0);
static SENS_BITS: AtomicU32 = AtomicU32::new(0);
static INVERT_Y: AtomicBool = AtomicBool::new(false);
static CAPTURED: AtomicBool = AtomicBool::new(false);
static RAW_DX: AtomicI32 = AtomicI32::new(0);
static RAW_DY: AtomicI32 = AtomicI32::new(0);
/// When the look last ran (µs since start), and the block and counts it
/// took: a second camera blending in within 1.5 ms gets the same counts.
static LAST_LOOK_US: AtomicU64 = AtomicU64::new(0);
/// `(block, when, engine ms, dx, dy)` of the last hand-out, for a second camera.
static LATCH: std::sync::Mutex<(usize, u64, u32, i32, i32)> = std::sync::Mutex::new((0, 0, 0, 0, 0));
/// The raw input thread owns the mouse's `WM_INPUT` ([`start_raw_thread`]).
static RAW_THREAD: AtomicBool = AtomicBool::new(false);
/// The window raw input was registered for.
static RAW_WINDOW: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// Active `look_pull` calls on this thread: (real return, block).
    static LOOK_CALLS: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
}

fn now_us() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_micros() as u64
}

fn ptr_ok(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 3) == 0
}

/// The look hook is in: the mouse aims 1:1.
pub fn installed() -> bool {
    BASE.load(Ordering::Acquire) != 0
}

/// Installs the look hook if mouse and keyboard is on (`bindings.ini`), its
/// `NativeAim` not off and the image (`blake3_hex`) is [`BUILD`]. Call
/// before the title runs.
pub fn install_for(blake3_hex: &str, base: usize) {
    let Some(aim) = crate::modules::gameinput::aim_settings() else { return };
    if !aim.native {
        tracing::info!("mouse aiming: through the right stick (NativeAim = 0)");
        return;
    }
    if blake3_hex != BUILD {
        tracing::info!("mouse aiming: through the right stick (no look hook for this build)");
        return;
    }
    // Native keyboard and mouse (`crate::native`) has the menus and the map (its own hooks on the
    // same functions): only the look here.
    let menus = aim.menus && !crate::native::enabled();
    // SAFETY: the image of [`BUILD`] at `base`, before the title runs.
    unsafe { install(base, aim.sensitivity, aim.invert_y, menus) };
}

/// Installs the look hook: `base` the title's image, of [`BUILD`];
/// `sensitivity` radians per count (`None`: the default), `invert_y` up and
/// down swapped.
///
/// # Safety
/// `base` is the mapped title image of [`BUILD`], and no title thread runs.
pub unsafe fn install(base: usize, sensitivity: Option<f32>, invert_y: bool, menus: bool) {
    let sens = sensitivity.filter(|s| s.is_finite() && *s > 0.0).unwrap_or(DEFAULT_SENS).clamp(0.00005, 0.05);
    SENS_BITS.store(sens.to_bits(), Ordering::Relaxed);
    INVERT_Y.store(invert_y, Ordering::Relaxed);
    let stub = match callhook::after_stub(look_returned) {
        Ok(stub) => stub,
        Err(e) => {
            tracing::warn!("mouse aiming: not in, its return stub was not made: {e}");
            return;
        }
    };
    AFTER.store(stub, Ordering::Relaxed);
    BASE.store(base, Ordering::Release);
    // SAFETY: the caller's promise; `hook_entry` compares the prologue first.
    match unsafe { callhook::hook_entry(base + LOOK_PULL, &LOOK_PULL_PROLOGUE, look_entered) } {
        Ok(()) => {
            tracing::info!(
                at = format_args!("{:#x}", PREFERRED + LOOK_PULL),
                sensitivity = sens,
                invert_y,
                "mouse aiming: 1:1 through the title's look (released on its menus, F10 and the weapon wheel)"
            );
            // SAFETY: as this function.
            if menus {
                unsafe { install_menus(base) };
            }
        }
        Err(e) => {
            BASE.store(0, Ordering::Release);
            tracing::warn!("mouse aiming: not in, the look's entry is not the code expected: {e}");
        }
    }
}

unsafe extern "C" fn look_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers and return slot.
    let regs = unsafe { &mut *regs };
    let block = regs.rcx;
    if !ptr_ok(block) {
        return;
    }
    LOOK_CALLS.with(|c| c.borrow_mut().push((regs.ret, block)));
    regs.ret = AFTER.load(Ordering::Relaxed) as u64;
}

unsafe extern "C" fn look_returned(_rax: u64, slot: *mut u64) {
    let Some((ret, block)) = LOOK_CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    // SAFETY: the stub's return-address slot.
    unsafe { *slot = ret };
    note_look(block);
    // `tools\mouse-360.cmd` (`LARP_MOUSE_MEASURE`): counts fed as a mouse would, the turn they made
    // read back when this look is done.
    measure::feed();
    let _measured = measure::Turn(block);
    // Native keyboard and mouse's own camera (`LARP_NATIVE_CAMERA=1`): the look is the game's
    // look actions' (`crate::native`); this hook observes, and caps the turn.
    // Aimed in (the right mouse button), the camera turns 1:1 here instead ([`aimed_direct`]): the
    // stick feed tops out at the game's aimed turn rate, which slowed a quick aimed move.
    let direct_aim = crate::native::enabled() && crate::native::native_camera() && aiming() && aimed_direct();
    if crate::native::enabled() && crate::native::native_camera() && !direct_aim {
        // (The counts are the stick feed's here; these are dropped, so aiming starts from none.)
        let _ = take_delta(block as usize);
        if larp_gpu::mousetrace::on() {
            let before = look_turn(block);
            turn_cap(block);
            let after = look_turn(block);
            larp_gpu::mousetrace::look(before, after, before != after, None);
        } else {
            turn_cap(block);
        }
        return;
    }
    let (dx, dy) = take_delta(block as usize);
    if dx == 0 && dy == 0 {
        return;
    }
    let _ = std::panic::catch_unwind(|| {
        let base = BASE.load(Ordering::Relaxed);
        let sens = if direct_aim {
            // The hip-fire camera's speed per count at this sensitivity (measured, 8 and 9 Dec: some 6
            // degrees per 1,000 counts per unit of sensitivity), times F10's When aimed; the zoom
            // below narrows it with the aimed view.
            let m = crate::native::look_speed().unwrap_or_else(sensitivity_multiplier);
            m * AIMED_RAD_PER_COUNT * aimed_scale() * launcher_look_scale()
        } else {
            f32::from_bits(SENS_BITS.load(Ordering::Relaxed)) * launcher_look_scale() * if aiming() { aimed_scale() } else { 1.0 }
        };
        // SAFETY: `block` is the live `LookInputBlock` the look just filled;
        // the engine clock lies in the image's data.
        unsafe {
            let zoom = |at: usize| {
                let z = (block as *const u8).add(at).cast::<f32>().read_unaligned();
                if z.is_finite() && (0.02..=2.0).contains(&z) { z } else { 1.0 }
            };
            let (sx, sy) = (zoom(0x30), zoom(0x34));
            // RAGE axes: mouse right turns clockwise (heading down), mouse
            // up (dy < 0) raises the pitch.
            // 1:1 (1.4): no acceleration; bindings.ini's `Acceleration` only under `LARP_MOUSE_ACCEL=1` ([`accel_factor`]).
            let accel = accel_factor(dx, dy);
            let mut dh = -(dx as f32) * sens * sx * accel;
            let mut dp = if INVERT_Y.load(Ordering::Relaxed) { dy as f32 } else { -(dy as f32) } * sens * sy * accel;
            // The turn cap (F10, bindings.ini `TurnCap`; none by default since 1.4): an absolute
            // wall, at most that much a frame; the rest is dropped, not turned later.
            let cap = turn_cap_rad();
            let len = (dh * dh + dp * dp).sqrt();
            let before = (dh, dp);
            if cap > 0.0 && len > cap {
                let k = cap / len;
                dh *= k;
                dp *= k;
            }
            larp_gpu::mousetrace::look(before, (dh, dp), before != (dh, dp), direct_aim.then_some((dx, dy)));
            let heading = (block as *mut u8).cast::<f32>();
            let pitch = (block as *mut u8).add(0x04).cast::<f32>();
            let (h, p) = (heading.read_unaligned(), pitch.read_unaligned());
            heading.write_unaligned(if h.is_finite() { h + dh } else { dh });
            pitch.write_unaligned(if p.is_finite() { p + dp } else { dp });
            // As a pad's look would leave it: the input fresh, now.
            let now_ms = ((base + ENGINE_TIME_MS) as *const u32).read_unaligned();
            (block as *mut u8).add(0x8c).cast::<f32>().write_unaligned(1.0);
            (block as *mut u8).add(0x90).cast::<u32>().write_unaligned(now_ms);
            (block as *mut u8).add(0x94).write(1);
        }
    });
}

/// The look block's turn as the look left it (heading, pitch; radians).
fn look_turn(block: u64) -> (f32, f32) {
    // SAFETY: `block` is the live `LookInputBlock` the look just filled.
    unsafe {
        let b = block as *const u8;
        (b.cast::<f32>().read_unaligned(), b.add(0x04).cast::<f32>().read_unaligned())
    }
}

/// The most the camera turns in a frame, radians: `LARP_NATIVE_TURN_CAP` degrees (none by default since 1.4;
/// 5 is where frame generation's pictures stopped breaking up around the player). What a
/// frame holds back is dropped. A fast flick turned the camera further in a frame than the game and frame generation
/// keep up with: a stutter, the player jumping between pictures. A controller's fastest turn is
/// well under it, so it holds the mouse only.
/// The turn cap in degrees a frame, as F10 or the start set it (f32 bits; `u32::MAX` not read yet).
static TURN_CAP_DEG: AtomicU32 = AtomicU32::new(u32::MAX);

/// The turn cap with nothing set: none (1.4: mouse look is 1:1, so a fast flick turns all the way). `TurnCap = 5`
/// in bindings.ini, F10 or `LARP_NATIVE_TURN_CAP=5` sets a cap (degrees a frame) for frame generation's pictures.
pub const DEFAULT_TURN_CAP: f32 = 0.0;

/// The turn cap in degrees a frame: `LARP_NATIVE_TURN_CAP`, else bindings.ini's `TurnCap` (F10,
/// Bindings), else none (0); then what F10 sets.
pub fn turn_cap_degrees() -> f32 {
    let bits = TURN_CAP_DEG.load(Ordering::Relaxed);
    if bits != u32::MAX {
        return f32::from_bits(bits);
    }
    let from_file = || {
        let text = std::fs::read_to_string(std::env::var_os("LARP_MNK_BINDINGS")?).ok()?;
        text.lines()
            .filter_map(|l| l.split('#').next()?.split_once('='))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case("TurnCap"))
            .and_then(|(_, v)| v.trim().parse::<f32>().ok())
    };
    let deg = std::env::var("LARP_NATIVE_TURN_CAP")
        .ok()
        .and_then(|v| v.trim().parse::<f32>().ok())
        .or_else(from_file)
        .filter(|v| v.is_finite() && *v >= 0.0)
        .unwrap_or(DEFAULT_TURN_CAP);
    TURN_CAP_DEG.store(deg.to_bits(), Ordering::Relaxed);
    deg
}

/// F10 sets the turn cap (degrees a frame; 0 none), at once.
pub fn set_turn_cap(deg: f32) {
    TURN_CAP_DEG.store(deg.max(0.0).to_bits(), Ordering::Relaxed);
}

fn turn_cap_rad() -> f32 {
    // (None while a 360 measurement runs: the turn the counts make is what is measured.)
    if measure::running() {
        return 0.0;
    }
    static SAID: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    let deg = turn_cap_degrees();
    SAID.get_or_init(|| {
        tracing::info!(degrees_a_frame = deg, "mouse: the camera's turn capped a frame, absolutely, the rest dropped (LARP_NATIVE_TURN_CAP or F10; 0 none)");
    });
    deg.to_radians()
}

/// Looks with nothing fed whose block still held a turn past a degree: the block holding the
/// camera's heading, not its turn, so the cap stands down (said once).
static TURN_CAP_OFF: AtomicBool = AtomicBool::new(false);
static STILL_LOOKS: AtomicU32 = AtomicU32::new(0);

/// The look block's turn (heading and pitch, radians, the look's own this call) shortened to
/// [`turn_cap_rad`] where longer, its direction kept.
fn turn_cap(block: u64) {
    let cap = turn_cap_rad();
    if cap <= 0.0 || TURN_CAP_OFF.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: `block` is the live `LookInputBlock` the look just filled (checked by the entry).
    unsafe {
        let heading = (block as *mut u8).cast::<f32>();
        let pitch = (block as *mut u8).add(0x04).cast::<f32>();
        let (h, p) = (heading.read_unaligned(), pitch.read_unaligned());
        if !h.is_finite() || !p.is_finite() {
            return;
        }
        let len = (h * h + p * p).sqrt();
        if !crate::native::fed() {
            // Nothing fed, yet the same large value look after look: a heading, not a turn (a
            // pad's turn changes from look to look).
            static LAST: AtomicU64 = AtomicU64::new(0);
            let both = (u64::from(h.to_bits()) << 32) | u64::from(p.to_bits());
            let same = LAST.swap(both, Ordering::Relaxed) == both;
            if len > 1f32.to_radians() && same {
                if STILL_LOOKS.fetch_add(1, Ordering::Relaxed) > 30 {
                    TURN_CAP_OFF.store(true, Ordering::Relaxed);
                    tracing::warn!(heading = h, pitch = p, "mouse: the look block holds no turn here; the turn cap is off");
                }
            } else {
                STILL_LOOKS.store(0, Ordering::Relaxed);
            }
            return;
        }
        // An absolute cap: below it the turn is the mouse's own, one to one; past it the turn is
        // the cap, its direction kept, and the rest dropped. (The soft knee bent turns from 60 %
        // of the cap and the carried rest kept turning the camera after the mouse stopped: the
        // slow, dragging feel.)
        if len > cap {
            heading.write_unaligned(h * cap / len);
            pitch.write_unaligned(p * cap / len);
        }
    }
}

/// The look block the look last filled, its heading and pitch then (f32 bits) and the number of
/// looks, and its zoom scale (`+0x20`): for native keyboard and mouse (`crate::native`).
static LOOK_BLOCK: AtomicU64 = AtomicU64::new(0);
static LOOK_HEADING: AtomicU32 = AtomicU32::new(0);
static LOOK_PITCH: AtomicU32 = AtomicU32::new(0);
static LOOK_COUNT: AtomicU32 = AtomicU32::new(0);
static LOOK_ZOOM: AtomicU32 = AtomicU32::new(0x3f80_0000);

fn note_look(block: u64) {
    // SAFETY: `block` is the live `LookInputBlock` the look just filled (checked by the entry).
    let (h, p, z) = unsafe {
        let at = |o: usize| (block as *const u8).add(o).cast::<f32>().read_unaligned();
        (at(0x00), at(0x04), at(0x20))
    };
    LOOK_BLOCK.store(block, Ordering::Relaxed);
    LOOK_HEADING.store(h.to_bits(), Ordering::Relaxed);
    LOOK_PITCH.store(p.to_bits(), Ordering::Relaxed);
    LOOK_COUNT.fetch_add(1, Ordering::Relaxed);
    let z = if z.is_finite() && (0.01..=4.0).contains(&z) { z } else { 1.0 };
    LOOK_ZOOM.store(z.to_bits(), Ordering::Relaxed);
}

/// The look block's heading and pitch at the last look, and the number of looks.
pub fn look_out() -> (f32, f32, u32) {
    (
        f32::from_bits(LOOK_HEADING.load(Ordering::Relaxed)),
        f32::from_bits(LOOK_PITCH.load(Ordering::Relaxed)),
        LOOK_COUNT.load(Ordering::Relaxed),
    )
}

/// The look block the look last filled (0 before the first).
pub fn look_block() -> u64 {
    LOOK_BLOCK.load(Ordering::Relaxed)
}

/// The last look block's zoom scale (`+0x20`: about 1 on foot, about 0.5 in binoculars).
pub fn look_zoom() -> f32 {
    f32::from_bits(LOOK_ZOOM.load(Ordering::Relaxed))
}

/// The mouse is on a stick, not the look (`mnk`: flying with `FlyMouse`, a
/// puzzle drag key held): the counts wait for [`take_raw`] instead.
static DIVERTED: AtomicBool = AtomicBool::new(false);
/// The look's sensitivity is multiplied by this (`AdsSensitivity` while
/// aiming a weapon on foot; 1 otherwise).
static AIM_SCALE_BITS: AtomicU32 = AtomicU32::new(0x3f80_0000);

/// Sends the mouse's counts to [`take_raw`] (`on`) or back to the look.
pub fn divert(on: bool) {
    if DIVERTED.swap(on, Ordering::Relaxed) != on {
        RAW_DX.store(0, Ordering::Relaxed);
        RAW_DY.store(0, Ordering::Relaxed);
    }
}

/// The counts gathered since the last call while [`divert`]ed.
pub fn take_raw() -> (i32, i32) {
    (RAW_DX.swap(0, Ordering::AcqRel), RAW_DY.swap(0, Ordering::AcqRel))
}

/// The sensitivity when aimed in (a multiplier of the look's, 0.10 to 2.00), at once (F10).
pub fn set_aim_scale(scale: f32) {
    let scale = if scale.is_finite() { scale.clamp(0.1, 2.0) } else { 1.0 };
    AIM_SCALE_BITS.store(scale.to_bits(), Ordering::Relaxed);
    AIM_SCALE_READ.store(true, Ordering::Relaxed);
}

static AIM_SCALE_READ: AtomicBool = AtomicBool::new(false);

/// The sensitivity when aimed in: bindings.ini's `AimedSensitivity` (1.00, the look's own, if
/// none), then what F10 sets. On top of the game's own slowing by the aim's zoom.
pub fn aimed_multiplier() -> f32 {
    if !AIM_SCALE_READ.swap(true, Ordering::Relaxed) {
        let from_file = || {
            let text = std::fs::read_to_string(std::env::var_os("LARP_MNK_BINDINGS")?).ok()?;
            text.lines()
                .filter_map(|l| l.split('#').next()?.split_once('='))
                .find(|(k, _)| k.trim().eq_ignore_ascii_case("AimedSensitivity"))
                .and_then(|(_, v)| v.trim().parse::<f32>().ok())
        };
        let v = from_file().filter(|v| v.is_finite() && *v > 0.0).unwrap_or(1.0).clamp(0.1, 2.0);
        AIM_SCALE_BITS.store(v.to_bits(), Ordering::Relaxed);
    }
    f32::from_bits(AIM_SCALE_BITS.load(Ordering::Relaxed))
}

/// Aimed in: the right mouse button (the aim, `LT`) held.
/// Radians a mouse count turns the aimed camera per unit of sensitivity ([`aimed_direct`]): the
/// native camera's hip-fire speed, about 6 degrees per 1,000 counts per unit.
const AIMED_RAD_PER_COUNT: f32 = 0.000_105;

/// Whether the aimed camera turns 1:1 through the look under the native camera (`LARP_AIM_DIRECT`,
/// on unless `0`): the stick feed is capped at the game's aimed turn rate, so a quick aimed move
/// slowed down, and the game's aim slowdown shaped it.
pub fn aimed_direct() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    installed()
        && *ON.get_or_init(|| {
            let on = !std::env::var("LARP_AIM_DIRECT").is_ok_and(|v| v.trim() == "0");
            tracing::info!(on, "mouse: aimed in, the camera turns 1:1 through the look, not the stick (LARP_AIM_DIRECT)");
            on
        })
}

fn aiming() -> bool {
    // SAFETY: a plain key query.
    unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(2) < 0 }
}

/// The counts for one run of the look on `block`.
fn take_delta(block: usize) -> (i32, i32) {
    if DIVERTED.load(Ordering::Relaxed) {
        return (0, 0);
    }
    let now = now_us();
    let last = LAST_LOOK_US.swap(now, Ordering::Relaxed);
    if (!CAPTURED.load(Ordering::Relaxed) && !measure::running())
        || radial_wheel_active()
        || STICK_MODE.load(Ordering::Relaxed)
        || now.saturating_sub(last) > STALE_US
    {
        RAW_DX.store(0, Ordering::Relaxed);
        RAW_DY.store(0, Ordering::Relaxed);
        return (0, 0);
    }
    let engine = engine_ms();
    let mut latch = LATCH.lock().unwrap_or_else(|e| e.into_inner());
    let (last_block, last_us, last_engine, last_dx, last_dy) = *latch;
    if same_tick(block, last_block, engine, last_engine, now.saturating_sub(last_us)) {
        return (last_dx, last_dy);
    }
    let dx = RAW_DX.swap(0, Ordering::AcqRel);
    let dy = RAW_DY.swap(0, Ordering::AcqRel);
    *latch = (block, now, engine, dx, dy);
    (dx, dy)
}

/// Whether a look on `block` belongs to the same engine tick as the last hand-out (on
/// `last_block`, `elapsed_us` ago): it then gets the same counts (LarpCeption d2f1ae8).
fn same_tick(block: usize, last_block: usize, engine_ms: u32, last_engine_ms: u32, elapsed_us: u64) -> bool {
    if block == last_block || last_block == 0 || elapsed_us >= BLEND_MAX_US {
        return false;
    }
    (engine_ms != 0 && engine_ms == last_engine_ms) || elapsed_us < BLEND_US
}

/// The engine's clock now (0 before the hook is in).
fn engine_ms() -> u32 {
    let base = BASE.load(Ordering::Relaxed);
    if base == 0 {
        return 0;
    }
    // SAFETY: the engine clock lies in the mapped image's data.
    unsafe { ((base + ENGINE_TIME_MS) as *const u32).read_unaligned() }
}

/// When the mouse last moved more than a jitter (raw input), microseconds.
static MOVED_US: AtomicU64 = AtomicU64::new(0);

/// Whether the mouse moved in the last 100 ms (the input used last, for the button prompts).
pub fn moved_lately() -> bool {
    let at = MOVED_US.load(Ordering::Relaxed);
    at != 0 && now_us().saturating_sub(at) < 100_000
}

/// The mouse is a stick for now (`StickMouse` held, `gameinput::mnk`): the look takes no counts.
static STICK_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Sets [`STICK_MODE`]; its counts gathered meanwhile are dropped when it ends.
pub fn set_stick_mode(on: bool) {
    if STICK_MODE.swap(on, Ordering::Relaxed) && !on {
        RAW_DX.store(0, Ordering::Relaxed);
        RAW_DY.store(0, Ordering::Relaxed);
    }
}

/// Whether the mouse is captured for the look now.
pub fn captured() -> bool {
    CAPTURED.load(Ordering::Relaxed)
}

/// Captures the mouse (`on`) for the look in `hwnd`, or lets it go: held in
/// the client area while captured. Called every poll; the counts gathered
/// while not captured are dropped.
pub fn set_captured(hwnd: *mut std::ffi::c_void, on: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::ClipCursor;
    let was = CAPTURED.swap(on, Ordering::Relaxed);
    if !on {
        RAW_DX.store(0, Ordering::Relaxed);
        RAW_DY.store(0, Ordering::Relaxed);
        if was {
            // SAFETY: releases the clip.
            unsafe { ClipCursor(std::ptr::null()) };
        }
        return;
    }
    clip_to(hwnd);
}

/// Holds the pointer in `hwnd`'s client area (one pixel in from each edge).
fn clip_to(hwnd: *mut std::ffi::c_void) {
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::WindowsAndMessaging::{ClipCursor, GetClientRect};
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: a window of this process; plain queries and a clip.
    unsafe {
        if GetClientRect(hwnd, &mut rect) == 0 {
            return;
        }
        let mut tl = POINT { x: rect.left, y: rect.top };
        let mut br = POINT { x: rect.right, y: rect.bottom };
        if ClientToScreen(hwnd, &mut tl) == 0 || ClientToScreen(hwnd, &mut br) == 0 || br.x - tl.x <= 4 || br.y - tl.y <= 4 {
            return;
        }
        let clip = RECT { left: tl.x + 1, top: tl.y + 1, right: br.x - 1, bottom: br.y - 1 };
        // Only when Windows does not hold this clip already: this runs at every poll of the
        // title's input, and a clip set again each time costs a trip into the window manager.
        let mut now = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let same = windows_sys::Win32::UI::WindowsAndMessaging::GetClipCursor(&mut now) != 0
            && (now.left, now.top, now.right, now.bottom) == (clip.left, clip.top, clip.right, clip.bottom);
        if !same {
            ClipCursor(&clip);
        }
    }
}

/// `LARP_MOUSE_CONFINE` (on unless `0`/`off`; the launcher's *Keep the mouse in the window*): while
/// mouse and keyboard is on and the game's window has the focus, the pointer is held in it in the
/// game's menus and the F10 menu too, not only while the look has it (a second screen, a click
/// beside the window, a fast flick no longer takes the focus away). F2 still frees it.
pub fn confine_wanted() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_MOUSE_CONFINE").is_ok_and(|v| matches!(v.trim(), "0" | "off")))
}

/// Whether [`confine`] holds the pointer now.
static CONFINED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Holds the pointer in `hwnd` (`on`), or lets it go unless the look holds it ([`set_captured`]).
/// Called every poll after [`set_captured`], so the clip is put back whenever Windows dropped it
/// (a focus change, another program's clip).
pub fn confine(hwnd: *mut std::ffi::c_void, on: bool) {
    let on = on && confine_wanted() && !hwnd.is_null();
    if !on {
        if CONFINED.swap(false, Ordering::Relaxed) && !captured() {
            // SAFETY: releases the clip.
            unsafe { windows_sys::Win32::UI::WindowsAndMessaging::ClipCursor(std::ptr::null()) };
        }
        return;
    }
    CONFINED.store(true, Ordering::Relaxed);
    clip_to(hwnd);
}

/// A window message for the look: raw input registered for the window the
/// first time it sends one, and `WM_INPUT`'s counts gathered while
/// captured. Every message goes on to the window.
pub fn window_message(hwnd: *mut std::ffi::c_void, message: u32, lparam: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::WM_INPUT;
    if !installed() || hwnd.is_null() {
        return;
    }
    // The window with the focus (the title's or the one shown in), on its
    // own thread; again only when the focus moves to another of ours.
    // SAFETY: a plain query.
    let foreground = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    if foreground == hwnd && RAW_WINDOW.swap(hwnd as usize, Ordering::Relaxed) != hwnd as usize {
        // The raw input thread, once; the game window where it can't start (or is off).
        if !RAW_THREAD.load(Ordering::Acquire) && !(raw_thread_wanted() && start_raw_thread()) {
            register_raw(hwnd);
        }
    }
    // (Whichever window the mouse's raw input is registered for gets its `WM_INPUT`, only
    // one: the game window's are taken too, should something register it there again.)
    if message == WM_INPUT && CAPTURED.load(Ordering::Relaxed) {
        crate::vehicle::note_mouse_motion();
        raw_input(lparam);
    }
}

/// `LARP_RAWINPUT_THREAD`: on unless `0`/`off`.
fn raw_thread_wanted() -> bool {
    !std::env::var("LARP_RAWINPUT_THREAD").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

unsafe extern "system" fn raw_sink(hwnd: windows_sys::Win32::Foundation::HWND, message: u32, wparam: usize, lparam: isize) -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::{DefWindowProcW, WM_INPUT};
    if message == WM_INPUT && CAPTURED.load(Ordering::Relaxed) {
        crate::vehicle::note_mouse_motion();
        raw_input(lparam);
    }
    // SAFETY: the default handling of our own window's message.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// The mouse's raw input on a thread of its own at the highest priority (a message-only
/// window, `RIDEV_INPUTSINK`), not behind the title's message loop, which runs once a frame:
/// at 30-40 fps a 1000-8000 Hz mouse's messages waited for it in bursts (LarpCeption d2f1ae8
/// by larpalpatin, as Delusion 2.0.0 adapted it; `LARP_RAWINPUT_THREAD=0` turns it off). The
/// counts are gathered as before; nothing in how they are scaled or handed out changes.
fn start_raw_thread() -> bool {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
    use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RIDEV_INPUTSINK, RegisterRawInputDevices};
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    let (tx, rx) = std::sync::mpsc::sync_channel::<Result<(), &'static str>>(1);
    let spawned = std::thread::Builder::new().name("larp raw mouse".into()).spawn(move || {
        // SAFETY: a message-only window of ours on this thread, and its message loop.
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
            let instance = GetModuleHandleW(std::ptr::null());
            let class: Vec<u16> = "LarpRawMouse\0".encode_utf16().collect();
            let wc = wm::WNDCLASSW { lpfnWndProc: Some(raw_sink), hInstance: instance, lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
            if wm::RegisterClassW(&wc) == 0 {
                let _ = tx.send(Err("its window class was refused"));
                return;
            }
            let hwnd = wm::CreateWindowExW(0, class.as_ptr(), std::ptr::null(), 0, 0, 0, 0, 0, wm::HWND_MESSAGE, std::ptr::null_mut(), instance, std::ptr::null());
            if hwnd.is_null() {
                let _ = tx.send(Err("its window was refused"));
                return;
            }
            let rid = RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x02, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd };
            if RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) == 0 {
                wm::DestroyWindow(hwnd);
                let _ = tx.send(Err("raw input was refused"));
                return;
            }
            RAW_THREAD.store(true, Ordering::Release);
            let _ = tx.send(Ok(()));
            let mut msg: wm::MSG = std::mem::zeroed();
            while wm::GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                wm::DispatchMessageW(&msg);
            }
        }
    });
    if spawned.is_err() {
        return false;
    }
    match rx.recv_timeout(std::time::Duration::from_secs(2)) {
        Ok(Ok(())) => {
            tracing::info!("mouse aiming: raw mouse input on its own thread (LARP_RAWINPUT_THREAD=0 puts it on the game window)");
            true
        }
        Ok(Err(why)) => {
            tracing::warn!(why, "mouse aiming: raw input thread did not start; on the game window");
            false
        }
        Err(_) => {
            tracing::warn!("mouse aiming: raw input thread did not answer; on the game window");
            false
        }
    }
}

fn register_raw(hwnd: *mut std::ffi::c_void) {
    use windows_sys::Win32::UI::Input::{RAWINPUTDEVICE, RegisterRawInputDevices};
    // The mouse (generic desktop page, usage 2), its messages to `hwnd`.
    let rid = RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x02, dwFlags: 0, hwndTarget: hwnd };
    // SAFETY: one device entry for a window of this process, on its thread.
    if unsafe { RegisterRawInputDevices(&rid, 1, size_of::<RAWINPUTDEVICE>() as u32) } == 0 {
        tracing::warn!(error = %std::io::Error::last_os_error(), "mouse aiming: raw mouse input not registered");
    } else {
        tracing::info!("mouse aiming: raw mouse input registered on the game window");
    }
}

fn raw_input(lparam: isize) {
    use windows_sys::Win32::UI::Input::{
        GetRawInputData, HRAWINPUT, MOUSE_MOVE_ABSOLUTE, RAWINPUT, RAWINPUTHEADER, RID_INPUT, RIM_TYPEMOUSE,
    };
    let mut buf = [0u64; 8];
    let mut size = size_of_val(&buf) as u32;
    // SAFETY: a buffer as large as a mouse's RAWINPUT (48 bytes on x64).
    let read = unsafe {
        GetRawInputData(lparam as HRAWINPUT, RID_INPUT, buf.as_mut_ptr().cast(), &mut size, size_of::<RAWINPUTHEADER>() as u32)
    };
    if read == u32::MAX || (read as usize) < size_of::<RAWINPUTHEADER>() {
        return;
    }
    // SAFETY: aligned, and at least the header was read.
    let raw = unsafe { &*(buf.as_ptr() as *const RAWINPUT) };
    if raw.header.dwType != RIM_TYPEMOUSE {
        return;
    }
    // SAFETY: a mouse's input.
    let mouse = unsafe { &raw.data.mouse };
    // Relative motion only (a tablet's absolute positions are left out).
    if mouse.usFlags & MOUSE_MOVE_ABSOLUTE == 0 {
        crate::native::on_raw_motion(mouse.lLastX, mouse.lLastY, true);
        RAW_DX.fetch_add(mouse.lLastX, Ordering::Relaxed);
        larp_gpu::mousetrace::raw(mouse.lLastX, mouse.lLastY);
        if mouse.lLastX.unsigned_abs() + mouse.lLastY.unsigned_abs() > 2 {
            MOVED_US.store(now_us(), Ordering::Relaxed);
        }
        RAW_DY.fetch_add(mouse.lLastY, Ordering::Relaxed);
    }
}

/// Whether a HUD component of `hash` shows, in the HUD manager's sorted
/// table (`entries`, `count` 16-byte entries), as the title's
/// `0x1452295a0` judges it.
///
/// # Safety
/// `entries` points at `count` entries of the live table.
unsafe fn hud_comp_visible(base: usize, entries: u64, count: usize, hash: u32) -> bool {
    let (mut lo, mut hi) = (0usize, count);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let entry = entries + (mid * 16) as u64;
        // SAFETY: inside the table (the caller).
        let entry_hash = unsafe { (entry as *const u32).read_unaligned() };
        match entry_hash.cmp(&hash) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            std::cmp::Ordering::Equal => {
                // SAFETY: pointers checked before each read.
                unsafe {
                    let comp = ((entry + 8) as *const u64).read_unaligned();
                    if !ptr_ok(comp) {
                        return false;
                    }
                    let vtbl = (comp as *const u64).read_unaligned();
                    if !ptr_ok(vtbl) || ((vtbl + 0x28) as *const u64).read_unaligned() != (base + HUD_STD_STATE_VFN) as u64 {
                        return false;
                    }
                    if ((comp + 0x3a) as *const u8).read() != 2 || ((comp + 0x38) as *const u16).read_unaligned() != 0 {
                        return false;
                    }
                    let vis = ((comp + 0x34) as *const u32).read_unaligned();
                    return (vis & 2) != 0 || (vis & 1) == 0;
                }
            }
        }
    }
    false
}

/// The HUD manager's table: (entries, count), where it reads.
///
/// # Safety
/// `base` is the title's image of [`BUILD`].
unsafe fn hud_table(base: usize) -> Option<(u64, usize)> {
    // SAFETY: the image's data (the caller), pointers checked.
    unsafe {
        let mgr = ((base + UI_HUD_MGR) as *const u64).read_unaligned();
        if !ptr_ok(mgr) {
            return None;
        }
        let entries = ((mgr + 0x20) as *const u64).read_unaligned();
        let count = ((mgr + 0x28) as *const u16).read_unaligned() as usize;
        ((1..=4096).contains(&count) && ptr_ok(entries)).then_some((entries, count))
    }
}

/// The weapon / equipment / radio wheel shows (and no pause or shop menu).
pub fn radial_wheel_active() -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || map_active() {
        return false;
    }
    // SAFETY: `BASE` is set only for the image of [`BUILD`].
    unsafe {
        let byte = |rva: usize| *((base + rva) as *const u8);
        if byte(UI_FRONTEND_ACTIVE) != 0
            || byte(USER_PAUSE) != 0
            || byte(MENU_PAUSE) != 0
            || byte(SYS_PAUSE) != 0
            || ((base + LOCAL_PLAYER) as *const u64).read_unaligned() == 0
        {
            return false;
        }
        let Some((entries, count)) = hud_table(base) else { return false };
        if hud_comp_visible(base, entries, count, HUD_PAUSE_MENU) || hud_comp_visible(base, entries, count, HUD_SHOP_MENU) {
            return false;
        }
        hud_comp_visible(base, entries, count, HUD_QUICK_SELECT)
    }
}

/// Why the mouse is not the look's now, of the title's screens: frontend,
/// pause, no player yet, the pause or shop menu, a modal; `None` in the
/// world (the weapon wheel included).
pub fn menu_or_paused() -> Option<&'static str> {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return None;
    }
    if map_active() {
        return Some("map");
    }
    // SAFETY: `BASE` is set only for the image of [`BUILD`].
    unsafe {
        let byte = |rva: usize| *((base + rva) as *const u8);
        if byte(UI_FRONTEND_ACTIVE) != 0 {
            return Some("frontend");
        }
        if byte(USER_PAUSE) != 0 {
            return Some("user_pause");
        }
        if byte(MENU_PAUSE) != 0 {
            return Some("menu_pause");
        }
        if byte(SYS_PAUSE) != 0 {
            return Some("sys_pause");
        }
        if ((base + LOCAL_PLAYER) as *const u64).read_unaligned() == 0 {
            return Some("no_local_player");
        }
        if let Some((entries, count)) = hud_table(base) {
            if hud_comp_visible(base, entries, count, HUD_PAUSE_MENU) {
                return Some("pause_menu");
            }
            if hud_comp_visible(base, entries, count, HUD_SHOP_MENU) {
                return Some("shop_menu");
            }
            if hud_comp_visible(base, entries, count, HUD_QUICK_SELECT) {
                return None;
            }
        }
        if ((base + EXTRA_PAUSE) as *const u32).read_unaligned() != 0 {
            return Some("extra_pause");
        }
        let modal = ((base + UI_MODAL_MGR) as *const u64).read_unaligned();
        if ptr_ok(modal) && ((modal + 0x14) as *const u32).read_unaligned() != 0 {
            return Some("modal");
        }
    }
    None
}

// ---- The map and the menus (Darner's map and fwui hooks) ----

const MAP_MGR: usize = 0x074f_c260;
const MAP_INPUT_HANDLER_VTABLE: usize = 0x061b_ae50;
const MAP_UPDATE_ENTRY: usize = 0x0232_2ea0;
const MAP_UPDATE_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
const MAP_BIND_INPUT: usize = 0x0232_3df0;
const MAP_BIND_PROLOGUE: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x40];
const MAP_UNBIND_INPUT: usize = 0x0232_2a20;
const MAP_UNBIND_PROLOGUE: [u8; 5] = [0x56, 0x48, 0x83, 0xec, 0x20];
const MAP_UNBIND_CHECK: [u8; 10] = [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x83, 0x79, 0x48, 0x00];
const MAP_DTOR_ENTRY: usize = 0x0232_2dc0;
const MAP_DTOR_PROLOGUE: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28];
const MAP_GET_CAM_SITE: usize = 0x0232_2ec3;
const MAP_GET_CAM_TARGET: usize = 0x0232_4020;
const MAP_CENTER_CURSOR_SITE: usize = 0x0232_3392;
const MAP_ADD_TARGET_DELTA: usize = 0x022d_aac0;
const MAP_ADD_TARGET_DELTA_PROLOGUE: [u8; 5] = [0x56, 0x48, 0x83, 0xec, 0x60];
const MAP_ZOOM_STEP_PIVOT: usize = 0x022d_af20;
const MAP_ZOOM_STEP_PIVOT_PROLOGUE: [u8; 12] = [0x48, 0x83, 0xec, 0x28, 0x48, 0x83, 0xb9, 0xc0, 0x01, 0x00, 0x00, 0x00];
const MAP_SCREEN_NORM_TO_WORLD: usize = 0x022d_a8c0;
const MAP_SCREEN_NORM_TO_WORLD_PROLOGUE: [u8; 8] = [0x56, 0x48, 0x83, 0xec, 0x30, 0x48, 0x89, 0xce];
const MAP_SET_INTERIOR_MODE: usize = 0x022d_a980;
const MAP_SET_INTERIOR_MODE_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x48];
const MAP_ON_DRAG_POST: usize = 0x022c_9be0;
const MAP_ON_DRAG_POST_PROLOGUE: [u8; 8] = [0x56, 0x48, 0x83, 0xec, 0x40, 0xc4, 0xe2, 0x79];
const MAP_SET_CURSOR_NORM: usize = 0x0232_46d0;
const MAP_SET_CURSOR_NORM_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x50, 0xc5];
const MAP_INIT_CURSOR: usize = 0x0232_4060;
const MAP_INIT_CURSOR_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x48, 0x48, 0x89];
const MAP_SET_CURSOR_ACTIVE: usize = 0x0232_40c0;
const MAP_SET_CURSOR_ACTIVE_PROLOGUE: [u8; 8] = [0x48, 0x81, 0xc1, 0x59, 0x01, 0x00, 0x00, 0x45];
const MAP_MARK_PANNED: usize = 0x0232_4120;
const MAP_MARK_PANNED_PROLOGUE: [u8; 8] = [0x38, 0x91, 0x5b, 0x01, 0x00, 0x00, 0x75, 0x01];
const MAP_MGR_RESET_IDLE: usize = 0x022d_dfc0;
const MAP_MGR_RESET_IDLE_PROLOGUE: [u8; 8] = [0xc7, 0x81, 0xb8, 0x04, 0x00, 0x00, 0x00, 0x00];
/// The map counts as open this long after its handler last updated.
const MAP_UPDATE_STALE_US: u64 = 250_000;
/// Map drag: Darner's default 2.5, at which the map follows the cursor 1:1.
const MAP_DRAG_SENS: f32 = 2.5;

const UI_SCREENS_LOOP: usize = 0x022b_f310;
const UI_SCREENS_LOOP_PROLOGUE: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20];
const FWUI_GET_BOUNDS: usize = 0x0108_abf0;
const FWUI_GET_BOUNDS_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x40, 0x48];
const FWUI_IS_FOCUSABLE_1: usize = 0x0232_f250;
const FWUI_IS_FOCUSABLE_1_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8d];
const FWUI_IS_FOCUSABLE_2: usize = 0x02a2_95f0;
const FWUI_IS_FOCUSABLE_2_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8d];
const FWUI_DYN_LIST_WIDGET: usize = 0x008e_84e0;
const FWUI_DYN_LIST_WIDGET_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8d];
const FWUI_LIST_ITEM_ID0: usize = 0x02a2_bc50;
const FWUI_LIST_ITEM_ID0_PROLOGUE: [u8; 8] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x89, 0xd6];
const FWUI_CTRL_PROCESS_FOCUS: usize = 0x0232_e580;
const FWUI_CTRL_PROCESS_FOCUS_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57];
const FWUI_CTRL_SET_TARGET: usize = 0x0232_f300;
const FWUI_CTRL_SET_TARGET_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
const FWUI_MGR_PROCESS_FOCUS: usize = 0x02a2_8670;
const FWUI_MGR_PROCESS_FOCUS_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53];
const FWUI_MGR_SET_TARGET: usize = 0x02a2_8820;
const FWUI_MGR_SET_TARGET_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57];

static MAP_CAM_AFTER: AtomicUsize = AtomicUsize::new(0);
static LIVE_MAP_HANDLER: AtomicUsize = AtomicUsize::new(0);
static LIVE_MAP_CAM: AtomicUsize = AtomicUsize::new(0);
static LAST_MAP_UPDATE_US: AtomicU64 = AtomicU64::new(0);
static MAP_HOOKED: AtomicBool = AtomicBool::new(false);
static MAP_ZOOM_HOOKED: AtomicBool = AtomicBool::new(false);
static MAP_HELPERS_OK: AtomicBool = AtomicBool::new(false);
static MAP_RAYCAST_OK: AtomicBool = AtomicBool::new(false);
static LOGGED_MAP: AtomicBool = AtomicBool::new(false);
/// The menus' and the map's mouse is on (`MenuMouse`, its hooks tried).
static MENUS_ON: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Active `get_map_cam` calls from the map's update on this thread: the real return.
    static MAP_CAM_CALLS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

use crate::modules::gameinput::menumouse::{self as mm, UiMode};

/// What the mouse is for now: the map, a menu, or the world (also with F10
/// open, or without the hooks).
pub fn ui_mode() -> UiMode {
    if crate::modules::gameinput::f10_open() {
        return UiMode::None;
    }
    // Native keyboard and mouse: its map hooks say when the map is open (these are not placed).
    if crate::native::enabled() && installed() {
        if crate::mapmouse::is_map_active() {
            return UiMode::Map;
        }
        return if menu_or_paused().is_some() { UiMode::Menu } else { UiMode::None };
    }
    if !MENUS_ON.load(Ordering::Relaxed) {
        return UiMode::None;
    }
    if map_active() {
        return UiMode::Map;
    }
    if menu_or_paused().is_some() { UiMode::Menu } else { UiMode::None }
}

/// The wheel zooms the map about the cursor (else the triggers zoom it).
pub fn map_zoom_hooked() -> bool {
    MAP_ZOOM_HOOKED.load(Ordering::Relaxed)
}

fn image_bytes(base: usize, rva: usize, n: usize) -> &'static [u8] {
    // SAFETY: inside the image of [`BUILD`] (its offsets).
    unsafe { std::slice::from_raw_parts((base + rva) as *const u8, n) }
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
struct Vec4([f32; 4]);

#[repr(C)]
struct HitTarget {
    widget: u64,
    slot_idx: i32,
    sub_idx: i32,
    item_id0: i32,
    item_id1: i32,
}

impl HitTarget {
    fn widget(widget: u64) -> Self {
        Self { widget, slot_idx: -1, sub_idx: -1, item_id0: -1, item_id1: -1 }
    }
}

unsafe fn widget_from_holder(holder: u64) -> Option<u64> {
    if !ptr_ok(holder) {
        return None;
    }
    // SAFETY: a widget holder (`0x14530dc70` reads `+0x10`).
    let w = unsafe { ((holder + 0x10) as *const u64).read_unaligned() };
    ptr_ok(w).then_some(w)
}

unsafe fn widget_visible(w: u64) -> bool {
    if !ptr_ok(w) {
        return false;
    }
    // SAFETY: an `fwuiWidget`; as `0x14530e200` reads its visibility.
    unsafe {
        ptr_ok((w as *const u64).read_unaligned())
            && ((w + 0x148) as *const u32).read_unaligned() & 0x400 == 0
            && ((w + 0x153) as *const u8).read() == 1
            && ((w + 0x155) as *const u8).read() == 1
    }
}

unsafe fn map_handler_bound(base: usize, handler: u64) -> bool {
    if base == 0 || !ptr_ok(handler) {
        return false;
    }
    // SAFETY: checked pointer; the handler's vtable, its behaviour active
    // (`+0x3c`) and its input bound (`+0x48`).
    unsafe {
        (handler as *const u64).read_unaligned() == (base + MAP_INPUT_HANDLER_VTABLE) as u64
            && ((handler + 0x3c) as *const u8).read() != 0
            && ptr_ok(((handler + 0x48) as *const u64).read_unaligned())
    }
}

unsafe fn map_active_at(base: usize, handler: u64, cam: u64, recent: bool) -> bool {
    // SAFETY: the handler checked first; the camera a visible widget with a viewport.
    unsafe {
        if !recent || !map_handler_bound(base, handler) {
            return false;
        }
        let cam = if ptr_ok(cam) && cam & 0x0f == 0 {
            cam
        } else {
            match widget_from_holder(((handler + 0x30) as *const u64).read_unaligned()) {
                Some(c) => c,
                None => return false,
            }
        };
        widget_visible(cam) && ptr_ok(((cam + 0x1c0) as *const u64).read_unaligned())
    }
}

/// The title's map is open and updating.
pub fn map_active() -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !MAP_HOOKED.load(Ordering::Relaxed) {
        return false;
    }
    let last = LAST_MAP_UPDATE_US.load(Ordering::Acquire);
    let recent = last != 0 && now_us().saturating_sub(last) <= MAP_UPDATE_STALE_US;
    // SAFETY: the image of [`BUILD`].
    unsafe {
        map_active_at(
            base,
            LIVE_MAP_HANDLER.load(Ordering::Acquire) as u64,
            LIVE_MAP_CAM.load(Ordering::Acquire) as u64,
            recent,
        )
    }
}

fn forget_map() {
    LIVE_MAP_HANDLER.store(0, Ordering::Release);
    LIVE_MAP_CAM.store(0, Ordering::Release);
    LAST_MAP_UPDATE_US.store(0, Ordering::Release);
    mm::set_map_cursor_active(false);
}

unsafe extern "C" fn map_update_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers.
    let handler = unsafe { (*regs).rcx };
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: checked pointers.
    unsafe {
        if base == 0
            || !ptr_ok(handler)
            || (handler as *const u64).read_unaligned() != (base + MAP_INPUT_HANDLER_VTABLE) as u64
        {
            return;
        }
        if map_handler_bound(base, handler) {
            LIVE_MAP_HANDLER.store(handler as usize, Ordering::Release);
            LAST_MAP_UPDATE_US.store(now_us().max(1), Ordering::Release);
        } else if LIVE_MAP_HANDLER.load(Ordering::Relaxed) == handler as usize {
            forget_map();
        }
    }
}

unsafe extern "C" fn map_bind_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers.
    let handler = unsafe { (*regs).rcx };
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: checked pointers.
    unsafe {
        if !map_handler_bound(base, handler) {
            return;
        }
        LIVE_MAP_HANDLER.store(handler as usize, Ordering::Release);
        LAST_MAP_UPDATE_US.store(now_us().max(1), Ordering::Release);
        if let Some(cam) = widget_from_holder(((handler + 0x30) as *const u64).read_unaligned())
            && cam & 0x0f == 0
        {
            LIVE_MAP_CAM.store(cam as usize, Ordering::Release);
        }
    }
}

unsafe extern "C" fn map_unbound(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers.
    let handler = unsafe { (*regs).rcx as usize };
    if handler != 0 && LIVE_MAP_HANDLER.load(Ordering::Acquire) == handler {
        forget_map();
    }
}

/// The map re-centres its cursor (`call MAP_SET_CURSOR_NORM` at
/// `0x142323392`): to the mouse's, while the mouse has the map.
unsafe extern "C" fn map_center_cursor_before(regs: *mut Regs) {
    if ui_mode() != UiMode::Map || !mm::map_cursor_active() {
        return;
    }
    // SAFETY: `callhook`'s saved registers.
    let regs = unsafe { &*regs };
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !ptr_ok(regs.rcx) || !ptr_ok(regs.rdx) {
        return;
    }
    // SAFETY: `rdx` the call's cursor buffer (`[f32; 4]` on its stack).
    unsafe {
        (regs.rdx as *mut [f32; 2]).write_unaligned(mm::cursor_norm());
        if MAP_HELPERS_OK.load(Ordering::Relaxed) && ((regs.rcx + 0x159) as *const u8).read() == 0 {
            let set_active: unsafe extern "C" fn(u64, u8) = std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
            set_active(regs.rcx, 1);
        }
    }
}

unsafe extern "C" fn map_get_cam_before(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers and return slot.
    let regs = unsafe { &mut *regs };
    MAP_CAM_CALLS.with(|c| c.borrow_mut().push(regs.ret));
    regs.ret = MAP_CAM_AFTER.load(Ordering::Relaxed) as u64;
}

unsafe fn ensure_map_cursor(base: usize, handler: u64) {
    if !MAP_HELPERS_OK.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: a live handler on the map's thread; as `0x1423237a6` starts its cursor.
    unsafe {
        if ((handler + 0x159) as *const u8).read() == 0 {
            let init: unsafe extern "C" fn(u64) = std::mem::transmute(base + MAP_INIT_CURSOR);
            let set_active: unsafe extern "C" fn(u64, u8) = std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
            init(handler);
            set_active(handler, 1);
        }
    }
}

unsafe fn after_pan_or_zoom(base: usize, handler: u64, cam: u64) {
    if !MAP_HELPERS_OK.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: live handler and camera; the helpers' prologues checked.
    unsafe {
        ((cam + 0x48b) as *mut u8).write(2);
        let on_drag_post: unsafe extern "C" fn(u64) = std::mem::transmute(base + MAP_ON_DRAG_POST);
        on_drag_post(cam);
        let mgr = ((base + MAP_MGR) as *const u64).read_unaligned();
        if ptr_ok(mgr) {
            let reset_idle: unsafe extern "C" fn(u64) = std::mem::transmute(base + MAP_MGR_RESET_IDLE);
            reset_idle(mgr);
        }
        let mark_panned: unsafe extern "C" fn(u64, u8) = std::mem::transmute(base + MAP_MARK_PANNED);
        mark_panned(handler, 1);
    }
}

unsafe fn cancel_pan_lerp(cam: u64) {
    // SAFETY: a live camera.
    unsafe {
        if ((cam + 0x350) as *const u32).read_unaligned() != 0 {
            ((cam + 0x350) as *mut u32).write_unaligned(0);
            ((cam + 0x478) as *mut u32).write_unaligned(0);
        }
    }
}

/// A drag as the world's motion under the cursor: both cursor points cast
/// onto the map's plane.
unsafe fn drag_world_delta(base: usize, cam: u64, step: mm::DragStep) -> Option<[f32; 2]> {
    if !MAP_RAYCAST_OK.load(Ordering::Relaxed) || step.prev_norm == step.cur_norm {
        return None;
    }
    let safe = |p: [f32; 2]| (0.02..=0.98).contains(&p[0]) && (0.12..=0.98).contains(&p[1]);
    let (a, b) = if safe(step.prev_norm) && safe(step.cur_norm) {
        (step.prev_norm, step.cur_norm)
    } else {
        let dx = (step.cur_norm[0] - step.prev_norm[0]).clamp(-0.8, 0.8);
        let dy = (step.cur_norm[1] - step.prev_norm[1]).clamp(-0.7, 0.7);
        ([0.5 - 0.5 * dx, 0.5 - 0.5 * dy], [0.5 + 0.5 * dx, 0.5 + 0.5 * dy])
    };
    // SAFETY: a live camera; the cast's prologue checked.
    unsafe {
        let viewport = ((cam + 0x1c0) as *const u64).read_unaligned();
        let plane = ((cam + 0x308) as *const f32).read_unaligned();
        if !ptr_ok(viewport) || !plane.is_finite() {
            return None;
        }
        let to_world: unsafe extern "C" fn(u64, *const [f32; 4], f32, *mut [f32; 4]) -> u8 =
            std::mem::transmute(base + MAP_SCREEN_NORM_TO_WORLD);
        let (pa, pb) = (Vec4([a[0], a[1], 0.0, 0.0]), Vec4([b[0], b[1], 0.0, 0.0]));
        let (mut wa, mut wb) = (Vec4([f32::NAN; 4]), Vec4([f32::NAN; 4]));
        if to_world(viewport, &pa.0, plane, &mut wa.0) == 0 || to_world(viewport, &pb.0, plane, &mut wb.0) == 0 {
            return None;
        }
        let k = MAP_DRAG_SENS / 2.5;
        let (dx, dy) = ((wa.0[0] - wb.0[0]) * k, (wa.0[1] - wb.0[1]) * k);
        (dx.is_finite() && dy.is_finite() && (dx != 0.0 || dy != 0.0) && dx.hypot(dy) <= 8_000.0).then_some([dx, dy])
    }
}

/// Without the cast: pixels rotated by the map's heading over its zoom.
fn drag_pixels_delta(dx: i32, dy: i32, heading_deg: f32, zoom: f32) -> [f32; 2] {
    let (u, v) = (-(dx as f32), dy as f32);
    let zoom = if zoom.is_finite() && zoom > 0.05 { zoom } else { 1.0 };
    let (s, c) = if heading_deg.is_finite() { heading_deg.to_radians().sin_cos() } else { (0.0, 1.0) };
    let k = MAP_DRAG_SENS / zoom;
    [(u * c + v * s) * k, (v * c - u * s) * k]
}

unsafe extern "C" fn map_cam_returned(rax: u64, slot: *mut u64) {
    let Some(ret) = MAP_CAM_CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    // SAFETY: the stub's return-address slot.
    unsafe { *slot = ret };
    let base = BASE.load(Ordering::Acquire);
    let handler = LIVE_MAP_HANDLER.load(Ordering::Acquire) as u64;
    let cam = rax;
    // SAFETY: pointers checked before the map's state is read.
    if base == 0 || !ptr_ok(cam) || cam & 0x0f != 0 || !unsafe { map_active_at(base, handler, cam, true) } {
        let _ = (mm::take_drag(), mm::take_zoom_wheel());
        return;
    }
    LIVE_MAP_CAM.store(cam as usize, Ordering::Release);
    LAST_MAP_UPDATE_US.store(now_us().max(1), Ordering::Release);
    if !LOGGED_MAP.swap(true, Ordering::Relaxed) {
        tracing::info!("menu mouse: the map is open, its cursor follows the mouse");
    }
    if ui_mode() != UiMode::Map {
        let _ = (mm::take_drag(), mm::take_zoom_wheel());
        return;
    }
    // Opening: what is queued waits.
    // SAFETY: a live camera.
    if unsafe { ((cam + 0x450) as *const u32).read_unaligned() } != 0 {
        return;
    }
    let drag = mm::take_drag();
    let wheel = mm::take_zoom_wheel();
    let follow = mm::map_cursor_active();
    if !follow && drag.is_none() && wheel == 0 {
        return;
    }
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: handler and camera live on this, the map's, thread; every
        // function called had its prologue checked at install.
        unsafe {
            if follow && MAP_HELPERS_OK.load(Ordering::Relaxed) {
                ensure_map_cursor(base, handler);
                // Not locked onto a blip or pulled toward one while the mouse points.
                ((cam + 0x48b) as *mut u8).write(2);
                let norm = mm::cursor_norm();
                let set_norm: unsafe extern "C" fn(u64, *const [f32; 2]) =
                    std::mem::transmute(base + MAP_SET_CURSOR_NORM);
                let set_active: unsafe extern "C" fn(u64, u8) = std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
                set_norm(handler, &norm);
                set_active(handler, 1);
            }
            if let Some(step) = drag {
                ensure_map_cursor(base, handler);
                cancel_pan_lerp(cam);
                let delta = drag_world_delta(base, cam, step).unwrap_or_else(|| {
                    let heading = ((cam + 0x238) as *const f32).read_unaligned();
                    let zoom = ((cam + 0x314) as *const f32).read_unaligned();
                    drag_pixels_delta(step.dx_px, step.dy_px, heading, zoom)
                });
                if delta.iter().all(|d| d.is_finite()) && delta != [0.0, 0.0] {
                    let d = Vec4([delta[0], delta[1], 0.0, 0.0]);
                    let add: unsafe extern "C" fn(u64, *const [f32; 4]) -> u8 =
                        std::mem::transmute(base + MAP_ADD_TARGET_DELTA);
                    let _ = add(cam, &d.0);
                    after_pan_or_zoom(base, handler, cam);
                }
            }
            if wheel != 0 && MAP_ZOOM_HOOKED.load(Ordering::Relaxed) {
                ensure_map_cursor(base, handler);
                cancel_pan_lerp(cam);
                if ((cam + 0x3cc) as *const u8).read() != 0 {
                    // An interior's map: out of it on a wheel down (unless the title locks it).
                    let mgr = ((base + MAP_MGR) as *const u64).read_unaligned();
                    let locked = ptr_ok(mgr) && ((mgr + 0x486) as *const u8).read() != 0;
                    if wheel < 0 && !locked && MAP_HELPERS_OK.load(Ordering::Relaxed) {
                        let set_interior: unsafe extern "C" fn(u64, u8, u8) =
                            std::mem::transmute(base + MAP_SET_INTERIOR_MODE);
                        let set_active: unsafe extern "C" fn(u64, u8) =
                            std::mem::transmute(base + MAP_SET_CURSOR_ACTIVE);
                        set_interior(cam, 0, 1);
                        set_active(handler, 1);
                        after_pan_or_zoom(base, handler, cam);
                    }
                } else {
                    let factor = 1.24_f32.powf((wheel as f32 / 120.0).clamp(-12.0, 12.0));
                    if factor.is_finite() && factor > 0.0 {
                        let [x, y] = mm::cursor_norm();
                        let pivot = Vec4([x, y, 0.0, 0.0]);
                        let zoom: unsafe extern "C" fn(u64, f32, *const [f32; 4]) -> u8 =
                            std::mem::transmute(base + MAP_ZOOM_STEP_PIVOT);
                        let _ = zoom(cam, factor, &pivot.0);
                        after_pan_or_zoom(base, handler, cam);
                    }
                }
            }
        }
    });
}

unsafe fn focus_input_active(node: u64) -> bool {
    // SAFETY: checked pointers; as `0x14232f2f0`.
    unsafe {
        ptr_ok(node) && {
            let p = ((node + 0x48) as *const u64).read_unaligned();
            ptr_ok(p) && ((p + 0x20) as *const u8).read() != 0
        }
    }
}

unsafe fn top_root_widget(mut w: u64) -> u64 {
    for _ in 0..16 {
        // SAFETY: checked pointers; the parent at `+0x70`.
        let parent = unsafe { ((w + 0x70) as *const u64).read_unaligned() };
        if !ptr_ok(parent) || parent == w {
            break;
        }
        w = parent;
    }
    w
}

unsafe fn widget_bounds(base: usize, w: u64) -> Option<[f32; 4]> {
    let mut rect = Vec4::default();
    // SAFETY: a live widget; the prologue checked.
    unsafe {
        let get: unsafe extern "C" fn(u64, *mut [f32; 4]) = std::mem::transmute(base + FWUI_GET_BOUNDS);
        get(w, &mut rect.0);
    }
    (rect.0.iter().all(|v| v.is_finite()) && rect.0[2] > 1e-4 && rect.0[3] > 1e-4).then_some(rect.0)
}

/// The area of `rect` (x, y, w, h) if it holds the point.
fn rect_area_at(rect: [f32; 4], px: f32, py: f32) -> Option<f32> {
    let [x, y, w, h] = rect;
    const EPS: f32 = 0.001;
    (w > 0.0 && h > 0.0 && px >= x - EPS && px <= x + w + EPS && py >= y - EPS && py <= y + h + EPS)
        .then_some(w * h)
}

#[derive(Clone, Copy)]
enum Hover {
    /// A focus controller's (`mgr == false`) or a focus manager's widget.
    Widget { mgr: bool, root: u64, widget: u64 },
    /// An item of a list.
    ListItem { mgr: bool, root: u64, list: u64, list_widget: u64, id0: i32 },
}

/// The smallest under the cursor wins.
fn consider(best: &mut Option<(f32, Hover)>, area: f32, hover: Hover) {
    if area > 0.0 && best.is_none_or(|(a, _)| area < a) {
        *best = Some((area, hover));
    }
}

unsafe fn hovered_list_item(base: usize, root: u64, px: f32, py: f32, depth: usize) -> Option<(i32, f32)> {
    // SAFETY: live widgets; the prologues checked.
    unsafe {
        if depth > 5 || !widget_visible(root) {
            return None;
        }
        let count = ((root + 0x16c) as *const i32).read_unaligned();
        let children = ((root + 0x170) as *const u64).read_unaligned();
        if !(1..=512).contains(&count) || !ptr_ok(children) {
            return None;
        }
        let dyn_list: unsafe extern "C" fn(u64) -> u64 = std::mem::transmute(base + FWUI_DYN_LIST_WIDGET);
        let item_id0: unsafe extern "C" fn(u64, i32) -> i32 = std::mem::transmute(base + FWUI_LIST_ITEM_ID0);
        let is_list = dyn_list(root) != 0;
        let mut best: Option<(i32, f32)> = None;
        for i in 0..count as usize {
            let child = ((children + (i * 8) as u64) as *const u64).read_unaligned();
            if !widget_visible(child) {
                continue;
            }
            if let Some((id, area)) = hovered_list_item(base, child, px, py, depth + 1)
                && best.is_none_or(|(_, a)| area < a)
            {
                best = Some((id, area));
            }
            if is_list
                && let Some(bounds) = widget_bounds(base, child)
                && let Some(area) = rect_area_at(bounds, px, py)
                && best.is_none_or(|(_, a)| area < a)
            {
                let id = item_id0(root, i as i32);
                if id != -1 {
                    best = Some((id, area));
                }
            }
        }
        best
    }
}

/// Walks a focus controller's (`mgr == false`) or a sibling focus
/// manager's tree for what is under the cursor; their layouts differ by a
/// few offsets.
#[allow(clippy::too_many_arguments)]
unsafe fn walk_focus(
    base: usize,
    mgr: bool,
    root: u64,
    node: u64,
    px: f32,
    py: f32,
    depth: usize,
    best: &mut Option<(f32, Hover)>,
) {
    let (children_at, count_at, list_at, focusable) =
        if mgr { (0x58, 0x60, 0x198, base + FWUI_IS_FOCUSABLE_2) } else { (0x60, 0x68, 0x1a8, base + FWUI_IS_FOCUSABLE_1) };
    // SAFETY: live focus nodes (checked as they are reached); prologues checked.
    unsafe {
        if depth > 6 || !focus_input_active(node) {
            return;
        }
        let focusable: unsafe extern "C" fn(u64) -> u8 = std::mem::transmute(focusable);
        let count = ((node + count_at) as *const u16).read_unaligned() as usize;
        let children = ((node + children_at) as *const u64).read_unaligned();
        if (1..=256).contains(&count) && ptr_ok(children) {
            for i in 0..count {
                let child = ((children + (i * 8) as u64) as *const u64).read_unaligned();
                if !focus_input_active(child) {
                    continue;
                }
                let Some(w) = widget_from_holder(((child + 0x30) as *const u64).read_unaligned()) else { continue };
                if !widget_visible(w) {
                    continue;
                }
                let sub = ((child + count_at) as *const u16).read_unaligned();
                if sub > 0 {
                    walk_focus(base, mgr, root, child, px, py, depth + 1, best);
                }
                if focusable(child) == 0 {
                    continue;
                }
                if ((child + list_at) as *const u32).read_unaligned() != 0 {
                    if let Some((id0, area)) = hovered_list_item(base, w, px, py, 0) {
                        consider(best, area, Hover::ListItem { mgr, root, list: child, list_widget: w, id0 });
                    }
                } else if sub == 0
                    && let Some(bounds) = widget_bounds(base, w)
                    && let Some(area) = rect_area_at(bounds, px, py)
                {
                    consider(best, area, Hover::Widget { mgr, root, widget: w });
                }
            }
        } else if ((node + list_at) as *const u32).read_unaligned() != 0
            && focusable(node) != 0
            && let Some(w) = widget_from_holder(((node + 0x30) as *const u64).read_unaligned())
            && let Some((id0, area)) = hovered_list_item(base, w, px, py, 0)
        {
            consider(best, area, Hover::ListItem { mgr, root, list: node, list_widget: w, id0 });
        }
    }
}

/// The title's screens take their focus (`0x1422bf310`, `ecx` the count,
/// `rdx` the screens): first, what the cursor moved onto is selected.
unsafe extern "C" fn ui_screens_before(regs: *mut Regs) {
    if ui_mode() != UiMode::Menu {
        return;
    }
    let Some([nx, ny]) = mm::take_hover_if_moved() else { return };
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: `callhook`'s saved registers.
    let regs = unsafe { &*regs };
    let count = regs.rcx as u32 as usize;
    let screens = regs.rdx;
    if base == 0 || !(1..=64).contains(&count) || !ptr_ok(screens) {
        return;
    }
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: the screens' live focus objects, checked as read; every
        // function called had its prologue checked at install.
        unsafe {
            let mut best = None;
            for i in 0..count {
                let wrapper = ((screens + (i * 8) as u64) as *const u64).read_unaligned();
                if !ptr_ok(wrapper) {
                    continue;
                }
                let kind = ((wrapper + 8) as *const u8).read();
                let obj = (wrapper as *const u64).read_unaligned();
                if kind > 1 || !focus_input_active(obj) {
                    continue;
                }
                let Some(root_w) = widget_from_holder(((obj + 0x30) as *const u64).read_unaligned()) else {
                    continue;
                };
                if !widget_visible(root_w) {
                    continue;
                }
                let (px, py) = match widget_bounds(base, top_root_widget(root_w)) {
                    Some([rx, ry, rw, rh]) => (rx + nx * rw, ry + ny * rh),
                    None => (nx, ny),
                };
                walk_focus(base, kind == 1, obj, obj, px, py, 0, &mut best);
            }
            let Some((_, hover)) = best else { return };
            let set_target = |mgr: bool, root: u64, widget: u64| {
                let (at, how) = if mgr { (FWUI_MGR_SET_TARGET, 2) } else { (FWUI_CTRL_SET_TARGET, 3) };
                let f: unsafe extern "C" fn(u64, *const HitTarget, u32) = std::mem::transmute(base + at);
                let target = HitTarget::widget(widget);
                f(root, &target, how);
            };
            match hover {
                Hover::Widget { mgr, root, widget } => set_target(mgr, root, widget),
                Hover::ListItem { mgr, root, list, list_widget, id0 } => {
                    if list != root {
                        set_target(mgr, root, list_widget);
                    }
                    let (current, wanted, how, process) =
                        if mgr { (0x190, 0x178, 2, FWUI_MGR_PROCESS_FOCUS) } else { (0x19c, 0x180, 3, FWUI_CTRL_PROCESS_FOCUS) };
                    if ((list + current) as *const i32).read_unaligned() != id0 {
                        ((list + wanted) as *mut u32).write_unaligned(id0 as u32);
                        ((list + wanted + 4) as *mut u32).write_unaligned(u32::MAX);
                        let f: unsafe extern "C" fn(u64, u32, u8) = std::mem::transmute(base + process);
                        f(list, how, 1);
                    }
                }
            }
        }
    });
}

/// The map's and the menus' hooks, after the look's.
///
/// # Safety
/// As [`install`].
unsafe fn install_menus(base: usize) {
    MENUS_ON.store(true, Ordering::Release);
    let same = |rva: usize, bytes: &[u8]| image_bytes(base, rva, bytes.len()) == bytes;
    // SAFETY (each hook below): the image of [`BUILD`] before the title
    // runs; each entry's prologue (or call site's target) is compared first.
    match unsafe { callhook::hook_entry(base + MAP_UPDATE_ENTRY, &MAP_UPDATE_PROLOGUE, map_update_entered) } {
        Ok(()) => {
            let bind = unsafe { callhook::hook_entry(base + MAP_BIND_INPUT, &MAP_BIND_PROLOGUE, map_bind_entered) };
            let unbind = if same(MAP_UNBIND_INPUT, &MAP_UNBIND_CHECK) {
                unsafe { callhook::hook_entry(base + MAP_UNBIND_INPUT, &MAP_UNBIND_PROLOGUE, map_unbound) }
            } else {
                Ok(())
            };
            let dtor = unsafe { callhook::hook_entry(base + MAP_DTOR_ENTRY, &MAP_DTOR_PROLOGUE, map_unbound) };
            if let Err(e) = bind.and(unbind).and(dtor) {
                tracing::warn!("menu mouse: a map hook is not in ({e}); the map may keep the mouse a moment longer");
            }
            MAP_HOOKED.store(true, Ordering::Release);
        }
        Err(e) => tracing::warn!("menu mouse: no map (its update is not the code expected: {e})"),
    }
    if MAP_HOOKED.load(Ordering::Relaxed) && same(MAP_ADD_TARGET_DELTA, &MAP_ADD_TARGET_DELTA_PROLOGUE) {
        match callhook::after_stub(map_cam_returned) {
            Ok(stub) => {
                MAP_CAM_AFTER.store(stub, Ordering::Relaxed);
                match unsafe {
                    callhook::redirect_call(base + MAP_GET_CAM_SITE, base + MAP_GET_CAM_TARGET, map_get_cam_before)
                } {
                    Ok(()) => {
                        MAP_ZOOM_HOOKED
                            .store(same(MAP_ZOOM_STEP_PIVOT, &MAP_ZOOM_STEP_PIVOT_PROLOGUE), Ordering::Release);
                        MAP_RAYCAST_OK.store(
                            same(MAP_SCREEN_NORM_TO_WORLD, &MAP_SCREEN_NORM_TO_WORLD_PROLOGUE),
                            Ordering::Release,
                        );
                        let helpers = same(MAP_SET_INTERIOR_MODE, &MAP_SET_INTERIOR_MODE_PROLOGUE)
                            && same(MAP_ON_DRAG_POST, &MAP_ON_DRAG_POST_PROLOGUE)
                            && same(MAP_SET_CURSOR_NORM, &MAP_SET_CURSOR_NORM_PROLOGUE)
                            && same(MAP_INIT_CURSOR, &MAP_INIT_CURSOR_PROLOGUE)
                            && same(MAP_SET_CURSOR_ACTIVE, &MAP_SET_CURSOR_ACTIVE_PROLOGUE)
                            && same(MAP_MARK_PANNED, &MAP_MARK_PANNED_PROLOGUE)
                            && same(MAP_MGR_RESET_IDLE, &MAP_MGR_RESET_IDLE_PROLOGUE);
                        MAP_HELPERS_OK.store(helpers, Ordering::Release);
                        if helpers
                            && let Err(e) = unsafe {
                                callhook::redirect_call(
                                    base + MAP_CENTER_CURSOR_SITE,
                                    base + MAP_SET_CURSOR_NORM,
                                    map_center_cursor_before,
                                )
                            }
                        {
                            tracing::warn!("menu mouse: the map's cursor re-centring is not hooked ({e})");
                        }
                        tracing::info!(
                            zoom = map_zoom_hooked(),
                            raycast = MAP_RAYCAST_OK.load(Ordering::Relaxed),
                            helpers,
                            "menu mouse: map cursor, drag and wheel zoom hooked"
                        );
                    }
                    Err(e) => tracing::warn!("menu mouse: no map drag (its call is not the code expected: {e})"),
                }
            }
            Err(e) => tracing::warn!("menu mouse: no map drag (no return stub: {e})"),
        }
    }
    let fwui = same(FWUI_GET_BOUNDS, &FWUI_GET_BOUNDS_PROLOGUE)
        && same(FWUI_IS_FOCUSABLE_1, &FWUI_IS_FOCUSABLE_1_PROLOGUE)
        && same(FWUI_IS_FOCUSABLE_2, &FWUI_IS_FOCUSABLE_2_PROLOGUE)
        && same(FWUI_DYN_LIST_WIDGET, &FWUI_DYN_LIST_WIDGET_PROLOGUE)
        && same(FWUI_LIST_ITEM_ID0, &FWUI_LIST_ITEM_ID0_PROLOGUE)
        && same(FWUI_CTRL_PROCESS_FOCUS, &FWUI_CTRL_PROCESS_FOCUS_PROLOGUE)
        && same(FWUI_CTRL_SET_TARGET, &FWUI_CTRL_SET_TARGET_PROLOGUE)
        && same(FWUI_MGR_PROCESS_FOCUS, &FWUI_MGR_PROCESS_FOCUS_PROLOGUE)
        && same(FWUI_MGR_SET_TARGET, &FWUI_MGR_SET_TARGET_PROLOGUE);
    if !fwui {
        tracing::warn!("menu mouse: no hover-to-select (the menus' code is not as expected)");
    } else {
        match unsafe { callhook::hook_entry(base + UI_SCREENS_LOOP, &UI_SCREENS_LOOP_PROLOGUE, ui_screens_before) } {
            Ok(()) => tracing::info!("menu mouse: hover-to-select on the title's menus hooked"),
            Err(e) => tracing::warn!("menu mouse: no hover-to-select ({e})"),
        }
    }
}

/// `tools\mouse-360.cmd`: how many mouse counts make the camera turn a whole circle (360 degrees), so the
/// tool can say the centimetres a 360 at the player's DPI and the sensitivity for the centimetres asked for.
/// `LARP_MOUSE_MEASURE=<file>`: once the file exists (the tool makes it a while after the world is
/// reached), the camera is turned by counts fed each look as a mouse's would be (to both the hip-fire look
/// here and the native camera's feed), with the turn cap off, until three turns or so are made; then the
/// counts a turn are written to `<file>.result` and the log. Nothing is fed without the variable.
mod measure {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Counts fed a look: some 0.9 degrees a look at the default sensitivity, well under any turn cap.
    const COUNTS_A_LOOK: i32 = 8;
    /// Turns measured, and looks read with nothing fed (to know what the block holds), and after (lag).
    const TURNS: f64 = 3.0;
    const IDLE_LOOKS: u32 = 30;
    const DRAIN_LOOKS: u32 = 45;
    /// At most this many looks fed (a camera that does not turn: not in play, or mouse and keyboard off).
    const MOST_LOOKS: u32 = 6000;

    #[derive(Default)]
    struct State {
        /// 0 waiting for the file, 1 idle reading, 2 feeding, 3 draining, 4 done.
        phase: u8,
        looks: u32,
        counts: i64,
        idle_abs: f64,
        absolute: bool,
        last: Option<f32>,
        /// The turn as the sum of the looks' turns, and as the sum of the heading's steps.
        sum_turns: f64,
        sum_steps: f64,
        polls: u32,
    }
    static STATE: Mutex<Option<State>> = Mutex::new(None);
    static RUNNING: AtomicBool = AtomicBool::new(false);

    fn file() -> Option<&'static str> {
        static F: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        F.get_or_init(|| std::env::var("LARP_MOUSE_MEASURE").ok().filter(|v| !v.trim().is_empty())).as_deref()
    }

    /// Whether counts are being fed now (the turn cap stands down, the look takes counts uncaptured).
    pub(super) fn running() -> bool {
        RUNNING.load(Ordering::Relaxed)
    }

    /// Before the look takes its counts: the counts of this look fed, once the file is there.
    pub(super) fn feed() {
        let Some(path) = file() else { return };
        let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let st = g.get_or_insert_with(State::default);
        if st.phase == 0 {
            st.polls += 1;
            if !st.polls.is_multiple_of(30) || !std::path::Path::new(path).exists() {
                return;
            }
            tracing::warn!("mouse 360: measuring (LARP_MOUSE_MEASURE): the camera turns by itself for a while");
            st.phase = 1;
        }
        if st.phase == 2 {
            super::RAW_DX.fetch_add(COUNTS_A_LOOK, Ordering::Relaxed);
            crate::native::on_raw_motion(COUNTS_A_LOOK, 0, true);
            st.counts += i64::from(COUNTS_A_LOOK);
        }
    }

    /// The angle `b - a` in (-pi, pi].
    fn step(a: f32, b: f32) -> f64 {
        let mut d = f64::from(b) - f64::from(a);
        while d > std::f64::consts::PI {
            d -= std::f64::consts::TAU;
        }
        while d <= -std::f64::consts::PI {
            d += std::f64::consts::TAU;
        }
        d
    }

    /// Read when the look is done: the turn it left in the block.
    pub(super) struct Turn(pub(super) u64);
    impl Drop for Turn {
        fn drop(&mut self) {
            if file().is_none() {
                return;
            }
            let h = super::look_turn(self.0).0;
            if !h.is_finite() {
                return;
            }
            let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
            let Some(st) = g.as_mut() else { return };
            match st.phase {
                1 => {
                    st.looks += 1;
                    st.idle_abs += f64::from(h.abs());
                    st.last = Some(h);
                    if st.looks >= IDLE_LOOKS {
                        // A block that holds more than a degree a look with nothing fed holds the
                        // camera's heading, not its turn: then the heading's steps are the turn.
                        st.absolute = st.idle_abs / f64::from(st.looks) > 1f64.to_radians();
                        st.looks = 0;
                        st.phase = 2;
                        RUNNING.store(true, Ordering::Relaxed);
                    }
                }
                2 | 3 => {
                    st.looks += 1;
                    st.sum_turns += f64::from(h);
                    if let Some(last) = st.last {
                        st.sum_steps += step(last, h);
                    }
                    st.last = Some(h);
                    let turn = if st.absolute { st.sum_steps } else { st.sum_turns }.abs();
                    if st.phase == 2 && (turn >= TURNS * std::f64::consts::TAU || st.looks >= MOST_LOOKS) {
                        st.phase = 3;
                        st.looks = 0;
                        RUNNING.store(false, Ordering::Relaxed);
                    } else if st.phase == 3 && st.looks >= DRAIN_LOOKS {
                        st.phase = 4;
                        finish(st, turn);
                    }
                }
                _ => {}
            }
        }
    }

    fn finish(st: &State, turn: f64) {
        let Some(path) = file() else { return };
        let text = if turn < 0.1 || st.counts == 0 {
            tracing::warn!(counts = st.counts, "mouse 360: no turn measured (not in play, or mouse and keyboard off)");
            "error=no turn measured: not in play, or mouse and keyboard off\n".to_owned()
        } else {
            let per_turn = st.counts as f64 * std::f64::consts::TAU / turn;
            tracing::warn!(
                counts_per_360 = format_args!("{per_turn:.1}"),
                turns = format_args!("{:.2}", turn / std::f64::consts::TAU),
                counts = st.counts,
                block = if st.absolute { "heading" } else { "turn" },
                native_camera = crate::native::enabled() && crate::native::native_camera(),
                "mouse 360: counts a whole turn of the camera (LARP_MOUSE_MEASURE)"
            );
            format!(
                "counts_per_360={per_turn:.3}\nturns={:.3}\ncounts={}\nblock={}\nnative_camera={}\n",
                turn / std::f64::consts::TAU,
                st.counts,
                if st.absolute { "heading" } else { "turn" },
                crate::native::enabled() && crate::native::native_camera()
            )
        };
        if let Err(e) = std::fs::write(format!("{path}.result"), text) {
            tracing::warn!(error = %e, "mouse 360: the result file was not written");
        }
    }
}

/// Mouse acceleration (bindings.ini `Acceleration`: 0 none, 0.25 low, 0.5 medium, 1 high; f32 bits,
/// `u32::MAX` not read yet): a move of more counts a frame turns further a count, up to four times.
static ACCEL_BITS: AtomicU32 = AtomicU32::new(u32::MAX);

/// The acceleration as set (0 none).
pub fn acceleration() -> f32 {
    let bits = ACCEL_BITS.load(Ordering::Relaxed);
    if bits != u32::MAX {
        return f32::from_bits(bits);
    }
    let a = std::env::var_os("LARP_MNK_BINDINGS")
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|text| {
            text.lines()
                .filter_map(|l| l.split('#').next()?.split_once('='))
                .find(|(k, _)| k.trim().eq_ignore_ascii_case("Acceleration"))
                .and_then(|(_, v)| v.trim().parse::<f32>().ok())
        })
        .filter(|v| v.is_finite() && *v >= 0.0)
        .unwrap_or(0.0)
        .min(2.0);
    ACCEL_BITS.store(a.to_bits(), Ordering::Relaxed);
    a
}

/// The acceleration set (the settings menu), at once.
pub fn set_acceleration(a: f32) {
    ACCEL_BITS.store(a.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
}

/// The mouse look is 1:1 (owner, 1.4: "only use 1:1"): raw counts in, the turn in proportion, no
/// acceleration. bindings.ini's `Acceleration` is applied only under the hidden developer switch
/// `LARP_MOUSE_ACCEL=1`; no launcher row sets it.
fn acceleration_allowed() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_MOUSE_ACCEL").is_ok_and(|v| v.trim() == "1");
        if on && acceleration() > 0.0 {
            tracing::info!(acceleration = acceleration(), "mouse: acceleration on (LARP_MOUSE_ACCEL=1, developer switch); the look is not 1:1");
        }
        on
    })
}

fn accel_factor(dx: i32, dy: i32) -> f32 {
    accel_scale(if acceleration_allowed() { acceleration() } else { 0.0 }, dx, dy)
}

/// A move's acceleration factor at acceleration `a` (0: none, the factor 1 at every speed).
fn accel_scale(a: f32, dx: i32, dy: i32) -> f32 {
    if a <= 0.0 || !a.is_finite() {
        return 1.0;
    }
    let counts = ((dx as f32).powi(2) + (dy as f32).powi(2)).sqrt();
    1.0 + a * (counts / 25.0).min(3.0)
}

/// A launcher scale from its variable's text: 1 when unset or not a number, else 0.05 to 5.
fn launcher_scale(v: Option<&str>) -> f32 {
    v.and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite() && *v > 0.0).map_or(1.0, |v| v.clamp(0.05, 5.0))
}

/// The launcher's Look sensitivity (`LARP_MOUSE_LOOK_SCALE`; 1, nothing set, the default): times the
/// look's own speed (bindings.ini `Sensitivity`, F10's Mouse sensitivity), for both cameras.
pub fn launcher_look_scale() -> f32 {
    static S: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *S.get_or_init(|| launcher_scale(std::env::var("LARP_MOUSE_LOOK_SCALE").ok().as_deref()))
}

/// The launcher's Aiming sensitivity (`LARP_MOUSE_AIM_SCALE`; 1 the default): times the aimed-in
/// sensitivity (bindings.ini `AimedSensitivity`, F10's).
pub fn launcher_aim_scale() -> f32 {
    static S: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *S.get_or_init(|| launcher_scale(std::env::var("LARP_MOUSE_AIM_SCALE").ok().as_deref()))
}

/// The aimed-in look's factor: F10's / bindings.ini's [`aimed_multiplier`] times the launcher's
/// [`launcher_aim_scale`] (F10 shows and sets its own part only).
pub fn aimed_scale() -> f32 {
    aimed_multiplier() * launcher_aim_scale()
}

/// Whether the mouse's up and down are inverted (bindings.ini `InvertY`).
pub fn invert_y() -> bool {
    INVERT_Y.load(Ordering::Relaxed)
}

/// Inverts the mouse's up and down (the settings menu), at once.
pub fn set_invert_y(on: bool) {
    INVERT_Y.store(on, Ordering::Relaxed);
}

#[cfg(test)]
mod one_to_one_tests {
    use super::*;

    #[test]
    fn mouselook_no_acceleration_turns_in_proportion() {
        // At acceleration 0 (the 1:1 look's, whatever bindings.ini says) every speed turns as far a count.
        for &(dx, dy) in &[(0, 0), (1, 0), (3, -2), (25, 25), (400, -90), (5000, 0)] {
            assert_eq!(accel_scale(0.0, dx, dy), 1.0, "{dx} {dy}");
        }
        let turn = |dx: i32| dx as f32 * DEFAULT_SENS * accel_scale(0.0, dx, 0);
        assert!((turn(200) - 100.0 * turn(2)).abs() < 1e-6, "a hundred times the counts, a hundred times the turn");
        // The developer switch's acceleration still bends it (a faster move turns further a count).
        assert!(accel_scale(1.0, 50, 0) > accel_scale(1.0, 5, 0));
        assert_eq!(accel_scale(f32::NAN, 50, 0), 1.0);
    }

    #[test]
    fn mouselook_launcher_scales_default_to_one() {
        assert_eq!(launcher_scale(None), 1.0);
        assert_eq!(launcher_scale(Some("")), 1.0);
        assert_eq!(launcher_scale(Some("abc")), 1.0);
        assert_eq!(launcher_scale(Some("-1")), 1.0);
        assert_eq!(launcher_scale(Some("NaN")), 1.0);
        assert_eq!(launcher_scale(Some(" 0.25 ")), 0.25);
        assert_eq!(launcher_scale(Some("3")), 3.0);
        assert_eq!(launcher_scale(Some("0.001")), 0.05);
        assert_eq!(launcher_scale(Some("99")), 5.0);
    }
}

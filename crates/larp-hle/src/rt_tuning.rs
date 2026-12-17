//! Ray-tracing tuning — Ultra RT 2.0 (sov87, after github.com/sov87/larp-rt-ultra; succeeds
//! PR #248), with cuddlyblanket/larp-frontier's defaults: the Ultra guard is on by default
//! (since 1.4), every other part off. The RT denoiser clarity presets that were here (`rt_clarity`,
//! Crisp and the others) are removed: the title's own denoiser values are never written.
//!
//! - **Ultra (Q3) full-res safety & clean reflections** (`LARP_RT_Q3_NAN_GUARD`, on by default
//!   since 1.4 as in cuddlyblanket/larp-frontier; `=0` turns it off unless `LARP_GI_ULTRA_PROBES`
//!   is set, which needs it). Each part acts only at GI Ultra: the Ultra row is read only there,
//!   its live copies are `[1, 1, 1, 1]` only there, the switch is already `1` below it and the
//!   tile pointers alias only there:
//!   - Guards all five degenerate `[1, 1, 1, 1]` vectors in entry 3 of the title's 4-tier RT
//!     quality table (`+0x60/+0x70` -> `[1, 2, 1, 1]`; `+0x80..+0xA0` -> High's `[0, 0.25, 0, 0]`)
//!     and their live copies so `1 / (e1 - e0)` never divides by zero.
//!   - Syncs `sr_upscale_mode` (`byte_146B4DF58`: `0` when active GI == 3, `1` when <= 2) so Q3
//!     runs the engine's native full-res direct SR path instead of feeding full-res buffers into
//!     the half-res 2x upscaler (root cause of Q3's 8x8 neon blue/purple dot grid).
//!   - Arms Q3-gated indirect dispatch splitting (`larp_gpu::set_q3_indirect_split`) only while
//!     active GI == 3 so Q0-Q2 pays zero extra indirect clamps or GPU barriers.
//!   - Clears aliased Q3 tile buffer/view pointers (`E640 == E680`, `E660 == E6A0`) before
//!     `sr_destroy` frees them, preventing double-free crashes on reset/exit without breaking
//!     `CS_Tiling_Generate_Opaque`.
//! - **Reflection resolution** (`reflection_resolution`, `LARP_REFLECTION_RESOLUTION=full`; Auto, the
//!   game's own, by default; #407 by fever308): GI Medium and High trace reflections at the full
//!   internal size, as Ultra does. At the first reflection reset, before the title makes its
//!   targets, the two rows' three resolution shifts are made 0 (only after all four rows hold the
//!   build's `[1, 1, 1]`, `[1, 1, 1]`, `[1, 1, 1]`, `[0, 0, 0]`), and the upscale switch, indirect
//!   splitting and tile pointer guard above then cover those tiers too. Needs the Q3 guard, the
//!   frame update hook and `LARP_GI_ULTRA_REFLECT_FIX` (all on by default); else Auto. Taken at the
//!   next start.
//! - **Decoupled Q3 ScreenProbes density** (`LARP_GI_ULTRA_PROBES=32|16|8`, off by default):
//!   decouples Q3's 8 px ScreenProbes (`16x` probe tiles vs High's 32 px; ~21 base fps on RTX 5090
//!   at 4K DLSS Balanced) from Q3's Full-Res reflections, resetting the sticky `rtgi_probe_clamp`
//!   (`0x6B4_DC88`) before re-init.
//! - **GI High+** (`gi_high_plus`, `LARP_GI_HIGH_PLUS`): two of Ultra's clean upgrades written into
//!   High's row (SSR steps 24 -> 32, radiance cache atlas 16 -> 32), preserving High's half-res
//!   reflections and stock roughness cutoff `[0.5, 0.75, 0.5, 0.5]` (v1.0's roughness override
//!   triggered bright 16x16 squares on glossy surfaces in High's half-res SR upscaler).
//! - **GI radiance cache update rate** (`LARP_GI_BATCH=<batch>` or `<iterations>x<batch>`, off by
//!   default): the cache's update iterations and batch (`0x6B4_DE20/DE24`, the build's `1x8`) set
//!   apart from the hysteresis, so more samples per update at the same lag (`16`: `1x16`, `24`:
//!   `1x24`), written after each reset and again at a frame where the title wrote its own; only
//!   these two values. Iterations 1 to 3, batch 8 to 24; anything else is refused with a warning.
//! - **The GI tiers in the log** (always with the hooks): at the first reflection reset the four
//!   rows of the RT quality table (`rt tiers: row N (name): ...`), and at each reset that changes
//!   the GI tier what is in effect (`rt tiers: GI tier N (name) applied: ...`): probe spacing,
//!   screen probe and radiance cache hysteresis, cache update rate, the reflection settings.
//!
//! With the Q3 guard on by default the hooks are placed in every run; with the guard off
//! (`LARP_RT_Q3_NAN_GUARD=0`) and nothing else asked none is placed.
//!
//! Every address is checked before anything is written there: the static table values must be the
//! build's own at the title's first SR reset. A group whose values differ is left alone, with a
//! warning naming the address. Later writes check again: the Ultra vectors and their live copies
//! are written only over the exact `[1, 1, 1, 1]`, the upscale switch only from `0`/`1` with the GI
//! tier one of the title's four, a tile pointer only where it equals its pair's. PR #282 by sov87
//! (RicerBoy/DropItLikeItsHot), reviewed and changed here.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU8, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, TryLockError};

use larp_game::hooks::RtTuning;

/// Proven finite replacements for Ultra's degenerate `[1, 1, 1, 1]` table vectors.
const Q3_SAFE_ROUGH: [f32; 4] = [1.0, 2.0, 1.0, 1.0];
const Q3_SAFE_REMAP_Q2: [f32; 4] = [0.0, 0.25, 0.0, 0.0];
const Q3_STOCK_VEC: [f32; 4] = [1.0; 4];

/// The build's own values (1.0.2.1), verified from the title image's `.data`.
const STOCK_Q2_SSR_STEPS: i32 = 24;
const STOCK_Q2_ATLAS_DIM: i32 = 16;
const STOCK_Q3_PROBE_SPACING: i32 = 8;
const STOCK_Q3_PROBE_MULT: i32 = 1;
const STOCK_Q3_PROBE_SCALE: f32 = 4.0;
const STOCK_RTGI_PROBE_CLAMP: i32 = 32;
const STOCK_SR_UPSCALE_MODE: u8 = 1;
const STOCK_RTGI_ITERS: i32 = 1;
const STOCK_RTGI_BATCH: u32 = 8;

/// The RT quality table's rows (the GI tier's values 0 to 3), 0x100 bytes each.
const TIERS: [&str; 4] = ["low", "medium", "high", "ultra"];
const ROW: usize = 0x100;
/// A row's fields the log names: (offset, name, 32-bit words), the rest is listed by offset.
const ROW_FIELDS: [(usize, &str, usize); 10] = [
    (0x00, "probe spacing", 1),
    (0x04, "probes mult", 1),
    (0x0C, "probe scale", 1),
    (0x40, "ssr steps", 1),
    (0x60, "rough", 4),
    (0x70, "rough", 4),
    (0x80, "remap", 4),
    (0x90, "remap", 4),
    (0xA0, "remap", 4),
    (0xF0, "atlas", 1),
];

/// A 32-bit word of the table as text: an integer where it reads as a small one, else a float.
fn word_text(bits: u32) -> String {
    let i = bits.cast_signed();
    if (-0x1_0000..0x100_0000).contains(&i) {
        i.to_string()
    } else {
        f32::from_bits(bits).to_string()
    }
}

/// A row of the RT quality table as a log line: its known fields by name, then every other
/// non-zero word as `+offset=value`.
fn row_line(row: &[u8]) -> String {
    let word = |at: usize| u32::from_le_bytes([row[at], row[at + 1], row[at + 2], row[at + 3]]);
    let mut parts: Vec<String> = ROW_FIELDS
        .iter()
        .map(|&(at, name, n)| {
            let words: Vec<String> = (0..n).map(|k| word_text(word(at + 4 * k))).collect();
            if n == 1 { format!("{name} {}", words[0]) } else { format!("{name} [{}]", words.join(", ")) }
        })
        .collect();
    let named = |at: usize| ROW_FIELDS.iter().any(|&(f, _, n)| (f..f + 4 * n).contains(&at));
    let rest: Vec<String> = (0..row.len() / 4)
        .map(|k| 4 * k)
        .filter(|&at| !named(at) && word(at) != 0)
        .map(|at| format!("+{at:#04x}={}", word_text(word(at))))
        .collect();
    if !rest.is_empty() {
        parts.push(format!("other words {}", rest.join(" ")));
    }
    parts.join(", ")
}

/// Optional decoupled RTGI ScreenProbes spacing for GI Ultra (Q3), independent of Full-Res SR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Q3Probes {
    /// Leave Q3's stock `(8, 1, 4.0)` untouched.
    Stock = 0,
    /// `32px` `(32, 4, 2.0)`: Full-Res Q3 reflections at High's RTGI ScreenProbes cost.
    Fast32px = 1,
    /// `16px` `(16, 2, 2.0)`: 4x denser RTGI than High, 4x fewer probe tiles than native 8 px Q3.
    Ultra16px = 2,
    /// `8px` `(8, 1, 4.0)`: Native Q3 ScreenProbes (16x probe tiles vs High; very heavy GPU load).
    Native8px = 3,
}

impl Q3Probes {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Fast32px,
            2 => Self::Ultra16px,
            3 => Self::Native8px,
            _ => Self::Stock,
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "0" | "off" | "stock" => Some(Self::Stock),
            "32" | "32px" | "fast" => Some(Self::Fast32px),
            "16" | "16px" | "ultra" => Some(Self::Ultra16px),
            "8" | "8px" | "native" => Some(Self::Native8px),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Stock => "stock",
            Self::Fast32px => "32px",
            Self::Ultra16px => "16px",
            Self::Native8px => "8px",
        }
    }

    pub const fn params(self) -> Option<(i32, i32, f32)> {
        match self {
            Self::Stock => None,
            Self::Fast32px => Some((32, 4, 2.0)),
            Self::Ultra16px => Some((16, 2, 2.0)),
            Self::Native8px => Some((8, 1, 4.0)),
        }
    }
}

static HIGH_PLUS: AtomicBool = AtomicBool::new(false);
static NAN_GUARD: AtomicBool = AtomicBool::new(false);
static Q3_PROBES: AtomicU8 = AtomicU8::new(Q3Probes::Stock as u8);
/// `LARP_GI_BATCH`'s radiance cache update, `iterations << 8 | batch`; `0`: none asked.
static GI_BATCH: AtomicU32 = AtomicU32::new(0);
/// Live Ultra vectors made finite (the first eight said in the log).
static LIVE_FIXES: AtomicU32 = AtomicU32::new(0);

/// The image and table, and which groups [`Installed::check`] verified, for [`before_sr_destroy`]
/// (which takes no lock: it touches only the tile pointer arrays, which nothing else of larp's
/// writes).
static FRAME_BASE: AtomicUsize = AtomicUsize::new(0);
static FRAME_TABLE: AtomicPtr<RtTuning> = AtomicPtr::new(std::ptr::null_mut());
static CHECKED_BITS: AtomicU8 = AtomicU8::new(0);

const BIT_Q3: u8 = 1 << 0;
const BIT_Q2: u8 = 1 << 1;
const BIT_GI_BATCH: u8 = 1 << 2;
const BIT_Q3_PROBES: u8 = 1 << 3;

/// Which groups of addresses held what was expected (checked at the first SR reset).
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Checked {
    q3: bool,
    q3_probes: bool,
    q2: bool,
    /// The radiance cache's update iterations and batch (`LARP_GI_BATCH`'s).
    gi_batch: bool,
}

impl Checked {
    fn bits(self) -> u8 {
        (if self.q3 { BIT_Q3 } else { 0 })
            | (if self.q2 { BIT_Q2 } else { 0 })
            | (if self.gi_batch { BIT_GI_BATCH } else { 0 })
            | (if self.q3_probes { BIT_Q3_PROBES } else { 0 })
    }
}

struct Installed {
    base: usize,
    table: &'static RtTuning,
    checked: Option<Checked>,
    /// The reflection grid of this renderer ([`configure_resolution`]).
    resolution: Resolution,
    high_plus_applied: bool,
    said_tier_odd: bool,
    /// The GI tier the upscale switch was last logged for.
    upscale_logged: Option<i32>,
    /// The GI tier whose values were last logged (`rt tiers: GI tier ...`).
    tier_logged: Option<i32>,
}

static INSTALLED: Mutex<Option<Installed>> = Mutex::new(None);

fn installed() -> std::sync::MutexGuard<'static, Option<Installed>> {
    INSTALLED.lock().unwrap_or_else(|e| e.into_inner())
}

/// GI High+ asked (settings, `LARP_GI_HIGH_PLUS`): written into High's row now, read by the title
/// at its next SR reset.
pub fn set_high_plus(on: bool) {
    HIGH_PLUS.store(on, Ordering::Release);
    if let Some(inst) = installed().as_mut() {
        // SAFETY: as above.
        unsafe { inst.apply_high_plus() };
    }
}

pub fn q3_probes() -> Q3Probes {
    Q3Probes::from_u8(Q3_PROBES.load(Ordering::Acquire))
}

/// Whether the Q3 full-res safety guards are on (`LARP_RT_Q3_NAN_GUARD`, on unless `=0`; forced on
/// by `LARP_GI_ULTRA_PROBES`).
pub fn q3_guard_asked() -> bool {
    NAN_GUARD.load(Ordering::Acquire)
}

/// Disables the Q3 guard (e.g. if `sr_destroy` could not be hooked, so Q3 never runs without its
/// double-free guard).
pub fn disable_q3_guard() {
    NAN_GUARD.store(false, Ordering::Release);
    Q3_PROBES.store(Q3Probes::Stock as u8, Ordering::Release);
    larp_gpu::set_q3_indirect_split(false);
}

/// The radiance cache update `LARP_GI_BATCH` asked: `(iterations, batch)`.
pub fn gi_batch() -> Option<(i32, u32)> {
    let v = GI_BATCH.load(Ordering::Acquire);
    (v != 0).then_some(((v >> 8) as i32, v & 0xFF))
}

/// `LARP_GI_BATCH`'s text: `Some(None)` off (unset words), `Some(Some((iterations, batch)))`, or
/// `None` where it is not `<batch>` or `<iterations>x<batch>` within iterations 1 to 3, batch 8 to 24.
fn parse_gi_batch(raw: &str) -> Option<Option<(i32, u32)>> {
    let raw = raw.trim().to_ascii_lowercase();
    if matches!(raw.as_str(), "" | "0" | "off") {
        return Some(None);
    }
    let (iters, batch): (i32, u32) = match raw.split_once('x') {
        Some((i, b)) => (i.trim().parse().ok()?, b.trim().parse().ok()?),
        None => (1, raw.parse().ok()?),
    };
    ((1..=3).contains(&iters) && (8..=24).contains(&batch)).then_some(Some((iters, batch)))
}

/// The reflection grid ([`set_full_resolution`]): Auto is the title's own; Full asked waits for the
/// first reflection reset (Pending), then holds (Full) or falls back (Refused). Fixed for the life of
/// the renderer: its targets are made at that reset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Resolution {
    #[default]
    Auto,
    Pending,
    Full,
    Refused,
}

/// Full reflections asked (settings' `reflection_resolution`, `LARP_REFLECTION_RESOLUTION`).
static FULL_RESOLUTION: AtomicBool = AtomicBool::new(false);

/// The reflection grid asked for this run (settings, at the start; a change waits for the next).
pub fn set_full_resolution(full: bool) {
    FULL_RESOLUTION.store(full, Ordering::Release);
}

/// A line for the F10 menu's Reflection resolution row.
pub fn resolution_status() -> String {
    if !FULL_RESOLUTION.load(Ordering::Acquire) {
        return "Auto: the tracing grid follows global illumination.".into();
    }
    match installed().as_ref().map(|i| i.resolution) {
        Some(Resolution::Full) => "Full for GI Medium and High; Low and Ultra keep their own grid.",
        Some(Resolution::Pending) => "Full asked: set at the first reflection reset.",
        _ => "Full not available: Auto runs (the log's rt tuning lines say why).",
    }
    .into()
}

/// After the hooks were placed (`update`: the frame update hook is), before the first reset: Full
/// asked is armed only with everything it needs, else Auto runs, said once.
pub fn configure_resolution(update: bool) {
    if !FULL_RESOLUTION.load(Ordering::Acquire) {
        return;
    }
    let shader = larp_core::switch::on_by_default("LARP_GI_ULTRA_REFLECT_FIX");
    if let Some(inst) = installed().as_mut() {
        inst.request_full_resolution(update, shader);
    } else {
        tracing::warn!("rt tuning: full reflections need the reflection hooks (none placed); Auto runs");
    }
}

/// Whether anything of this module is asked for: the hooks are placed only then.
pub fn asked() -> bool {
    HIGH_PLUS.load(Ordering::Acquire) || NAN_GUARD.load(Ordering::Acquire) || gi_batch().is_some()
}

/// `LARP_RT_Q3_NAN_GUARD` (on unless `=0`) and `LARP_GI_ULTRA_PROBES=32|16|8`, read once at the start.
pub fn read_env() {
    let (nan_guard, probes) = env_asks(
        larp_core::switch::on_by_default("LARP_RT_Q3_NAN_GUARD"),
        dilih_core::env::var("LARP_GI_ULTRA_PROBES").ok(),
    );
    Q3_PROBES.store(probes as u8, Ordering::Release);
    NAN_GUARD.store(nan_guard, Ordering::Release);
    let batch = dilih_core::env::var("LARP_GI_BATCH").ok().and_then(|raw| {
        parse_gi_batch(&raw).unwrap_or_else(|| {
            tracing::warn!(
                value = raw.trim(),
                "rt tuning: LARP_GI_BATCH is not <batch> or <iterations>x<batch> (iterations 1 to 3, batch 8 to 24); the game's 1x8"
            );
            None
        })
    });
    GI_BATCH.store(batch.map_or(0, |(i, b)| ((i as u32) << 8) | b), Ordering::Release);
}

/// The Q3 guard and probes asked by `LARP_RT_Q3_NAN_GUARD` (read as a switch on by default) and
/// `LARP_GI_ULTRA_PROBES` (its text, if set).
fn env_asks(mut nan_guard: bool, probes: Option<String>) -> (bool, Q3Probes) {
    let probes = match probes {
        Some(raw) => match Q3Probes::parse(&raw) {
            Some(p) => p,
            None => {
                tracing::warn!(
                    value = raw.trim(),
                    "rt tuning: unknown LARP_GI_ULTRA_PROBES (expected 32, 16, 8, or off); leaving Q3 probes stock"
                );
                Q3Probes::Stock
            }
        },
        None => Q3Probes::Stock,
    };
    if probes != Q3Probes::Stock {
        // Decoupled Q3 probes imply the full Q3 guard suite (QNaN, DF58=0, SR_Destroy, OVER_Q3).
        if !nan_guard {
            tracing::warn!("rt tuning: LARP_GI_ULTRA_PROBES needs the Q3 guard; LARP_RT_Q3_NAN_GUARD=0 is overridden");
        }
        nan_guard = true;
    }
    (nan_guard, probes)
}

/// A line for the F10 menu.
pub fn status() -> String {
    let guard = installed();
    let Some(inst) = guard.as_ref() else {
        return if asked() {
            "Not active: no hook for this build, or its bytes were not the expected ones (see the log).".to_owned()
        } else {
            "Off. The hooks are placed at the start unless LARP_RT_Q3_NAN_GUARD=0 and nothing here is asked: restart after choosing.".to_owned()
        };
    };
    match inst.checked {
        None => "Hooked; checked at the title's first reflection reset.".to_owned(),
        Some(c) => format!(
            "GI High+ {} ({}), Q3 guard {} ({}, probes {}), GI cache updates {}.",
            if inst.high_plus_applied { "on" } else { "off" },
            if c.q2 { "verified" } else { "refused" },
            if NAN_GUARD.load(Ordering::Acquire) { "on" } else { "off" },
            if c.q3 { "verified" } else { "refused" },
            if q3_probes() == Q3Probes::Stock {
                "stock"
            } else if c.q3_probes {
                q3_probes().label()
            } else {
                "refused"
            },
            match gi_batch() {
                Some((iters, batch)) if c.gi_batch => format!("{iters}x{batch}"),
                Some(_) => "refused".to_owned(),
                None => "the game's".to_owned(),
            },
        ),
    }
}

/// Registers the image and its table once `sr_init_reset` is hooked. Nothing is read or written
/// until the title's first SR reset (its statics are set by then).
///
/// # Safety
/// `base` is the mapped title image `table` is for.
pub unsafe fn hooked(base: usize, table: &'static RtTuning) {
    CHECKED_BITS.store(0, Ordering::Release);
    FRAME_TABLE.store(std::ptr::from_ref(table).cast_mut(), Ordering::Release);
    FRAME_BASE.store(base, Ordering::Release);
    *installed() = Some(Installed {
        base,
        table,
        checked: None,
        resolution: Resolution::Auto,
        high_plus_applied: false,
        said_tier_odd: false,
        upscale_logged: None,
        tier_logged: None,
    });
}

/// Before the title's `sr_init_reset`: the first time, the addresses are checked; then the Ultra
/// row's guard, decoupled Q3 probes, and High+ are written before the title reads the table.
pub fn before_sr_reset() {
    if let Some(inst) = installed().as_mut() {
        // SAFETY: the image `inst` was installed for, on the title's reset.
        unsafe {
            if inst.checked.is_none() {
                inst.check();
                inst.apply_resolution();
            }
            inst.guard_q3();
            inst.apply_q3_probes();
            inst.apply_high_plus();
        }
    }
}

/// After the title's `sr_init_reset`: the live copies and full-res direct SR switch are updated
/// and `LARP_GI_BATCH`'s update rate is written again.
pub fn after_sr_reset() {
    if let Some(inst) = installed().as_mut() {
        // SAFETY: as above.
        unsafe {
            inst.guard_live();
            inst.sync_q3_direct_mode();
            inst.apply_gi_batch();
            inst.log_tier();
        }
    }
}

/// At the entry of `sr_frame_update` (title+0x22AEE0, PR #282; once a frame on the render thread):
/// the Q3 upscale switch kept in step with the GI tier, the live copies of the Ultra row kept
/// finite, and `LARP_GI_BATCH`'s update rate written again where the title wrote its own.
///
/// Never waits: when larp's own writer holds the lock (the SR reset hooks, [`status`]), this frame
/// is skipped and the next one does it.
pub fn on_sr_frame_update() {
    let mut guard = match INSTALLED.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(e)) => e.into_inner(),
        Err(TryLockError::WouldBlock) => return,
    };
    let Some(inst) = guard.as_mut() else { return };
    if inst.checked.is_none() {
        return;
    }
    // SAFETY: the image `inst` was installed for; verified groups only (each method checks).
    unsafe {
        inst.guard_live();
        inst.sync_q3_direct_mode();
        inst.apply_gi_batch();
    }
}

/// At the entry of `sr_destroy` (title+0x358D170, PR #282): clears aliased Q3 tile buffer and view
/// pointers (`E640[i] == E680[i]`, `E660[i] == E6A0[i]`) before the title frees both arrays, so
/// GI Ultra does not free one twice on a frame reset or at exit. Only with the Q3 guard asked and
/// its group verified; a pointer is cleared only where it is the same non-null pointer as its
/// pair's (a free of it twice). No lock: nothing else of larp's writes these arrays.
pub fn before_sr_destroy() {
    if !NAN_GUARD.load(Ordering::Acquire) || CHECKED_BITS.load(Ordering::Acquire) & BIT_Q3 == 0 {
        return;
    }
    let base = FRAME_BASE.load(Ordering::Acquire);
    let table = FRAME_TABLE.load(Ordering::Acquire);
    if base == 0 || table.is_null() {
        return;
    }
    // SAFETY: `base` and `table` belong to the live title image; called on the title's own
    // `sr_destroy` thread right before it releases the two pointer arrays.
    unsafe {
        clear_aliased_tile_ptrs(base, &*table);
    }
}

/// Clears `A[i]` wherever `A[i] != 0 && A[i] == B[i]` for both tile buffers and tile views.
unsafe fn clear_aliased_tile_ptrs(base: usize, t: &RtTuning) {
    // SAFETY: caller guarantees `base` is the image `t` describes.
    unsafe {
        let buf_a = (base + t.sr_tile_buf_a) as *mut u64;
        let view_a = (base + t.sr_tile_view_a) as *mut u64;
        let buf_b = (base + t.sr_tile_buf_b) as *const u64;
        let view_b = (base + t.sr_tile_view_b) as *const u64;
        let mut cleared = 0;
        for i in 0..3 {
            let a = buf_a.add(i).read_unaligned();
            if a != 0 && a == buf_b.add(i).read_unaligned() {
                buf_a.add(i).write_unaligned(0);
                cleared += 1;
            }
            let va = view_a.add(i).read_unaligned();
            if va != 0 && va == view_b.add(i).read_unaligned() {
                view_a.add(i).write_unaligned(0);
                cleared += 1;
            }
        }
        if cleared > 0 {
            tracing::info!("rt tuning: {cleared} aliased reflection tile pointers cleared before sr_destroy (Q3 double-free guard)");
        }
    }
}

/// `[e0, e1, ..]` would divide by zero in `1 / (e1 - e0)` (the guards write only over the exact
/// `[1, 1, 1, 1]`; this says their replacements are not degenerate).
#[cfg(test)]
fn is_degenerate_remap(v: [f32; 4]) -> bool {
    (v[1] - v[0]).abs() < 1e-4 && v[0] > 0.5
}

impl Installed {
    /// # Safety
    /// `rva` names a value of `T` in the image's data.
    unsafe fn get<T: Copy>(&self, rva: usize) -> T {
        unsafe { ((self.base + rva) as *const T).read_unaligned() }
    }

    /// # Safety
    /// As [`Installed::get`], writable.
    unsafe fn put<T>(&self, rva: usize, v: T) {
        unsafe { ((self.base + rva) as *mut T).write_unaligned(v) }
    }

    /// The aligned 32-bit word at `rva`, as one atomic access (never torn by the title's threads);
    /// `None` where it is not aligned.
    ///
    /// # Safety
    /// As [`Installed::get`], writable.
    unsafe fn word(&self, rva: usize) -> Option<&'static AtomicU32> {
        let at = self.base + rva;
        // SAFETY: the caller's; aligned for `AtomicU32`.
        at.is_multiple_of(4).then(|| unsafe { AtomicU32::from_ptr(at as *mut u32) })
    }

    /// Checks each group's addresses against the build's own values; logs what differs.
    unsafe fn check(&mut self) {
        let t = self.table;
        let mut odd: Vec<String> = Vec::new();
        let mut same = |what: &str, rva: usize, ok: bool| {
            if !ok {
                odd.push(format!("{what} at title+{rva:#x}"));
            }
            ok
        };
        // SAFETY: the table's addresses in the image's data.
        let c = unsafe {
            // (every address checked, so the log names each that differs)
            let q3_rough_ok = t
                .q3_rough_table
                .map(|rva| same("Ultra row roughness vector", rva, self.get::<[f32; 4]>(rva) == Q3_STOCK_VEC))
                .iter()
                .all(|&b| b);
            let q3_nan_ok = t
                .q3_nan_table
                .map(|rva| same("Ultra row remap vector", rva, self.get::<[f32; 4]>(rva) == Q3_STOCK_VEC))
                .iter()
                .all(|&b| b);
            let q3_tier_ok = same(
                "SR active GI tier",
                t.sr_active_gi_tier,
                (0..=3).contains(&self.get::<i32>(t.sr_active_gi_tier)),
            );
            let q3_upscale_ok = same(
                "SR upscale mode",
                t.sr_upscale_mode,
                self.get::<u8>(t.sr_upscale_mode) == STOCK_SR_UPSCALE_MODE,
            );
            let q3 = q3_rough_ok && q3_nan_ok && q3_tier_ok && q3_upscale_ok;

            let q3_probes = [
                same("Ultra row probe spacing", t.q3_probe_spacing, self.get::<i32>(t.q3_probe_spacing) == STOCK_Q3_PROBE_SPACING),
                same("Ultra row probe mult", t.q3_probe_mult, self.get::<i32>(t.q3_probe_mult) == STOCK_Q3_PROBE_MULT),
                same("Ultra row probe scale", t.q3_probe_scale, self.get::<f32>(t.q3_probe_scale) == STOCK_Q3_PROBE_SCALE),
                same("RTGI probe clamp", t.rtgi_probe_clamp, self.get::<i32>(t.rtgi_probe_clamp) == STOCK_RTGI_PROBE_CLAMP),
            ]
            .iter()
            .all(|&b| b);

            let q2 = [
                same("High row SSR steps", t.q2_ssr_steps, self.get::<i32>(t.q2_ssr_steps) == STOCK_Q2_SSR_STEPS),
                same("High row atlas", t.q2_atlas_dim, self.get::<i32>(t.q2_atlas_dim) == STOCK_Q2_ATLAS_DIM),
            ]
            .iter()
            .all(|&b| b);

            let gi_batch = [
                same("RTGI iterations", t.rtgi_iters, self.get::<i32>(t.rtgi_iters) == STOCK_RTGI_ITERS),
                same("RTGI batch", t.rtgi_batch, self.get::<u32>(t.rtgi_batch) == STOCK_RTGI_BATCH),
            ]
            .iter()
            .all(|&b| b);
            Checked { q3, q3_probes, q2, gi_batch }
        };
        if odd.is_empty() {
            tracing::info!("rt tuning: every address holds the build's own value (checked at the first reflection reset)");
        } else {
            tracing::warn!(
                "rt tuning: not the build's values: {}; those groups are left alone (q3 guard {}, q3 probes {}, GI High+ {}, GI batch {})",
                odd.join(", "),
                if c.q3 { "ok" } else { "refused" },
                if c.q3_probes { "ok" } else { "refused" },
                if c.q2 { "ok" } else { "refused" },
                if c.gi_batch { "ok" } else { "refused" }
            );
        }
        self.checked = Some(c);
        CHECKED_BITS.store(c.bits(), Ordering::Release);
        // The four rows as the build has them, before anything of larp's is written there.
        // SAFETY: the table's four rows in the image's data.
        let rows = unsafe { std::slice::from_raw_parts((self.base + t.tier_table) as *const u8, TIERS.len() * ROW) };
        for (i, row) in rows.chunks(ROW).enumerate() {
            tracing::info!("rt tiers: row {i} ({}): {}", TIERS[i], row_line(row));
        }
    }

    /// After a reset that changed the GI tier (and after the first): what is in effect now, the
    /// title's tier values (with `LARP_GI_BATCH`'s update rate, if asked).
    unsafe fn log_tier(&mut self) {
        let t = self.table;
        // SAFETY: addresses of the image's data, read only.
        unsafe {
            let tier = self.get::<i32>(t.sr_active_gi_tier);
            if self.tier_logged == Some(tier) {
                return;
            }
            self.tier_logged = Some(tier);
            let name = usize::try_from(tier).ok().and_then(|i| TIERS.get(i)).copied().unwrap_or("not one of the four");
            let h = t.rtgi_hyst.map(|r| self.get::<f32>(r));
            let cap = t.sr_temp_cap.map(|r| self.get::<i32>(r));
            let range = self.get::<[f32; 4]>(t.sr_trace_dist4);
            tracing::info!(
                "rt tiers: GI tier {tier} ({name}) applied: probe spacing {} px; screen probes weight {} hysteresis {}; \
                 radiance cache hysteresis {}/{}/{}, update {}x{}; reflections denoiser {}, sample cap {}/{}, spatial passes {}, \
                 upscale {} (0 full-res, 1 half-res), ramp {}, min blend {}, range {}/{}/{}/{}",
                self.get::<i32>(t.rtgi_probe_clamp),
                self.get::<f32>(t.rtgi_screen_weight),
                self.get::<f32>(t.rtgi_screen_hyst),
                h[0],
                h[1],
                h[2],
                self.get::<i32>(t.rtgi_iters),
                self.get::<u32>(t.rtgi_batch),
                self.get::<u8>(t.sr_denoiser_enable),
                cap[0],
                cap[1],
                self.get::<i32>(t.sr_spatial_steps),
                self.get::<u8>(t.sr_upscale_mode),
                self.get::<f32>(t.sr_temporal_ramp),
                self.get::<f32>(t.sr_min_blend_alpha),
                range[0],
                range[1],
                range[2],
                range[3],
            );
        }
    }

    fn ok(&self) -> Checked {
        self.checked.unwrap_or_default()
    }

    /// Guards all 5 degenerate Q3 table vectors (`+0x60/+0x70` -> `[1, 2, 1, 1]`,
    /// `+0x80..+0xA0` -> `[0, 0.25, 0, 0]`) before `sr_init_reset` copies them.
    unsafe fn guard_q3(&self) {
        if !NAN_GUARD.load(Ordering::Acquire) || !self.ok().q3 {
            return;
        }
        let mut n = 0;
        for &rva in &self.table.q3_rough_table {
            // SAFETY: checked address of the image's data; written only where it holds the build's
            // own `[1, 1, 1, 1]`.
            unsafe {
                if self.get::<[f32; 4]>(rva) == Q3_STOCK_VEC {
                    self.put(rva, Q3_SAFE_ROUGH);
                    n += 1;
                }
            }
        }
        for &rva in &self.table.q3_nan_table {
            // SAFETY: as above.
            unsafe {
                if self.get::<[f32; 4]>(rva) == Q3_STOCK_VEC {
                    self.put(rva, Q3_SAFE_REMAP_Q2);
                    n += 1;
                }
            }
        }
        if n > 0 {
            tracing::info!("rt tuning: Ultra row's {n} degenerate vectors made finite (LARP_RT_Q3_NAN_GUARD)");
        }
    }

    /// Writes decoupled Q3 ScreenProbes density (`LARP_GI_ULTRA_PROBES=32|16|8`) and resets the
    /// sticky `rtgi_probe_clamp` (`0x6B4_DC88`) before `sr_init_reset` computes `min(clamp, spacing)`.
    unsafe fn apply_q3_probes(&self) {
        let Some((spacing, mult, scale)) = q3_probes().params() else {
            return;
        };
        if !self.ok().q3_probes || !self.ok().q3 {
            return;
        }
        let t = self.table;
        // SAFETY: checked addresses of the image's data.
        unsafe {
            self.put(t.q3_probe_spacing, spacing);
            self.put(t.q3_probe_mult, mult);
            self.put(t.q3_probe_scale, scale);
            // Reset the sticky min(clamp, spacing) accumulator to stock 32 so sub_141EE7BC0
            // derives the exact chosen spacing (32, 16, or 8) cleanly on every reset.
            self.put(t.rtgi_probe_clamp, STOCK_RTGI_PROBE_CLAMP);
        }
    }

    /// The live copies the reset made of the Ultra row (only where they would divide by zero).
    unsafe fn guard_live(&self) {
        if !NAN_GUARD.load(Ordering::Acquire) || !self.ok().q3 {
            return;
        }
        for &rva in &self.table.sr_live_rough {
            // SAFETY: an address of the image's data, written only where it holds the Ultra row's
            // `[1, 1, 1, 1]` the reset copied.
            unsafe {
                if self.get::<[f32; 4]>(rva) == Q3_STOCK_VEC {
                    self.put(rva, Q3_SAFE_ROUGH);
                    if LIVE_FIXES.fetch_add(1, Ordering::Relaxed) < 8 {
                        tracing::info!("rt tuning: a live roughness vector at title+{rva:#x} made finite (LARP_RT_Q3_NAN_GUARD)");
                    }
                }
            }
        }
        for &rva in &self.table.sr_live_vecs {
            // SAFETY: as above.
            unsafe {
                if self.get::<[f32; 4]>(rva) == Q3_STOCK_VEC {
                    self.put(rva, Q3_SAFE_REMAP_Q2);
                    if LIVE_FIXES.fetch_add(1, Ordering::Relaxed) < 8 {
                        tracing::info!("rt tuning: a live reflection vector at title+{rva:#x} made finite (LARP_RT_Q3_NAN_GUARD)");
                    }
                }
            }
        }
    }

    /// Syncs `sr_upscale_mode` (`byte_146B4DF58`) and Q3-gated indirect dispatch splitting to the
    /// active GI tier: `0` (full-res direct SR) at GI Ultra (3), `1` (half-res 2x upscaler) below.
    /// After each SR reset and at each frame; only with the Q3 guard asked and its group verified,
    /// only while the tier is one of the title's four and the switch holds `0` or `1` (else left
    /// alone, said once). One-byte and aligned four-byte atomic accesses.
    unsafe fn sync_q3_direct_mode(&mut self) {
        if !NAN_GUARD.load(Ordering::Acquire) || !self.ok().q3 {
            return;
        }
        let t = self.table;
        let tier_at = self.base + t.sr_active_gi_tier;
        if !tier_at.is_multiple_of(4) {
            return;
        }
        // SAFETY: checked addresses of the image's data (a 4-byte aligned i32, a byte).
        let (tier, upscale) = unsafe { (AtomicI32::from_ptr(tier_at as *mut i32), AtomicU8::from_ptr((self.base + t.sr_upscale_mode) as *mut u8)) };
        let active_gi = tier.load(Ordering::Relaxed);
        if !(0..=3).contains(&active_gi) {
            if !self.said_tier_odd {
                self.said_tier_odd = true;
                tracing::warn!(active_gi, "rt tuning: the active GI tier at title+{:#x} is not one of the title's four; the SR upscale switch is left alone", t.sr_active_gi_tier);
            }
            return;
        }
        // The direct path wherever the grid is the full size: Ultra, and Medium and High with Full.
        let direct = active_gi == 3 || (self.resolution == Resolution::Full && matches!(active_gi, 1 | 2));
        let want = u8::from(!direct);
        let now = upscale.load(Ordering::Relaxed);
        if now != want {
            if now <= 1 {
                upscale.store(want, Ordering::Relaxed);
                if self.upscale_logged != Some(active_gi) {
                    self.upscale_logged = Some(active_gi);
                    tracing::info!(active_gi, upscale_mode = want, "rt tuning: SR upscale mode synced (0 = full-res direct, 1 = half-res upscaler)");
                }
            } else if !self.said_tier_odd {
                self.said_tier_odd = true;
                tracing::warn!(now, "rt tuning: the SR upscale switch at title+{:#x} is not 0 or 1; left alone", t.sr_upscale_mode);
            }
        }
        larp_gpu::set_q3_indirect_split(direct);
    }

    /// Full asked: armed (Pending) only with the frame update hook, the Q3 guard and the reflection
    /// code rules, before the first reset; else Refused (Auto runs), said once.
    fn request_full_resolution(&mut self, update: bool, shader: bool) {
        if self.checked.is_some() {
            return;
        }
        let guard = q3_guard_asked();
        self.resolution = if update && guard && shader {
            Resolution::Pending
        } else {
            tracing::warn!(update, guard, shader, "rt tuning: full reflections need the frame update hook, the Q3 guard and LARP_GI_ULTRA_REFLECT_FIX; Auto runs");
            Resolution::Refused
        };
    }

    /// At the first reset, before the title makes its reflection targets: GI Medium's and High's
    /// three resolution shifts (row + 0x20: width, height and the third, each a power of two down)
    /// made 0, as Ultra's. Only with the Ultra, High and probe groups verified, the guard on and
    /// all four rows' shifts the build's own; else Auto, said once. Low and Ultra, the probes, the
    /// history limits and the tracing budgets are left as they are.
    unsafe fn apply_resolution(&mut self) {
        if self.resolution != Resolution::Pending {
            return;
        }
        let c = self.ok();
        let at = |tier: usize| self.table.tier_table + tier * ROW + 0x20;
        // SAFETY: inside the four rows of the verified table.
        let shifts: [[u32; 3]; 4] = std::array::from_fn(|i| unsafe { self.get(at(i)) });
        if !c.q3 || !c.q2 || !c.q3_probes || !q3_guard_asked() || shifts != [[1; 3], [1; 3], [1; 3], [0; 3]] {
            self.resolution = Resolution::Refused;
            tracing::warn!(?shifts, "rt tuning: the reflection table is not the build's own or a group was refused; Auto runs");
            return;
        }
        // SAFETY: checked above, once, on the title's reset thread before it reads the rows.
        unsafe {
            self.put(at(1), [0u32; 3]);
            self.put(at(2), [0u32; 3]);
        }
        self.resolution = Resolution::Full;
        tracing::info!("rt tuning: full reflection grid for GI Medium and High; Low and Ultra keep their own");
    }

    /// Clean GI High+: upgrades SSR steps (`24 -> 32`) and Radiance Cache atlas (`16 -> 32`)
    /// without touching High's roughness cutoff `[0.5, 0.75, 0.5, 0.5]` (avoiding 16x16 glossy
    /// squares in the half-res SR upscaler).
    unsafe fn apply_high_plus(&mut self) {
        let want = HIGH_PLUS.load(Ordering::Acquire);
        if !self.ok().q2 || want == self.high_plus_applied {
            return;
        }
        let t = self.table;
        // SAFETY: checked addresses of the image's data.
        unsafe {
            if want {
                self.put(t.q2_ssr_steps, 32i32);
                self.put(t.q2_atlas_dim, 32i32);
            } else {
                self.put(t.q2_ssr_steps, STOCK_Q2_SSR_STEPS);
                self.put(t.q2_atlas_dim, STOCK_Q2_ATLAS_DIM);
            }
        }
        self.high_plus_applied = want;
        tracing::info!("rt tuning: GI High+ {} (High's row; taken at the title's next reflection reset)", if want { "on" } else { "off" });
    }

    /// `LARP_GI_BATCH`'s iterations and batch over the title's, wherever they differ (after each
    /// reset and at each frame); only with both addresses verified at the start. One aligned
    /// atomic access a value.
    unsafe fn apply_gi_batch(&self) {
        let Some((iters, batch)) = gi_batch() else { return };
        if !self.ok().gi_batch {
            return;
        }
        for (rva, ours) in [(self.table.rtgi_iters, iters.cast_unsigned()), (self.table.rtgi_batch, batch)] {
            // SAFETY: a verified address of the image's data.
            if let Some(w) = unsafe { self.word(rva) }
                && w.load(Ordering::Relaxed) != ours
            {
                w.store(ours, Ordering::Relaxed);
            }
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn degenerate_q3_vectors_are_detected_and_safe_replacements_are_finite() {
        assert!(is_degenerate_remap(Q3_STOCK_VEC));
        assert!(!is_degenerate_remap(Q3_SAFE_ROUGH));
        assert!(!is_degenerate_remap(Q3_SAFE_REMAP_Q2));
        assert!(!is_degenerate_remap([0.0, 0.0, 0.0, 0.0]));
        let d_rough = Q3_SAFE_ROUGH[1] - Q3_SAFE_ROUGH[0];
        let d_remap = Q3_SAFE_REMAP_Q2[1] - Q3_SAFE_REMAP_Q2[0];
        assert!(d_rough > 0.0 && (1.0 / d_rough).is_finite());
        assert!(d_remap > 0.0 && (1.0 / d_remap).is_finite());
    }

    #[test]
    fn probes_roundtrip_and_defaults() {
        assert_eq!(Q3Probes::parse("off"), Some(Q3Probes::Stock));
        assert_eq!(Q3Probes::parse("32"), Some(Q3Probes::Fast32px));
        assert_eq!(Q3Probes::parse("16px"), Some(Q3Probes::Ultra16px));
        assert_eq!(Q3Probes::parse("8"), Some(Q3Probes::Native8px));
        assert_eq!(Q3Probes::parse("bogus"), None);
        assert_eq!(Q3Probes::Fast32px.params(), Some((32, 4, 2.0)));
        assert_eq!(Q3Probes::Ultra16px.params(), Some((16, 2, 2.0)));
        assert_eq!(Q3Probes::Native8px.params(), Some((8, 1, 4.0)));
        assert_eq!(Q3Probes::Stock.params(), None);
    }

    /// A row of the RT quality table in the log: named fields, then every other non-zero word.
    #[test]
    fn a_tier_row_reads_as_its_fields() {
        let mut row = [0u8; ROW];
        let mut put = |at: usize, bits: u32| row[at..at + 4].copy_from_slice(&bits.to_le_bytes());
        put(0x00, 32);
        put(0x04, 4);
        put(0x0C, 2.0f32.to_bits());
        put(0x40, 24);
        for k in 0..4 {
            put(0x60 + 4 * k, [0.5f32, 0.75, 0.5, 0.5][k].to_bits());
        }
        put(0xF0, 16);
        put(0x14, 0.995f32.to_bits());
        put(0x18, u32::MAX);
        let line = row_line(&row);
        assert!(line.starts_with("probe spacing 32, probes mult 4, probe scale 2, ssr steps 24, rough [0.5, 0.75, 0.5, 0.5], "), "{line}");
        assert!(line.contains("atlas 16"), "{line}");
        assert!(line.ends_with("other words +0x14=0.995 +0x18=-1"), "{line}");
        assert_eq!(word_text(0), "0");
        assert_eq!(word_text(1.0f32.to_bits()), "1");
    }


    /// Serialises the tests that use this module's statics (switches, the installed image).
    static STATICS: Mutex<()> = Mutex::new(());

    fn statics() -> std::sync::MutexGuard<'static, ()> {
        let guard = STATICS.lock().unwrap_or_else(|e| e.into_inner());
        reset_statics();
        guard
    }

    /// Every switch at its start value and nothing installed.
    fn reset_statics() {
        HIGH_PLUS.store(false, Ordering::Release);
        NAN_GUARD.store(false, Ordering::Release);
        Q3_PROBES.store(Q3Probes::Stock as u8, Ordering::Release);
        GI_BATCH.store(0, Ordering::Release);
        FULL_RESOLUTION.store(false, Ordering::Release);
        *installed() = None;
        FRAME_BASE.store(0, Ordering::Release);
        FRAME_TABLE.store(std::ptr::null_mut(), Ordering::Release);
        CHECKED_BITS.store(0, Ordering::Release);
        larp_gpu::set_q3_indirect_split(false);
    }

    const EMPTY_FN: larp_game::hooks::Function = larp_game::hooks::Function { rva: 0, entry: &[], rip_relative: &[] };
    static TABLE: RtTuning = RtTuning {
        sr_init_reset: EMPTY_FN,
        sr_frame_update: EMPTY_FN,
        sr_destroy: EMPTY_FN,
        tier_table: 0x200,
        q2_ssr_steps: 0x00,
        q2_atlas_dim: 0x04,
        q3_probe_spacing: 0x08,
        q3_probe_mult: 0x0C,
        q3_probe_scale: 0x10,
        q3_rough_table: [0x20, 0x30],
        q3_nan_table: [0x40, 0x50, 0x60],
        sr_live_rough: [0x70, 0x80, 0x90],
        sr_live_vecs: [0xA0, 0xB0, 0xC0],
        sr_active_gi_tier: 0xD0,
        sr_upscale_mode: 0xD4,
        rtgi_probe_clamp: 0xD8,
        sr_tile_buf_a: 0xE0,
        sr_tile_view_a: 0x100,
        sr_tile_buf_b: 0x120,
        sr_tile_view_b: 0x140,
        sr_temp_cap: [0x168, 0x16C],
        sr_denoiser_enable: 0x170,
        sr_min_blend_alpha: 0x174,
        sr_temporal_ramp: 0x178,
        sr_trace_dist4: 0x180,
        sr_spatial_steps: 0x190,
        rtgi_screen_weight: 0x194,
        rtgi_screen_hyst: 0x198,
        rtgi_hyst: [0x19C, 0x1A0, 0x1A4],
        rtgi_iters: 0x1A8,
        rtgi_batch: 0x1AC,
    };

    /// A fake image (8-byte aligned) holding the build's own values at [`TABLE`]'s addresses: GI
    /// tier `tier`, the reflection reset's three values as it leaves them at that tier, and
    /// aliased tile pointers in slots 0 and 2.
    struct Img(Vec<u64>);

    impl Img {
        fn new(tier: i32) -> Self {
            // (the RT quality table's four rows at 0x200)
            let mut img = Img(vec![0u64; 0x600 / 8]);
            img.put(0x00, STOCK_Q2_SSR_STEPS);
            img.put(0x04, STOCK_Q2_ATLAS_DIM);
            img.put(0x08, STOCK_Q3_PROBE_SPACING);
            img.put(0x0C, STOCK_Q3_PROBE_MULT);
            img.put(0x10, STOCK_Q3_PROBE_SCALE);
            for r in [0x20, 0x30, 0x40, 0x50, 0x60] {
                img.put(r, Q3_STOCK_VEC);
            }
            img.put(0xD0, tier);
            img.put(0xD4, STOCK_SR_UPSCALE_MODE);
            img.put(0xD8, STOCK_RTGI_PROBE_CLAMP);
            img.put(0xE0, [0x1111u64, 0x2222, 0x3333]);
            img.put(0x120, [0x1111u64, 0x9999, 0x3333]);
            img.put(0x100, [0x4444u64, 0x5555, 0x0]);
            img.put(0x140, [0x4444u64, 0x8888, 0x0]);
            let (cap, steps) = if tier == 3 { (16i32, 16i32) } else { (2, 4) };
            img.put(0x168, [cap, cap]);
            img.put(0x170, 1u8);
            img.put(0x174, 0.05f32);
            img.put(0x178, 8.0f32);
            img.put(0x180, [75.0f32, 150.0, 75.0, 75.0]);
            img.put(0x190, steps);
            img.put(0x194, 8.0f32);
            img.put(0x198, 0.995f32);
            img.put(0x19C, [0.995f32, 0.95, 0.95]);
            img.put(0x1A8, STOCK_RTGI_ITERS);
            img.put(0x1AC, STOCK_RTGI_BATCH);
            img
        }

        fn base(&self) -> usize {
            self.0.as_ptr() as usize
        }

        fn put<T>(&mut self, rva: usize, v: T) {
            assert!(rva + size_of::<T>() <= self.0.len() * 8);
            // SAFETY: inside the buffer.
            unsafe { ((self.base() + rva) as *mut T).write_unaligned(v) }
        }

        fn get<T: Copy>(&self, rva: usize) -> T {
            assert!(rva + size_of::<T>() <= self.0.len() * 8);
            // SAFETY: inside the buffer.
            unsafe { ((self.base() + rva) as *const T).read_unaligned() }
        }
    }

    /// [`Img`] with the build's resolution shifts in the four rows: `[1, 1, 1]` below Ultra, Ultra's 0.
    fn grid_image(tier: i32) -> Img {
        let mut img = Img::new(tier);
        for i in 0..3 {
            img.put(TABLE.tier_table + ROW * i + 0x20, [1u32; 3]);
        }
        img
    }

    fn arm_grid(img: &Img, guard: bool, update: bool, shader: bool) {
        set_full_resolution(true);
        NAN_GUARD.store(guard, Ordering::Release);
        // SAFETY: the fake image TABLE describes, held by the test through the last reset.
        unsafe { hooked(img.base(), &TABLE) };
        installed().as_mut().unwrap().request_full_resolution(update, shader);
    }

    /// Auto (the default) writes no row; Full needs the guard, the update hook and the code rules,
    /// and all four rows as the build has them: anything else leaves every byte and Auto runs.
    #[test]
    fn reflection_grid_is_opt_in_and_needs_every_guard_and_all_four_rows() {
        let _s = statics();
        assert!(resolution_status().starts_with("Auto"));
        let img = grid_image(1);
        let stock = img.0.clone();
        NAN_GUARD.store(true, Ordering::Release);
        // SAFETY: the fake image TABLE describes.
        unsafe { hooked(img.base(), &TABLE) };
        configure_resolution(true);
        before_sr_reset();
        after_sr_reset();
        assert_eq!(&img.0[0x200 / 8..], &stock[0x200 / 8..], "Auto: the rows as they were");
        assert_eq!(img.get::<u8>(TABLE.sr_upscale_mode), 1);
        for (guard, update, shader) in [(false, true, true), (true, false, true), (true, true, false)] {
            reset_statics();
            let img = grid_image(2);
            arm_grid(&img, guard, update, shader);
            assert!(resolution_status().contains("not available"));
            before_sr_reset();
            after_sr_reset();
            assert_eq!(&img.0[0x200 / 8..], &stock[0x200 / 8..]);
            assert!(!larp_gpu::q3_indirect_split());
        }
        for wrong in (0..4)
            .flat_map(|i| (0..3).map(move |j| TABLE.tier_table + ROW * i + 0x20 + j * 4))
            .chain([TABLE.q2_ssr_steps, TABLE.q3_rough_table[1], TABLE.q3_probe_spacing])
        {
            reset_statics();
            let mut img = grid_image(1);
            img.put(wrong, 0x101u32);
            let saved = img.0.clone();
            arm_grid(&img, true, true, true);
            before_sr_reset();
            after_sr_reset();
            assert_eq!(&img.0[0x200 / 8..], &saved[0x200 / 8..], "{wrong:#x}");
            assert_eq!(img.get::<u8>(TABLE.sr_upscale_mode), 1);
            assert!(!larp_gpu::q3_indirect_split());
        }
        // Without the hooks at all: said, and Auto.
        reset_statics();
        set_full_resolution(true);
        configure_resolution(true);
        assert!(resolution_status().contains("not available"));
    }

    /// Full: only Medium's and High's shifts change, once; the direct path follows the live tier
    /// through later resets and frames (Low keeps the upscaler), and the tile guard still runs.
    #[test]
    fn full_reflections_change_only_two_rows_and_follow_the_live_tier() {
        let _s = statics();
        let mut img = grid_image(2);
        let mut expected = grid_image(2);
        for tier in [1, 2] {
            expected.put(TABLE.tier_table + ROW * tier + 0x20, [0u32; 3]);
        }
        arm_grid(&img, true, true, true);
        assert!(resolution_status().contains("first reflection reset"));
        for tier in [2, 1, 0, 3, 1, 0] {
            img.put(TABLE.sr_active_gi_tier, tier);
            before_sr_reset();
            after_sr_reset();
            assert_eq!(&img.0[0x200 / 8..], &expected.0[0x200 / 8..]);
            assert!(resolution_status().starts_with("Full for"));
            assert_eq!(img.get::<i32>(TABLE.rtgi_probe_clamp), STOCK_RTGI_PROBE_CLAMP);
            assert_eq!(img.get::<u8>(TABLE.sr_upscale_mode), u8::from(tier == 0));
            assert_eq!(larp_gpu::q3_indirect_split(), tier != 0);
            img.put(TABLE.sr_upscale_mode, u8::from(tier != 0));
            on_sr_frame_update();
            assert_eq!(img.get::<u8>(TABLE.sr_upscale_mode), u8::from(tier == 0));
            if tier == 2 {
                before_sr_destroy();
                assert_eq!(img.get::<[u64; 3]>(TABLE.sr_tile_buf_a), [0, 0x2222, 0]);
                assert_eq!(img.get::<[u64; 3]>(TABLE.sr_tile_view_a), [0, 0x5555, 0]);
            }
        }
    }

    /// With the Q3 guard turned off (`LARP_RT_Q3_NAN_GUARD=0`) and nothing else set nothing is
    /// asked (so `apps/larp` places no hook), and even with the hooks in place a whole cycle (both
    /// reset halves, frames, `sr_destroy`) with nothing asked leaves every byte of the image as it
    /// was and Q3 splitting off.
    #[test]
    fn nothing_asked_places_nothing_and_writes_nothing() {
        let _s = statics();
        assert_eq!(env_asks(false, None), (false, Q3Probes::Stock));
        assert_eq!(env_asks(false, Some("off".into())), (false, Q3Probes::Stock));
        assert_eq!(env_asks(false, Some("bogus".into())), (false, Q3Probes::Stock));
        assert_eq!(env_asks(false, Some("16".into())), (true, Q3Probes::Ultra16px), "probes imply the Q3 guard");
        assert_eq!(env_asks(true, None), (true, Q3Probes::Stock));
        assert!(!asked(), "nothing asked at the start");

        for tier in [2, 3] {
            let img = Img::new(tier);
            let before = img.0.clone();
            // SAFETY: the fake image `TABLE` describes.
            unsafe { hooked(img.base(), &TABLE) };
            before_sr_reset();
            after_sr_reset();
            for _ in 0..3 {
                on_sr_frame_update();
            }
            before_sr_destroy();
            after_sr_reset();
            assert_eq!(img.0, before, "tier {tier}: nothing asked, nothing written");
            assert!(!larp_gpu::q3_indirect_split());
            reset_statics();
        }
    }

    /// The Q3 guard on by default (1.4): below GI Ultra a whole cycle writes only the Ultra row's
    /// five vectors (which only GI Ultra reads) and leaves the upscale switch, the live copies, the
    /// tile pointers and Q3 splitting alone; at GI Ultra every guard acts.
    #[test]
    fn the_default_guard_acts_only_at_ultra() {
        let _s = statics();
        let switch = |v: Option<&str>| larp_core::switch::value_on_by_default("LARP_RT_Q3_NAN_GUARD", v.map(std::ffi::OsStr::new));
        assert!(switch(None), "on when unset");
        assert!(!switch(Some("0")), "=0 turns it off");
        assert_eq!(env_asks(true, None), (true, Q3Probes::Stock));
        assert_eq!(env_asks(false, Some("32".into())), (true, Q3Probes::Fast32px), "the probes need the guard");
        for tier in 0..=2 {
            let mut img = Img::new(tier);
            // Below Ultra the title's tile pointers do not alias.
            img.put(0x120, [0x7777u64, 0x9999, 0x6666]);
            img.put(0x140, [0xAAAAu64, 0x8888, 0x0]);
            let mut want = Img(img.0.clone());
            for r in [0x20, 0x30] {
                want.put(r, Q3_SAFE_ROUGH);
            }
            for r in [0x40, 0x50, 0x60] {
                want.put(r, Q3_SAFE_REMAP_Q2);
            }
            NAN_GUARD.store(true, Ordering::Release);
            assert!(asked(), "the guard alone places the hooks");
            // SAFETY: the fake image `TABLE` describes.
            unsafe { hooked(img.base(), &TABLE) };
            before_sr_reset();
            after_sr_reset();
            for _ in 0..3 {
                on_sr_frame_update();
            }
            before_sr_destroy();
            assert_eq!(img.0, want.0, "tier {tier}: only the Ultra row's vectors");
            assert!(!larp_gpu::q3_indirect_split());
            reset_statics();
        }
        let img = Img::new(3);
        NAN_GUARD.store(true, Ordering::Release);
        // SAFETY: as above.
        unsafe { hooked(img.base(), &TABLE) };
        before_sr_reset();
        after_sr_reset();
        on_sr_frame_update();
        assert_eq!(img.get::<u8>(0xD4), 0, "GI Ultra on the full-res path");
        assert!(larp_gpu::q3_indirect_split());
        before_sr_destroy();
        assert_eq!(img.get::<[u64; 3]>(0xE0), [0, 0x2222, 0], "aliased tile pointers cleared");
        reset_statics();
    }

    /// The whole cycle through the module's entry points on a fake image: refused groups are never
    /// written, verified ones are guarded, the frame keeps the upscale switch in step with the
    /// GI tier and writes nothing else, and aliased Q3 tile pointers are cleared.
    #[test]
    fn checked_groups_only_and_q3_guards_work() {
        let _s = statics();
        let mut img = Img::new(3);
        // The probe clamp is not the build's: the decoupled Ultra probes are refused.
        img.put(0xD8, 16i32);
        NAN_GUARD.store(true, Ordering::Release);
        Q3_PROBES.store(Q3Probes::Fast32px as u8, Ordering::Release);
        // SAFETY: the fake image `TABLE` describes.
        unsafe { hooked(img.base(), &TABLE) };
        before_sr_reset();
        assert_eq!(installed().as_ref().unwrap().checked, Some(Checked { q3: true, q3_probes: false, q2: true, gi_batch: true }));
        assert_eq!((img.get::<i32>(0x08), img.get::<i32>(0x0C), img.get::<f32>(0x10), img.get::<i32>(0xD8)), (8, 1, 4.0, 16), "a refused group is not written");
        assert_eq!((img.get::<i32>(0x00), img.get::<i32>(0x04)), (STOCK_Q2_SSR_STEPS, STOCK_Q2_ATLAS_DIM), "GI High+ not asked");
        assert_eq!(img.get::<[f32; 4]>(0x20), Q3_SAFE_ROUGH);
        assert_eq!(img.get::<[f32; 4]>(0x30), Q3_SAFE_ROUGH);
        assert_eq!(img.get::<[f32; 4]>(0x40), Q3_SAFE_REMAP_Q2);
        // The title's reset: live copies of the (stock) Ultra row, nothing else.
        img.put(0x70, Q3_STOCK_VEC);
        img.put(0xA0, Q3_STOCK_VEC);
        img.put(0xB0, [0.0f32, 0.25, 0.0, 0.0]);
        after_sr_reset();
        assert_eq!(img.get::<[f32; 4]>(0x70), Q3_SAFE_ROUGH);
        assert_eq!(img.get::<[f32; 4]>(0xA0), Q3_SAFE_REMAP_Q2);
        assert_eq!(img.get::<[f32; 4]>(0x80), [0.0; 4], "a live copy not the stock vector is left alone");
        assert_eq!(img.get::<u8>(0xD4), 0, "GI Ultra switches to full-res direct SR");
        assert!(larp_gpu::q3_indirect_split());

        // The title puts its own switch back and a scene writes a reflection value: the frame puts
        // the switch back and leaves the reflection value the title's.
        img.put(0xD4, 1u8);
        img.put(0x178, 5.0f32);
        on_sr_frame_update();
        assert_eq!(img.get::<u8>(0xD4), 0, "frame update re-enforces DF58=0 at Q3");
        assert_eq!(img.get::<f32>(0x178), 5.0, "the reflection values are the title's");

        // While larp's own writer holds the lock the frame waits for nothing and writes nothing.
        img.put(0xD4, 1u8);
        {
            let _held = installed();
            on_sr_frame_update();
        }
        assert_eq!(img.get::<u8>(0xD4), 1, "skipped while the lock is held");
        on_sr_frame_update();
        assert_eq!(img.get::<u8>(0xD4), 0);

        // An odd upscale switch is left alone.
        img.put(0xD4, 7u8);
        on_sr_frame_update();
        assert_eq!(img.get::<u8>(0xD4), 7);
        img.put(0xD4, 0u8);

        // Below Ultra the half-res upscaler is put back and splitting is off.
        img.put(0xD0, 2i32);
        on_sr_frame_update();
        assert_eq!(img.get::<u8>(0xD4), 1);
        assert!(!larp_gpu::q3_indirect_split());

        // Aliased tile pointers cleared before sr_destroy; distinct pointers stay.
        before_sr_destroy();
        assert_eq!(img.get::<[u64; 3]>(0xE0), [0, 0x2222, 0]);
        assert_eq!(img.get::<[u64; 3]>(0x100), [0, 0x5555, 0]);
        assert_eq!(img.get::<[u64; 3]>(0x120), [0x1111, 0x9999, 0x3333], "the pair's own pointers are freed once");
        reset_statics();
    }

    #[test]
    fn gi_batch_reads_its_two_forms_within_bounds() {
        for off in ["", "0", "off", " OFF "] {
            assert_eq!(parse_gi_batch(off), Some(None), "{off:?}");
        }
        assert_eq!(parse_gi_batch("16"), Some(Some((1, 16))));
        assert_eq!(parse_gi_batch("24"), Some(Some((1, 24))));
        assert_eq!(parse_gi_batch("1x24"), Some(Some((1, 24))));
        assert_eq!(parse_gi_batch("3X24"), Some(Some((3, 24))));
        assert_eq!(parse_gi_batch("8"), Some(Some((1, 8))));
        for bad in ["4", "32", "4x16", "0x16", "x16", "1x", "fast", "-8"] {
            assert_eq!(parse_gi_batch(bad), None, "{bad:?}");
        }
    }

    /// `LARP_GI_BATCH` alone places the hooks and writes only the update rate (the hysteresis and
    /// the reflections stay the title's), again at the frame after the title writes its own; with an
    /// update rate that is not the build's at the start nothing is written.
    #[test]
    fn gi_batch_alone_writes_only_the_update_rate() {
        let _s = statics();
        GI_BATCH.store((1 << 8) | 16, Ordering::Release);
        assert_eq!(gi_batch(), Some((1, 16)));
        assert!(asked(), "the batch alone places the hooks");
        let mut img = Img::new(1);
        let mut want = Img(img.0.clone());
        want.put(0x1AC, 16u32);
        // SAFETY: the fake image `TABLE` describes.
        unsafe { hooked(img.base(), &TABLE) };
        before_sr_reset();
        after_sr_reset();
        on_sr_frame_update();
        assert_eq!(img.0, want.0, "only the batch");
        // The title writes its rate and a scene its hysteresis: only the rate is written again.
        img.put(0x1AC, 8u32);
        img.put(0x198, 0.5f32);
        want.put(0x198, 0.5f32);
        on_sr_frame_update();
        assert_eq!(img.0, want.0, "the batch again, the hysteresis the title's");
        reset_statics();

        GI_BATCH.store((1 << 8) | 16, Ordering::Release);
        let mut odd = Img::new(1);
        odd.put(0x1A8, 2i32);
        let before = odd.0.clone();
        // SAFETY: as above.
        unsafe { hooked(odd.base(), &TABLE) };
        before_sr_reset();
        after_sr_reset();
        on_sr_frame_update();
        assert!(!installed().as_ref().unwrap().checked.unwrap().gi_batch);
        assert_eq!(odd.0, before, "refused: nothing written");
        reset_statics();
    }

    /// A Q3 group that is not the build's is never written, by the resets, the frame or `sr_destroy`.
    #[test]
    fn a_refused_q3_group_is_left_alone() {
        let _s = statics();
        let mut img = Img::new(3);
        img.put(0xD4, 0u8); // the upscale switch not the build's own `1`
        let before = img.0.clone();
        NAN_GUARD.store(true, Ordering::Release);
        // SAFETY: the fake image `TABLE` describes.
        unsafe { hooked(img.base(), &TABLE) };
        before_sr_reset();
        after_sr_reset();
        on_sr_frame_update();
        before_sr_destroy();
        assert!(!installed().as_ref().unwrap().checked.unwrap().q3);
        assert_eq!(img.0, before);
        reset_statics();
    }
}

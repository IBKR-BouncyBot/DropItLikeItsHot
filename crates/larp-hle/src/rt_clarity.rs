//! Ray-tracing tuning — Ultra RT 2.0 (sov87, after github.com/sov87/larp-rt-ultra; succeeds
//! PR #248), with cuddlyblanket/larp-frontier's presets and defaults: the Ultra guard is on by default
//! (since 1.4), every other part off; `rt_clarity = crisp` was 1.4's default, off since 1.4.1 (owner).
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
//! - **Decoupled Q3 ScreenProbes density** (`LARP_GI_ULTRA_PROBES=32|16|8`, off by default):
//!   decouples Q3's 8 px ScreenProbes (`16x` probe tiles vs High's 32 px; ~21 base fps on RTX 5090
//!   at 4K DLSS Balanced) from Q3's Full-Res reflections, resetting the sticky `rtgi_probe_clamp`
//!   (`0x6B4_DC88`) before re-init.
//! - **GI High+** (`gi_high_plus`, `LARP_GI_HIGH_PLUS`): two of Ultra's clean upgrades written into
//!   High's row (SSR steps 24 -> 32, radiance cache atlas 16 -> 32), preserving High's half-res
//!   reflections and stock roughness cutoff `[0.5, 0.75, 0.5, 0.5]` (v1.0's roughness override
//!   triggered bright 16x16 squares on glossy surfaces in High's half-res SR upscaler).
//! - **RT denoiser clarity** (`rt_clarity`, `LARP_RT_CLARITY`), the presets of
//!   cuddlyblanket/larp-frontier's `rtultra.rs` (sov87's 2.0 values): `off`, `crisp` (2.0's
//!   default, for DLSS-SR and DLSS-RR: 2-pass spatial pre-filter, shorter reflection/GI history,
//!   1.5x trace distance, `1x12` RTGI updates, stock local shadow blends), `max` (1.x's high-end
//!   values: 1 spatial pass, sample cap 1, 3x trace distance, GI hysteresis 0.86, `3x24` RTGI
//!   updates, local shadow blends 0.88/0.35/0.82), `raw` (`rr_passthrough`, `rr`: the reflection
//!   denoiser off, one sample straight to DLSS Ray Reconstruction; only while ray reconstruction
//!   runs, crisp otherwise, said in the log), `auto` (frontier's rule: raw while ray reconstruction
//!   runs, else crisp), and ours, `gi` (crisp's GI part alone: ScreenProbes weight and hysteresis,
//!   radiance cache hysteresis and `1x12` updates; the reflections the title's own, for a clean A/B
//!   of GI history, #330). `raw` and `auto` follow ray reconstruction at each frame.
//!   Live, and written again at each frame's `sr_frame_update` wherever a value differs from the
//!   mode's, whatever the title's timecycle or scene wrote there (as frontier; #330), each made
//!   from the build's stock values so nothing compounds (the frame never waits: it skips a frame
//!   while larp's own writer holds the lock; each value one aligned atomic access, so none is torn).
//!
//! - **GI radiance cache update rate** (`LARP_GI_BATCH=<batch>` or `<iterations>x<batch>`, off by
//!   default): the cache's update iterations and batch (`0x6B4_DE20/DE24`, the build's `1x8`) set
//!   apart from the hysteresis, so more samples per update at the same lag (`16`: `1x16`, `24`:
//!   `1x24`); over any clarity mode's own. Iterations 1 to 3, batch 8 to 24 (frontier's `max` runs
//!   `3x24`); anything else is refused with a warning.
//! - **The GI tiers in the log** (always with the hooks): at the first reflection reset the four
//!   rows of the RT quality table (`rt tiers: row N (name): ...`), and at each reset that changes
//!   the GI tier what is in effect (`rt tiers: GI tier N (name) applied: ...`): probe spacing,
//!   screen probe and radiance cache hysteresis, cache update rate, the reflection settings.
//!
//! With the Q3 guard on by default the hooks are placed in every run (so `rt_clarity` and
//! `gi_high_plus` change live without a restart); with the guard off (`LARP_RT_Q3_NAN_GUARD=0`) and
//! nothing else asked none is placed.
//!
//! Every address is checked before anything is written there: the static table values must be the
//! build's own at the title's first SR reset, and the three values that reset writes must be ones
//! it writes. A group whose values differ is left alone, with a warning naming the address. Later
//! writes check again: the Ultra vectors and their live copies are written only over the exact
//! `[1, 1, 1, 1]`, the upscale switch only from `0`/`1` with the GI tier one of the title's four,
//! a tile pointer only where it equals its pair's. The clarity values, once their group is
//! verified at the start, are written at each frame over whatever differs (frontier's rule); with
//! the group refused nothing of it is written all run. PR #282 by sov87 (RicerBoy/DropItLikeItsHot), reviewed and changed here.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU8, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, TryLockError};

use larp_game::hooks::RtClarity;

/// Proven finite replacements for Ultra's degenerate `[1, 1, 1, 1]` table vectors.
const Q3_SAFE_ROUGH: [f32; 4] = [1.0, 2.0, 1.0, 1.0];
const Q3_SAFE_REMAP_Q2: [f32; 4] = [0.0, 0.25, 0.0, 0.0];
const Q3_STOCK_VEC: [f32; 4] = [1.0; 4];

/// The build's own values (1.0.2.1), verified from the title image's `.data`.
const STOCK_Q2_SSR_STEPS: i32 = 24;
const STOCK_Q2_ATLAS_DIM: i32 = 16;
const STOCK_Q2_ROUGH: [f32; 2] = [0.5, 0.75];
const STOCK_Q3_PROBE_SPACING: i32 = 8;
const STOCK_Q3_PROBE_MULT: i32 = 1;
const STOCK_Q3_PROBE_SCALE: f32 = 4.0;
const STOCK_RTGI_PROBE_CLAMP: i32 = 32;
const STOCK_SR_UPSCALE_MODE: u8 = 1;
const STOCK_SR_MIN_ALPHA2: [f32; 2] = [0.025, 0.05];
const STOCK_SR_MIN_BLEND_ALPHA: f32 = 0.05;
const STOCK_SR_TEMPORAL_RAMP: f32 = 8.0;
const STOCK_SR_TRACE_DIST4: [f32; 4] = [75.0, 150.0, 75.0, 75.0];
const STOCK_RTGI_SCREEN_WEIGHT: f32 = 8.0;
const STOCK_RTGI_SCREEN_HYST: f32 = 0.995;
const STOCK_RTGI_HYST: [f32; 3] = [0.995, 0.95, 0.95];
const STOCK_RTGI_ITERS: i32 = 1;
const STOCK_RTGI_BATCH: u32 = 8;
/// RT local shadows: blend and two bases (`0x6B5_31DC`, `0x6B5_321C`, `0x6B5_3224`).
const STOCK_LS: [f32; 3] = [1.0, 0.25, 0.75];
/// `max`'s local shadow blends (frontier's, 1.x's).
const MAX_LS: [f32; 3] = [0.88, 0.35, 0.82];

/// The values the frame writes again ([`Installed::reapply_clarity`]), by field, for its minute line.
const FIELD_NAMES: [&str; 22] = [
    "min_alpha[0]",
    "min_alpha[1]",
    "min_blend",
    "ramp",
    "trace[0]",
    "trace[1]",
    "trace[2]",
    "trace[3]",
    "cap[0]",
    "cap[1]",
    "spatial",
    "denoiser",
    "gi_weight",
    "gi_screen_hyst",
    "gi_cache_hyst[0]",
    "gi_cache_hyst[1]",
    "gi_cache_hyst[2]",
    "gi_iters",
    "gi_batch",
    "ls[0]",
    "ls[1]",
    "ls[2]",
];
const F_MIN_ALPHA: usize = 0;
const F_MIN_BLEND: usize = 2;
const F_RAMP: usize = 3;
const F_TRACE: usize = 4;
const F_CAP: usize = 8;
const F_SPATIAL: usize = 10;
const F_DENOISER: usize = 11;
const F_GI_WEIGHT: usize = 12;
const F_GI_SCREEN_HYST: usize = 13;
const F_GI_CACHE_HYST: usize = 14;
const F_GI_ITERS: usize = 17;
const F_GI_BATCH: usize = 18;
const F_LS: usize = 19;

/// A field's 32-bit value as text: an integer for the caps, passes, switch, iterations and batch.
fn field_text(field: usize, bits: u32) -> String {
    match field {
        F_CAP | 9 | F_SPATIAL | F_GI_ITERS => bits.cast_signed().to_string(),
        F_DENOISER | F_GI_BATCH => bits.to_string(),
        _ => f32::from_bits(bits).to_string(),
    }
}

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

/// The clarity mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Mode {
    Off = 0,
    Crisp = 1,
    /// The reflection denoiser off into DLSS Ray Reconstruction (`rr_passthrough`); crisp without it.
    Raw = 2,
    /// Crisp's GI part alone; the reflections the title's own.
    Gi = 3,
    /// 1.x's high-end values (frontier's `max`).
    Max = 4,
    /// Raw while DLSS Ray Reconstruction runs, else crisp (frontier's `auto`).
    Auto = 5,
}

impl Mode {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Crisp,
            2 => Self::Raw,
            3 => Self::Gi,
            4 => Self::Max,
            5 => Self::Auto,
            _ => Self::Off,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Crisp => "crisp",
            Self::Raw => "raw",
            Self::Gi => "gi",
            Self::Max => "max",
            Self::Auto => "auto",
        }
    }

    /// The mode whose values are written while ray reconstruction runs (`rr`) or not: `auto` is
    /// raw with it and crisp without (frontier's `tune_now`), `raw` is crisp without it.
    pub const fn effective(self, rr: bool) -> Self {
        match self {
            Self::Auto | Self::Raw if rr => Self::Raw,
            Self::Auto | Self::Raw => Self::Crisp,
            m => m,
        }
    }
}

/// Whether DLSS Ray Reconstruction runs now (a test sets [`TEST_RR`] in its place).
fn rr_now() -> bool {
    if cfg!(test) { TEST_RR.load(Ordering::Relaxed) } else { larp_gpu::dlss::rr_active() }
}

/// Ray reconstruction as the tests have it.
static TEST_RR: AtomicBool = AtomicBool::new(false);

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

static MODE: AtomicU8 = AtomicU8::new(Mode::Off as u8);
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
static FRAME_TABLE: AtomicPtr<RtClarity> = AtomicPtr::new(std::ptr::null_mut());
static CHECKED_BITS: AtomicU8 = AtomicU8::new(0);

const BIT_Q3: u8 = 1 << 0;
const BIT_Q2: u8 = 1 << 1;
const BIT_CLARITY: u8 = 1 << 2;
const BIT_Q3_PROBES: u8 = 1 << 3;
const BIT_LS: u8 = 1 << 4;

/// What the title's three reset-written values were after its last SR reset.
#[derive(Clone, Copy)]
struct ResetStock {
    denoiser: u8,
    temp_cap: [i32; 2],
    spatial_steps: i32,
}

/// Which groups of addresses held what was expected (checked at the first SR reset).
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Checked {
    q3: bool,
    q3_probes: bool,
    q2: bool,
    clarity: bool,
    /// The local shadow blends (`max`'s alone).
    ls: bool,
}

impl Checked {
    fn bits(self) -> u8 {
        (if self.q3 { BIT_Q3 } else { 0 })
            | (if self.q2 { BIT_Q2 } else { 0 })
            | (if self.clarity { BIT_CLARITY } else { 0 })
            | (if self.q3_probes { BIT_Q3_PROBES } else { 0 })
            | (if self.ls { BIT_LS } else { 0 })
    }
}

struct Installed {
    base: usize,
    table: &'static RtClarity,
    checked: Option<Checked>,
    /// After the last SR reset, if its values were ones it writes.
    reset: Option<ResetStock>,
    /// What is applied now (so Off and High+ off restore only what was changed): the effective
    /// mode, never `auto` (raw or crisp in its place).
    clarity_applied: Mode,
    /// The GI values written (the build's own until something is).
    gi_applied: Gi,
    /// The local shadow blends written (the build's own until `max`).
    ls_applied: [f32; 3],
    /// `raw` was asked without ray reconstruction (said once a change).
    said_raw_fallback: bool,
    high_plus_applied: bool,
    said_reset_odd: bool,
    /// Times [`on_sr_frame_update`] put a clarity value back after the title wrote its own (F10).
    reapplied: u64,
    /// Since the last minute line: the frame's rewrites by field ([`FIELD_NAMES`]) and what the
    /// title had written there last.
    rewrites: [u64; FIELD_NAMES.len()],
    title_wrote: [u32; FIELD_NAMES.len()],
    said_at: Option<std::time::Instant>,
    first_frame: Option<std::time::Instant>,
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

/// The clarity mode asked (settings, F10, `LARP_RT_CLARITY`); applied at once where verified.
/// `raw` runs only while DLSS Ray Reconstruction does (crisp otherwise, said in the log).
pub fn set(mode: Mode) {
    MODE.store(mode as u8, Ordering::Release);
    if let Some(inst) = installed().as_mut() {
        // SAFETY: the image `inst` was installed for.
        unsafe { inst.apply_clarity() };
    }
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

pub fn mode() -> Mode {
    Mode::from_u8(MODE.load(Ordering::Acquire))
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

/// Whether anything of this module is asked for: the hooks are placed only then.
pub fn asked() -> bool {
    mode() != Mode::Off || HIGH_PLUS.load(Ordering::Acquire) || NAN_GUARD.load(Ordering::Acquire) || gi_batch().is_some()
}

/// `LARP_RT_Q3_NAN_GUARD` (on unless `=0`) and `LARP_GI_ULTRA_PROBES=32|16|8`, read once at the start.
pub fn read_env() {
    let (nan_guard, probes) = env_asks(
        larp_core::switch::on_by_default("LARP_RT_Q3_NAN_GUARD"),
        std::env::var("LARP_GI_ULTRA_PROBES").ok(),
    );
    Q3_PROBES.store(probes as u8, Ordering::Release);
    NAN_GUARD.store(nan_guard, Ordering::Release);
    let batch = std::env::var("LARP_GI_BATCH").ok().and_then(|raw| {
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
            "Clarity {}{} ({}; put back {} times after the game's own; GI cache updates {}x{}), GI High+ {} ({}), Q3 guard {} ({}, probes {}).",
            inst.clarity_applied.label(),
            if mode() == inst.clarity_applied { String::new() } else { format!(" (asked {})", mode().label()) },
            if c.clarity { "verified" } else { "refused: values not the build's" },
            inst.reapplied,
            inst.gi_applied.iters,
            inst.gi_applied.batch,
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
        ),
    }
}

/// Registers the image and its table once `sr_init_reset` is hooked. Nothing is read or written
/// until the title's first SR reset (its statics are set by then).
///
/// # Safety
/// `base` is the mapped title image `table` is for.
pub unsafe fn hooked(base: usize, table: &'static RtClarity) {
    CHECKED_BITS.store(0, Ordering::Release);
    FRAME_TABLE.store(std::ptr::from_ref(table).cast_mut(), Ordering::Release);
    FRAME_BASE.store(base, Ordering::Release);
    *installed() = Some(Installed {
        base,
        table,
        checked: None,
        reset: None,
        clarity_applied: Mode::Off,
        gi_applied: STOCK_GI,
        ls_applied: STOCK_LS,
        said_raw_fallback: false,
        high_plus_applied: false,
        said_reset_odd: false,
        reapplied: 0,
        rewrites: [0; FIELD_NAMES.len()],
        title_wrote: [0; FIELD_NAMES.len()],
        said_at: None,
        first_frame: None,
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
            }
            inst.guard_q3();
            inst.apply_q3_probes();
            inst.apply_high_plus();
        }
    }
}

/// After the title's `sr_init_reset`: its reset-written values are taken as the stock ones (if
/// they are values it writes), the live copies and full-res direct SR switch are updated, and the
/// clarity mode is applied again.
pub fn after_sr_reset() {
    if let Some(inst) = installed().as_mut() {
        // SAFETY: as above.
        unsafe {
            let t = inst.table;
            let r = ResetStock {
                denoiser: inst.get::<u8>(t.sr_denoiser_enable),
                temp_cap: [inst.get::<i32>(t.sr_temp_cap[0]), inst.get::<i32>(t.sr_temp_cap[1])],
                spatial_steps: inst.get::<i32>(t.sr_spatial_steps),
            };
            if reset_values_known(r.denoiser, r.temp_cap, r.spatial_steps) {
                inst.reset = Some(r);
            } else {
                inst.reset = None;
                if !inst.said_reset_odd {
                    inst.said_reset_odd = true;
                    tracing::warn!(
                        denoiser = r.denoiser,
                        temp_cap = ?r.temp_cap,
                        spatial_steps = r.spatial_steps,
                        "rt tuning: the reflection reset's values at title+{:#x}/{:#x}/{:#x}/{:#x} are not ones it writes; \
                         they are left alone",
                        t.sr_denoiser_enable,
                        t.sr_temp_cap[0],
                        t.sr_temp_cap[1],
                        t.sr_spatial_steps
                    );
                }
            }
            inst.guard_live();
            inst.sync_q3_direct_mode();
            // The reset wrote its own values: what was applied of them is gone.
            let applied = inst.clarity_applied;
            inst.apply_clarity_from(applied, true);
            inst.log_tier();
        }
    }
}

/// At the entry of `sr_frame_update` (title+0x22AEE0, PR #282; once a frame on the render thread):
/// the clarity values written again where the title's timecycle tick (`sub_1415EB440`) or a
/// scene wrote its own, and the Q3 upscale switch kept in step with the GI tier.
///
/// Never waits: when larp's own writer holds the lock (F10's [`set`], the SR reset hooks,
/// [`status`]), this frame is skipped and the next one does it, so a mode change and this can
/// never interleave (the PR's lock-free form could write a stale mode's values after F10 put the
/// game's back). Against the title's writers each value is one aligned 32-bit (or 8-bit) atomic
/// access, so no value is torn ([`Installed::reapply_clarity`]).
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
        // The live copies of the Ultra row kept finite each frame too (as frontier's `frame`).
        inst.guard_live();
        inst.sync_q3_direct_mode();
        // `raw` and `auto` follow ray reconstruction (it starts, or fails, at any frame).
        if mode().effective(rr_now()) != inst.clarity_applied {
            inst.apply_clarity();
        }
        inst.reapply_clarity();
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
unsafe fn clear_aliased_tile_ptrs(base: usize, t: &RtClarity) {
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

/// Whether the reflection reset's three values are ones the title writes (denoiser on; sample
/// caps 2 at Low to High, 16 at Ultra; spatial steps 4 at Low to High, 16 at Ultra).
fn reset_values_known(denoiser: u8, temp_cap: [i32; 2], spatial_steps: i32) -> bool {
    denoiser == 1 && temp_cap[0] == temp_cap[1] && matches!(temp_cap[0], 2 | 16) && matches!(spatial_steps, 4 | 16)
}

/// `[e0, e1, ..]` would divide by zero in `1 / (e1 - e0)` (the guards write only over the exact
/// `[1, 1, 1, 1]`; this says their replacements are not degenerate).
#[cfg(test)]
fn is_degenerate_remap(v: [f32; 4]) -> bool {
    (v[1] - v[0]).abs() < 1e-4 && v[0] > 0.5
}

/// A clarity mode's v2.0 reflection values: SR min alpha pair, denoiser, sample caps, min blend
/// alpha, temporal ramp, trace distances, spatial steps (frontier's `Tune`, its scales applied).
struct Refl {
    min_alpha2: [f32; 2],
    denoiser: u8,
    temp_cap: i32,
    min_blend_alpha: f32,
    temporal_ramp: f32,
    trace_dist4: [f32; 4],
    spatial_steps: i32,
}

/// A clarity mode's GI values: ScreenProbes weight and hysteresis, radiance cache hysteresis, RTGI
/// (radiance cache update) iterations and batch.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Gi {
    screen_weight: f32,
    screen_hyst: f32,
    hyst: [f32; 3],
    iters: i32,
    batch: u32,
}

/// The build's own GI values.
const STOCK_GI: Gi = Gi {
    screen_weight: STOCK_RTGI_SCREEN_WEIGHT,
    screen_hyst: STOCK_RTGI_SCREEN_HYST,
    hyst: STOCK_RTGI_HYST,
    iters: STOCK_RTGI_ITERS,
    batch: STOCK_RTGI_BATCH,
};

/// crisp's (and `raw`'s and `gi`'s) GI values: v2.0's, RTGI at 1x12 (1.5x stock 1x8).
const CRISP_GI: Gi = Gi { screen_weight: 5.0, screen_hyst: 0.94, hyst: [0.94, 0.90, 0.90], iters: 1, batch: 12 };
/// `max`'s GI values (1.x's): RTGI at 3x24 (9x stock 1x8), hysteresis 0.86.
const MAX_GI: Gi = Gi { screen_weight: 3.5, screen_hyst: 0.86, hyst: [0.90, 0.82, 0.85], iters: 3, batch: 24 };

/// The GI values of `mode`, with `batch` (`LARP_GI_BATCH`: iterations, batch) over its update rate.
fn gi_values(mode: Mode, batch: Option<(i32, u32)>) -> Gi {
    let mut gi = match mode {
        Mode::Off => STOCK_GI,
        Mode::Crisp | Mode::Raw | Mode::Gi | Mode::Auto => CRISP_GI,
        Mode::Max => MAX_GI,
    };
    if let Some((iters, batch)) = batch {
        gi.iters = iters;
        gi.batch = batch;
    }
    gi
}

/// The local shadow blends of `mode`.
fn ls_values(mode: Mode) -> [f32; 3] {
    if mode == Mode::Max { MAX_LS } else { STOCK_LS }
}

/// The reflection values of `mode` (an effective one: `auto` reads as crisp); `None`: the title's own.
fn refl_values(mode: Mode) -> Option<Refl> {
    match mode {
        Mode::Off | Mode::Gi => None,
        // Recommended for both DLSS-SR and DLSS-RR: keeps a light 2-pass spatial pre-filter so
        // the pre-RR HDR composite does not feed raw 1-spp noise into RR/FG.
        Mode::Crisp | Mode::Auto => Some(Refl {
            min_alpha2: STOCK_SR_MIN_ALPHA2.map(|v| (v * 2.0).clamp(0.005, 0.50)),
            denoiser: 1,
            temp_cap: 2,
            min_blend_alpha: 0.15,
            temporal_ramp: 3.0,
            trace_dist4: STOCK_SR_TRACE_DIST4.map(|v| (v * 1.5).clamp(50.0, 600.0)),
            spatial_steps: 2,
        }),
        // 1.x's high-end values: one spatial pass, sample cap 1, 3x trace distance.
        Mode::Max => Some(Refl {
            min_alpha2: STOCK_SR_MIN_ALPHA2.map(|v| (v * 3.0).clamp(0.005, 0.50)),
            denoiser: 1,
            temp_cap: 1,
            min_blend_alpha: 0.25,
            temporal_ramp: 2.0,
            trace_dist4: STOCK_SR_TRACE_DIST4.map(|v| (v * 3.0).clamp(50.0, 600.0)),
            spatial_steps: 1,
        }),
        // 2.0's raw bypass: the reflection denoiser and its spatial passes off, one sample to
        // DLSS Ray Reconstruction (written only while it runs: `Mode::effective`).
        Mode::Raw => Some(Refl {
            min_alpha2: STOCK_SR_MIN_ALPHA2.map(|v| (v * 4.0).clamp(0.005, 0.50)),
            denoiser: 0,
            temp_cap: 1,
            min_blend_alpha: 0.30,
            temporal_ramp: 1.5,
            trace_dist4: STOCK_SR_TRACE_DIST4.map(|v| (v * 1.5).clamp(50.0, 600.0)),
            spatial_steps: 0,
        }),
    }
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

            let clarity = [
                same("SR min alpha pair", t.sr_min_alpha2, self.get::<[f32; 2]>(t.sr_min_alpha2) == STOCK_SR_MIN_ALPHA2),
                same("SR min blend alpha", t.sr_min_blend_alpha, self.get::<f32>(t.sr_min_blend_alpha) == STOCK_SR_MIN_BLEND_ALPHA),
                same("SR temporal ramp", t.sr_temporal_ramp, self.get::<f32>(t.sr_temporal_ramp) == STOCK_SR_TEMPORAL_RAMP),
                same("SR trace distances", t.sr_trace_dist4, self.get::<[f32; 4]>(t.sr_trace_dist4) == STOCK_SR_TRACE_DIST4),
                same("ScreenProbes weight", t.rtgi_screen_weight, self.get::<f32>(t.rtgi_screen_weight) == STOCK_RTGI_SCREEN_WEIGHT),
                same("ScreenProbes hysteresis", t.rtgi_screen_hyst, self.get::<f32>(t.rtgi_screen_hyst) == STOCK_RTGI_SCREEN_HYST),
                same("radiance cache hysteresis", t.rtgi_hyst[0], t.rtgi_hyst.map(|r| self.get::<f32>(r)) == STOCK_RTGI_HYST),
                same("RTGI iterations", t.rtgi_iters, self.get::<i32>(t.rtgi_iters) == STOCK_RTGI_ITERS),
                same("RTGI batch", t.rtgi_batch, self.get::<u32>(t.rtgi_batch) == STOCK_RTGI_BATCH),
            ]
            .iter()
            .all(|&b| b);
            let ls = same("local shadow blends", t.ls_blend[0], t.ls_blend.map(|r| self.get::<f32>(r)) == STOCK_LS);
            let q2_rough = same("High row roughness cutoff", t.q2_rough, self.get::<[f32; 2]>(t.q2_rough) == STOCK_Q2_ROUGH);
            // As strict as frontier's check: any of its stock values differing (the High row's
            // included) and no clarity value is written.
            let clarity = clarity && ls && q2 && q2_rough;
            Checked { q3, q3_probes, q2, clarity, ls }
        };
        if odd.is_empty() {
            tracing::info!("rt tuning: every address holds the build's own value (checked at the first reflection reset)");
        } else {
            tracing::warn!(
                "rt tuning: not the build's values: {}; those groups are left alone (q3 guard {}, q3 probes {}, GI High+ {}, clarity {}, \
                 max's local shadows {})",
                odd.join(", "),
                if c.q3 { "ok" } else { "refused" },
                if c.q3_probes { "ok" } else { "refused" },
                if c.q2 { "ok" } else { "refused" },
                if c.clarity { "ok" } else { "refused" },
                if c.ls { "ok" } else { "refused" }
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
    /// title's tier values with larp's clarity mode on top (named at the end).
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
                 upscale {} (0 full-res, 1 half-res), ramp {}, min blend {}, range {}/{}/{}/{}; rt_clarity {}",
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
                self.clarity_applied.label(),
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
        let is_q3 = active_gi == 3;
        let want = u8::from(!is_q3);
        let now = upscale.load(Ordering::Relaxed);
        if now != want {
            if now <= 1 {
                upscale.store(want, Ordering::Relaxed);
                if self.upscale_logged != Some(active_gi) {
                    self.upscale_logged = Some(active_gi);
                    tracing::info!(active_gi, upscale_mode = want, "rt tuning: SR upscale mode synced (0 = Q3 full-res direct, 1 = half-res upscaler)");
                }
            } else if !self.said_tier_odd {
                self.said_tier_odd = true;
                tracing::warn!(now, "rt tuning: the SR upscale switch at title+{:#x} is not 0 or 1; left alone", t.sr_upscale_mode);
            }
        }
        larp_gpu::set_q3_indirect_split(is_q3);
    }

    /// At each frame, as cuddlyblanket/larp-frontier's `frame`: every value of the applied mode's
    /// parts (the reflection values, the reset-written denoiser switch, caps and passes where the
    /// reset's were ones it writes, the GI values and `max`'s local shadow blends when larp changed
    /// them) written again wherever it differs from the mode's, whatever the title's timecycle or
    /// scene put there (#330: a scene wrote 0.0 into the min alpha pair and crisp lapsed). The
    /// mode's values are made from the build's stock values ([`refl_values`]), never from what is
    /// live, so nothing compounds. Only with the clarity group verified at the start; `off` (and a
    /// part left the title's) writes nothing. One aligned access a value; a line a minute counts
    /// the rewrites by field and what the title had written ([`Installed::say_rewrites`]).
    unsafe fn reapply_clarity(&mut self) {
        let ok = self.ok();
        if !ok.clarity {
            return;
        }
        let t = self.table;
        // (field, address, the mode's) as 32-bit words; no allocation at the frame.
        let mut words = [(0usize, 0usize, 0u32); FIELD_NAMES.len()];
        let mut n = 0;
        let mut word = |field: usize, rva: usize, ours: u32| {
            words[n] = (field, rva, ours);
            n += 1;
        };
        let refl = refl_values(self.clarity_applied);
        if let Some(v) = &refl {
            for k in 0..2 {
                word(F_MIN_ALPHA + k, t.sr_min_alpha2 + 4 * k, v.min_alpha2[k].to_bits());
            }
            word(F_MIN_BLEND, t.sr_min_blend_alpha, v.min_blend_alpha.to_bits());
            word(F_RAMP, t.sr_temporal_ramp, v.temporal_ramp.to_bits());
            for k in 0..4 {
                word(F_TRACE + k, t.sr_trace_dist4 + 4 * k, v.trace_dist4[k].to_bits());
            }
            if self.reset.is_some() {
                for k in 0..2 {
                    word(F_CAP + k, t.sr_temp_cap[k], v.temp_cap.cast_unsigned());
                }
                word(F_SPATIAL, t.sr_spatial_steps, v.spatial_steps.cast_unsigned());
            }
        }
        let gi = self.gi_applied;
        if gi != STOCK_GI {
            word(F_GI_WEIGHT, t.rtgi_screen_weight, gi.screen_weight.to_bits());
            word(F_GI_SCREEN_HYST, t.rtgi_screen_hyst, gi.screen_hyst.to_bits());
            for k in 0..3 {
                word(F_GI_CACHE_HYST + k, t.rtgi_hyst[k], gi.hyst[k].to_bits());
            }
            word(F_GI_ITERS, t.rtgi_iters, gi.iters.cast_unsigned());
            word(F_GI_BATCH, t.rtgi_batch, gi.batch);
        }
        if ok.ls && self.ls_applied != STOCK_LS {
            for k in 0..3 {
                word(F_LS + k, t.ls_blend[k], self.ls_applied[k].to_bits());
            }
        }
        let mut put = 0u64;
        for &(field, rva, ours) in &words[..n] {
            // SAFETY: an address of a verified group.
            let Some(w) = (unsafe { self.word(rva) }) else { continue };
            let now = w.load(Ordering::Relaxed);
            if now != ours {
                w.store(ours, Ordering::Relaxed);
                self.rewrites[field] += 1;
                self.title_wrote[field] = now;
                put += 1;
            }
        }
        if let (Some(v), Some(_)) = (&refl, self.reset) {
            // SAFETY: the verified denoiser switch, one byte.
            let d = unsafe { AtomicU8::from_ptr((self.base + t.sr_denoiser_enable) as *mut u8) };
            let now = d.load(Ordering::Relaxed);
            if now != v.denoiser {
                d.store(v.denoiser, Ordering::Relaxed);
                self.rewrites[F_DENOISER] += 1;
                self.title_wrote[F_DENOISER] = u32::from(now);
                put += 1;
            }
        }
        if put > 0 {
            if self.reapplied == 0 {
                tracing::info!("rt tuning: the game wrote over larp's clarity values (its timecycle or scene); written again at the frame (a line a minute says which; F10 counts)");
            }
            self.reapplied += put;
        }
        self.say_rewrites();
    }

    /// Once a minute: the rewrites since the last line, by field, with what the title had written
    /// last (`rt clarity: rewrote min_alpha[0] 3412x (game wrote 0), ...`); and for the first five
    /// minutes from the first frame the live GI values, to show the GI part held.
    fn say_rewrites(&mut self) {
        let now = std::time::Instant::now();
        let first = *self.first_frame.get_or_insert(now);
        let since = *self.said_at.get_or_insert(now);
        if now.duration_since(since) < std::time::Duration::from_secs(60) {
            return;
        }
        self.said_at = Some(now);
        if self.rewrites.iter().any(|&c| c > 0) {
            let parts: Vec<String> = (0..FIELD_NAMES.len())
                .filter(|&f| self.rewrites[f] > 0)
                .map(|f| format!("{} {}x (game wrote {})", FIELD_NAMES[f], self.rewrites[f], field_text(f, self.title_wrote[f])))
                .collect();
            tracing::info!("rt clarity: rewrote {} in the last minute", parts.join(", "));
            self.rewrites = [0; FIELD_NAMES.len()];
        }
        if now.duration_since(first) <= std::time::Duration::from_secs(5 * 60 + 30) && self.ok().clarity {
            let t = self.table;
            // SAFETY: verified addresses of the image's data, read only.
            let (weight, hyst, cache, iters, batch) = unsafe {
                (
                    self.get::<f32>(t.rtgi_screen_weight),
                    self.get::<f32>(t.rtgi_screen_hyst),
                    t.rtgi_hyst.map(|r| self.get::<f32>(r)),
                    self.get::<i32>(t.rtgi_iters),
                    self.get::<u32>(t.rtgi_batch),
                )
            };
            tracing::info!(
                "rt clarity: live GI screen probes hysteresis {hyst} weight {weight}, radiance cache hysteresis {}/{}/{}, update {iters}x{batch} (rt_clarity {})",
                cache[0],
                cache[1],
                cache[2],
                self.clarity_applied.label()
            );
        }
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

    unsafe fn apply_clarity(&mut self) {
        let was = self.clarity_applied;
        // SAFETY: as the caller's.
        unsafe { self.apply_clarity_from(was, false) };
    }

    /// Applies the mode asked, from `was` (the mode whose values stand; after a reset its
    /// reset-written ones are the title's again): the GI part where it differs from what is
    /// written (and again after a reset where it is not the build's own), the reflection part
    /// where the mode changed or a reset wrote the title's.
    unsafe fn apply_clarity_from(&mut self, was: Mode, after_reset: bool) {
        let asked = mode();
        let rr = rr_now();
        let want = asked.effective(rr);
        let ok = self.ok();
        if !ok.clarity {
            return;
        }
        if asked == Mode::Raw && !rr {
            if !self.said_raw_fallback {
                self.said_raw_fallback = true;
                tracing::info!("rt tuning: rt_clarity raw needs DLSS Ray Reconstruction running; crisp in its place until it runs");
            }
        } else {
            self.said_raw_fallback = false;
        }
        let t = self.table;
        let ls = ls_values(want);
        if ok.ls && (ls != self.ls_applied || (after_reset && ls != STOCK_LS)) {
            for k in 0..3 {
                // SAFETY: checked addresses of the image's data.
                unsafe { self.put(t.ls_blend[k], ls[k]) };
            }
            self.ls_applied = ls;
        }
        let gi = gi_values(want, gi_batch());
        if gi != self.gi_applied || (after_reset && gi != STOCK_GI) {
            // SAFETY: checked addresses of the image's data.
            unsafe {
                self.put(t.rtgi_screen_weight, gi.screen_weight);
                self.put(t.rtgi_screen_hyst, gi.screen_hyst);
                for i in 0..3 {
                    self.put(t.rtgi_hyst[i], gi.hyst[i]);
                }
                self.put(t.rtgi_iters, gi.iters);
                self.put(t.rtgi_batch, gi.batch);
            }
            if gi != self.gi_applied {
                tracing::info!(
                    "rt tuning: GI screen probes weight {} hysteresis {}, radiance cache hysteresis {}/{}/{}, update {}x{}",
                    gi.screen_weight,
                    gi.screen_hyst,
                    gi.hyst[0],
                    gi.hyst[1],
                    gi.hyst[2],
                    gi.iters,
                    gi.batch
                );
            }
            self.gi_applied = gi;
        }
        let (want_refl, was_refl) = (refl_values(want), refl_values(was));
        let refl_stands = (want == was && !after_reset) || (want_refl.is_none() && was_refl.is_none());
        // SAFETY: checked addresses of the image's data (the reset-written three only when the
        // reset's values were ones it writes).
        unsafe {
            match want_refl {
                _ if refl_stands => {}
                Some(v) => {
                    self.put(t.sr_min_alpha2, v.min_alpha2);
                    self.put(t.sr_min_blend_alpha, v.min_blend_alpha);
                    self.put(t.sr_temporal_ramp, v.temporal_ramp);
                    self.put(t.sr_trace_dist4, v.trace_dist4);
                    if self.reset.is_some() {
                        self.put(t.sr_denoiser_enable, v.denoiser);
                        self.put(t.sr_temp_cap[0], v.temp_cap);
                        self.put(t.sr_temp_cap[1], v.temp_cap);
                        self.put(t.sr_spatial_steps, v.spatial_steps);
                    }
                }
                None => {
                    self.put(t.sr_min_alpha2, STOCK_SR_MIN_ALPHA2);
                    self.put(t.sr_min_blend_alpha, STOCK_SR_MIN_BLEND_ALPHA);
                    self.put(t.sr_temporal_ramp, STOCK_SR_TEMPORAL_RAMP);
                    self.put(t.sr_trace_dist4, STOCK_SR_TRACE_DIST4);
                    // After a reset the title's own stand already.
                    if let (Some(r), false) = (self.reset, after_reset) {
                        self.put(t.sr_denoiser_enable, r.denoiser);
                        self.put(t.sr_temp_cap[0], r.temp_cap[0]);
                        self.put(t.sr_temp_cap[1], r.temp_cap[1]);
                        self.put(t.sr_spatial_steps, r.spatial_steps);
                    }
                }
            }
        }
        self.clarity_applied = want;
        if want != was {
            tracing::info!("rt tuning: denoiser clarity {} (was {}; asked {}, ray reconstruction {})", want.label(), was.label(), asked.label(), if rr { "on" } else { "off" });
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
    fn mode_and_probe_roundtrip_and_defaults() {
        assert_eq!(Mode::from_u8(0), Mode::Off);
        assert_eq!(Mode::from_u8(1), Mode::Crisp);
        assert_eq!(Mode::from_u8(2), Mode::Raw);
        assert_eq!(Mode::from_u8(99), Mode::Off);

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

    #[test]
    fn only_values_the_reset_writes_are_known() {
        assert!(reset_values_known(1, [2, 2], 4)); // Low to High
        assert!(reset_values_known(1, [16, 16], 16)); // Ultra
        assert!(!reset_values_known(0, [2, 2], 4)); // the denoiser off: not the title's
        assert!(!reset_values_known(1, [2, 16], 4));
        assert!(!reset_values_known(1, [0, 0], 4));
        assert!(!reset_values_known(1, [2, 2], 0));
    }

    #[test]
    fn the_modes_values_are_v2() {
        assert!(refl_values(Mode::Off).is_none());
        assert!(refl_values(Mode::Gi).is_none(), "gi leaves the reflections the title's");
        let c = refl_values(Mode::Crisp).unwrap();
        assert_eq!(c.trace_dist4, [112.5, 225.0, 112.5, 112.5]);
        assert!((c.min_alpha2[0] - 0.05).abs() < 1e-6 && (c.min_alpha2[1] - 0.10).abs() < 1e-6);
        assert_eq!((c.denoiser, c.temp_cap, c.spatial_steps), (1, 2, 2));
        let r = refl_values(Mode::Raw).unwrap();
        assert_eq!(r.trace_dist4, [112.5, 225.0, 112.5, 112.5]);
        assert!((r.min_alpha2[0] - 0.10).abs() < 1e-6 && (r.min_alpha2[1] - 0.20).abs() < 1e-6);
        assert_eq!((r.denoiser, r.temp_cap, r.spatial_steps), (0, 1, 0));
        assert_eq!(gi_values(Mode::Off, None), STOCK_GI);
        // LARP_GI_BATCH over a mode's update rate, its hysteresis kept.
        let b = gi_values(Mode::Off, Some((1, 16)));
        assert_eq!((b.screen_hyst, b.hyst, b.iters, b.batch), (STOCK_RTGI_SCREEN_HYST, STOCK_RTGI_HYST, 1, 16));
        let b = gi_values(Mode::Crisp, Some((1, 24)));
        assert_eq!((b.screen_hyst, b.iters, b.batch), (0.94, 1, 24));
        for m in [Mode::Crisp, Mode::Raw, Mode::Gi, Mode::Auto] {
            let g = gi_values(m, None);
            assert_eq!((g.screen_weight, g.screen_hyst, g.hyst, g.iters, g.batch), (5.0, 0.94, [0.94, 0.90, 0.90], 1, 12), "{m:?}");
        }
        assert_eq!(Mode::from_u8(3), Mode::Gi);
        assert_eq!(Mode::Gi.label(), "gi");
        // frontier's MAX: spatial 1, cap 1, ramp 2, min blend 0.25, min alpha x3, trace x3; GI
        // 0.86 / 3.5 / [0.90, 0.82, 0.85] / 3x24; local shadows [0.88, 0.35, 0.82].
        let m = refl_values(Mode::Max).unwrap();
        assert_eq!((m.denoiser, m.temp_cap, m.spatial_steps, m.temporal_ramp, m.min_blend_alpha), (1, 1, 1, 2.0, 0.25));
        assert!((m.min_alpha2[0] - 0.075).abs() < 1e-6 && (m.min_alpha2[1] - 0.15).abs() < 1e-6);
        assert_eq!(m.trace_dist4, [225.0, 450.0, 225.0, 225.0]);
        let g = gi_values(Mode::Max, None);
        assert_eq!((g.screen_weight, g.screen_hyst, g.hyst, g.iters, g.batch), (3.5, 0.86, [0.90, 0.82, 0.85], 3, 24));
        assert_eq!(ls_values(Mode::Max), [0.88, 0.35, 0.82]);
        for m in [Mode::Off, Mode::Crisp, Mode::Raw, Mode::Gi, Mode::Auto] {
            assert_eq!(ls_values(m), STOCK_LS, "{m:?}: the local shadows the build's");
        }
        // crisp and raw: frontier's CRISP and RAW, value for value (min blend, ramp).
        let c = refl_values(Mode::Crisp).unwrap();
        assert_eq!((c.min_blend_alpha, c.temporal_ramp), (0.15, 3.0));
        let r = refl_values(Mode::Raw).unwrap();
        assert_eq!((r.min_blend_alpha, r.temporal_ramp), (0.30, 1.5));
    }

    /// Serialises the tests that use this module's statics (mode, switches, the installed image).
    static STATICS: Mutex<()> = Mutex::new(());

    fn statics() -> std::sync::MutexGuard<'static, ()> {
        let guard = STATICS.lock().unwrap_or_else(|e| e.into_inner());
        reset_statics();
        guard
    }

    /// Every switch at its start value and nothing installed.
    fn reset_statics() {
        MODE.store(Mode::Off as u8, Ordering::Release);
        HIGH_PLUS.store(false, Ordering::Release);
        NAN_GUARD.store(false, Ordering::Release);
        Q3_PROBES.store(Q3Probes::Stock as u8, Ordering::Release);
        GI_BATCH.store(0, Ordering::Release);
        TEST_RR.store(false, Ordering::Release);
        *installed() = None;
        FRAME_BASE.store(0, Ordering::Release);
        FRAME_TABLE.store(std::ptr::null_mut(), Ordering::Release);
        CHECKED_BITS.store(0, Ordering::Release);
        larp_gpu::set_q3_indirect_split(false);
    }

    const EMPTY_FN: larp_game::hooks::Function = larp_game::hooks::Function { rva: 0, entry: &[], rip_relative: &[] };
    static TABLE: RtClarity = RtClarity {
        sr_init_reset: EMPTY_FN,
        sr_frame_update: EMPTY_FN,
        sr_destroy: EMPTY_FN,
        tier_table: 0x200,
        q2_ssr_steps: 0x00,
        q2_atlas_dim: 0x04,
        q2_rough: 0x1C0,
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
        sr_min_alpha2: 0x160,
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
        ls_blend: [0x1B0, 0x1B4, 0x1B8],
    };

    /// A fake image (8-byte aligned) holding the build's own values at [`TABLE`]'s addresses: GI
    /// tier `tier`, the reset-written three as the title's reset leaves them at that tier, and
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
            img.put(0x160, STOCK_SR_MIN_ALPHA2);
            let (cap, steps) = if tier == 3 { (16i32, 16i32) } else { (2, 4) };
            img.put(0x168, [cap, cap]);
            img.put(0x170, 1u8);
            img.put(0x174, STOCK_SR_MIN_BLEND_ALPHA);
            img.put(0x178, STOCK_SR_TEMPORAL_RAMP);
            img.put(0x180, STOCK_SR_TRACE_DIST4);
            img.put(0x190, steps);
            img.put(0x194, STOCK_RTGI_SCREEN_WEIGHT);
            img.put(0x198, STOCK_RTGI_SCREEN_HYST);
            img.put(0x19C, STOCK_RTGI_HYST);
            img.put(0x1A8, STOCK_RTGI_ITERS);
            img.put(0x1AC, STOCK_RTGI_BATCH);
            img.put(0x1B0, STOCK_LS);
            img.put(0x1C0, STOCK_Q2_ROUGH);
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

    /// frontier's `auto` rule (`tune_now`): raw while ray reconstruction runs, else crisp; `raw`
    /// without it is crisp; the others whatever ray reconstruction does.
    #[test]
    fn auto_and_raw_follow_ray_reconstruction() {
        assert_eq!(Mode::Auto.effective(true), Mode::Raw);
        assert_eq!(Mode::Auto.effective(false), Mode::Crisp);
        assert_eq!(Mode::Raw.effective(true), Mode::Raw);
        assert_eq!(Mode::Raw.effective(false), Mode::Crisp, "raw's fallback without ray reconstruction");
        for m in [Mode::Off, Mode::Crisp, Mode::Gi, Mode::Max] {
            assert_eq!(m.effective(true), m);
            assert_eq!(m.effective(false), m);
        }
        for v in 0..=5 {
            assert_eq!(Mode::from_u8(v) as u8, v);
        }
    }

    /// On a fake image: `raw` without ray reconstruction writes crisp's values, and the frame
    /// switches to raw's (the reflection denoiser off) when ray reconstruction starts and back to
    /// crisp's when it stops; `auto` the same.
    #[test]
    fn raw_and_auto_switch_with_ray_reconstruction_at_the_frame() {
        let _s = statics();
        let img = Img::new(1);
        // SAFETY: the fake image `TABLE` describes.
        unsafe { hooked(img.base(), &TABLE) };
        before_sr_reset();
        after_sr_reset();
        for asked in [Mode::Raw, Mode::Auto] {
            set(asked);
            assert_eq!(installed().as_ref().unwrap().clarity_applied, Mode::Crisp, "{asked:?} without RR");
            assert_eq!((img.get::<u8>(0x170), img.get::<i32>(0x190), img.get::<f32>(0x178)), (1, 2, 3.0));
            TEST_RR.store(true, Ordering::Release);
            on_sr_frame_update();
            assert_eq!(installed().as_ref().unwrap().clarity_applied, Mode::Raw, "{asked:?} with RR");
            assert_eq!((img.get::<u8>(0x170), img.get::<i32>(0x190), img.get::<f32>(0x178)), (0, 0, 1.5));
            assert_eq!(img.get::<[i32; 2]>(0x168), [1, 1]);
            TEST_RR.store(false, Ordering::Release);
            on_sr_frame_update();
            assert_eq!((img.get::<u8>(0x170), img.get::<i32>(0x190), img.get::<f32>(0x178)), (1, 2, 3.0));
        }
        set(Mode::Off);
        assert_eq!((img.get::<u8>(0x170), img.get::<i32>(0x190), img.get::<f32>(0x178)), (1, 4, STOCK_SR_TEMPORAL_RAMP));
        assert_eq!(img.get::<[i32; 2]>(0x168), [2, 2]);
        reset_statics();
    }

    /// `max` writes 1.x's values, its local shadow blends included, and off puts every one back.
    #[test]
    fn max_writes_its_local_shadow_blends_and_off_restores() {
        let _s = statics();
        let mut img = Img::new(2);
        let before = img.0.clone();
        // SAFETY: the fake image `TABLE` describes.
        unsafe { hooked(img.base(), &TABLE) };
        before_sr_reset();
        after_sr_reset();
        set(Mode::Max);
        assert_eq!(img.get::<[f32; 3]>(0x1B0), MAX_LS);
        assert_eq!((img.get::<u8>(0x170), img.get::<[i32; 2]>(0x168), img.get::<i32>(0x190)), (1, [1, 1], 1));
        assert_eq!(img.get::<[f32; 4]>(0x180), [225.0, 450.0, 225.0, 225.0]);
        assert_eq!((img.get::<f32>(0x198), img.get::<i32>(0x1A8), img.get::<u32>(0x1AC)), (0.86, 3, 24));
        // The title puts a local shadow blend back: the frame puts max's back.
        img.put(0x1B4, STOCK_LS[1]);
        on_sr_frame_update();
        assert_eq!(img.get::<[f32; 3]>(0x1B0), MAX_LS);
        set(Mode::Off);
        assert_eq!(img.0, before, "off: every byte the build's again");
        reset_statics();
    }

    /// The whole cycle through the module's entry points on a fake image: refused groups are never
    /// written, verified ones are guarded, applied and restored, the frame puts back what the
    /// timecycle restored (and only that), and aliased Q3 tile pointers are cleared.
    #[test]
    fn checked_groups_only_restored_and_q3_guards_work() {
        let _s = statics();
        let mut img = Img::new(3);
        // The probe clamp is not the build's: the decoupled Ultra probes are refused.
        img.put(0xD8, 16i32);
        NAN_GUARD.store(true, Ordering::Release);
        Q3_PROBES.store(Q3Probes::Fast32px as u8, Ordering::Release);
        // SAFETY: the fake image `TABLE` describes.
        unsafe { hooked(img.base(), &TABLE) };
        before_sr_reset();
        assert_eq!(installed().as_ref().unwrap().checked, Some(Checked { q3: true, q3_probes: false, q2: true, clarity: true, ls: true }));
        assert_eq!((img.get::<i32>(0x08), img.get::<i32>(0x0C), img.get::<f32>(0x10), img.get::<i32>(0xD8)), (8, 1, 4.0, 16), "a refused group is not written");
        assert_eq!((img.get::<i32>(0x00), img.get::<i32>(0x04)), (STOCK_Q2_SSR_STEPS, STOCK_Q2_ATLAS_DIM), "GI High+ not asked");
        assert_eq!(img.get::<[f32; 4]>(0x20), Q3_SAFE_ROUGH);
        assert_eq!(img.get::<[f32; 4]>(0x30), Q3_SAFE_ROUGH);
        assert_eq!(img.get::<[f32; 4]>(0x40), Q3_SAFE_REMAP_Q2);
        // The title's reset: live copies of the (stock) Ultra row, its own reset-written three.
        img.put(0x70, Q3_STOCK_VEC);
        img.put(0xA0, Q3_STOCK_VEC);
        img.put(0xB0, [0.0f32, 0.25, 0.0, 0.0]);
        after_sr_reset();
        assert_eq!(img.get::<[f32; 4]>(0x70), Q3_SAFE_ROUGH);
        assert_eq!(img.get::<[f32; 4]>(0xA0), Q3_SAFE_REMAP_Q2);
        assert_eq!(img.get::<[f32; 4]>(0x80), [0.0; 4], "a live copy not the stock vector is left alone");
        assert_eq!(img.get::<u8>(0xD4), 0, "GI Ultra switches to full-res direct SR");
        assert!(larp_gpu::q3_indirect_split());

        set(Mode::Crisp);
        assert_eq!(img.get::<u8>(0x170), 1);
        assert_eq!(img.get::<i32>(0x190), 2);
        assert_eq!(img.get::<f32>(0x178), 3.0);

        // The timecycle puts the game's own back; the frame puts crisp's back.
        img.put(0xD4, 1u8);
        img.put(0x178, STOCK_SR_TEMPORAL_RAMP);
        img.put(0x184, STOCK_SR_TRACE_DIST4[1]);
        on_sr_frame_update();
        assert_eq!(img.get::<u8>(0xD4), 0, "frame update re-enforces DF58=0 at Q3");
        assert_eq!(img.get::<f32>(0x178), 3.0, "frame update re-enforces the temporal ramp");
        assert_eq!(img.get::<[f32; 4]>(0x180), refl_values(Mode::Crisp).unwrap().trace_dist4);
        assert_eq!(installed().as_ref().unwrap().reapplied, 2);

        // While larp's own writer holds the lock the frame waits for nothing and writes nothing.
        img.put(0x178, STOCK_SR_TEMPORAL_RAMP);
        {
            let _held = installed();
            on_sr_frame_update();
        }
        assert_eq!(img.get::<f32>(0x178), STOCK_SR_TEMPORAL_RAMP, "skipped while the lock is held");
        on_sr_frame_update();
        assert_eq!(img.get::<f32>(0x178), 3.0);

        // A value the title's scene wrote (neither the build's nor larp's) is written over, as
        // frontier does (#330); an odd upscale switch is left alone.
        img.put(0x178, 5.0f32);
        img.put(0xD4, 7u8);
        on_sr_frame_update();
        assert_eq!(img.get::<f32>(0x178), 3.0);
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

        // Off restores the build's values (the reset-written three to the reset's).
        set(Mode::Off);
        assert_eq!(img.get::<u8>(0x170), 1);
        assert_eq!(img.get::<[i32; 2]>(0x168), [16, 16]);
        assert_eq!(img.get::<i32>(0x190), 16);
        assert_eq!(img.get::<f32>(0x178), STOCK_SR_TEMPORAL_RAMP);
        assert_eq!(img.get::<[f32; 4]>(0x180), STOCK_SR_TRACE_DIST4);
        assert_eq!(img.get::<[f32; 2]>(0x160), STOCK_SR_MIN_ALPHA2);
        // And the frame no longer writes clarity values.
        img.put(0x178, 1.0f32);
        on_sr_frame_update();
        assert_eq!(img.get::<f32>(0x178), 1.0);
        reset_statics();
    }

    /// `gi` writes crisp's GI values and leaves the reflections the title's: from off, from crisp
    /// (crisp's reflection values put back to the build's), after a reset and at the frame.
    #[test]
    fn gi_mode_is_crisps_gi_part_alone() {
        let _s = statics();
        let img = Img::new(2);
        let refl = |img: &Img| {
            (
                img.get::<[f32; 2]>(0x160),
                img.get::<[i32; 2]>(0x168),
                img.get::<u8>(0x170),
                img.get::<f32>(0x174),
                img.get::<f32>(0x178),
                img.get::<[f32; 4]>(0x180),
                img.get::<i32>(0x190),
            )
        };
        let gi = |img: &Img| (img.get::<f32>(0x194), img.get::<f32>(0x198), img.get::<[f32; 3]>(0x19C), img.get::<i32>(0x1A8), img.get::<u32>(0x1AC));
        let stock_refl = refl(&img);
        // SAFETY: the fake image `TABLE` describes.
        unsafe { hooked(img.base(), &TABLE) };
        before_sr_reset();
        after_sr_reset();
        set(Mode::Gi);
        assert_eq!(gi(&img), (5.0, 0.94, [0.94, 0.90, 0.90], 1, 12));
        assert_eq!(refl(&img), stock_refl, "off -> gi: reflections untouched");
        set(Mode::Crisp);
        assert_eq!(img.get::<f32>(0x178), 3.0);
        set(Mode::Gi);
        assert_eq!(refl(&img), stock_refl, "crisp -> gi: reflections the build's again");
        assert_eq!(gi(&img), (5.0, 0.94, [0.94, 0.90, 0.90], 1, 12));
        // A reset, then the frame: GI written again, the reflections left as the title has them.
        after_sr_reset();
        on_sr_frame_update();
        assert_eq!(refl(&img), stock_refl);
        assert_eq!(gi(&img).4, 12);
        set(Mode::Off);
        assert_eq!(gi(&img), (STOCK_RTGI_SCREEN_WEIGHT, STOCK_RTGI_SCREEN_HYST, STOCK_RTGI_HYST, STOCK_RTGI_ITERS, STOCK_RTGI_BATCH));
        assert_eq!(refl(&img), stock_refl);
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
    /// the reflections stay the build's), and stays over each clarity mode's rate.
    #[test]
    fn gi_batch_alone_writes_only_the_update_rate() {
        let _s = statics();
        GI_BATCH.store((1 << 8) | 16, Ordering::Release);
        assert_eq!(gi_batch(), Some((1, 16)));
        assert!(asked(), "the batch alone places the hooks");
        let img = Img::new(1);
        let mut want = Img(img.0.clone());
        want.put(0x1AC, 16u32);
        // SAFETY: the fake image `TABLE` describes.
        unsafe { hooked(img.base(), &TABLE) };
        before_sr_reset();
        after_sr_reset();
        on_sr_frame_update();
        assert_eq!(img.0, want.0, "only the batch");
        set(Mode::Crisp);
        assert_eq!((img.get::<f32>(0x198), img.get::<i32>(0x1A8), img.get::<u32>(0x1AC)), (0.94, 1, 16));
        set(Mode::Off);
        assert_eq!((img.get::<f32>(0x198), img.get::<i32>(0x1A8), img.get::<u32>(0x1AC)), (STOCK_RTGI_SCREEN_HYST, 1, 16));
        reset_statics();
    }

    /// As strict as frontier: one of its checked stock values differing (here the High row's atlas,
    /// or a local shadow blend) and no clarity value is written, crisp asked or not; the Ultra guard
    /// is a group of its own and still acts.
    #[test]
    fn any_stock_value_differing_writes_no_clarity_value() {
        for (rva, odd) in [(0x04usize, 99.0f32.to_bits()), (0x1B4, 0.3f32.to_bits()), (0x1C4, 0.7f32.to_bits())] {
            let _s = statics();
            let mut img = Img::new(2);
            img.put(rva, odd);
            let before = img.0.clone();
            // SAFETY: the fake image `TABLE` describes.
            unsafe { hooked(img.base(), &TABLE) };
            set(Mode::Crisp);
            before_sr_reset();
            after_sr_reset();
            on_sr_frame_update();
            set(Mode::Max);
            on_sr_frame_update();
            assert!(!installed().as_ref().unwrap().checked.unwrap().clarity, "{rva:#x}");
            assert_eq!(img.0, before, "{rva:#x}: nothing written");
            reset_statics();
        }
    }

    /// #330: a scene writes 0.0 into the min alpha pair (and odd values elsewhere); the frame writes
    /// crisp's values again, made from the build's stock values each time (never from what is live,
    /// so a scaled field cannot compound), and counts the rewrites with what the title wrote.
    #[test]
    fn scene_writes_are_written_over_from_stock_never_compounding() {
        let _s = statics();
        let mut img = Img::new(1);
        // SAFETY: the fake image `TABLE` describes.
        unsafe { hooked(img.base(), &TABLE) };
        before_sr_reset();
        after_sr_reset();
        set(Mode::Crisp);
        let crisp = refl_values(Mode::Crisp).unwrap();
        for round in 0..3 {
            img.put(0x160, [0.0f32, 0.0]);
            img.put(0x180, [999.0f32, 1.0, 75.0, 0.0]);
            img.put(0x168, [7i32, 7]);
            img.put(0x170, 0u8);
            img.put(0x198, 0.5f32);
            img.put(0x1AC, 64u32);
            on_sr_frame_update();
            assert_eq!(img.get::<[f32; 2]>(0x160), crisp.min_alpha2, "round {round}");
            assert_eq!(img.get::<[f32; 4]>(0x180), [112.5, 225.0, 112.5, 112.5], "round {round}: x1.5 of stock, not of what was live");
            assert_eq!((img.get::<[i32; 2]>(0x168), img.get::<u8>(0x170)), ([2, 2], 1), "round {round}");
            assert_eq!((img.get::<f32>(0x198), img.get::<u32>(0x1AC)), (0.94, 12), "round {round}");
        }
        // Frames with nothing changed by the title write nothing.
        let settled = img.0.clone();
        on_sr_frame_update();
        assert_eq!(img.0, settled);
        {
            let g = installed();
            let inst = g.as_ref().unwrap();
            assert_eq!(inst.rewrites[F_MIN_ALPHA], 3);
            assert_eq!(inst.title_wrote[F_MIN_ALPHA], 0.0f32.to_bits());
            assert_eq!(inst.rewrites[F_TRACE], 3);
            assert_eq!(field_text(F_TRACE, inst.title_wrote[F_TRACE]), "999");
            assert_eq!(field_text(F_CAP, inst.title_wrote[F_CAP]), "7");
            assert_eq!(inst.rewrites[F_DENOISER], 3);
            assert_eq!(inst.rewrites[F_GI_BATCH], 3);
        }
        reset_statics();
    }

    /// `off` (and `gi`'s reflection part) writes nothing over what the title's scene writes.
    #[test]
    fn off_writes_nothing_over_scene_writes() {
        let _s = statics();
        let mut img = Img::new(1);
        // SAFETY: the fake image `TABLE` describes.
        unsafe { hooked(img.base(), &TABLE) };
        before_sr_reset();
        after_sr_reset();
        set(Mode::Crisp);
        set(Mode::Off);
        img.put(0x160, [0.0f32, 0.0]);
        img.put(0x198, 0.5f32);
        img.put(0x1B0, [0.9f32, 0.3, 0.7]);
        let scene = img.0.clone();
        for _ in 0..3 {
            on_sr_frame_update();
        }
        assert_eq!(img.0, scene, "off: the title's values stand");
        set(Mode::Gi);
        img.put(0x160, [0.0f32, 0.0]);
        on_sr_frame_update();
        assert_eq!(img.get::<[f32; 2]>(0x160), [0.0, 0.0], "gi leaves the reflections to the title");
        assert_eq!(img.get::<f32>(0x198), 0.94, "gi's own part written");
        assert_eq!(img.get::<[f32; 3]>(0x1B0), [0.9, 0.3, 0.7], "the local shadows the title's");
        reset_statics();
    }

    /// The crisp default turns on none of the experimental parts (frontier's "experimental ray
    /// tracing": High's 32 march steps and 32 atlas, Ultra's decoupled probes): High's and Ultra's
    /// rows stay the build's.
    #[test]
    fn crisp_turns_on_nothing_experimental() {
        for tier in [2, 3] {
            let _s = statics();
            NAN_GUARD.store(true, Ordering::Release);
            set(Mode::Crisp);
            let img = Img::new(tier);
            // SAFETY: the fake image `TABLE` describes.
            unsafe { hooked(img.base(), &TABLE) };
            before_sr_reset();
            after_sr_reset();
            on_sr_frame_update();
            assert_eq!((img.get::<i32>(0x00), img.get::<i32>(0x04)), (STOCK_Q2_SSR_STEPS, STOCK_Q2_ATLAS_DIM), "tier {tier}");
            assert_eq!((img.get::<i32>(0x08), img.get::<i32>(0x0C), img.get::<f32>(0x10)), (8, 1, 4.0), "tier {tier}");
            assert_eq!(img.get::<i32>(0x190), 2, "tier {tier}: crisp itself applied");
            reset_statics();
        }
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

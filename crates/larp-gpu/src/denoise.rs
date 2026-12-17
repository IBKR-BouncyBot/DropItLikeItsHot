//! The layer's own ray-tracing denoiser in place of the title's (`LARP_OWN_DENOISER`, off by
//! default): the opaque surfaces' reflections, where the title runs the chain the table names
//! (global illumination at medium).
//!
//! The title traces one reflection ray for each 2 x 2 pixels, filters the result over its
//! neighbours (two spatial filter programs) and blends it with its history (a temporal resolve),
//! which writes the image its lighting reads, pixel by pixel, at the render size, and only at the
//! pixels that carry reflections this frame (elsewhere the image keeps the light of the title's
//! other passes). With the switch on, the layer copies that image right before each dispatch of
//! the resolve and records five passes of its own right after it ([`passes`], version 2): they
//! take the traced light as it was before the title's filters, the rays' lengths
//! (`crate::rrspec`) and the G-buffer's depth, normals with roughness and motion vectors
//! (`crate::gbuffer`), work at the render size with a history of their own of that size, as the
//! title's resolve does, and write the title's image over, in its format, at exactly the pixels
//! the title's resolve wrote this frame (those whose bits it changed). Everything after reads the
//! same image as before.
//!
//! Version 1 worked at the trace's size and told the reflections' pixels from the trace's raw
//! bits; its picture was softer than the title's, and the guess wrote some pixels the title had
//! not (and left some it had). See `larp-research/frontier-denoiser.md` for why version 2 is
//! built the way the title's own chain is.
//!
//! Which programs, and where their images are, is data: the denoise table ([`table`]). A view
//! that is not what its row says (not there, another format or size, or more than one that
//! fits) turns the effect off for the rest of the run with one warning, and the title's own
//! denoiser's picture stands, as it does on every frame the passes cannot run (no G-buffer or
//! camera yet, the passes still compiling). The title's own passes keep running either way: the
//! layer writes over their result. The translator's lever `LARP_RR_RT_BLEND=0` set beside the
//! switch makes those passes pass their frame through unfiltered (the table's `PassThrough`
//! rows are the lever's programs); then, where the layer's passes do not run, the picture is
//! the unfiltered one.
//!
//! Switches:
//! - `LARP_OWN_DENOISER=reflections` (read once; unset, `off` or `0`: off, and nothing here
//!   runs).
//! - `LARP_OWN_DENOISER_LIVE` (live, `LARP_LIVE_FILE`; on by default): `0` leaves the frame to
//!   the title's denoiser, `1` runs the layer's. The passes are the layer's own, so a flip
//!   needs no second translation and no second pipeline.
//! - `LARP_OWN_DENOISER_VIEWS=noisy=<slot>/<entry>,output=<slot>/<entry>`: places in the
//!   programs' view tables that stand in for the table's. The first three dispatches of each of
//!   the table's programs say every view they name (`own denoiser log:`), to set it from.
//! - `LARP_OWN_DENOISER_FRAMES=<8..32>` (read once; 8 by default, the fewest FidelityFX's
//!   reprojection keeps): the most frames a pixel's history counts for. More: smoother, slower to
//!   follow a moving reflection.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::object::This;

mod passes;
mod table;

pub(crate) use table::Denoise;
use table::{Action, Miss, Role, Seen};

/// The passes' zone in the card's time (`crate::cardzones`).
const ZONE: &str = "layer: denoiser (reflections)";
/// The most frames a pixel's history counts for, unless `LARP_OWN_DENOISER_FRAMES` says another.
/// Short, as the title's own history is when tuned for less smear (a ramp of 3 frames, a blend
/// of at least 0.15: about 6 frames): the title runs at a third to a half of the frame rate the
/// FidelityFX passes were tuned at, so a history as long in frames lasts longer in time.
const MAX_SAMPLES: u32 = 8;
/// The range `LARP_OWN_DENOISER_FRAMES` is held to. (FidelityFX's reprojection keeps at least
/// 8 frames whatever it is asked: fewer would do nothing.)
const SAMPLES_RANGE: std::ops::RangeInclusive<u32> = 8..=32;
/// How wide the history is clipped around the frame's neighbourhood (FidelityFX's default).
const CLIP_WEIGHT: f32 = 0.7;

/// What the switch asks for. Pure, for testing: `Err` for a word it does not know.
fn parse(text: Option<&str>) -> Result<bool, ()> {
    match text.map(|t| t.trim().to_ascii_lowercase()).as_deref() {
        None | Some("" | "0" | "off" | "false" | "no" | "game") => Ok(false),
        Some("reflections") => Ok(true),
        Some(_) => Err(()),
    }
}

/// `LARP_OWN_DENOISER_FRAMES`: the history's length in frames. Pure, for testing: unset or not a
/// number, the default; a number, held to [`SAMPLES_RANGE`].
fn samples_of(text: Option<&str>) -> u32 {
    text.and_then(|t| t.trim().parse::<u32>().ok())
        .map_or(MAX_SAMPLES, |n| n.clamp(*SAMPLES_RANGE.start(), *SAMPLES_RANGE.end()))
}

fn max_samples() -> u32 {
    static SET: OnceLock<u32> = OnceLock::new();
    *SET.get_or_init(|| {
        let text = dilih_core::env::var("LARP_OWN_DENOISER_FRAMES").ok();
        let n = samples_of(text.as_deref());
        if text.is_some() {
            tracing::info!(frames = n, "own denoiser: the history's length (LARP_OWN_DENOISER_FRAMES)");
        }
        n
    })
}

/// Whether the translator's pass-through lever is set (`LARP_RR_RT_BLEND` at 0, as
/// `larp-shader` reads it). Pure, for testing.
fn passes_through(blend: Option<&str>) -> bool {
    blend.and_then(|v| v.trim().parse::<f32>().ok()).is_some_and(|c| c.is_finite() && c <= 0.0)
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let text = dilih_core::env::var("LARP_OWN_DENOISER").ok();
        match parse(text.as_deref()) {
            Ok(true) => {
                crate::gbuffer::watch_for_denoiser();
                tracing::info!(
                    programs = table::TABLE.len(),
                    title_passes = if passes_through(dilih_core::env::var("LARP_RR_RT_BLEND").ok().as_deref()) {
                        "pass their frame through (LARP_RR_RT_BLEND=0)"
                    } else {
                        "run as the title's"
                    },
                    "own denoiser: the layer's passes clean the opaque reflections in place of the title's (LARP_OWN_DENOISER=reflections)"
                );
                true
            }
            Ok(false) => false,
            Err(()) => {
                tracing::warn!(set = ?text, "LARP_OWN_DENOISER is not off or reflections: off");
                false
            }
        }
    })
}

/// The effect was left to the title for the rest of the run ([`leave`]).
static LEFT: AtomicBool = AtomicBool::new(false);

/// Whether anything of this module runs: with it off the dispatch path is as before.
#[inline]
pub(crate) fn active() -> bool {
    on() && !LEFT.load(Relaxed)
}

/// A program's row in the table, by the hash the logs name it with; `None` with the switch off.
pub(crate) fn row_of(hash: &str) -> Option<&'static Denoise> {
    if !on() {
        return None;
    }
    table::row(hash)
}

/// Whether a frame is the layer's (`LARP_OWN_DENOISER_LIVE`; on unless `0`).
#[inline]
pub(crate) fn live_on() -> bool {
    static ENV: OnceLock<bool> = OnceLock::new();
    let env = || dilih_core::env::var("LARP_OWN_DENOISER_LIVE").ok().and_then(|v| larp_core::live::word(&v)) != Some(0);
    larp_core::live::OWN_DENOISER_LIVE.on_or(|| *ENV.get_or_init(env))
}

fn places() -> &'static [(Role, (u8, u32))] {
    static SET: OnceLock<Vec<(Role, (u8, u32))>> = OnceLock::new();
    SET.get_or_init(|| table::parse_places(dilih_core::env::var("LARP_OWN_DENOISER_VIEWS").ok().as_deref()))
}

fn place(role: Role) -> Option<(u8, u32)> {
    places().iter().find(|(r, _)| *r == role).map(|&(_, at)| at)
}

/// The table does not fit `row`'s program as it runs: its effect is the title's from here on.
/// One line a run.
fn leave(row: &Denoise, role: Role, miss: &Miss) {
    if LEFT.swap(true, Relaxed) {
        return;
    }
    let unfiltered = passes_through(dilih_core::env::var("LARP_RR_RT_BLEND").ok().as_deref());
    tracing::warn!(
        "own denoiser: {:?} are left to the title's denoiser for the rest of the run: {} ({:016x}), {role:?}: {miss}{}",
        row.effect,
        row.name,
        row.hash,
        if unfiltered { "; LARP_RR_RT_BLEND=0 keeps the title's passes unfiltered: take it out" } else { "" }
    );
}

/// The traced light a spatial filter of the title's read: the title's texture, when its
/// dispatch was recorded, its size and format.
#[derive(Clone, Copy)]
struct Noisy {
    resource: usize,
    at: Instant,
    size: [u32; 2],
    format: u32,
}

/// The camera a frame was denoised with: when, the world to the camera's space, that to clip
/// space.
type Camera = (Instant, crate::dlssfg::M4, crate::dlssfg::M4);

/// A filter's dispatch and the chain's end are recorded one right after the other: the traced
/// light noted longer ago than this is another frame's.
const SAME_FRAME: Duration = Duration::from_millis(250);
/// A frame denoised longer ago than this is no history for the next (a load, a pause, the
/// switch off for a while).
const HISTORY_GAP: Duration = Duration::from_millis(500);

/// The copy of the title's reflection image made right before its resolve: which texture, when,
/// at what size.
#[derive(Clone, Copy)]
struct Snapshot {
    resource: usize,
    at: Instant,
    size: [u32; 2],
}

struct State {
    set: Option<Arc<passes::Set>>,
    /// The set was made anew (a first frame, another size): its history is not read.
    fresh: bool,
    noisy: Option<Noisy>,
    snapshot: Option<Snapshot>,
    camera: Option<Camera>,
}

static STATE: Mutex<State> = Mutex::new(State { set: None, fresh: false, noisy: None, snapshot: None, camera: None });

/// Whether a `size` image is the trace of a scene rendered at `render`: half of it each way,
/// rounded either way. Pure, for testing.
fn half_of(size: [u32; 2], render: [u32; 2]) -> bool {
    (0..2).all(|i| size[i] == render[i] / 2 || size[i] == render[i].div_ceil(2))
}

/// Rows whose view was not found, by their index in the table: not asked again.
static ROW_OFF: [AtomicBool; 8] = [const { AtomicBool::new(false) }; 8];
const _: () = assert!(table::TABLE.len() <= 8);

fn index(row: &Denoise) -> usize {
    table::TABLE.iter().position(|d| d.hash == row.hash).unwrap_or(0)
}

/// What the upscaler's last dispatch said of the title's motion vectors: the scale that makes
/// them render pixels, the render size, the texture, and whether depth is 1 at the near plane.
#[derive(Clone, Copy)]
struct Motion {
    scale: [f32; 2],
    render: [u32; 2],
    texture: usize,
    depth_inverted: bool,
}

static MOTION: Mutex<Option<Motion>> = Mutex::new(None);

/// The title dispatched its upscaler (`crate::dlss`): what its motion vectors are measured in.
#[inline]
pub(crate) fn motion_scale_seen(scale: [f32; 2], render: [u32; 2], texture: usize, depth_inverted: bool) {
    if !active() {
        return;
    }
    *MOTION.lock().unwrap_or_else(|e| e.into_inner()) = Some(Motion { scale, render, texture, depth_inverted });
}

/// The offset in uv to the last frame that one unit of the title's motion vector stands for.
/// `None`: not known, or not a number to move by. Pure, for testing.
fn motion_scale(scale: [f32; 2], render: [u32; 2]) -> Option<[f32; 2]> {
    let ok = scale.iter().all(|s| s.is_finite() && *s != 0.0) && render.iter().all(|&n| n > 0);
    ok.then(|| [scale[0] / render[0] as f32, scale[1] / render[1] as f32])
}

/// Makes the passes with `make` into `slot`, which is set whatever happens: what was made, or
/// `None` with a warning (no device, an error, a panic), so a frame never waits on passes that
/// will not come. Pure of the card, for testing.
fn settle<T>(slot: &OnceLock<Option<T>>, make: impl FnOnce() -> Result<T, String>) {
    let made = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(make)) {
        Ok(Ok(made)) => {
            tracing::info!("own denoiser: passes made");
            Some(made)
        }
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "own denoiser: its passes were not made; the title's denoiser stays");
            None
        }
        Err(_) => {
            tracing::warn!("own denoiser: making its passes panicked; the title's denoiser stays");
            None
        }
    };
    let _ = slot.set(made);
}

/// The passes once made; the first ask makes them on a thread of their own (as `crate::rrspec`).
/// Asked at the first dispatch of any of the table's programs ([`after_dispatch`]), whatever the
/// live switch or the frame's guides say, so the passes are ready by the time a frame can use them.
fn chain() -> Option<&'static passes::Chain> {
    static MADE: OnceLock<Option<passes::Chain>> = OnceLock::new();
    static STARTED: AtomicBool = AtomicBool::new(false);
    if let Some(made) = MADE.get() {
        return made.as_ref();
    }
    if !STARTED.swap(true, Relaxed) {
        let spawned = std::thread::Builder::new().name("larp-denoise-compile".into()).spawn(|| {
            settle(&MADE, || {
                let host = crate::host::host().ok_or_else(|| "no host device".to_owned())?;
                passes::Chain::make(&host.device).map_err(|e| e.to_string())
            });
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "own denoiser: no thread to make its passes on; the title's denoiser stays");
            let _ = MADE.set(None);
        }
    }
    None
}

/// The textures `views` name, as the table reads them.
fn seen(views: &[crate::descriptor::TableView]) -> Vec<Seen> {
    views
        .iter()
        .filter_map(|v| {
            let (resource, uav) = crate::descriptor::texture_of(&v.view)?;
            let texture = crate::resource::host_resource(resource as This)?;
            // SAFETY: a live texture.
            let d = unsafe { texture.GetDesc() };
            (d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D && d.SampleDesc.Count == 1).then_some(Seen {
                slot: v.slot,
                entry: v.entry,
                uav,
                format: d.Format.0 as u32,
                size: [d.Width as u32, d.Height],
                resource,
            })
        })
        .collect()
}

fn describe(s: &Seen) -> String {
    format!("{}/{} {} fmt {} {}x{}", s.slot, s.entry, if s.uav { "uav" } else { "srv" }, s.format, s.size[0], s.size[1])
}

/// Why the last frame was the title's (`None`: it was ours); a line when that changes, the
/// first [`WHY_LINES`] times.
static LAST_WHY: Mutex<Option<&'static str>> = Mutex::new(Some(""));
const WHY_LINES: u32 = 24;

fn said(why: Option<&'static str>) {
    static LINES: AtomicU32 = AtomicU32::new(0);
    let mut last = LAST_WHY.lock().unwrap_or_else(|e| e.into_inner());
    if *last == why {
        return;
    }
    *last = why;
    if LINES.fetch_add(1, Relaxed) < WHY_LINES {
        match why {
            Some(why) => tracing::info!("own denoiser: the frame is left to the title's denoiser ({why})"),
            None => tracing::info!("own denoiser: the layer's passes run"),
        }
    }
}

/// The frame cannot be ours: `false` for the caller to give back.
fn skip(why: &'static str) -> bool {
    said(Some(why));
    false
}

/// A typed format the passes view a title texture of DXGI format `format` in, as `role` reads
/// it; `None`: not one they read.
fn view_format(role: Role, format: u32) -> Option<DXGI_FORMAT> {
    match (role, table::typed(format)) {
        (Role::NoisyRadiance | Role::Output, 26) => Some(DXGI_FORMAT_R11G11B10_FLOAT),
        (Role::NoisyRadiance, 10) => Some(DXGI_FORMAT_R16G16B16A16_FLOAT),
        (Role::Output, 42) => Some(DXGI_FORMAT_R32_UINT),
        _ => None,
    }
}

/// The G-buffer's normals and motion vectors as the passes view them.
fn normals_format(f: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    matches!(f, DXGI_FORMAT_R8G8B8A8_TYPELESS | DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB).then_some(DXGI_FORMAT_R8G8B8A8_UNORM)
}

fn motion_format(f: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    matches!(f, DXGI_FORMAT_R16G16_TYPELESS | DXGI_FORMAT_R16G16_FLOAT).then_some(DXGI_FORMAT_R16G16_FLOAT)
}

/// Lines of views said so far, per row (the first [`LOG_LINES`] dispatches).
static LOGGED: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];
const LOG_LINES: u32 = 3;

/// Right before a dispatch of the title's program `p` on `list`, with the views its tables name
/// (`views`): at the chain's end (the resolve), the title's reflection image is copied
/// ([`passes::record_snapshot`]), so that right after it the layer's passes know which pixels the
/// resolve wrote. True if the copy was recorded: the list's heaps, compute root signature and
/// pipeline are then ours (the caller sets the title's again before its dispatch). Anything not
/// found here is said by [`after_dispatch`], which looks again.
pub(crate) fn before_dispatch(
    list: &crate::host::HostList,
    p: &crate::pipeline::host::HostPipeline,
    views: impl FnOnce() -> Vec<crate::descriptor::TableView>,
) -> bool {
    let Some(row) = p.stages.iter().find_map(|s| s.shader.denoise) else { return false };
    if row.action != Action::RunOursAfter || ROW_OFF[index(row)].load(Relaxed) || !live_on() {
        return false;
    }
    let Some(chain) = chain() else { return false };
    let Some(view) = row.view(Role::Output) else { return false };
    let seen = seen(&views());
    let Ok((i, render)) = table::find(view, place(Role::Output), &seen, &crate::gbuffer::fresh_sizes()) else { return false };
    let output = seen[i];
    let Some(format) = view_format(Role::Output, output.format) else { return false };
    let Some(host) = crate::host::host() else { return false };
    let Some(image) = crate::dlss::output_resource(list, output.resource as This) else { return false };
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if state.set.as_ref().is_none_or(|s| s.size != render) {
        match passes::Set::make(&host.device, render) {
            Ok(set) => {
                state.set = Some(Arc::new(set));
                state.fresh = true;
            }
            Err(_) => {
                state.snapshot = None;
                return false;
            }
        }
    }
    let Some(set) = state.set.clone() else { return false };
    crate::cardzones::own(list, ZONE);
    passes::record_snapshot(&host.device, &list.list, chain, &set, passes::Image { texture: image, format }, format == DXGI_FORMAT_R32_UINT);
    list.hold(Box::new(set));
    state.snapshot = Some(Snapshot { resource: output.resource, at: Instant::now(), size: render });
    true
}

/// Right after a dispatch of the title's program `p` on `list`, with the views its tables name
/// (`views`): what its row asks. True if the layer's passes were recorded: the list's heaps,
/// compute root signature and pipeline are then ours (the caller sets the title's again).
pub(crate) fn after_dispatch(
    list: &crate::host::HostList,
    p: &crate::pipeline::host::HostPipeline,
    views: impl FnOnce() -> Vec<crate::descriptor::TableView>,
) -> bool {
    let Some(row) = p.stages.iter().find_map(|s| s.shader.denoise) else { return false };
    // The passes start compiling at the chain's first dispatch, before any check of the frame.
    let _ = chain();
    let k = index(row);
    if ROW_OFF[k].load(Relaxed) {
        return false;
    }
    let seen = seen(&views());
    if LOGGED[k].fetch_add(1, Relaxed) < LOG_LINES {
        let named: Vec<String> = seen.iter().map(describe).collect();
        tracing::info!("own denoiser log: {} ({:016x}, {:?}): the program's views: {}", row.name, row.hash, row.stage, named.join("; "));
    }
    let renders = crate::gbuffer::fresh_sizes();
    match row.action {
        Action::PassThrough => {
            let Some(view) = row.view(Role::NoisyRadiance) else { return false };
            match table::find(view, place(Role::NoisyRadiance), &seen, &renders) {
                Ok((i, _)) => {
                    let s = seen[i];
                    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
                    state.noisy = Some(Noisy { resource: s.resource, at: Instant::now(), size: s.size, format: s.format });
                }
                Err(Miss::NoRender) => {}
                // (The other filter may still name it; the chain's end decides.)
                Err(miss) => {
                    ROW_OFF[k].store(true, Relaxed);
                    tracing::warn!(
                        "own denoiser: {} ({:016x}): {:?} not found ({miss}); this program is not asked again",
                        row.name,
                        row.hash,
                        Role::NoisyRadiance
                    );
                }
            }
            false
        }
        Action::RunOursAfter => run(list, row, &seen, &renders),
    }
}

/// The chain's end ran: the layer's passes for this frame, if everything they need is there.
fn run(list: &crate::host::HostList, row: &Denoise, seen: &[Seen], renders: &[[u32; 2]]) -> bool {
    let Some(view) = row.view(Role::Output) else { return false };
    let (output, render) = match table::find(view, place(Role::Output), seen, renders) {
        Ok((i, render)) => (seen[i], render),
        Err(Miss::NoRender) => return skip("no G-buffer bound in the last frames"),
        Err(miss) => {
            leave(row, Role::Output, &miss);
            return false;
        }
    };
    let Some(output_format) = view_format(Role::Output, output.format) else {
        leave(row, Role::Output, &Miss::Format(output.format));
        return false;
    };
    if !live_on() {
        return skip("LARP_OWN_DENOISER_LIVE=0");
    }
    let Some(chain) = chain() else { return skip("the passes are not made (yet)") };
    let now = Instant::now();
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    // (Taken: a second dispatch of the resolve in the frame has its own copy, or none.)
    let snapshot = state.snapshot.take();
    if !snapshot.is_some_and(|s| s.resource == output.resource && s.size == render && now.duration_since(s.at) <= SAME_FRAME) {
        return skip("no copy of the reflection image from right before the title's resolve");
    }
    let Some(noisy) = state.noisy.filter(|n| now.duration_since(n.at) <= SAME_FRAME && crate::resource::is_resource(n.resource as This)) else {
        // No filter of the chain names the traced light: the table does not fit.
        let filters = || table::TABLE.iter().enumerate().filter(|(_, d)| d.effect == row.effect && d.action == Action::PassThrough);
        if filters().all(|(i, _)| ROW_OFF[i].load(Relaxed)) {
            leave(row, Role::NoisyRadiance, &Miss::NotThere);
            return false;
        }
        return skip("no spatial filter of the reflections ran this frame");
    };
    let Some(noisy_format) = view_format(Role::NoisyRadiance, noisy.format) else {
        leave(row, Role::NoisyRadiance, &Miss::Format(noisy.format));
        return false;
    };
    if !half_of(noisy.size, render) {
        return skip("the traced light is not half the reflection image's size this frame");
    }
    let guides = match crate::gbuffer::guides(render) {
        Ok(g) if g.size == render => g,
        Ok(_) => return skip("no G-buffer of the reflection image's size this frame"),
        Err(why) => return skip(why),
    };
    if !crate::resource::is_resource(guides.depth) {
        return skip("the G-buffer's depth target is gone");
    }
    let motion = *MOTION.lock().unwrap_or_else(|e| e.into_inner());
    let Some(camera) = crate::dlssfg::camera_spaces(motion.is_none_or(|m| m.depth_inverted)) else {
        state.camera = None;
        return skip("no title camera (the camera hook)");
    };
    let Some(host) = crate::host::host() else { return false };
    // The title's textures: the program has just used the output under unordered access; the
    // others the chain's programs read as shader resources this frame.
    let Some(output_host) = crate::dlss::output_resource(list, output.resource as This) else { return skip("the reflection image has no host copy") };
    let texture = |r: This| crate::dlss::input_resource(list, r);
    let (Some(noisy_host), Some(normals_host), Some(depth_host)) = (texture(noisy.resource as This), texture(guides.targets[1]), texture(guides.depth)) else {
        return skip("a texture the passes read has no host copy");
    };
    // SAFETY: live textures.
    let (normals_desc, depth_desc, noisy_desc) = unsafe { (normals_host.GetDesc(), depth_host.GetDesc(), noisy_host.GetDesc()) };
    // (The texture noted at the filter's dispatch, still what it was.)
    if noisy_desc.Format.0 as u32 != noisy.format || [noisy_desc.Width as u32, noisy_desc.Height] != noisy.size {
        return skip("the traced light's texture changed under the chain");
    }
    let (Some(normals_format), Some(depth_format)) = (normals_format(normals_desc.Format), crate::ambient::depth_format(depth_desc.Format)) else {
        return skip("the G-buffer's normals or depth are not of a format the passes read");
    };
    if [depth_desc.Width as u32, depth_desc.Height] != render {
        return skip("the G-buffer's depth is not of the reflection image's size");
    }
    // The motion vectors, where the upscaler said what they are measured in; else the passes
    // work the motion out from the camera alone.
    let motion_image = motion.and_then(|m| {
        let scale = motion_scale(m.scale, m.render)?;
        let vectors = crate::resource::is_resource(guides.motion).then(|| texture(guides.motion)).flatten()?;
        // SAFETY: a live texture.
        let format = motion_format(unsafe { vectors.GetDesc() }.Format)?;
        Some((passes::Image { texture: vectors, format }, scale, m.texture == guides.motion as usize))
    });
    let hit = crate::rrspec::hit_now().and_then(|r| {
        let lengths = texture(r)?;
        // SAFETY: a live texture.
        let d = unsafe { lengths.GetDesc() };
        let format = (d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D && d.SampleDesc.Count == 1).then(|| crate::rrspec::view_format(d.Format)).flatten()?;
        Some((passes::Image { texture: lengths, format }, [d.Width as u32, d.Height]))
    });
    // (The copy before the resolve made the set, of the render size.)
    let Some(set) = state.set.clone().filter(|s| s.size == render) else { return skip("no textures of the passes for this size") };
    let fresh = std::mem::take(&mut state.fresh);
    // A point of this frame's camera space to the last frame's clip space; with no last frame
    // (or one too far back), to this frame's, and no history is read.
    let last = state.camera.filter(|c| !fresh && now.duration_since(c.0) <= HISTORY_GAP);
    let (from_world, to_clip) = last.map_or((camera.from_world, camera.to_clip), |c| (c.1, c.2));
    let to_last = crate::dlssfg::mul(&crate::dlssfg::mul(&camera.to_world, &from_world), &to_clip);
    let c = &camera.to_clip;
    let frame = passes::Frame {
        view_to_prev_clip: to_last.map(|row| row.map(|v| v as f32)),
        proj: [c[0][0] as f32, c[1][1] as f32, c[2][2] as f32, c[3][2] as f32],
        trace: noisy.size,
        motion_scale: motion_image.as_ref().map_or([0.0; 2], |m| m.1),
        reset: last.is_none(),
        max_samples: max_samples(),
        clip_weight: CLIP_WEIGHT,
    };
    let title = passes::Title {
        noisy: passes::Image { texture: noisy_host, format: noisy_format },
        hit,
        normals: passes::Image { texture: normals_host, format: normals_format },
        depth: passes::Image { texture: depth_host, format: depth_format },
        motion: motion_image.as_ref().map(|m| m.0),
        output: passes::Image { texture: output_host, format: output_format },
        packed: output_format == DXGI_FORMAT_R32_UINT,
    };
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::info!(
            after = row.name,
            image = format_args!("{}/{} fmt {} {}x{}", output.slot, output.entry, output.format, render[0], render[1]),
            traced = format_args!("fmt {} {}x{}", noisy.format, noisy.size[0], noisy.size[1]),
            hit_distance = hit.is_some(),
            frames = max_samples(),
            motion = match &motion_image {
                Some((_, _, true)) => "the title's vectors (the upscaler's texture)",
                Some((_, _, false)) => "the title's vectors (the G-buffer's; the upscaler is given another texture)",
                None => "from the camera alone (no upscaler dispatch yet)",
            },
            "own denoiser: the reflections' passes are recorded (said once)"
        );
    }
    said(None);
    crate::cardzones::own(list, ZONE);
    passes::record(&host.device, &list.list, chain, &set, &title, &frame);
    list.hold(Box::new(set));
    state.camera = Some((now, camera.from_world, camera.to_clip));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_takes_off_or_reflections() {
        assert_eq!(parse(None), Ok(false));
        for off in ["", "0", "off", " OFF ", "false", "no", "game"] {
            assert_eq!(parse(Some(off)), Ok(false), "{off:?}");
        }
        assert_eq!(parse(Some("reflections")), Ok(true));
        assert_eq!(parse(Some(" Reflections ")), Ok(true));
        // A word of a later version (shadows, all) is not guessed at.
        assert_eq!(parse(Some("1")), Err(()));
        assert_eq!(parse(Some("shadows")), Err(()));
    }

    #[test]
    fn the_translators_lever_is_read_as_the_translator_reads_it() {
        assert!(passes_through(Some("0")) && passes_through(Some(" 0.0 ")) && passes_through(Some("-1")));
        assert!(!passes_through(None) && !passes_through(Some("0.5")) && !passes_through(Some("1")) && !passes_through(Some("x")));
    }

    #[test]
    fn the_historys_length_is_held_to_its_range() {
        assert_eq!(samples_of(None), MAX_SAMPLES);
        assert_eq!(samples_of(Some("x")), MAX_SAMPLES);
        assert_eq!(samples_of(Some(" 12 ")), 12);
        assert_eq!(samples_of(Some("0")), 8);
        assert_eq!(samples_of(Some("4")), 8);
        assert_eq!(samples_of(Some("1000")), 32);
        assert!(SAMPLES_RANGE.contains(&MAX_SAMPLES));
    }

    #[test]
    fn motion_vectors_scale_to_uv() {
        assert_eq!(motion_scale([1712.0, 960.0], [1712, 960]), Some([1.0, 1.0]));
        assert_eq!(motion_scale([-1.0, 0.5], [100, 50]), Some([-0.01, 0.01]));
        assert_eq!(motion_scale([0.0, 1.0], [100, 50]), None);
        assert_eq!(motion_scale([f32::NAN, 1.0], [100, 50]), None);
        assert_eq!(motion_scale([1.0, 1.0], [0, 50]), None);
    }

    #[test]
    fn the_trace_is_half_the_render_size() {
        assert!(half_of([856, 480], [1712, 960]));
        assert!(half_of([853, 480], [1707, 960]) && half_of([854, 480], [1707, 960]));
        // The trace at the render size (another quality level): not this chain's.
        assert!(!half_of([1712, 960], [1712, 960]) && !half_of([856, 479], [1712, 960]));
    }

    #[test]
    fn only_formats_the_passes_handle_are_viewed() {
        assert_eq!(view_format(Role::Output, 26), Some(DXGI_FORMAT_R11G11B10_FLOAT));
        // The packed light, typed or typeless; never a float image the passes do not know the alpha of.
        assert_eq!(view_format(Role::Output, 42), Some(DXGI_FORMAT_R32_UINT));
        assert_eq!(view_format(Role::Output, 39), Some(DXGI_FORMAT_R32_UINT));
        assert_eq!(view_format(Role::Output, 10), None);
        assert_eq!(view_format(Role::NoisyRadiance, 9), Some(DXGI_FORMAT_R16G16B16A16_FLOAT));
        assert_eq!(view_format(Role::NoisyRadiance, 42), None);
        assert_eq!(normals_format(DXGI_FORMAT_R8G8B8A8_TYPELESS), Some(DXGI_FORMAT_R8G8B8A8_UNORM));
        assert_eq!(normals_format(DXGI_FORMAT_R16G16B16A16_FLOAT), None);
        assert_eq!(motion_format(DXGI_FORMAT_R16G16_TYPELESS), Some(DXGI_FORMAT_R16G16_FLOAT));
        assert_eq!(motion_format(DXGI_FORMAT_R16G16B16A16_FLOAT), None);
        // Every format a row lists is one the passes view.
        for d in table::TABLE {
            for v in d.views {
                for &f in v.formats {
                    assert!(view_format(v.role, f).is_some(), "{}: {:?} format {f}", d.name, v.role);
                }
            }
        }
    }

    /// The fail-safe: a view that is not what the table says leaves the effect to the title,
    /// once, and nothing of the module runs after.
    #[test]
    fn a_miss_leaves_the_effect_to_the_title_for_the_run() {
        let row = table::row("71883e40620a567a").expect("the resolve");
        let was = LEFT.swap(false, Relaxed);
        leave(row, Role::Output, &Miss::Ambiguous(2));
        assert!(LEFT.load(Relaxed));
        // (`active` is `on() && !LEFT`: with the effect left, off whatever the switch says.)
        assert!(!active());
        leave(row, Role::Output, &Miss::NotThere);
        assert!(LEFT.load(Relaxed));
        LEFT.store(was, Relaxed);
    }

    /// Making the passes always settles: made, or `None` on an error or a panic, never a slot
    /// left empty for every frame to wait on ("the passes are not made (yet)" for the run).
    #[test]
    fn making_the_passes_always_settles() {
        let made = OnceLock::new();
        settle(&made, || Ok(7u32));
        assert_eq!(made.get(), Some(&Some(7)));
        let failed = OnceLock::<Option<u32>>::new();
        settle(&failed, || Err("no host device".to_owned()));
        assert_eq!(failed.get(), Some(&None));
        let panicked = OnceLock::<Option<u32>>::new();
        settle(&panicked, || panic!("a compile that panics"));
        assert_eq!(panicked.get(), Some(&None));
        // Once settled, a second make changes nothing.
        settle(&made, || Ok(8));
        assert_eq!(made.get(), Some(&Some(7)));
    }

    #[test]
    fn why_a_frame_is_the_titles_is_said_when_it_changes() {
        let mut last = LAST_WHY.lock().unwrap_or_else(|e| e.into_inner());
        let was = *last;
        *last = Some("");
        drop(last);
        assert!(!skip("a reason"));
        assert_eq!(*LAST_WHY.lock().unwrap(), Some("a reason"));
        said(None);
        assert_eq!(*LAST_WHY.lock().unwrap(), None);
        *LAST_WHY.lock().unwrap() = was;
    }
}

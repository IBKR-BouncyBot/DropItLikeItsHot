//! Translated shaders kept on disk (decision 0003): under the configured
//! cache folder, keyed by the container's content, by the translator
//! that translated it (the BLAKE3 of its sources and settings, [`build`]),
//! and by the rules by hash that apply to the container's program
//! (`larp_shader::emit::rules_for`), so a changed translator never serves
//! an old translation, one that did not change keeps its translations
//! through a rebuild, and a rule by hash edited, added or removed translates
//! again only the programs it applies to. Entries go through
//! `larp-pipeline`'s content-addressed cache, which writes them
//! atomically; an entry that does not read back is translated again.
//!
//! The entry is our own encoding of [`HostShader`]: a field added to it
//! must be added to `encode` and `decode` too (entries of older builds
//! are ignored anyway).
//!
//! Each translator key has a folder of its own under the cache folder, named
//! by the key's first 16 hex digits ([`set`]): a translator or a switch
//! combination is a set the start of a run can delete whole once it is not
//! used any more (`crate::cache_prune`, `larp_pipeline::prune`). Before 1.3
//! the entries of every key were mixed under the cache folder itself.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use larp_pipeline::{Cache, Converter};
use larp_shader::emit::{HostShader, StaticSampler, UserData};
use larp_shader::resource::RootIndexedView;
use larp_shader::{HwStage, RootType};

/// The shaders' folder of the cache (`<LARP_CACHE_DIR>\shaders`).
static ROOT: OnceLock<PathBuf> = OnceLock::new();
static HITS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);

/// Keeps translated shaders in `dir` from now on.
pub fn use_shader_cache(dir: PathBuf) {
    match Cache::open(&dir) {
        Ok(_) => {
            let _ = ROOT.set(dir);
        }
        Err(e) => tracing::warn!(error = %e, "shader cache: cannot be opened, every shader is translated afresh"),
    }
}

/// This translator's set: the folder of its key ([`key_hex`], 16 digits) under
/// [`ROOT`], opened at the first translation (the key needs the host's view
/// heap) and marked used then (`larp_pipeline::prune::mark_used`).
fn set() -> Option<&'static Cache> {
    static SET: OnceLock<Option<Cache>> = OnceLock::new();
    SET.get_or_init(|| {
        let dir = ROOT.get()?.join(&key_hex()[..16]);
        match Cache::open(&dir) {
            Ok(cache) => {
                let before = larp_pipeline::prune::mark_used(&dir);
                crate::cache_prune::current(dir, before);
                Some(cache)
            }
            Err(e) => {
                tracing::warn!(error = %e, "shader cache: cannot be opened, every shader is translated afresh");
                None
            }
        }
    })
    .as_ref()
}

/// Shaders found in the cache and translated since the start.
pub(crate) fn counts() -> (u64, u64) {
    (HITS.load(Ordering::Relaxed), MISSES.load(Ordering::Relaxed))
}

/// [`build`]'s key: what a translation follows from, for the pipelines' warm manifest
/// (`pipeline::manifest`).
pub(crate) fn translator_key() -> [u8; 32] {
    *build()
}

/// What identifies this translator: the BLAKE3 of its sources
/// (`larp_shader::sources`: the rules by hash are not among them, each
/// program's key takes its own, [`cached`]), of this file (the entries' encoding), of
/// the package version, and of the translation settings it runs with (the loop limit, the view heap's null slot and the
/// end of the title's slots there, the clean-up passes, and every
/// `LARP_` switch a translation reads, `larp_shader::SWITCHES`).
fn build() -> &'static [u8; 32] {
    static BUILD: OnceLock<[u8; 32]> = OnceLock::new();
    BUILD.get_or_init(|| build_key(&[]))
}

/// [`build`] of the same run without `LARP_MESH_FOLD`: the key of a folded mesh program's
/// plain twin ([`host_shader_unfolded`]), whose cache entries are those of a run with the
/// switch unset.
fn build_unfolded() -> &'static [u8; 32] {
    static BUILD: OnceLock<[u8; 32]> = OnceLock::new();
    BUILD.get_or_init(|| build_key(&["LARP_MESH_FOLD"]))
}

/// [`build`] of the same run without the `LARP_LMB_*` pass switches: the key of a program's
/// plain twin ([`host_shader_unlmb`]), whose cache entries are those of a run with the
/// switches off (the ones on by default set to `0`, [`key_value`]).
fn build_unlmb() -> &'static [u8; 32] {
    static BUILD: OnceLock<[u8; 32]> = OnceLock::new();
    BUILD.get_or_init(|| build_key(&larp_shader::emit::LMB_SWITCHES))
}

/// [`build`] of the same run without `LARP_TILED_CB_LOCAL`: the key of the plain twin of one of
/// its two programs ([`host_shader_unlocal`]), whose cache entries are those of a run with the
/// switch off (`=0`, [`key_value`]).
fn build_unlocal() -> &'static [u8; 32] {
    static BUILD: OnceLock<[u8; 32]> = OnceLock::new();
    BUILD.get_or_init(|| build_key(&["LARP_TILED_CB_LOCAL"]))
}

/// [`build`] of the same run without `LARP_TABLE_WORDS`: the key of a program's plain twin
/// ([`host_shader_unworded`]), whose cache entries are those of a run with the switch unset.
fn build_unworded() -> &'static [u8; 32] {
    static BUILD: OnceLock<[u8; 32]> = OnceLock::new();
    BUILD.get_or_init(|| build_key(&["LARP_TABLE_WORDS"]))
}

/// [`build`]'s key, with the switches of `unset` taken as unset.
fn build_key(unset: &[&str]) -> [u8; 32] {
    let limit = larp_shader::emit::loop_limit();
    if limit != larp_shader::emit::DEFAULT_LOOP_LIMIT {
        tracing::info!(
            limit,
            "LARP_SHADER_LOOP_LIMIT: translated loops stop sooner"
        );
    }
    let mut hash = blake3::Hasher::new();
    for source in larp_shader::sources().iter().copied().chain([include_str!("shader_cache.rs")]) {
        hash.update(&(source.len() as u64).to_le_bytes());
        hash.update(source.as_bytes());
    }
    hash.update(env!("CARGO_PKG_VERSION").as_bytes());
    hash.update(&limit.to_le_bytes());
    // So are the view heap's null slot (it differs by host GPU) and the
    // null slot that ends the title's slots there (it follows from the
    // host's own regions, `descriptor/host.rs`): a translation cached
    // with another clamp must not be served.
    crate::descriptor::host::probe_view_limit();
    hash.update(&larp_shader::emit::view_heap_limit().to_le_bytes());
    hash.update(&larp_shader::emit::view_title_limit().to_le_bytes());
    // And whether the host runs waves of 32 (wave64 programs are made
    // for them then), and the switches whose default is not what the
    // environment says (the AMD switches, `LARP_LOOP_EXIT` and
    // `LARP_JOIN_EDGES` as this host takes them): their names in
    // `SWITCHES` below see only what the environment says. Also
    // whether the host is NVIDIA's, whose graphics stages add the host's
    // zero to their user-data rows (`larp_shader::emit::USER_ZERO`).
    hash.update(&[
        u8::from(larp_shader::emit::host_uses_wave32()),
        u8::from(larp_shader::emit::nv_user_zero()),
        u8::from(larp_shader::emit::bvh_fences()),
        u8::from(larp_shader::emit::heap_first_lane()),
        u8::from(larp_shader::emit::loop_exit()),
        u8::from(larp_shader::emit::join_edges()),
        u8::from(larp_shader::emit::mad64_carry_dwords()),
        u8::from(larp_shader::emit::i64_compare_dwords()),
        u8::from(larp_shader::emit::amd_keep_latches()),
    ]);
    // And `LARP_NO_LIVE_QUADS` as this host takes it (on by default on AMD under Windows).
    key_no_live_quads(&mut hash, larp_shader::emit::no_live_quads_key().as_deref());
    // And whether its waves are all of one size, where the conservative translation
    // leaves the wave-size pin out (`host_shader_conservative`).
    hash.update(&[u8::from(larp_shader::emit::pin_droppable(32)), u8::from(larp_shader::emit::pin_droppable(64))]);
    // So are the switches a translation reads: without them here a
    // run with a translator switch set is served the translations an
    // earlier run of the same executable cached with the switch unset.
    let fold = larp_shader::emit::mesh_fold();
    key_switches(&mut hash, &larp_shader::SWITCHES, |name| value_but(unset, name, |n| key_value(n, fold, |n| dilih_core::env::var_os(n))));
    // And which clean-up passes ran over the translated code.
    hash.update(&larp_shader::emit::shader_opt().to_le_bytes());
    *hash.finalize().as_bytes()
}

/// `value(name)`, but nothing for a switch of `unset`: a plain twin's key. Nothing is what
/// [`key_value`] gives a switch that is off, also one that is on by default.
fn value_but(unset: &[&str], name: &str, value: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<std::ffi::OsString> {
    if unset.contains(&name) { None } else { value(name) }
}

/// What the key holds for switch `name`: what `value` gives (the environment), but for
/// `LARP_MESH_FOLD` the form in force on this host (`fold`, `larp_shader::emit::mesh_fold`:
/// its default is the host vendor's, and `1` is `dyn`), and nothing where it is off. So a
/// folded translation and a plain one never share a key, whatever turned the fold on or
/// off, and every plain one (unset on a card that does not fold, `off`, `0`, the plain
/// twin's) has the key of a run with the switch unset before it had a default.
///
/// Likewise the on/off switches of [`KEYED_IN_FORCE`], on by default since the rework's second
/// candidates: `1` where the switch is on (unset or an on word), nothing where it is off; and
/// `LARP_FMA_SPLIT_ONLY` as `larp_shader::emit::fma_split_only_key` gives it (`1` for its
/// default list, nothing where it is off). So unset and `=1` share their translations, and
/// a run with one of them `=0`, or a plain twin that leaves it out ([`value_but`]), has the
/// key it had with the switch unset while that was off.
fn key_value(
    name: &str,
    fold: Option<larp_shader::emit::MeshFoldMode>,
    value: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Option<std::ffi::OsString> {
    if name == "LARP_MESH_FOLD" {
        fold.map(|mode| mode.word().into())
    } else if name == "LARP_LAMP_SHADOW_UNPACK" {
        // The layout and lamp fixes normally key just the atlas programs.
        // They also decide whether the lighting reader changes. Key the
        // effective reader so it cannot outlive either required writer fix.
        larp_shader::emit::lamp_shadow_unpack_for(value).then(|| "1".into())
    } else if KEYED_IN_FORCE.contains(&name) {
        let on = dilih_core::switch::find(name).is_some_and(|s| s.on_for(value(name).as_deref()));
        on.then(|| "1".into())
    } else if name == "LARP_FMA_SPLIT_ONLY" {
        match value(name) {
            // (a value that is not text names no program and is no off word: kept as it is)
            Some(v) if v.to_str().is_none() => Some(v),
            v => larp_shader::emit::fma_split_only_key(v.as_deref().and_then(|v| v.to_str())).map(Into::into),
        }
    } else {
        value(name)
    }
}

/// The on/off switches of the key that are on by default and keyed by whether they are on
/// ([`key_value`]), not by the environment's text.
const KEYED_IN_FORCE: [&str; 7] = [
    "LARP_TILED_CB_LOCAL",
    "LARP_LMB_FLM3",
    "LARP_LMB_FLM3_CLASS",
    "LARP_LMB_GUARD_SELECTS",
    "LARP_SHIFTED_RAW",
    "LARP_CS_CONST_ROOTS",
    "LARP_LANE_PAIRS_LDS",
];

/// The part of [`build`]'s key for the switches a translation reads: each of `names`, in
/// their order, with what `value` gives for it (the environment; nothing when unset).
fn key_switches(hash: &mut blake3::Hasher, names: &[&str], value: impl Fn(&str) -> Option<std::ffi::OsString>) {
    for name in names {
        hash.update(name.as_bytes());
        hash.update(b"=");
        if let Some(value) = value(name) {
            hash.update(value.as_encoded_bytes());
        }
        hash.update(&[0]);
    }
}

/// The part of [`build`]'s key for `LARP_NO_LIVE_QUADS` (`larp_shader::emit::no_live_quads_key`):
/// its effective value on this host, the vendor's default included, so the translations of an
/// AMD card's default (pixel programs with live-quad kills leaving at the kill) and of
/// another card's, or of the switch's on and off arms, are never served for each other.
/// `SWITCHES` alone keys only what the environment says.
fn key_no_live_quads(hash: &mut blake3::Hasher, effective: Option<&str>) {
    hash.update(b"LARP_NO_LIVE_QUADS(host)=");
    if let Some(value) = effective {
        hash.update(value.as_bytes());
    }
    hash.update(&[0]);
}

/// `LARP_INTERP_HIGH_HALF` (`report` or `1`, GIMZZY's larp fork v3.0.0): the translation
/// tally (`larp_shader::emit::interp_high_half_summary`) every 20 s while it changes. Started
/// at the first translation asked for, once; off: nothing (an unknown value said once).
fn interp_report_start() {
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if STARTED.load(Ordering::Relaxed) || STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let (mode, unknown) = larp_shader::emit::interp_high_half_setting();
    if let Some(v) = unknown {
        tracing::warn!(value = v, "LARP_INTERP_HIGH_HALF: not report, 1 or 0; off");
    }
    if mode == larp_shader::emit::InterpHigh::Off {
        return;
    }
    tracing::info!(
        "interp high half (LARP_INTERP_HIGH_HALF={}): f16 pixel interpolations counted at translation{}; a line every          20 s while it changes",
        mode.name(),
        if mode == larp_shader::emit::InterpHigh::Live { " and written into the half op_sel[3] names" } else { "" }
    );
    let spawned = std::thread::Builder::new().name("larp-interp-report".into()).spawn(|| {
        let mut last = None;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(20));
            let line = larp_shader::emit::interp_high_half_summary();
            if line.is_some() && line != last {
                tracing::info!("{}", line.as_deref().unwrap_or_default());
            }
            last = line;
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "interp high half: the report thread was not started");
    }
}

/// This translator's key ([`build`]) as hex: what a precompile filled the
/// cache for, to be the same as the run's.
pub(crate) fn key_hex() -> String {
    build().iter().map(|b| format!("{b:02x}")).collect()
}

/// Translates `container` into the cache if it is not there (`larp
/// precompile` over the game's files); whether it translates.
pub fn translate_into_cache(container: &[u8]) -> bool {
    crate::descriptor::host::probe_view_limit();
    let translated = host_shader(container);
    if let Ok(host) = &translated {
        // (`larp precompile --validate`; the program by the hash the translator's own lines name)
        crate::pipeline::precompile::validate::check(&host.dxil, host.stage == larp_shader::HwStage::Cs, || {
            let h = u64::from_be_bytes(blake3::hash(container).as_bytes()[..8].try_into().expect("8 bytes"));
            format!("{h:016x} {:?}", host.stage)
        });
    }
    translated.is_ok()
}

/// The translation of a console shader container, from the cache when
/// there is one.
pub(crate) fn host_shader(container: &[u8]) -> Result<HostShader, String> {
    translation(container, "shader.dxil", build(), translate_said)
}

/// [`host_shader`] of a mesh program for one pixel program it is drawn with, keeping only the
/// arbitrary outputs `keep` names (`LARP_MESH_PRUNE_OUTPUTS`, `crate::pipeline::meshprune`):
/// an entry of its own, keyed by the build's key and the kept outputs (what the pixel
/// program's inputs leave of the mesh program's outputs).
/// `pixel`: of a pixel program, keeping only the arbitrary inputs `keep` names.
pub(crate) fn host_shader_pruned(
    container: &[u8],
    keep: &larp_shader::emit::MeshKeep,
    pixel: bool,
) -> Result<HostShader, String> {
    let build = build_pruned(build(), keep, pixel);
    let translate = |c: &[u8]| {
        if pixel {
            larp_shader::emit::with_pixel_inputs_kept(keep, || translate_said(c))
        } else {
            larp_shader::emit::with_mesh_outputs_kept(keep, || translate_said(c))
        }
    };
    translation(container, "shader.dxil", &build, translate)
}

/// [`build`]'s key for a pruned translation keeping `keep` ([`host_shader_pruned`]).
fn build_pruned(build: &[u8; 32], keep: &larp_shader::emit::MeshKeep, pixel: bool) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(build);
    hash.update(if pixel { b"LARP_MESH_PRUNE_OUTPUTS inputs kept=" } else { b"LARP_MESH_PRUNE_OUTPUTS kept=" });
    hash.update(keep.key().as_bytes());
    *hash.finalize().as_bytes()
}

/// [`host_shader`] as a run without `LARP_TABLE_WORDS` makes and keys it: the plain twin of a
/// compute program translated with words (`LARP_TABLE_WORDS_LIVE`).
pub(crate) fn host_shader_unworded(container: &[u8]) -> Result<HostShader, String> {
    let translate = |c: &[u8]| larp_shader::emit::binding::without_words(|| translate_said(c));
    translation(container, "shader.dxil", build_unworded(), translate)
}

/// [`host_shader`] as a run without `LARP_MESH_FOLD` makes and keys it: the plain twin of a
/// folded mesh program (`LARP_MESH_FOLD_LIVE`).
pub(crate) fn host_shader_unfolded(container: &[u8]) -> Result<HostShader, String> {
    let translate = |c: &[u8]| larp_shader::emit::without_mesh_fold(|| translate_said(c));
    translation(container, "shader.dxil", build_unfolded(), translate)
}

/// [`host_shader`] as a run without `LARP_TILED_CB_LOCAL` makes and keys it (the build's key
/// and the program's own rules): the plain twin of one of the switch's two programs
/// (`LARP_TILED_CB_LOCAL_LIVE`).
pub(crate) fn host_shader_unlocal(container: &[u8]) -> Result<HostShader, String> {
    use larp_shader::emit::without_tiled_cb_local as plain;
    plain(|| translation(container, "shader.dxil", build_unlocal(), |c: &[u8]| plain(|| translate_said(c))))
}

/// [`host_shader`] as a run without the `LARP_LMB_*` pass switches makes and keys it: the
/// plain twin of a program those passes changed (`LARP_LMB_PASSES_LIVE`).
pub(crate) fn host_shader_unlmb(container: &[u8]) -> Result<HostShader, String> {
    let translate = |c: &[u8]| larp_shader::emit::without_lmb(|| translate_said(c));
    translation(container, "shader.dxil", build_unlmb(), translate)
}

fn translate_said(c: &[u8]) -> Result<HostShader, String> {
    let r = larp_shader::emit::translate(c).map_err(|e| e.to_string());
    // (logged when translated, not on a cache hit: a translator change translates again)
    if r.is_ok() && larp_shader::emit::last_approximate() {
        let h = u64::from_be_bytes(blake3::hash(c).as_bytes()[..8].try_into().expect("8 bytes"));
        tracing::info!(program = format!("{h:016x}"), "shader: wave64 program in an approximate 32-lane form (each half-wave its own wave-wide results)");
    }
    if let Ok(host) = &r {
        note_coherent(c, host.stage);
    }
    r
}

/// `LARP_GLC_COHERENT`: programs translated with views declared globally coherent, those views,
/// and the programs of the console's structure builder among them.
static COHERENT: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];

/// `LARP_GLC_COHERENT`: a line for a program just translated (on this thread) that declared views
/// globally coherent, and the totals at most once a minute.
fn note_coherent(c: &[u8], stage: HwStage) {
    let views = larp_shader::emit::last_coherent_views();
    if views == 0 {
        return;
    }
    let h = u64::from_be_bytes(blake3::hash(c).as_bytes()[..8].try_into().expect("8 bytes"));
    // (the structure builder's programs are the ones with a spilled user-data table)
    let builder = larp_shader::Container::parse(c)
        .ok()
        .and_then(|c| c.part(larp_shader::FourCC::DXIL).and_then(|part| larp_shader::native_programs(part.data).ok()))
        .is_some_and(|programs| programs.iter().any(larp_shader::spill::is_spilled));
    tracing::info!(program = format!("{h:016x}"), stage = ?stage, views, builder, "glc coherent: views declared globally coherent");
    COHERENT[0].fetch_add(1, Ordering::Relaxed);
    COHERENT[1].fetch_add(u64::from(views), Ordering::Relaxed);
    COHERENT[2].fetch_add(u64::from(builder), Ordering::Relaxed);
    static SAID: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    let mut said = SAID.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if said.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(60)) {
        return;
    }
    *said = Some(std::time::Instant::now());
    let [programs, views, builders] = [0, 1, 2].map(|k| COHERENT[k].load(Ordering::Relaxed));
    tracing::info!(programs, views, builder_programs = builders, "glc coherent: translated so far with views declared globally coherent");
}

/// The quad mask variant of a pixel program's translation
/// (`larp_shader::emit::translate_quad_masked`), from the cache when there
/// is one: an entry of its own, beside the program's translation.
pub(crate) fn host_shader_quad_masked(container: &[u8]) -> Result<HostShader, String> {
    let translate = |c: &[u8]| larp_shader::emit::translate_quad_masked(c).map_err(|e| e.to_string());
    translation(container, "shader-quad-mask.dxil", build(), translate)
}

/// The conservative translation (`larp_shader::emit::translate_conservative`), for the retry
/// after the host refused a compute program's pipeline: an entry of its own.
pub(crate) fn host_shader_conservative(container: &[u8]) -> Result<HostShader, String> {
    let translate = |c: &[u8]| larp_shader::emit::translate_conservative(c).map_err(|e| e.to_string());
    translation(container, "shader-conservative.dxil", build(), translate)
}

fn translation(
    container: &[u8],
    id: &'static str,
    build: &[u8; 32],
    translate: impl Fn(&[u8]) -> Result<HostShader, String> + Send + Sync,
) -> Result<HostShader, String> {
    interp_report_start();
    match set() {
        Some(cache) => cached(
            cache,
            id,
            build,
            larp_shader::emit::host_uses_wave32(),
            larp_shader::emit::differs_by_diagnostics(container),
            &larp_shader::emit::rules_for(container),
            container,
            translate,
        ),
        None => translate(container),
    }
}

/// The cache entry's converter: the build, host wave mode, diagnostics mark,
/// rules and container in ([`KEYED`] bytes before the container), the encoded
/// translation out. `ran` tells a miss from a hit.
struct Translate<F> {
    /// The converter's name: the translation or its quad mask variant.
    id: &'static str,
    translate: F,
    ran: AtomicBool,
}

impl<F: Fn(&[u8]) -> Result<HostShader, String> + Send + Sync> Converter for Translate<F> {
    fn id(&self) -> &'static str {
        self.id
    }
    fn version(&self) -> u32 {
        // Version 1 did not distinguish translations made for 32-lane hosts.
        2
    }
    fn convert(&self, input: &[u8]) -> anyhow::Result<Vec<u8>> {
        self.ran.store(true, Ordering::Relaxed);
        let shader = (self.translate)(&input[KEYED..]).map_err(anyhow::Error::msg)?;
        let _zone = larp_tracy::zone!("shader cache: encode");
        Ok(encode(&shader))
    }
}

/// The key's bytes before the container: the build, the host wave mode, the
/// diagnostics mark and the rules.
const KEYED: usize = 32 + 1 + 1 + 32;

/// `diagnostics`: whether this build's translation of the container is one a
/// build without the diagnostics feature does not make
/// (`larp_shader::emit::differs_by_diagnostics`). Only those entries are
/// kept apart: every other translation is the same in both builds, which
/// share them. `rules`: the digest of the rules by hash that apply to the
/// container's program (`larp_shader::emit::rules_for`).
#[allow(clippy::too_many_arguments)] // each part of the cache key, named
fn cached(
    cache: &Cache,
    id: &'static str,
    build: &[u8; 32],
    wave32: bool,
    diagnostics: bool,
    rules: &[u8; 32],
    container: &[u8],
    translate: impl Fn(&[u8]) -> Result<HostShader, String> + Send + Sync,
) -> Result<HostShader, String> {
    let input = [&build[..], &[u8::from(wave32)], &[u8::from(diagnostics)], &rules[..], container].concat();
    debug_assert_eq!(input.len(), KEYED + container.len());
    let converter = Translate {
        id,
        translate,
        ran: AtomicBool::new(false),
    };
    for _ in 0..2 {
        let path = cache
            .get_or_convert(&converter, &input)
            .map_err(|e| format!("{e:#}"))?;
        let read = {
            let _zone = larp_tracy::zone!("shader cache: read");
            std::fs::read(&path).ok().and_then(|b| decode(&b))
        };
        if let Some(shader) = read {
            let (counter, what) = if converter.ran.load(Ordering::Relaxed) {
                (&MISSES, "translated and cached")
            } else {
                (&HITS, "from the cache")
            };
            counter.fetch_add(1, Ordering::Relaxed);
            tracing::trace!(path = %path.display(), "shader cache: {what}");
            return Ok(shader);
        }
        tracing::debug!(path = %path.display(), "shader cache: entry unreadable, translated again");
        let _ = std::fs::remove_file(&path);
    }
    MISSES.fetch_add(1, Ordering::Relaxed);
    (converter.translate)(container)
}

const MAGIC: &[u8; 4] = b"VSH1";
const STAGES: [HwStage; 8] = [
    HwStage::Ls,
    HwStage::Hs,
    HwStage::Es,
    HwStage::Gs,
    HwStage::Vs,
    HwStage::Ps,
    HwStage::Ms,
    HwStage::Cs,
];

fn root_code(r: RootType) -> u32 {
    match r {
        RootType::Constants => 0,
        RootType::Descriptor => 1,
        RootType::Table => 2,
        RootType::ImmediateSampler => 3,
        RootType::ResourceHeap => 4,
        RootType::SamplerHeap => 5,
        RootType::Other(x) => 6 + x,
    }
}

fn root_type(code: u32) -> RootType {
    match code {
        0 => RootType::Constants,
        1 => RootType::Descriptor,
        2 => RootType::Table,
        3 => RootType::ImmediateSampler,
        4 => RootType::ResourceHeap,
        5 => RootType::SamplerHeap,
        x => RootType::Other(x - 6),
    }
}

/// Little-endian words and length-prefixed lists.
fn encode(s: &HostShader) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    let word = |out: &mut Vec<u8>, v: u32| out.extend(v.to_le_bytes());
    let stage = STAGES.iter().position(|&x| x == s.stage).unwrap_or(0) as u32;
    word(&mut out, stage);
    word(&mut out, s.dxil.len() as u32);
    out.extend(&s.dxil);
    word(&mut out, s.user_data.len() as u32);
    for u in &s.user_data {
        for v in [u.index, u32::from(u.slot), root_code(u.root), u.dword] {
            word(&mut out, v);
        }
    }
    word(&mut out, s.samplers.len() as u32);
    for sampler in &s.samplers {
        for &v in sampler {
            word(&mut out, v);
        }
    }
    word(&mut out, s.static_samplers.len() as u32);
    for t in &s.static_samplers {
        let [u, v, w] = t.address;
        let words = [
            t.filter,
            u,
            v,
            w,
            t.mip_lod_bias.to_bits(),
            t.max_anisotropy,
            t.comparison,
            t.border,
            t.min_lod.to_bits(),
            t.max_lod.to_bits(),
        ];
        for v in words {
            word(&mut out, v);
        }
    }
    for slots in [&s.root_cbvs, &s.root_srvs, &s.root_uavs] {
        word(&mut out, slots.len() as u32);
        out.extend(slots);
    }
    word(&mut out, s.root_indexed_views.len() as u32);
    for view in &s.root_indexed_views {
        for value in [
            u32::from(view.table_slot),
            u32::from(view.constant_slot),
            view.constant_dword,
            view.byte_offset,
            u32::from(view.shift),
        ] {
            word(&mut out, value);
        }
    }
    word(&mut out, s.half_views.len() as u32);
    for &(slot, dword) in &s.half_views {
        word(&mut out, u32::from(slot));
        word(&mut out, dword);
    }
    word(&mut out, s.half_accesses);
    for n in s.lds_meetings {
        word(&mut out, n);
    }
    word(&mut out, s.constant_reads.len() as u32);
    for &(slot, dword, end, computed) in &s.constant_reads {
        for value in [u32::from(slot), dword, end, computed] {
            word(&mut out, value);
        }
    }
    word(&mut out, s.slot_views.len() as u32);
    for &(slot, entry) in &s.slot_views {
        word(&mut out, u32::from(slot));
        word(&mut out, entry);
    }
    word(&mut out, s.const_roots.len() as u32);
    for r in &s.const_roots {
        for value in [u32::from(r.table), r.entry, u32::from(r.reg), r.max_bytes] {
            word(&mut out, value);
        }
    }
    word(&mut out, s.table_roots.len() as u32);
    out.extend(&s.table_roots);
    out
}

fn decode(bytes: &[u8]) -> Option<HostShader> {
    struct Reader<'a>(&'a [u8]);
    impl<'a> Reader<'a> {
        fn take(&mut self, n: usize) -> Option<&'a [u8]> {
            let (head, rest) = self.0.split_at_checked(n)?;
            self.0 = rest;
            Some(head)
        }
        fn word(&mut self) -> Option<u32> {
            Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
        }
        fn list(&mut self) -> Option<Vec<u8>> {
            let n = self.word()? as usize;
            Some(self.take(n)?.to_vec())
        }
    }
    let mut r = Reader(bytes);
    if r.take(4)? != MAGIC {
        return None;
    }
    let stage = *STAGES.get(r.word()? as usize)?;
    let dxil = r.list()?;
    let n = r.word()? as usize;
    let mut user_data = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        user_data.push(UserData {
            index: r.word()?,
            slot: u8::try_from(r.word()?).ok()?,
            root: root_type(r.word()?),
            dword: r.word()?,
        });
    }
    let n = r.word()? as usize;
    let mut samplers = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        samplers.push([r.word()?, r.word()?, r.word()?, r.word()?]);
    }
    let n = r.word()? as usize;
    let mut static_samplers = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        static_samplers.push(StaticSampler {
            filter: r.word()?,
            address: [r.word()?, r.word()?, r.word()?],
            mip_lod_bias: f32::from_bits(r.word()?),
            max_anisotropy: r.word()?,
            comparison: r.word()?,
            border: r.word()?,
            min_lod: f32::from_bits(r.word()?),
            max_lod: f32::from_bits(r.word()?),
        });
    }
    let root_cbvs = r.list()?;
    let root_srvs = r.list()?;
    let root_uavs = r.list()?;
    let n = r.word()? as usize;
    let mut root_indexed_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        root_indexed_views.push(RootIndexedView {
            table_slot: u8::try_from(r.word()?).ok()?,
            constant_slot: u8::try_from(r.word()?).ok()?,
            constant_dword: r.word()?,
            byte_offset: r.word()?,
            shift: u8::try_from(r.word()?).ok().filter(|&s| s < 32)?,
        });
    }
    let n = r.word()? as usize;
    let mut half_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        half_views.push((u8::try_from(r.word()?).ok()?, r.word()?));
    }
    let half_accesses = r.word()?;
    let lds_meetings = [r.word()?, r.word()?];
    let n = r.word()? as usize;
    let mut constant_reads = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        constant_reads.push((u8::try_from(r.word()?).ok()?, r.word()?, r.word()?, r.word()?));
    }
    let n = r.word()? as usize;
    let mut slot_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        slot_views.push((u8::try_from(r.word()?).ok()?, r.word()?));
    }
    let n = r.word()? as usize;
    let mut const_roots = Vec::with_capacity(n.min(larp_shader::emit::CONST_ROOTS_MAX));
    for _ in 0..n {
        const_roots.push(larp_shader::emit::ConstRoot {
            table: u8::try_from(r.word()?).ok()?,
            entry: r.word()?,
            reg: u8::try_from(r.word()?).ok()?,
            max_bytes: r.word()?,
        });
    }
    let table_roots = r.list()?;
    r.0.is_empty().then_some(HostShader {
        stage,
        dxil,
        user_data,
        samplers,
        static_samplers,
        root_cbvs,
        root_srvs,
        root_uavs,
        root_indexed_views,
        half_views,
        half_accesses,
        lds_meetings,
        constant_reads,
        slot_views,
        const_roots,
        table_roots,
    })
}

/// A pruned translation's key (`LARP_MESH_PRUNE_OUTPUTS`) is the build's key with the kept
/// outputs: never the plain one's, one of its own for each kept list, the same for the same.
#[cfg(test)]
#[test]
fn a_pruned_translations_key_is_its_kept_outputs() {
    use larp_shader::emit::MeshKeep;
    let build = [7u8; 32];
    let none = build_pruned(&build, &MeshKeep::default(), false);
    let some = build_pruned(&build, &MeshKeep::of([("TEXCOORD", 0), ("COLOR", 1)]), false);
    let same = build_pruned(&build, &MeshKeep::of([("color", 1), ("texcoord", 0)]), false);
    let other = build_pruned(&build, &MeshKeep::of([("TEXCOORD", 0)]), false);
    assert_ne!(none, build);
    assert_ne!(some, build);
    assert_ne!(none, some);
    assert_eq!(some, same);
    assert_ne!(some, other);
    assert_ne!(build_pruned(&[8u8; 32], &MeshKeep::default(), false), none);
    // (a pixel program's inputs kept: never a mesh program's entry of the same list)
    assert_ne!(build_pruned(&build, &MeshKeep::of([("TEXCOORD", 0)]), true), other);
}

#[cfg(test)]
#[path = "../../larp-shader/tests/page_boundaries/dispatch.rs"]
mod page_boundary;

#[cfg(test)]
#[test]
#[ignore = "requires D3D12 with shader model 6.6"]
fn page_boundary_shader_cache_replays_dispatch() {
    use larp_shader::emit::{self, host::Host};

    let host = Host::new().expect("D3D12 host");
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("larp-shader-boundary-{}-{unique}", std::process::id()));
    let cache = Cache::open(&dir).expect("create empty shader cache");
    let lookup = |cache: &Cache, container: &[u8], translate: fn(&[u8]) -> Result<HostShader, String>| {
        let build = build();
        cached(
            cache,
            "shader.dxil",
            build,
            emit::host_uses_wave32(),
            emit::differs_by_diagnostics(container),
            &emit::rules_for(container),
            container,
            translate,
        )
        .expect("load shader translation")
    };

    let before = counts();
    page_boundary::resident_boundary_load(&host, |container| {
        lookup(&cache, container, |bytes| emit::translate(bytes).map_err(|e| e.to_string()))
    });
    assert_eq!(counts(), (before.0, before.1 + 1), "cold dispatch must translate");

    let cache = Cache::open(&dir).expect("reopen populated shader cache");
    page_boundary::resident_boundary_load(&host, |container| {
        lookup(&cache, container, |_| panic!("disk cache did not serve the translation"))
    });
    assert_eq!(counts(), (before.0 + 1, before.1 + 1), "warm dispatch must load from disk");
    std::fs::remove_dir_all(dir).expect("remove test shader cache");
}

#[cfg(test)]
#[test]
fn the_key_differs_by_the_effective_no_live_quads() {
    let key = |effective: Option<&str>| {
        let mut hash = blake3::Hasher::new();
        key_no_live_quads(&mut hash, effective);
        *hash.finalize().as_bytes()
    };
    // NVIDIA and Intel, and AMD with `LARP_NO_LIVE_QUADS=0`: nothing taken.
    let off = key(None);
    // AMD's default, and `=1` on any card.
    let all = key(Some("all"));
    let list = key(Some("43fc2af1f70920f1,c10e7d95d8266d2a"));
    assert_ne!(off, all);
    assert_ne!(off, list);
    assert_ne!(all, list);
    assert_eq!(all, key(Some("all")));
}

/// `larp_shader::SWITCHES` as larp 1.4.1 kept it by hand, in its order: the list the shader
/// cache's key was made from before the registry.
#[cfg(test)]
#[rustfmt::skip]
const SWITCHES_1_4_1: &[&str] = &[
    "LARP_BARRIER_UAV",
    "LARP_BFE_NATIVE",
    "LARP_BVH_FENCES",
    "LARP_COLOUR_GUARD",
    "LARP_CVT_SATURATE",
    "LARP_DXIL_EXACT",
    "LARP_DXIL_OPT",
    "LARP_DXIL_SALT",
    "LARP_EXCHANGE_OPT",
    "LARP_EXEC_LOAD_SKIPS",
    "LARP_FAST_FP",
    "LARP_F16_HOST_ROUND",
    "LARP_F16_NATIVE",
    "LARP_FMA_SPLIT",
    "LARP_HEAP_FIRST_LANE",
    "LARP_HEAP_INDEX_GUARD",
    "LARP_I64_COMPARE_DWORDS",
    "LARP_INTERP_HIGH_HALF",
    "LARP_ISA_EXACT",
    "LARP_JOIN_EDGES",
    "LARP_LDS_ONE_HALF",
    "LARP_LEGACY_FINITE",
    "LARP_LEGACY_MUL",
    "LARP_LEGACY_NEUTRAL",
    "LARP_LOOP_EXIT",
    "LARP_LOOP_REPORT",
    "LARP_MAD64_CARRY_DWORDS",
    "LARP_MESH_EDGE_FLAGS",
    "LARP_MESH_EXACT",
    "LARP_MINMAX_NONZERO",
    "LARP_MOVREL_WATERFALL",
    "LARP_NAN_COUNT",
    "LARP_NAN_EXACT",
    "LARP_NAN_SCRUB",
    "LARP_NO_LIVE_QUADS",
    "LARP_NV_USER_ZERO",
    "LARP_RCP_ROUNDED",
    "LARP_RT_TMIN_BIAS",
    "LARP_RT_TMIN_CLAMP",
    "LARP_SHADER_D2",
    "LARP_SHADER_FLAGS_EXACT",
    "LARP_SHADER_LOOP_LIMIT",
    "LARP_SHADER_OPT",
    "LARP_SMEM_VEC",
    "LARP_TILED_GUARD",
    "LARP_TILE_ALLOC_PATCH",
    "LARP_TILE_BALANCE_CAP",
    "LARP_UNSPILL_FALLBACK",
    "LARP_VODKA_PASSES",
    "LARP_W32_DST_READS",
];

/// The registry's list is the old list, name for name and in its order, and the key made
/// from it is the key the old loop made, whatever the environment says.
#[cfg(test)]
#[test]
fn the_registry_keys_the_cache_as_the_hand_kept_list_did() {
    // Key switches added after 1.4.1 come after its list, in this order.
    const ADDED_SINCE_1_4_1: &[&str] = &[
        "LARP_BINDING_PLAN",
        "LARP_TABLE_WORDS",
        "LARP_SIGNATURE_VALID",
        "LARP_MESH_FOLD",
        "LARP_TILED_CB_LOCAL",
        "LARP_LMB_PASSES",
        "LARP_LMB_DOM_LOADS",
        "LARP_LMB_LOOP_READS",
        "LARP_LMB_SINK",
        "LARP_LMB_BOUNDED_LOOPS",
        "LARP_LMB_FLM3",
        "LARP_FMA_SPLIT_ONLY",
        "LARP_LMB_FLM3_CLASS",
        "LARP_LMB_GUARD_SELECTS",
        "LARP_SHIFTED_RAW",
        "LARP_NATIVE_RULES",
        "LARP_NATIVE_RT_SITES",
        "LARP_MESH_STRICT_TRI",
        "LARP_MERGE_TABLE_LOADS",
        "LARP_NATIVE_CLASS_TESTS",
        "LARP_AMD_KEEP_LATCHES",
        "LARP_LEGACY_SWEEP",
        "LARP_CS_CONST_ROOTS",
        "LARP_CS_TABLE_ROOTS",
        "LARP_GFX_TABLE_ROOTS",
        "LARP_LANE_PAIRS_LDS",
        "LARP_AMD_LIVE_QUADS",
        "LARP_GLC_COHERENT",
        "LARP_LAMP_SHADOW_UNPACK",
    ];
    // (the switches a plain twin's key leaves out are all among them)
    assert_eq!(&ADDED_SINCE_1_4_1[5..11], &larp_shader::emit::LMB_SWITCHES[..6]);
    assert!(larp_shader::emit::LMB_SWITCHES.iter().all(|s| ADDED_SINCE_1_4_1.contains(s)));
    assert_eq!(&larp_shader::SWITCHES[..SWITCHES_1_4_1.len()], SWITCHES_1_4_1);
    assert_eq!(&larp_shader::SWITCHES[SWITCHES_1_4_1.len()..], ADDED_SINCE_1_4_1);
    let environments: [&[(&str, &str)]; 6] = [
        &[],
        &[("LARP_LAMP_SHADOW_UNPACK", "1")],
        &[("LARP_SHADER_OPT", "0")],
        &[("LARP_FAST_FP", "1"), ("LARP_F16_NATIVE", " 1 "), ("LARP_LEGACY_MUL", "fast")],
        &[("LARP_NO_LIVE_QUADS", "all"), ("LARP_DXIL_SALT", ""), ("LARP_W32_DST_READS", "0"), ("LARP_BARRIER_UAV", "1")],
        &[("LARP_TILE_BALANCE_CAP", "64"), ("LARP_VODKA_PASSES", "a,b"), ("LARP_ANISO_16", "1")],
    ];
    for environment in environments {
        let value = |name: &str| environment.iter().find(|(n, _)| *n == name).map(|(_, v)| std::ffi::OsString::from(v));
        // The loop of 1.4.1, word for word, over its list.
        let mut old = blake3::Hasher::new();
        for name in SWITCHES_1_4_1.iter().chain(ADDED_SINCE_1_4_1) {
            old.update(name.as_bytes());
            old.update(b"=");
            if let Some(value) = value(name) {
                old.update(value.as_encoded_bytes());
            }
            old.update(&[0]);
        }
        let mut new = blake3::Hasher::new();
        key_switches(&mut new, &larp_shader::SWITCHES, value);
        assert_eq!(new.finalize(), old.finalize(), "{environment:?}");
    }
}

#[cfg(test)]
#[test]
fn lamp_reader_cache_key_requires_the_linear_atlas() {
    const READER: &str = "LARP_LAMP_SHADOW_UNPACK";
    let key = |env: &[(&str, &str)]| {
        let value = |name: &str| env.iter().find(|(n, _)| *n == name).map(|(_, v)| std::ffi::OsString::from(v));
        key_value(READER, None, value)
    };
    assert_eq!(key(&[]), None);
    assert_eq!(key(&[(READER, "0")]), None);
    assert_eq!(key(&[(READER, "1")]), Some("1".into()));
    assert_eq!(key(&[(READER, "on"), ("LARP_NATIVE_RULES", "all")]), Some("1".into()));
    for off in [("LARP_SHADOW_ATLAS_LAYOUT", "0"), ("LARP_LAMP_SHADOW_FIX", "off"),
                ("LARP_NATIVE_RULES", "none"), ("LARP_NATIVE_RULES", "96cc")] {
        assert_eq!(key(&[(READER, "1"), off]), None, "{off:?}");
    }
}

/// A plain twin's key (`LARP_TABLE_WORDS_LIVE`, `LARP_MESH_FOLD_LIVE`, `LARP_TILED_CB_LOCAL_LIVE`,
/// `LARP_LMB_PASSES_LIVE`) is the key of the same run without its switches, and not the run's own.
#[cfg(test)]
#[test]
fn a_twins_key_is_the_key_without_its_switches() {
    let key = |environment: &[(&str, &str)], unset: &[&str]| {
        let value = |name: &str| environment.iter().find(|(n, _)| *n == name).map(|(_, v)| std::ffi::OsString::from(v));
        let mut hash = blake3::Hasher::new();
        key_switches(&mut hash, &larp_shader::SWITCHES, |name| value_but(unset, name, |n| key_value(n, None, value)));
        hash.finalize()
    };
    let lmb: &[&str] = &larp_shader::emit::LMB_SWITCHES;
    // The switches on by default, turned off: the environment every twin's key is compared in
    // but for its own switches.
    const OFF: [(&str, &str); 8] = [
        ("LARP_LANE_PAIRS_LDS", "0"),
        ("LARP_CS_CONST_ROOTS", "0"),
        ("LARP_TILED_CB_LOCAL", "0"),
        ("LARP_LMB_FLM3", "0"),
        ("LARP_LMB_FLM3_CLASS", "0"),
        ("LARP_LMB_GUARD_SELECTS", "0"),
        ("LARP_SHIFTED_RAW", "0"),
        ("LARP_FMA_SPLIT_ONLY", "0"),
    ];
    let off = |more: &[(&'static str, &'static str)]| [&OFF[..], more].concat();
    // With nothing set: the twin's key is that of the run with the twin's switches `=0`, and
    // not the run's own, where its switches are on by default.
    assert_eq!(key(&[], &["LARP_TILED_CB_LOCAL"]), key(&[("LARP_TILED_CB_LOCAL", "0")], &[]));
    assert_ne!(key(&[], &["LARP_TILED_CB_LOCAL"]), key(&[], &[]));
    let lmb_off: &[(&str, &str)] = &[("LARP_LMB_FLM3", "off"), ("LARP_LMB_FLM3_CLASS", "0"), ("LARP_LMB_GUARD_SELECTS", "0")];
    assert_eq!(key(&[], lmb), key(lmb_off, &[]));
    assert_ne!(key(&[], lmb), key(&[], &[]));
    // Unset and `=1` are one key; `=0` is another, and it is the key the switch had unset
    // while it was off by default (nothing in the key).
    for (name, _) in OFF {
        assert_eq!(key(&[(name, "1")], &[]), key(&[], &[]), "{name}");
        assert_ne!(key(&[(name, "0")], &[]), key(&[], &[]), "{name}");
    }
    let raw = |environment: &[(&str, &str)]| {
        let mut hash = blake3::Hasher::new();
        key_switches(&mut hash, &larp_shader::SWITCHES, |name| environment.iter().find(|(n, _)| *n == name).map(|(_, v)| std::ffi::OsString::from(v)));
        hash.finalize()
    };
    assert_eq!(key(&OFF, &[]), raw(&[]));
    // (`LARP_MESH_FOLD` is keyed by its form in force, `the_fold_in_force_keys_the_cache`.)
    let sets: [(&[&str], &[(&str, &str)]); 5] = [
        (&["LARP_TABLE_WORDS"], &[("LARP_FAST_FP", "1"), ("LARP_TABLE_WORDS", "cs-free")]),
        (&["LARP_TILED_CB_LOCAL"], &[("LARP_FAST_FP", "1"), ("LARP_TILED_CB_LOCAL", "1")]),
        (lmb, &[("LARP_FAST_FP", "1"), ("LARP_LMB_PASSES", "all")]),
        (lmb, &[("LARP_FAST_FP", "1"), ("LARP_LMB_SINK", "1"), ("LARP_LMB_FLM3", "1")]),
        (lmb, &[("LARP_FAST_FP", "1"), ("LARP_LMB_FLM3", "1"), ("LARP_LMB_FLM3_CLASS", "1"), ("LARP_LMB_GUARD_SELECTS", "1")]),
    ];
    let without: &[(&str, &str)] = &[("LARP_FAST_FP", "1")];
    for (unset, with) in sets {
        let (with, without) = (off(with), off(without));
        // (a later entry of the same name is not read: `with`'s own come first)
        let with: Vec<_> = with.iter().rev().copied().collect();
        assert_eq!(key(&with, unset), key(&without, &[]));
        assert_eq!(key(&without, unset), key(&without, &[]));
        assert_ne!(key(&with, &[]), key(&without, &[]));
    }
}

/// `LARP_MESH_FOLD` is keyed by the form in force on the host, not by the environment: unset
/// on an NVIDIA card (folded) has another key than unset on Intel's, AMD's or an unknown card
/// and than `off` on NVIDIA's (plain, all one key: that of the plain twin); `1` is `dyn`.
#[cfg(test)]
#[test]
fn the_fold_in_force_keys_the_cache() {
    use larp_shader::emit::mesh_fold_for;
    let key = |asked: Option<&str>, vendor: u32, unset: &[&str]| {
        let value = |name: &str| (name == "LARP_MESH_FOLD").then_some(asked).flatten().map(std::ffi::OsString::from);
        let mut hash = blake3::Hasher::new();
        key_switches(&mut hash, &larp_shader::SWITCHES, |name| value_but(unset, name, |n| key_value(n, mesh_fold_for(asked, vendor), value)));
        hash.finalize()
    };
    let (nvidia, intel, amd) = (0x10DE, 0x8086, 0x1002);
    let folded = key(None, nvidia, &[]);
    let plain = key(None, intel, &[]);
    assert_ne!(folded, plain);
    for (asked, vendor) in [(None, amd), (None, 0), (Some("off"), nvidia), (Some("0"), nvidia), (Some("off"), intel)] {
        assert_eq!(key(asked, vendor, &[]), plain, "{asked:?} on {vendor:#x}");
    }
    // The plain twin of a folded program, on a card that folds by default and where asked.
    assert_eq!(key(None, nvidia, &["LARP_MESH_FOLD"]), plain);
    assert_eq!(key(Some("dyn"), intel, &["LARP_MESH_FOLD"]), plain);
    for (asked, vendor) in [(Some("dyn"), nvidia), (Some("1"), nvidia), (Some("dyn"), intel), (Some("1"), amd)] {
        assert_eq!(key(asked, vendor, &[]), folded, "{asked:?} on {vendor:#x}");
    }
    assert_ne!(key(Some("v1"), nvidia, &[]), folded);
    assert_ne!(key(Some("v1"), nvidia, &[]), plain);
}

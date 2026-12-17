//! `LARP_MESH_PRUNE_OUTPUTS=1` (off by default): a mesh pipeline runs its mesh program as
//! translated for its pixel program, without the arbitrary outputs that pixel program does not
//! read (`larp_shader::emit::mesh_prune`), and that pixel program without the inputs it declares
//! and does not read (D3D12 refuses a pixel input the mesh program does not write, read or
//! not). Made where a pipeline is made (`super::host::HostPipeline::build`), once for each
//! program and kept list (pairs that keep the same share it), from shader cache entries of their
//! own (`crate::shader_cache::host_shader_pruned`).
//!
//! Only for a mesh program whose translation is the only one its pipelines run: not a replaced
//! or native one, and none with a twin (`LARP_MESH_FOLD_LIVE`, `LARP_LMB_PASSES_LIVE`). Where
//! the pixel program cannot be translated anew (a replacement, a native program, one with a twin,
//! a quad mask variant's pipeline) the mesh program keeps what the pixel program declares (the
//! title's pixel programs declare all of it: then nothing changes). A pipeline the host refuses
//! so is made again with the plain programs (`HostPipeline::made`). Pruned translations live as
//! long as the process, as the programs' own do.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use super::{Shader, Translated};

/// `LARP_MESH_PRUNE_OUTPUTS` (read once).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| dilih_core::switch::on("LARP_MESH_PRUNE_OUTPUTS"))
}

/// A pair's pruned translations: the mesh program's, and the pixel program's where it is
/// pruned too.
#[derive(Clone, Copy)]
pub(crate) struct Pruned<'s> {
    pub(crate) mesh: (&'s Shader, &'static Translated),
    pub(crate) pixel: Option<(&'s Shader, &'static Translated)>,
}

impl Pruned<'_> {
    /// The translation it has for `s`, if any.
    pub(crate) fn of(&self, s: &Shader) -> Option<&'static Translated> {
        [Some(self.mesh), self.pixel].into_iter().flatten().find(|(p, _)| std::ptr::eq(*p, s)).map(|(_, t)| t)
    }
}

/// Each program's pruned translations by stage and kept list (`None`: it did not translate so).
type Made = HashMap<(String, &'static str, String), Option<&'static Translated>>;

static MADE: OnceLock<Mutex<Made>> = OnceLock::new();

/// Pairs said, so each (mesh, pixel) pair is logged once.
static SAID: OnceLock<Mutex<std::collections::HashSet<(String, String)>>> = OnceLock::new();

thread_local! {
    /// Pipelines on this thread are made without pruning (the retry of a refused one).
    static WITHOUT: Cell<bool> = const { Cell::new(false) };
    /// A pair was pruned on this thread since [`take_applied`].
    static APPLIED: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` (a pipeline's making) without pruning.
pub(crate) fn without<R>(f: impl FnOnce() -> R) -> R {
    let was = WITHOUT.replace(true);
    let r = f();
    WITHOUT.set(was);
    r
}

/// Whether a pair was pruned on this thread since the last call.
pub(crate) fn take_applied() -> bool {
    APPLIED.replace(false)
}

/// Whether the pixel program can be translated anew for a pair: its translation is the only
/// one its pipelines run.
fn pixel_plain(pixel: &Shader, quad: bool) -> bool {
    !quad
        && pixel.translated().is_some_and(|t| !t.replaced && !t.native)
        && pixel.unlmb_translated().is_none()
}

/// The pair's pruned translations for a pipeline of `mesh` and `pixel` (`None`: one without a
/// pixel stage; `quad`: a quad mask variant's pipeline, whose pixel stage is not pruned), or
/// `None` where nothing is left out, the switch is off, or the mesh program is not one this is
/// for.
pub(crate) fn for_pair<'s>(mesh: &'s Shader, pixel: Option<&'s Shader>, quad: bool) -> Option<Pruned<'s>> {
    if !on() || WITHOUT.get() || mesh.stage != "mesh" {
        return None;
    }
    let own = mesh.translated()?;
    if own.replaced || own.native || mesh.unfolded_translated().is_some() || mesh.unlmb_translated().is_some() {
        return None;
    }
    // What the pipeline's pixel stage runs: its translation or its replacement.
    let pixel_code = match pixel {
        Some(p) => Some(&p.translated()?.host.dxil[..]),
        None => None,
    };
    let by_reads = pixel.is_some_and(|p| pixel_plain(p, quad));
    let plan = match larp_shader::emit::mesh_prune(&mesh.container, pixel_code, by_reads) {
        Ok(plan) if plan.leaves_out() => plan,
        Ok(_) => return None,
        Err(e) => {
            tracing::debug!(mesh = %mesh.hash, error = %e, "mesh outputs pruned: not planned");
            return None;
        }
    };
    let t = made(mesh, "ms", &plan.keep);
    let p = match (pixel, &plan.pixel_keep) {
        (Some(p), Some(keep)) => made(p, "ps", keep).map(|t| (p, t)),
        _ => None,
    };
    // (the pixel program pruned where it must be, or the pair is not)
    let pruned = t.filter(|_| plan.pixel_keep.is_none() || p.is_some()).map(|t| Pruned { mesh: (mesh, t), pixel: p });
    let pair = (mesh.hash.clone(), pixel.map_or_else(|| "-".to_owned(), |p| p.hash.clone()));
    if SAID.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner()).insert(pair) {
        let pixel = pixel.map_or("-", |p| p.hash.as_str());
        tracing::info!(
            "mesh outputs pruned: {} {}->{} scalars, native={} (pixel {pixel}{}, per primitive {}->{}, {}->{} bytes, \
             native before {}{})",
            mesh.hash,
            plan.vertex_scalars.0,
            plan.vertex_scalars.1,
            plan.native.1,
            if plan.pixel_keep.is_some() { " pruned too" } else { "" },
            plan.primitive_scalars.0,
            plan.primitive_scalars.1,
            plan.bytes.0,
            plan.bytes.1,
            plan.native.0,
            if pruned.is_some() { "" } else { "; not translated so, the programs' own run" },
        );
    }
    APPLIED.set(APPLIED.get() || pruned.is_some());
    pruned
}

/// `s`'s translation keeping `keep` (`stage` "ms": its outputs; "ps": its inputs), made once
/// and leaked: kept for every pipeline with this kept list.
fn made(s: &Shader, stage: &'static str, keep: &larp_shader::emit::MeshKeep) -> Option<&'static Translated> {
    let key = (s.hash.clone(), stage, keep.key());
    let made = MADE.get_or_init(Default::default);
    if let Some(t) = made.lock().unwrap_or_else(|e| e.into_inner()).get(&key).copied() {
        return t;
    }
    // (made outside the lock: another thread making the same one makes it from the cache)
    let t = translate(s, stage, keep);
    *made.lock().unwrap_or_else(|e| e.into_inner()).entry(key).or_insert(t)
}

fn translate(s: &Shader, stage: &'static str, keep: &larp_shader::emit::MeshKeep) -> Option<&'static Translated> {
    let zone = larp_tracy::zone!("shader translation (mesh outputs pruned)", "{} {}", stage, s.hash);
    let pixel = stage == "ps";
    let done = super::translate_with(&s.container, |c| crate::shader_cache::host_shader_pruned(c, keep, pixel));
    drop(zone);
    match done {
        Ok(t) => {
            // (`larp precompile --validate`: counted with the other translations)
            super::precompile::validate::check(&t.host.dxil, false, || format!("{} {stage} pruned to {}", s.hash, keep.key()));
            Some(Box::leak(Box::new(t)))
        }
        Err(e) => {
            tracing::warn!(program = %s.hash, stage, error = %e, "mesh outputs pruned: does not translate so");
            None
        }
    }
}

/// `larp precompile --mesh-prune-count`: of the mesh programs the pipeline list in folder `dir`
/// names (`created-pipelines.bin`, `created-shaders.bin`), those whose outputs pass D3D12's
/// 32 KiB, and how many of them fit with the outputs their pipelines' pixel programs do not
/// declare left out. From the console containers alone (a replaced pixel program is counted by
/// the program it replaces); nothing is translated or made.
pub(crate) fn count(dir: &std::path::Path) -> Result<String, String> {
    use std::collections::BTreeMap;
    use std::fmt::Write;
    let (list, bytes) = super::created::read_from(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let containers = super::created::containers_of(&bytes);
    // Each mesh program: each pair's plan (the "before" sides are the program's own).
    // (and as if unread inputs were not declared either: `mesh_prune_by_reads`, an estimate)
    #[allow(clippy::type_complexity)]
    let mut meshes: BTreeMap<&str, Vec<(String, larp_shader::emit::MeshPrune, larp_shader::emit::MeshPrune)>> =
        BTreeMap::new();
    let (mut pairs, mut unread) = (std::collections::HashSet::new(), 0usize);
    for l in &list {
        let Some((_, mesh)) = l.shaders.iter().find(|(stage, _)| *stage == "mesh") else { continue };
        let pixel = l.shaders.iter().find(|(stage, _)| *stage == "pixel").map(|(_, h)| h.as_str());
        if !pairs.insert((mesh.as_str(), pixel)) {
            continue;
        }
        let Some(&mc) = containers.get(mesh) else {
            unread += 1;
            continue;
        };
        let pc = match pixel {
            Some(h) => match containers.get(h) {
                Some(&c) => Some(c),
                None => {
                    unread += 1;
                    continue;
                }
            },
            None => None,
        };
        match (larp_shader::emit::mesh_prune(mc, pc, false), larp_shader::emit::mesh_prune(mc, pc, true)) {
            (Ok(plan), Ok(by_reads)) => {
                meshes.entry(mesh.as_str()).or_default().push((pixel.unwrap_or("-").to_owned(), plan, by_reads));
            }
            _ => unread += 1,
        }
    }
    let over: Vec<_> = meshes.iter().filter(|(_, p)| p.first().is_some_and(|(_, x, _)| !x.native.0)).collect();
    let fit_pairs_reads: usize = over.iter().map(|(_, p)| p.iter().filter(|(_, _, r)| r.native.1).count()).sum();
    let every_reads = over.iter().filter(|(_, p)| p.iter().all(|(_, _, r)| r.native.1)).count();
    let pruned_pairs_reads: usize = meshes.values().map(|p| p.iter().filter(|(_, _, r)| r.leaves_out()).count()).sum();
    let over_pairs: usize = over.iter().map(|(_, p)| p.len()).sum();
    let fit_pairs: usize = over.iter().map(|(_, p)| p.iter().filter(|(_, x, _)| x.native.1).count()).sum();
    let every = over.iter().filter(|(_, p)| p.iter().all(|(_, x, _)| x.native.1)).count();
    let some = over.iter().filter(|(_, p)| p.iter().any(|(_, x, _)| x.native.1) && !p.iter().all(|(_, x, _)| x.native.1)).count();
    let pruned_pairs: usize = meshes.values().map(|p| p.iter().filter(|(_, x, _)| x.leaves_out()).count()).sum();
    let all_pairs: usize = meshes.values().map(Vec::len).sum();
    let mut out = String::new();
    let _ = writeln!(
        out,
        "mesh outputs pruned (offline, {}): {} mesh programs in {} pairs ({} pairs leave something out; {} not read); \
         past 32 KiB: {} programs in {} pairs; native after pruning: {} of those pairs, {} programs in every pair, {} in \
         some, {} in none; kept by reads (the switch, where the pixel program is a plain translation; its unread \
         inputs left out too): {} pairs leave something out, {} of the pairs past 32 KiB native, {} programs in \
         every pair",
        dir.display(),
        meshes.len(),
        all_pairs,
        pruned_pairs,
        unread,
        over.len(),
        over_pairs,
        fit_pairs,
        every,
        some,
        over.len() - every - some,
        pruned_pairs_reads,
        fit_pairs_reads,
        every_reads
    );
    for (mesh, plans) in &over {
        let alone = &plans[0].1;
        let after: Vec<u64> = plans.iter().map(|(_, x, _)| x.vertex_scalars.1).collect();
        let reads: Vec<u64> = plans.iter().map(|(_, _, r)| r.vertex_scalars.1).collect();
        let _ = writeln!(
            out,
            "  {mesh}: {} scalars a vertex (+{} a primitive), {} bytes; after: {}..{} scalars over {} pixel programs, \
             native in {}; by reads {}..{}, native in {}",
            alone.vertex_scalars.0,
            alone.primitive_scalars.0,
            alone.bytes.0,
            after.iter().min().copied().unwrap_or(0),
            after.iter().max().copied().unwrap_or(0),
            plans.len(),
            plans.iter().filter(|(_, x, _)| x.native.1).count(),
            reads.iter().min().copied().unwrap_or(0),
            reads.iter().max().copied().unwrap_or(0),
            plans.iter().filter(|(_, _, r)| r.native.1).count()
        );
    }
    // The pairs past 32 KiB kept by reads, translated so (both programs), given to the DXIL
    // validator and made as a pipeline on this card (`larp_shader::emit::host`).
    let mut validator = larp_shader::emit::validator::Validator::load(
        larp_shader::emit::validator::Validator::default_path().as_deref(),
    );
    let host = larp_shader::emit::host::Host::new();
    let (mut tried, mut translated, mut valid, mut made, mut fit) = (0, 0, 0, 0, 0);
    let mut first_error = None;
    let mut failed: BTreeMap<String, usize> = BTreeMap::new();
    for (mesh, plans) in &over {
        for (pixel, _, plan) in plans.iter() {
            let (Some(&mc), Some(&pc)) = (containers.get(**mesh), containers.get(pixel.as_str())) else { continue };
            tried += 1;
            let ms = larp_shader::emit::with_mesh_outputs_kept(&plan.keep, || larp_shader::emit::translate(mc));
            let ps = match &plan.pixel_keep {
                Some(keep) => larp_shader::emit::with_pixel_inputs_kept(keep, || larp_shader::emit::translate(pc)),
                None => larp_shader::emit::translate(pc),
            };
            let (ms, ps) = match (ms, ps) {
                (Ok(ms), Ok(ps)) => (ms, ps),
                (ms, ps) => {
                    let why = |r: Result<_, larp_shader::ShaderError>| r.err().map_or_else(|| "ok".to_owned(), |e| e.to_string());
                    *failed.entry(format!("mesh: {}; pixel: {}", why(ms.map(drop)), why(ps.map(drop)))).or_insert(0) += 1;
                    continue;
                }
            };
            translated += 1;
            if let Ok(v) = &mut validator {
                let checked = [&ms, &ps].iter().try_for_each(|s| v.validate(&mut s.dxil.clone()));
                match checked {
                    Ok(_) => valid += 1,
                    Err(e) => {
                        first_error.get_or_insert_with(|| format!("{mesh} with {pixel}: {e}"));
                    }
                }
            }
            fit += usize::from(plan.native.1);
            if let Ok(h) = &host {
                match h.mesh_pipeline(&ms, &ps) {
                    Ok(_) => made += 1,
                    Err(e) => {
                        first_error.get_or_insert_with(|| format!("{mesh} with {pixel}: pipeline: {e}"));
                    }
                }
            }
        }
    }
    let _ = writeln!(
        out,
        "  checked kept by reads: {tried} pairs past 32 KiB, {translated} translated so, {fit} within 32 KiB, {valid} \
         validated ({}), {made} made as pipelines ({}){}",
        if validator.is_ok() { "dxil.dll" } else { "no validator" },
        if host.is_ok() { "this card" } else { "no card" },
        first_error.map_or_else(String::new, |e| format!("; first error: {e}"))
    );
    for (why, n) in &failed {
        let _ = writeln!(out, "    {n:>4} not translated so: {why}");
    }
    Ok(out)
}

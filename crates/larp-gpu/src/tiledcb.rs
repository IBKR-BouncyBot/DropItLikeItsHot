//! `LARP_TILED_CB_LOCAL_LIVE` (live; on by default): the in-run arms of `LARP_TILED_CB_LOCAL`
//! (`larp_shader::emit::tiled_cb_local`, read at start, off by default since 1.5 RC2, #438: the two tiled cascade shadow programs
//! it names run as local 32-lane waves). With the switch on and twins asked for ([`twins`]:
//! the live switch set in the environment, or named by the live file at start), the pipeline
//! of each of the two is made twice, also with the program as a run with the switch off
//! translates it (the same bytes and cache entry), and a bind takes one of the two: the local
//! one, or (`0`) the plain twin. Each has its own stages and plan. Otherwise (a player's run,
//! a default precompile) only the one in force is made, and every bind takes it.
//!
//! As `crate::meshfold` does for `LARP_MESH_FOLD_LIVE`: pipelines and pipeline sets are
//! counted by arm and said under the live switches' target at the first frame with a pair,
//! at every change of arm and at the end of a precompile.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Whether a bind of a pipeline of the two programs runs the local form, or (`0`) its plain twin.
#[inline]
pub(crate) fn live_on() -> bool {
    static ENV: OnceLock<bool> = OnceLock::new();
    let env = || dilih_core::env::var("LARP_TILED_CB_LOCAL_LIVE").ok().and_then(|v| larp_core::live::word(&v)) != Some(0);
    larp_core::live::TILED_CB_LOCAL_LIVE.on_or(|| *ENV.get_or_init(env))
}

/// Whether plain twins are made at all (`larp_core::live::twins`; read once).
pub(crate) fn twins() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::live::twins(&larp_core::live::TILED_CB_LOCAL_LIVE))
}

/// Pipelines made with a twin, and without one ([`pair`]).
static PAIRS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// Pipeline sets of a pair's plain twin, and of the local one ([`bound`]).
static BOUND: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The host pipelines of one of the two programs, from `make(local)`: the one the run makes,
/// and its plain twin. The twin first: what the last one made leaves for its caller (its
/// blob's name) is the first's, as without a twin. No twin without the pipeline.
pub(crate) fn pair<P>(mut make: impl FnMut(bool) -> Option<P>) -> (Option<P>, Option<P>) {
    let twin = make(false);
    let made = make(true);
    if made.is_some() {
        let pairs = &PAIRS[usize::from(twin.is_none())];
        if pairs.fetch_add(1, Relaxed) == 0 && twin.is_none() {
            tracing::warn!("tiled CB local: a pipeline's plain twin could not be made; LARP_TILED_CB_LOCAL_LIVE=0 leaves such pipelines local");
        }
    }
    let twin = if made.is_some() { twin } else { None };
    (made, twin)
}

/// A host pipeline of a pair was set on a list: the local one, or its twin.
#[inline]
pub(crate) fn bound(local: bool) {
    BOUND[usize::from(local)].fetch_add(1, Relaxed);
}

/// Pipelines made with a twin, and without one (the twin was refused); pipeline sets of the
/// twins and of the local ones, since the start.
fn counts() -> [u64; 4] {
    [PAIRS[0].load(Relaxed), PAIRS[1].load(Relaxed), BOUND[0].load(Relaxed), BOUND[1].load(Relaxed)]
}

/// At a frame boundary, after the live switches' (`larp_core::live::frame`): says [`counts`]
/// at the first frame with a pair and whenever the arm has changed since the last frame.
#[inline]
pub(crate) fn frame() {
    // (0, 1: the arm last said; 2: none yet)
    static SAID: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(2);
    if PAIRS[0].load(Relaxed) != 0 {
        let on = u8::from(live_on());
        if SAID.swap(on, Relaxed) != on {
            report();
        }
    }
}

/// Says [`counts`], where a pipeline of the two programs was made (under the live switches'
/// target, which the minimal log keeps once the world runs).
pub(crate) fn report() {
    let [pairs, twinless, plain, local] = counts();
    if pairs + twinless > 0 {
        tracing::info!(
            target: "larp_core::live",
            pairs,
            twinless,
            binds_plain = plain,
            binds_local = local,
            now = if live_on() { "local" } else { "plain" },
            "tiled CB local (LARP_TILED_CB_LOCAL_LIVE): pipelines made with a plain twin, without one; pipeline sets by arm since the start; the arm binds take now"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both pipelines are asked for, the twin first; no twin without the pipeline; a refused
    /// twin is counted apart; sets are counted by arm.
    #[test]
    fn a_local_pipeline_is_made_with_its_plain_twin_and_counted_by_arm() {
        let before = counts();
        let mut asked = Vec::new();
        let made = pair(|local| {
            asked.push(local);
            Some(local)
        });
        assert_eq!((made, asked), ((Some(true), Some(false)), vec![false, true]));
        assert_eq!(pair(|local| local.then_some(())), (Some(()), None));
        assert_eq!(pair(|local| (!local).then_some(())), (None, None));
        bound(true);
        bound(true);
        bound(false);
        let after = counts();
        assert_eq!([after[0] - before[0], after[1] - before[1], after[2] - before[2], after[3] - before[3]], [1, 1, 1, 2]);
    }
}

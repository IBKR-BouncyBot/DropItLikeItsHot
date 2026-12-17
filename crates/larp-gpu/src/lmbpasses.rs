//! `LARP_LMB_PASSES_LIVE` (live; on by default): the in-run arms of the translator passes
//! ported from larp-more-better v0.4.1 (`LARP_LMB_PASSES` and each pass's own switch, read
//! at start: `larp_shader::emit::lmb_passes`; two are on by default). With any of them on and twins asked for
//! ([`twins`]: the switch set in the environment, or named by the live file at start), a pipeline with a
//! program (compute or graphics) whose translation the passes changed is made twice, also
//! with each such program as a run with those passes off translates it (the same bytes
//! and cache entry), and a bind takes one of the two: the one with the passes, or (`0`)
//! the plain twin. Each has its own stages and plan.
//!
//! As `descriptor::words` does for `LARP_TABLE_WORDS_LIVE`: pipelines and pipeline sets are
//! counted by arm and said under the live switches' target at the first frame with a pair,
//! at every change of arm and at the end of a precompile. Both pipelines of a pair stay
//! resident: `pairs` is the number of extra pipelines the twins cost.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Whether a bind of a pipeline with a program the passes changed runs it, or (`0`) its
/// plain twin.
#[inline]
pub(crate) fn live_on() -> bool {
    static ENV: OnceLock<bool> = OnceLock::new();
    let env = || dilih_core::env::var("LARP_LMB_PASSES_LIVE").ok().and_then(|v| larp_core::live::word(&v)) != Some(0);
    larp_core::live::LMB_PASSES_LIVE.on_or(|| *ENV.get_or_init(env))
}

/// Whether plain twins are made at all (`larp_core::live::twins`; read once).
pub(crate) fn twins() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::live::twins(&larp_core::live::LMB_PASSES_LIVE))
}

/// Pipelines made with a twin, and without one ([`pair`]).
static PAIRS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// Pipeline sets of a pair's plain twin, and of the one with the passes ([`bound`]).
static BOUND: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The host pipelines of programs the passes changed, from `make(passes)`: the one the run
/// makes, and its plain twin. The twin first: what the last one made leaves for its caller
/// (its blob's name) is the first's, as without a twin. No twin without the pipeline.
pub(crate) fn pair<P>(mut make: impl FnMut(bool) -> Option<P>) -> (Option<P>, Option<P>) {
    let twin = make(false);
    let made = make(true);
    if made.is_some() {
        let pairs = &PAIRS[usize::from(twin.is_none())];
        if pairs.fetch_add(1, Relaxed) == 0 && twin.is_none() {
            tracing::warn!("lmb passes: a pipeline's plain twin could not be made; LARP_LMB_PASSES_LIVE=0 leaves such pipelines with the passes");
        }
    }
    let twin = if made.is_some() { twin } else { None };
    (made, twin)
}

/// A host pipeline of a pair was set on a list: the one with the passes, or its twin.
#[inline]
pub(crate) fn bound(passes: bool) {
    BOUND[usize::from(passes)].fetch_add(1, Relaxed);
}

/// Pipelines made with a twin, and without one (the twin was refused); pipeline sets of the
/// twins and of the ones with the passes, since the start.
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

/// Says [`counts`], where a pipeline has a program the passes changed (under the live
/// switches' target, which the minimal log keeps once the world runs).
pub(crate) fn report() {
    let [pairs, twinless, plain, passes] = counts();
    if pairs + twinless > 0 {
        tracing::info!(
            target: "larp_core::live",
            pairs,
            twinless,
            binds_plain = plain,
            binds_passes = passes,
            extra_pipelines = pairs,
            now = if live_on() { "passes" } else { "plain" },
            "lmb passes (LARP_LMB_PASSES_LIVE): pipelines made with a plain twin, without one; pipeline sets by arm since the start; the pipelines the twins add (both of a pair stay resident); the arm binds take now"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both pipelines are asked for, the twin first; no twin without the pipeline; a refused
    /// twin is counted apart; sets are counted by arm.
    #[test]
    fn a_changed_pipeline_is_made_with_its_plain_twin_and_counted_by_arm() {
        let before = counts();
        let mut asked = Vec::new();
        let made = pair(|passes| {
            asked.push(passes);
            Some(passes)
        });
        assert_eq!((made, asked), ((Some(true), Some(false)), vec![false, true]));
        assert_eq!(pair(|passes| passes.then_some(())), (Some(()), None));
        assert_eq!(pair(|passes| (!passes).then_some(())), (None, None));
        bound(true);
        bound(true);
        bound(false);
        let after = counts();
        assert_eq!([after[0] - before[0], after[1] - before[1], after[2] - before[2], after[3] - before[3]], [1, 1, 1, 2]);
    }
}

//! `LARP_CUTSCENE_PIPELINES` (on by default, `=0` off): a shipped list of
//! title pipelines made at their creation and kept for the whole run, so a
//! cutscene finds them made. Without it a cutscene's characters, their
//! shadows and hair are made at their first draw: the draw is skipped
//! while a worker loads the pipeline (`make::ready`, `LARP_COMPILE_ASYNC`),
//! for a frame or a few with a blob on disk and for seconds without one
//! (a first session). In the owner's and the harness's runs half of the
//! first uses not made ahead were such pipelines (2026-12-10: 206 of 412),
//! with no place the chunks knew them in: they go where the characters go,
//! not where the player stands.
//!
//! The list is keys alone, one a line (`key why`, `#` comments), the key a
//! title pipeline has across runs (`make::key_of`): no byte of the title is
//! in it, but it is made from play of the game, so it lives outside the
//! repository as the Atlas tables do (docs/asset-policy.md):
//! `cutscene-pipelines.txt` in the folder `LARP_ATLAS_DIR` names at build
//! time, built into the program compressed, and for this exe only (game
//! build 1.0.2.1, `chunks::atlas_title_fits`). A `cutscene-pipelines.txt`
//! in the pipeline cache folder is read in its place (a new list tried
//! without a rebuild). `scripts/cutscene-pipelines.ps1` makes the list from
//! the runs' key lists (`created`: used, and first asked while a cinematic
//! ran, `crate::place::cinematic`) and the Atlas's key dump (`keydump`).
//!
//! Each listed key is queued when the title creates its pipeline
//! (`make::queue`), with the used ones, chunks or not: at a start with a
//! list, while the menu is held; at a first start, while the title waits for
//! its render phases (`make::wait_until_all_made`), compiled if no blob is on
//! disk. It is kept once made, and the chunks count it general (never
//! released nor dropped for room, `chunks::with_general`).

use std::collections::HashSet;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// The list's file, beside the Atlas tables (build) or the pipeline blobs (a trial).
pub(crate) const FILE: &str = "cutscene-pipelines.txt";

/// The list built into the program (packed as the Atlas tables are; empty if built without).
static EMBEDDED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/cutscene.bin"));
/// The built-in list's date.
const EMBEDDED_BUILT: &str = env!("LARP_CUTSCENE_BUILT");

/// `LARP_CUTSCENE_PIPELINES`: on unless `0`.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch(std::env::var("LARP_CUTSCENE_PIPELINES").ok().as_deref()))
}

fn switch(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

/// The keys of a list's text: the first word of each line that is a key
/// (32 hex digits, as `make::key_of` writes them); `#` comments and blank
/// lines passed over.
pub(crate) fn parse(text: &str) -> HashSet<String> {
    text.lines()
        .map(|line| line.split('#').next().unwrap_or(""))
        .filter_map(|line| line.split_ascii_whitespace().next())
        .filter(|word| is_key(word))
        .map(str::to_ascii_lowercase)
        .collect()
}

fn is_key(word: &str) -> bool {
    word.len() == 32 && word.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Where the list came from.
#[derive(Debug, PartialEq)]
enum Source {
    Folder,
    Embedded,
}

/// The list's text: the cache folder's file if there is one, else the
/// built-in list's if the program has one and the running exe is its own.
fn text(folder: Option<String>, title_fits: bool, embedded: impl FnOnce() -> Option<String>) -> Option<(Source, String)> {
    if let Some(t) = folder {
        return Some((Source::Folder, t));
    }
    if !title_fits {
        return None;
    }
    embedded().map(|t| (Source::Embedded, t))
}

/// The built-in list's text, if any.
fn embedded() -> Option<String> {
    if EMBEDDED.is_empty() {
        return None;
    }
    let unpacked = super::chunks::atlas_unpack(EMBEDDED);
    if unpacked.is_none() {
        tracing::warn!("cutscene pipelines: the built-in list does not unpack");
    }
    unpacked.map(|(list, _)| list)
}

/// The listed keys, read once (`None`: off, or no list for this exe).
pub(crate) fn keys() -> Option<&'static HashSet<String>> {
    static KEYS: OnceLock<Option<HashSet<String>>> = OnceLock::new();
    KEYS.get_or_init(|| {
        if !on() {
            tracing::info!("cutscene pipelines: off (LARP_CUTSCENE_PIPELINES=0)");
            return None;
        }
        let folder = super::blobs::dir().and_then(|d| std::fs::read_to_string(d.join(FILE)).ok());
        let fits = super::chunks::atlas_title_fits();
        let Some((source, text)) = text(folder, fits, embedded) else {
            if EMBEDDED.is_empty() {
                tracing::info!("cutscene pipelines: none (this build has no list built in, and the cache folder none)");
            } else {
                tracing::info!(
                    "cutscene pipelines: none (the built-in list is for game build 1.0.2.1 only, not this exe)"
                );
            }
            return None;
        };
        let keys = parse(&text);
        tracing::info!(
            keys = keys.len(),
            source = ?source,
            built = EMBEDDED_BUILT,
            "cutscene pipelines: made at their creation and kept (LARP_CUTSCENE_PIPELINES)"
        );
        (!keys.is_empty()).then_some(keys)
    })
    .as_ref()
}

/// For `larp precompile` (no title runs there, so no exe to check): the
/// list's keys, the cache folder's or the built-in one's, ranked with the
/// used ones (a key no listed pipeline has does nothing there). Empty when off.
pub(crate) fn keys_for_precompile() -> HashSet<String> {
    if !on() {
        return HashSet::new();
    }
    let folder = super::blobs::dir().and_then(|d| std::fs::read_to_string(d.join(FILE)).ok());
    text(folder, true, embedded).map_or_else(HashSet::new, |(_, t)| parse(&t))
}

/// Whether the pipeline with `key` is on the list.
pub(crate) fn contains(key: &str) -> bool {
    keys().is_some_and(|k| k.contains(key))
}

/// First uses of listed pipelines: made by then, and not.
static FIRST: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// A draw or dispatch asked for the pipeline with `key` for the first time in
/// the run (`make::ready`); `made` whether it was made by then. While a
/// cinematic runs it is written down for the capture
/// (`created::note_cinematic`) and counted for the cinematic's line.
pub(crate) fn first_ask(key: &str, made: bool) {
    if crate::place::cinematic() {
        super::created::note_cinematic(key);
        crate::place::note_first_use(made);
    }
    if contains(key) {
        FIRST[usize::from(!made)].fetch_add(1, Relaxed);
    }
}

/// For the chunks' report: listed keys, first uses of them made by then and not.
pub(crate) fn counts() -> (usize, u64, u64) {
    (keys().map_or(0, HashSet::len), FIRST[0].load(Relaxed), FIRST[1].load(Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "00112233445566778899aabbccddeeff";
    const B: &str = "ffeeddccbbaa99887766554433221100";

    #[test]
    fn parses_keys_and_passes_over_the_rest() {
        let text = format!("# a comment\n{A} seed\n\n  {B}  character # why\nnot-a-key\n{A}\n0123\n");
        let keys = parse(&text);
        assert_eq!(keys.len(), 2);
        assert!(keys.contains(A) && keys.contains(B));
        // Upper case is the same key.
        assert!(parse(&A.to_ascii_uppercase()).contains(A));
        // 33 digits is no key.
        assert!(parse(&format!("{A}0")).is_empty());
    }

    #[test]
    fn on_unless_zero() {
        assert!(switch(None));
        assert!(switch(Some("1")));
        assert!(!switch(Some(" 0 ")));
    }

    #[test]
    fn the_folder_wins_and_the_built_in_list_needs_its_exe() {
        let built = || Some("built".to_owned());
        assert_eq!(text(Some("mine".into()), false, built), Some((Source::Folder, "mine".into())));
        assert_eq!(text(None, true, built), Some((Source::Embedded, "built".into())));
        assert_eq!(text(None, false, built), None);
        assert_eq!(text(None, true, || None), None);
    }
}

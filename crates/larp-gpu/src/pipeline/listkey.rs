//! `LARP_CACHE_LISTS_ON_UPDATE=trim` (off by default): the pipeline lists
//! after a translator change (a larp update, or a switch that changes the
//! translation).
//!
//! The lists beside the blob folders (`created-pipelines.bin` and
//! `created-shaders.bin`: the title's creations and their shaders'
//! containers; `used-pipelines.txt` and `quad-pipelines.txt`; the chunks'
//! `chunk-*.txt`) name the title's pipelines by the title's own bytes
//! (`make::key_of`), not by a translation: they hold for every translator,
//! and a new one replays them (`make::listed`, `super::precompile`). What
//! does not hold after a translator change is the stamp (`precompiled.txt`):
//! its `mode all` says every listed pipeline has its blob, and a blob is named
//! by the translated code (`blobs::name`), so only the pipelines whose
//! translation came out the same have theirs.
//!
//! Unset (or `keep`), as before: the first `larp precompile --if-needed` after
//! the change makes every listed pipeline (some 90,000 with their quad mask
//! variants; cold where the translation changed: about 20 minutes on 32
//! threads when every one did), and in play the chunks make any listed one
//! ahead while the old stamp says `mode all`.
//!
//! `trim`: every list is kept, and
//! - a `larp precompile --if-needed` with lists there whose stamp is not of
//!   this translator (none, or of another key), or whose lists were last
//!   checked for another ([`RECORD`]), makes what `--used-only` makes: the
//!   used pipelines, their quad mask variants and every compute pipeline, what
//!   the game's start holds for and what play draws (some 10,000). Its stamp
//!   says `mode used`, so the next `--if-needed` makes the rest; one cut short
//!   goes on where it stopped. Without `--if-needed` (Advanced's Prepare
//!   shaders button) it makes all, as asked;
//! - in the game the stamp's `mode all` is believed (`precompile::covers_all`,
//!   the chunks' making ahead of pipelines not used before) only when it is of
//!   this translator and this blob folder;
//! - the translator the lists were last checked for is written to [`RECORD`]
//!   (by the run and by a whole precompile), and a change is said in one line.

use std::path::Path;
use std::sync::OnceLock;

/// The switch.
pub(crate) const SWITCH: &str = "LARP_CACHE_LISTS_ON_UPDATE";

/// Beside the lists: the translator they were last checked for
/// (`translation <key>`), and the larp version that checked.
pub(super) const RECORD: &str = "lists-key.txt";

/// `LARP_CACHE_LISTS_ON_UPDATE` as read: `Some(true)` `trim`, `Some(false)`
/// unset, `keep`, `0` or `off`; `None` a value it does not know.
fn parse(value: Option<&str>) -> Option<bool> {
    match value.map(str::trim) {
        None | Some("" | "keep" | "0" | "off") => Some(false),
        Some("trim") => Some(true),
        Some(_) => None,
    }
}

/// Whether the switch is set at all (`keep` too): the timing lines of a
/// test (`make::playstat`).
pub(crate) fn set() -> bool {
    dilih_core::env::var(SWITCH).is_ok_and(|v| !v.trim().is_empty())
}

/// Whether `trim` is asked for (read once; an unknown value is said once and
/// taken as unset).
pub(crate) fn trim() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let value = dilih_core::env::var(SWITCH).ok();
        parse(value.as_deref()).unwrap_or_else(|| {
            tracing::warn!(value = value.as_deref().unwrap_or_default(), "{SWITCH}: not trim or keep; kept as before");
            false
        })
    })
}

/// The value of the line `name value` of a stamp or record.
pub(super) fn field<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(' ')).map(str::trim)
}

/// The translator the lists were last checked or made for: the record's,
/// else the stamp's (`None`: neither says), and which said it.
fn lists_key<'a>(record: Option<&'a str>, stamp: Option<&'a str>) -> Option<(&'a str, &'static str)> {
    record
        .and_then(|r| field(r, "translation"))
        .map(|k| (k, RECORD))
        .or_else(|| stamp.and_then(|s| field(s, "translation")).map(|k| (k, "precompiled.txt")))
}

/// Whether a `--if-needed` precompile makes the used ones first ([`trim`]):
/// with `lists` there, the stamp not of `key` (none, or another), or the
/// record of another.
pub(super) fn used_first(stamp: Option<&str>, record: Option<&str>, key: &str, lists: bool) -> bool {
    let stamp_other = stamp.and_then(|s| field(s, "translation")) != Some(key);
    let record_other = record.and_then(|r| field(r, "translation")).is_some_and(|r| r != key);
    lists && (stamp_other || record_other)
}

/// Whether a stamp is of the translator `key` and the blob folder `folder`
/// (under [`trim`], only such a stamp's `mode all` is believed).
pub(super) fn stamp_current(stamp: &str, key: &str, folder: Option<&str>) -> bool {
    field(stamp, "translation") == Some(key) && folder.is_some_and(|f| field(stamp, "blobs") == Some(f))
}

/// The record's text for `key`.
fn record_text(key: &str) -> String {
    format!("translation {key}\nlarp {}\n", env!("CARGO_PKG_VERSION"))
}

/// Writes the record: the lists in `dir` checked for `key`.
pub(super) fn write_record(dir: &Path, key: &str) {
    if let Err(e) = std::fs::write(dir.join(RECORD), record_text(key)) {
        tracing::warn!(error = %e, "pipeline lists: {RECORD} not written");
    }
}

/// The record in `dir`, if there is one.
pub(super) fn read_record(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join(RECORD)).ok()
}

/// The first 16 digits of a key, for the lines.
fn short(key: &str) -> &str {
    &key[..key.len().min(16)]
}

/// What the lists hold, for the lines: creations listed, used keys, keys a
/// draw asked a quad mask variant of.
#[derive(Clone, Copy, Debug)]
pub(super) struct Counts {
    pub(super) listed: usize,
    pub(super) used: usize,
    pub(super) quad: usize,
}

/// The run's side, under [`trim`], once the lists are read (`make::listed`):
/// says in one line whether they were written for another translator than
/// this run's, and what is done with them, and records this one.
pub(super) fn at_run(counts: Counts) {
    if !trim() {
        return;
    }
    let Some(dir) = super::blobs::dir() else { return };
    let key = crate::shader_cache::key_hex();
    let record = read_record(dir);
    let stamp = std::fs::read_to_string(dir.join(super::precompile::STAMP)).ok();
    if let Some(line) = run_line(lists_key(record.as_deref(), stamp.as_deref()), &key, stamp.as_deref(), counts) {
        tracing::info!("{line}");
    }
    write_record(dir, &key);
}

/// [`at_run`]'s line; `None` when the lists are of this translator (or there are none).
fn run_line(before: Option<(&str, &'static str)>, key: &str, stamp: Option<&str>, c: Counts) -> Option<String> {
    if c.listed == 0 {
        return None;
    }
    let from = match before {
        Some((old, _)) if old == key => return None,
        Some((old, by)) => format!("written for translator {} ({by})", short(old)),
        None => "of a translator not recorded".to_owned(),
    };
    let stamp_all = stamp.is_some_and(|s| s.lines().any(|l| l.trim() == "mode all"));
    Some(format!(
        "pipeline lists: {from}, this run's is {} ({SWITCH}=trim): every list kept ({} listed, {} used, {} quad-asked); \
         made at the start as always (compute and the used ones' variants), cold where a translation changed; {}",
        short(key),
        c.listed,
        c.used,
        c.quad,
        if stamp_all {
            "the old stamp's 'every pipeline made' is not believed: the chunks make ahead only the used ones"
        } else {
            "no stamp says every pipeline is made"
        }
    ))
}

/// The precompile's line when it makes the used ones first ([`used_first`]).
pub(super) fn precompile_line(stamp: Option<&str>, record: Option<&str>, key: &str, c: Counts, made: usize) -> String {
    let from = match lists_key(record, stamp) {
        Some((old, by)) => format!("written for translator {} ({by})", short(old)),
        None => "not yet precompiled for any translator".to_owned(),
    };
    format!(
        "precompile: pipeline lists {from}, this one is {} ({SWITCH}=trim): every list kept ({} listed, {} used, \
         {} quad-asked); this precompile makes the used ones and every compute pipeline ({made} of the list), \
         the next one the rest",
        short(key),
        c.listed,
        c.used,
        c.quad
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const K1: &str = "aaaaaaaaaaaaaaaa1111";
    const K2: &str = "bbbbbbbbbbbbbbbb2222";

    fn stamp(key: &str, folder: &str, mode: &str) -> String {
        format!("translation {key}\nlarp 1 2\nfiles f\nblobs {folder}\nlisted 10\nused 2\nquad 1\nmode {mode}\n")
    }

    #[test]
    fn the_switch_reads() {
        assert_eq!(parse(None), Some(false));
        assert_eq!(parse(Some("keep")), Some(false));
        assert_eq!(parse(Some(" trim ")), Some(true));
        assert_eq!(parse(Some("0")), Some(false));
        assert_eq!(parse(Some("drop")), None);
    }

    #[test]
    fn fields_read() {
        let s = stamp(K1, "blobs-x", "all");
        assert_eq!(field(&s, "translation"), Some(K1));
        assert_eq!(field(&s, "blobs"), Some("blobs-x"));
        assert_eq!(field(&s, "listed"), Some("10"));
        assert_eq!(field(&s, "nothing"), None);
        // A line whose name only begins with the field's is not it.
        assert_eq!(field("translationx k\n", "translation"), None);
    }

    #[test]
    fn the_used_ones_first_after_a_translator_change() {
        let old = stamp(K1, "b", "all");
        let record = record_text(K1);
        // Same translator: as before.
        assert!(!used_first(Some(&old), Some(&record), K1, true));
        assert!(!used_first(Some(&old), None, K1, true));
        // Another translator, by the stamp or by the record.
        assert!(used_first(Some(&old), None, K2, true));
        assert!(used_first(Some(&stamp(K2, "b", "used")), Some(&record), K2, true));
        // No stamp yet, lists of the game's runs: the used ones first too.
        assert!(used_first(None, None, K2, true));
        // No lists: nothing to make first.
        assert!(!used_first(None, None, K2, false));
        // The used-only precompile of this translator done: the next one makes the rest.
        assert!(!used_first(Some(&stamp(K2, "b", "used")), Some(&record_text(K2)), K2, true));
    }

    #[test]
    fn a_stamp_of_another_translator_or_folder_is_not_current() {
        let s = stamp(K1, "blobs-a", "all");
        assert!(stamp_current(&s, K1, Some("blobs-a")));
        assert!(!stamp_current(&s, K2, Some("blobs-a")));
        assert!(!stamp_current(&s, K1, Some("blobs-b")));
        assert!(!stamp_current(&s, K1, None));
    }

    #[test]
    fn the_record_wins_over_the_stamp() {
        let s = stamp(K1, "b", "all");
        let r = record_text(K2);
        assert_eq!(lists_key(Some(&r), Some(&s)), Some((K2, RECORD)));
        assert_eq!(lists_key(None, Some(&s)), Some((K1, "precompiled.txt")));
        assert_eq!(lists_key(None, None), None);
    }

    #[test]
    fn the_run_says_a_change_once_and_nothing_otherwise() {
        let c = Counts { listed: 88_757, used: 4_566, quad: 547 };
        let s = stamp(K1, "b", "all");
        assert_eq!(run_line(Some((K2, RECORD)), K2, Some(&s), c), None, "the lists are of this translator");
        assert_eq!(run_line(None, K2, None, Counts { listed: 0, ..c }), None, "no lists");
        let line = run_line(Some((K1, "precompiled.txt")), K2, Some(&s), c).unwrap();
        assert!(line.contains("written for translator aaaaaaaaaaaaaaaa (precompiled.txt)"), "{line}");
        assert!(line.contains("this run's is bbbbbbbbbbbbbbbb"), "{line}");
        assert!(line.contains("88757 listed, 4566 used, 547 quad-asked"), "{line}");
        assert!(line.contains("not believed"), "{line}");
        let unknown = run_line(None, K2, None, c).unwrap();
        assert!(unknown.contains("not recorded") && unknown.contains("no stamp"), "{unknown}");
    }

    #[test]
    fn the_precompile_line_says_what_it_makes() {
        let c = Counts { listed: 100, used: 10, quad: 3 };
        let line = precompile_line(Some(&stamp(K1, "b", "all")), None, K2, c, 40);
        assert!(line.contains("written for translator aaaaaaaaaaaaaaaa"), "{line}");
        assert!(line.contains("(40 of the list)"), "{line}");
        assert!(precompile_line(None, None, K2, c, 40).contains("not yet precompiled"));
    }
}

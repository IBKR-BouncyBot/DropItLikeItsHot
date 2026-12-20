//! Host-resolved table words (`LARP_TABLE_WORDS`, off by default; `larp_shader::emit::binding`,
//! `dilih_abi::binding`): at a bind, each word of the stage's binding plan gets the word the
//! table's list holds for its entry, so the program need not read the list for it.
//!
//! [`fill`] is the whole of it, a function of the plan and of where the bind put the lists:
//! what a recorder of the dilih backend will call too. A word is resolved only where the
//! program's own list read is sure to land on the same list word (`resolve`: one list of the
//! table, on a dword, the entry inside it, and the table's row value as sent is that list's);
//! anything else gets `unresolved`, with which a guarded program reads its list as before.
//!
//! `LARP_TABLE_WORDS_VERIFY=1` (host only, no new translation): every resolved word is also
//! found the way the program's list read finds it (from the row value sent, by address) and
//! compared. That checks the host's resolution, not that the program reads the dword the host
//! filled, so there are two more checks:
//!
//! - [`consistent`], at every pipeline made (a precompile makes them all): what [`fill`]
//!   writes for the program's kept plan is exactly its word records, each with its entry's
//!   word, inside the root constants the pipeline's root signature gives it.
//! - `LARP_TABLE_WORDS=cs-verify` / `cs-free-verify` (a translation of its own): the program
//!   itself compares each word with the list word it would have read, on the card, and counts
//!   the differences in a buffer of ours ([`gpu`], its root UAV `SLOT_WORD_COUNTS`). The host's
//!   verify is on with it.
//!
//! The counts are said every 5 s of play ([`presented`]; the minimal log keeps the line) and
//! at exit, so a run that is killed has said them. Gate: `verify checked` above 0, `differed`
//! 0, `words differing on the card` 0, `inconsistent` 0.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use dilih_abi::binding::{BindingPlan, ListPlace, TableWord, list_read, resolve, row_value};
use larp_shader::emit::binding::{SLOT_WORD_COUNTS, USER_TABLE_WORD, WORD_COUNTS, count_slot, table_words, words_verify};
use larp_shader::emit::HostShader;
use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

/// Per stage bound with words: stages, words placed, words left unresolved (fallbacks), words
/// checked by verify, words that differed, stages left out (a replaced program); stages bound
/// whose program verifies on the card; pipeline stages with words checked by [`consistent`],
/// and those found inconsistent.
static COUNTED: crate::cpuports::Sharded<9> = crate::cpuports::Sharded::new();

/// What one [`fill`] did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Filled {
    pub placed: u64,
    pub fallback: u64,
    pub checked: u64,
    pub differed: u64,
}

/// Whether `LARP_TABLE_WORDS_VERIFY=1`, or the programs verify on the card (asked once).
pub(crate) fn verify() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| dilih_core::switch::on("LARP_TABLE_WORDS_VERIFY") || words_verify())
}

/// Whether a bind fills, of the `dwords` root constants of a stage translated as `host`,
/// exactly the dwords its word records name, each with the word of its record's entry: the
/// plan the host keeps ([`HostShader::binding_plan`]) run through [`fill`] over one made-up
/// list a table, against the records the translator emitted. Why not, otherwise.
pub(crate) fn consistent(host: &HostShader, dwords: u32) -> Result<(), String> {
    let plan = host.binding_plan();
    let lists: Vec<ListPlace> =
        // (2^16 words each, 2^20 bytes apart: no list reaches the next)
        plan.tables.iter().enumerate().map(|(i, r)| ListPlace { table: r.table, byte: (i as u64 + 1) << 20, len: 1 << 16 }).collect();
    let mut values: Vec<u32> = (0..dwords).map(|i| 0x5a5a_0000 | i).collect();
    for (r, l) in plan.tables.iter().zip(&lists) {
        let row = values.get_mut(r.user as usize).ok_or_else(|| format!("the row of table {} is past the root constants", r.table))?;
        *row = row_value(l.byte).unwrap_or(0);
    }
    let sent = values.clone();
    let word = |list: usize, entry: u32| 0x0100_0000 | (list as u32) << 16 | entry;
    let filled = fill(&plan, &lists, |list, entry| Some(word(list, entry)), TableWord::UNRESOLVED.0, true, &mut values);
    let records: Vec<_> = host.user_data.iter().filter(|u| u.root == larp_shader::RootType::Other(USER_TABLE_WORD)).collect();
    for u in &records {
        let want = lists.iter().position(|l| l.table == u.slot).map(|list| word(list, u.dword));
        let got = values.get(u.index as usize).copied();
        if want.is_none() || got != want {
            return Err(format!("user-data dword {} (table {} entry {}) is filled with {got:x?}, its word is {want:x?}", u.index, u.slot, u.dword));
        }
    }
    if let Some(i) = (0..values.len()).find(|&i| values[i] != sent[i] && !records.iter().any(|u| u.index as usize == i)) {
        return Err(format!("user-data dword {i} is no word's and is filled"));
    }
    let all = records.len() as u64;
    if (filled.placed, filled.fallback, filled.checked, filled.differed) != (all, 0, all, 0) {
        return Err(format!("{all} words: {filled:?}"));
    }
    Ok(())
}

/// The programs seen that verify on the card: hash and counter ([`count_slot`]).
static VERIFYING: Mutex<Vec<(String, u32)>> = Mutex::new(Vec::new());

/// A pipeline's stage `hash` is made with the translation `host` and `dwords` root constants:
/// [`consistent`] counted (and said where it fails), and a program that verifies on the card
/// noted for the report.
pub(crate) fn pipeline_stage(hash: &str, host: &HostShader, dwords: u32) {
    if host.root_uavs.contains(&SLOT_WORD_COUNTS)
        && let Ok(h) = u64::from_str_radix(hash, 16)
    {
        let mut seen = VERIFYING.lock().unwrap_or_else(|e| e.into_inner());
        if !seen.iter().any(|p| p.0 == hash) {
            seen.push((hash.to_owned(), count_slot(h)));
        }
    }
    if !host.user_data.iter().any(|u| u.root == larp_shader::RootType::Other(USER_TABLE_WORD)) {
        return;
    }
    said_at_exit();
    COUNTED.add(7, 1);
    if let Err(why) = consistent(host, dwords) {
        COUNTED.add(8, 1);
        tracing::warn!(hash, "table words: a program's plan is not what a bind fills: {why}");
    }
}

struct Counts {
    _buffer: ID3D12Resource,
    gpu: u64,
    data: *const u32,
}
// SAFETY: a mapped buffer that lives as long as the process; read with volatile loads.
unsafe impl Send for Counts {}
// SAFETY: as above.
unsafe impl Sync for Counts {}

fn counts() -> Option<&'static Counts> {
    static MADE: OnceLock<Option<Counts>> = OnceLock::new();
    MADE.get_or_init(|| {
        let host = crate::host::host()?;
        let (buffer, data) = host.shared_buffer(crate::hostmem::Pool::Diagnostics, u64::from(WORD_COUNTS) * 4)?;
        // SAFETY: the mapping of a buffer of that many bytes.
        unsafe { std::ptr::write_bytes(data, 0, WORD_COUNTS as usize * 4) };
        // SAFETY: a live buffer.
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        Some(Counts { _buffer: buffer, gpu, data: data.cast() })
    })
    .as_ref()
}

/// The counters' address for the root UAV of a program that verifies on the card, counted as
/// bound; `None` (the dispatch is dropped) when the buffer could not be made.
pub(crate) fn gpu() -> Option<u64> {
    let c = counts()?;
    COUNTED.add(6, 1);
    Some(c.gpu)
}

/// The card's counters: the words its programs found different from their list words, and
/// the programs whose own counter is not 0 (programs can share one).
fn on_the_card() -> (u32, Vec<String>) {
    let Some(c) = counts().filter(|_| COUNTED.sum(6) != 0) else { return (0, Vec::new()) };
    // SAFETY: the mapping holds WORD_COUNTS dwords; the card adds to them meanwhile.
    let read = |k: u32| unsafe { c.data.add((k % WORD_COUNTS) as usize).read_volatile() };
    let seen = VERIFYING.lock().unwrap_or_else(|e| e.into_inner());
    (read(0), seen.iter().filter(|p| read(p.1) != 0).map(|p| format!("{}={}", p.0, read(p.1))).collect())
}

/// Counts a presented frame's time: every 5 s, with `LARP_TABLE_WORDS` set, the line.
pub(crate) fn presented() {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    if table_words().is_none() {
        return;
    }
    let now = std::time::Instant::now();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|l| now.duration_since(l).as_secs_f32() < 5.0) {
        return;
    }
    if last.replace(now).is_some() {
        line("5 s");
    }
}

/// `LARP_TABLE_WORDS_LIVE` (live, `larp_core::live`; on by default): whether a bind of a
/// compute pipeline whose program has table words runs it, or (`0`) its twin translated as
/// without `LARP_TABLE_WORDS`. For in-run A/B arms of `LARP_TABLE_WORDS`, which says at start
/// what is made.
#[inline]
pub(crate) fn live_on() -> bool {
    static ENV: OnceLock<bool> = OnceLock::new();
    let env = || dilih_core::switch::on("LARP_TABLE_WORDS_LIVE");
    larp_core::live::TABLE_WORDS_LIVE.on_or(|| *ENV.get_or_init(env))
}

/// Whether twins without words are made at all (`larp_core::live::twins`; read once): else a
/// program with words has the one pipeline, and every bind takes it.
pub(crate) fn twins() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::live::twins(&larp_core::live::TABLE_WORDS_LIVE))
}

/// Compute pipelines made with a twin, and without one ([`pair`]).
static PAIRS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// Dispatch binds (pipeline sets) of a pair's twin, and of the one with words ([`bound`]).
static BOUND: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The host pipelines of a compute program with table words, from `make(words)`: the one the
/// run makes, and its twin made as without `LARP_TABLE_WORDS`. The twin first: what the last
/// one made leaves for its caller (its blob's name) is the first's, as without a twin. No
/// twin without the pipeline.
pub(crate) fn pair<P>(mut make: impl FnMut(bool) -> Option<P>) -> (Option<P>, Option<P>) {
    let twin = make(false);
    let made = make(true);
    if made.is_some() {
        let pairs = &PAIRS[usize::from(twin.is_none())];
        if pairs.fetch_add(1, Relaxed) == 0 && twin.is_none() {
            tracing::warn!("table words: a pipeline's twin without them could not be made; LARP_TABLE_WORDS_LIVE=0 leaves such pipelines with their words");
        }
    }
    let twin = if made.is_some() { twin } else { None };
    (made, twin)
}

/// A host pipeline of a pair was set on a list: the one with words, or its twin.
#[inline]
pub(crate) fn bound(words: bool) {
    BOUND[usize::from(words)].fetch_add(1, Relaxed);
}

/// Pipelines made with a twin, and without one (the twin was refused); dispatch binds of the
/// twins and of the ones with words, since the start.
fn live_counts() -> [u64; 4] {
    [PAIRS[0].load(Relaxed), PAIRS[1].load(Relaxed), BOUND[0].load(Relaxed), BOUND[1].load(Relaxed)]
}

/// At a frame boundary, after the live switches' (`larp_core::live::frame`): says
/// [`live_counts`] at the first frame with a pair and whenever the arm has changed since the
/// last frame, so the log shows each arm's binds (the other arm's count stands still).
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

/// Says [`live_counts`], where a pipeline has table words (under the live switches' target,
/// which the minimal log keeps once the world runs).
pub(crate) fn report() {
    let [pairs, twinless, plain, words] = live_counts();
    if pairs + twinless > 0 {
        tracing::info!(
            target: "larp_core::live",
            pairs,
            twinless,
            binds_plain = plain,
            binds_words = words,
            now = if live_on() { "words" } else { "plain" },
            "table words (LARP_TABLE_WORDS_LIVE): compute pipelines made with a twin, without one; dispatch binds by arm since the start; the arm binds take now"
        );
    }
}

fn said_at_exit() {
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| crate::stall::on_exit(|| line("exit")));
}

/// Sets each word of `plan` in `values`, the stage's user data as it is about to be sent
/// (table rows already in): the word of its entry in the table's list among `lists`
/// (`word_at`: the word of an entry of a list), else `unresolved`. `verify`: also compared with
/// what the program's list read would load.
pub(crate) fn fill(
    plan: &BindingPlan,
    lists: &[ListPlace],
    word_at: impl Fn(usize, u32) -> Option<u32>,
    unresolved: u32,
    verify: bool,
    values: &mut [u32],
) -> Filled {
    let mut out = Filled::default();
    for w in &plan.words.words {
        let row = plan.tables.iter().find(|r| r.table == w.table).and_then(|r| values.get(r.user as usize).copied());
        let word = resolve(lists, w.table, w.entry)
            .filter(|&(list, _)| row.is_some() && row == row_value(lists[list].byte))
            .and_then(|(list, entry)| word_at(list, entry));
        if verify && let (Some(word), Some(row)) = (word, row) {
            out.checked += 1;
            let read = list_read(lists, row, w.entry).and_then(|(list, entry)| word_at(list, entry));
            out.differed += u64::from(read != Some(word));
        }
        match word {
            Some(_) => out.placed += 1,
            None => out.fallback += 1,
        }
        if let Some(v) = values.get_mut(w.user as usize) {
            *v = word.unwrap_or(unresolved);
        }
    }
    out
}

/// Counts a stage bound with words ([`fill`]'s result), or one left out (`None`).
pub(crate) fn count(filled: Option<Filled>) {
    said_at_exit();
    let Some(f) = filled else {
        COUNTED.add(5, 1);
        return;
    };
    for (i, n) in [1, f.placed, f.fallback, f.checked, f.differed].into_iter().enumerate() {
        if n != 0 {
            COUNTED.add(i, n);
        }
    }
    if f.differed != 0 {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!("table words: a resolved word is not the one the program's list read loads (verify; said once)");
        });
    }
}

/// The counts since the start (`at`: "5 s", "exit", "the end of a precompile").
pub(crate) fn line(at: &str) {
    let n = |i: usize| COUNTED.sum(i);
    let t = larp_shader::emit::binding::translation_counts();
    let (differing, programs) = on_the_card();
    let said = format!(
        "table words (LARP_TABLE_WORDS), since the start, at {at}: compute stages bound={} words placed={} fallback={} \
         excluded stages (replaced program)={} verify checked={} differed={}; on the card (-verify): stages bound={} \
         words differing on the card={} [{}]; pipeline stages with words checked against a bind's fill={} \
         inconsistent={} (translated here: programs with words={} words={} fixed entries left on their list read={} \
         loads left on their list read, address not the row's={}; programs without: spilled user data={} lane \
         pairs={} no room in the root signature={} no fixed entry={} not lowered with words={})",
        n(0),
        n(1),
        n(2),
        n(5),
        n(3),
        n(4),
        n(6),
        differing,
        programs.join(" "),
        n(7),
        n(8),
        t.programs,
        t.words,
        t.left,
        t.unproven,
        t.excluded[0],
        t.excluded[1],
        t.excluded[2],
        t.excluded[3],
        t.excluded[4],
    );
    if n(4) != 0 || differing != 0 || n(8) != 0 {
        tracing::warn!("{said}");
    } else {
        tracing::info!("{said}");
    }
}

#[cfg(test)]
mod tests {
    use dilih_abi::binding::{TableRow, WordBlock, WordPlace};

    use super::*;

    /// Table 3 (row in dword 0, words in dwords 2 and 3 for entries 0 and 2) and table 5 (row
    /// in dword 1, word in dword 4 for entry 1).
    fn plan() -> BindingPlan {
        BindingPlan {
            tables: vec![TableRow { table: 3, user: 0 }, TableRow { table: 5, user: 1 }],
            words: WordBlock {
                words: vec![
                    WordPlace { user: 2, table: 3, entry: 0 },
                    WordPlace { user: 3, table: 3, entry: 2 },
                    WordPlace { user: 4, table: 5, entry: 1 },
                ],
            },
            ..Default::default()
        }
    }

    const LISTS: [ListPlace; 2] = [ListPlace { table: 3, byte: 64, len: 3 }, ListPlace { table: 5, byte: 76, len: 2 }];
    const WORDS: [[u32; 3]; 2] = [[10, 11, 12], [20, 21, 0]];
    const NONE: u32 = TableWord::UNRESOLVED.0;

    fn word_at(list: usize, entry: u32) -> Option<u32> {
        WORDS[list].get(entry as usize).copied()
    }

    /// Both pipelines are asked for, the twin first; no twin without the pipeline; a refused
    /// twin is counted apart.
    #[test]
    fn a_pipeline_with_words_is_made_with_its_plain_twin() {
        let before = live_counts();
        let mut asked = Vec::new();
        let made = pair(|words| {
            asked.push(words);
            Some(words)
        });
        assert_eq!((made, asked), ((Some(true), Some(false)), vec![false, true]));
        assert_eq!(pair(|words| words.then_some(())), (Some(()), None));
        assert_eq!(pair(|words| (!words).then_some(())), (None, None));
        let after = live_counts();
        assert_eq!((after[0] - before[0], after[1] - before[1]), (1, 1));
    }

    #[test]
    fn dispatch_binds_are_counted_by_arm() {
        let before = live_counts();
        bound(true);
        bound(true);
        bound(false);
        let after = live_counts();
        assert_eq!((after[2] - before[2], after[3] - before[3]), (1, 2));
    }

    /// A bind takes the arm the live switch names, the one with words unless it says 0.
    #[test]
    fn binds_follow_the_live_switch() {
        use larp_core::live;
        let env = live_on();
        for (value, on) in [(Some(0), false), (Some(1), true), (Some(0), false), (None, env)] {
            live::force(&live::TABLE_WORDS_LIVE, value);
            assert_eq!(live_on(), on, "{value:?}");
        }
    }

    #[test]
    fn words_are_the_lists_words_at_their_entries() {
        let mut values = [64 * 8, 76 * 8, 0, 0, 0, 7];
        let f = fill(&plan(), &LISTS, word_at, NONE, true, &mut values);
        assert_eq!(values, [64 * 8, 76 * 8, 10, 12, 21, 7]);
        assert_eq!(f, Filled { placed: 3, fallback: 0, checked: 3, differed: 0 });
        // without verify nothing is checked
        let f = fill(&plan(), &LISTS, word_at, NONE, false, &mut values);
        assert_eq!(f, Filled { placed: 3, ..Default::default() });
    }

    #[test]
    fn what_the_host_cannot_resolve_is_left_to_the_programs_list_read() {
        // table 5's row value is not its list's (the stage read no list for it): its word
        // falls back; so does an entry past table 3's list
        let mut plan = plan();
        plan.words.words[1].entry = 3;
        let mut values = [64 * 8, 0x1234, 0, 0, 0];
        let f = fill(&plan, &LISTS, word_at, NONE, true, &mut values);
        assert_eq!(values, [64 * 8, 0x1234, 10, NONE, NONE]);
        assert_eq!(f, Filled { placed: 1, fallback: 2, checked: 1, differed: 0 });
        // no lists at all (a stage whose lists were not made), and the null word of the
        // unguarded read
        let mut values = [64 * 8, 76 * 8, 0, 0, 0];
        let f = fill(&plan, &[], word_at, 99, true, &mut values);
        assert_eq!(values, [64 * 8, 76 * 8, 99, 99, 99]);
        assert_eq!(f, Filled { fallback: 3, ..Default::default() });
    }

    #[test]
    fn verify_counts_a_word_the_list_read_would_not_load() {
        // The list's own words differ by the way they are found: by address the read finds
        // another word than the resolution took (a list that moved after it was resolved).
        let moved = |list: usize, entry: u32| if list == 1 { Some(77) } else { word_at(list, entry) };
        let by_table = std::cell::Cell::new(true);
        let lying = |list: usize, entry: u32| {
            // first asked by the resolution, then by the verify read
            if list == 1 && by_table.replace(false) { Some(21) } else { moved(list, entry) }
        };
        let mut plan = plan();
        plan.words.words.drain(..2);
        let mut values = [64 * 8, 76 * 8, 0, 0, 0];
        let f = fill(&plan, &LISTS, lying, NONE, true, &mut values);
        assert_eq!(f, Filled { placed: 1, fallback: 0, checked: 1, differed: 1 });
        assert_eq!(values[4], 21);
    }

    /// A translation as kept: tables 0 and 1 with their rows in dwords 4 and 5, the words of
    /// table 1's entries 2 and 0 in dwords 8 and 9.
    fn kept(records: &[(u32, u8, larp_shader::RootType, u32)]) -> HostShader {
        HostShader {
            stage: larp_shader::HwStage::Cs,
            dxil: Vec::new(),
            user_data: records.iter().map(|&(index, slot, root, dword)| larp_shader::emit::UserData { index, slot, root, dword }).collect(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0; 2],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
            const_roots: Vec::new(),
            table_roots: Vec::new(),
        }
    }

    #[test]
    fn a_kept_plan_is_checked_against_what_a_bind_fills() {
        use larp_shader::RootType::{Other, Table};
        const WORD: larp_shader::RootType = Other(USER_TABLE_WORD);
        let good = [(4, 0, Table, 0), (5, 1, Table, 0), (8, 1, WORD, 2), (9, 1, WORD, 0)];
        assert_eq!(consistent(&kept(&good), 12), Ok(()));
        // (words of two tables: the made-up lists must not reach into each other)
        let two = [(4, 0, Table, 0), (5, 1, Table, 0), (8, 1, WORD, 2), (9, 0, WORD, 40), (10, 1, WORD, 0), (11, 0, WORD, 7)];
        assert_eq!(consistent(&kept(&two), 12), Ok(()));
        // the root signature gives fewer root constants than the words need
        assert!(consistent(&kept(&good), 8).is_err());
        // a word of a table whose row the program does not read: the host could not resolve it
        // at any bind (an unguarded program would read the null view everywhere)
        let no_row = [(4, 0, Table, 0), (8, 1, WORD, 2)];
        assert!(consistent(&kept(&no_row), 12).unwrap_err().contains("table 1"));
        // a program without words has nothing to check
        assert_eq!(consistent(&kept(&good[..2]), 8), Ok(()));
    }
}

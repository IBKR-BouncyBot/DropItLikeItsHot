//! The binding plan of a program (`dilih_abi::binding`), made before it is lowered, and the
//! two switches around it. Off by default: unset, every translation is byte for byte as before.
//!
//! - `LARP_BINDING_PLAN=1`: the lowering takes where a descriptor's word comes from (a
//!   table's list, the view heap, the sampler heap) and whether user data is read at
//!   `row + zero` from the plan, not from the layout as it goes. The bytes do not change.
//! - `LARP_TABLE_WORDS=cs`: a compute program's views at fixed table entries take their list
//!   word from a user-data dword the host resolves at each bind ([`USER_TABLE_WORD`]), after
//!   every dword the program reads without them; where the host could not resolve it
//!   (`TableWord::UNRESOLVED`) the program reads the table's list as before. `cs-free`: the
//!   program takes the word untested (the host then gives the null view where it has none).
//!   Either reads the plan. The words are read once, where the program begins
//!   (`lower/words.rs`), and a load takes its word only where its address is seen to be the
//!   table's row plus the entry's place; any other load reads its list as before.
//! - `LARP_TABLE_WORDS=cs-verify` / `cs-free-verify`: the same program, which also reads each
//!   word's list word where it begins and, where the two differ, adds to counters the host
//!   binds at root UAV [`SLOT_WORD_COUNTS`] and reports. A translation of its own, for a
//!   verify lap; programs lowered as lane pairs get no words in it.
//! - `LARP_TABLE_WORDS_LIVE` (live, host only): with `LARP_TABLE_WORDS` set, the host also
//!   makes each program with words as without the switch ([`without_words`]) and a bind takes
//!   one of the two.
//!
//! Only this file decides what is planned; `dilih-abi` holds the types (it is not among the
//! sources the shader cache keys on, so nothing there may change what is emitted).

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use dilih_abi::binding::{Access, BindingPlan, Computed, RootLayout, Source, TableRow, ViewKind, WordBlock, WordPlace, WordRead};

use super::lower::Parts;
use super::{HostShader, UserData};
use crate::gfx10::{Fields, NULL, Operand};
use crate::native::{HwStage, RootType};
use crate::resource::{self, Address, Role, Site};

/// `RootType::Other` code of a user-data dword the host sets to the list word of entry `dword`
/// of the table at root parameter `slot`, or to `TableWord::UNRESOLVED`.
/// (0x10b is the mesh and pixel word of the port/soggy-words branch.)
pub const USER_TABLE_WORD: u32 = 0x10c;

/// Words a program gets at most.
pub const WORDS_MAX: usize = 32;

/// The root UAV (`u246 space1`) of a program translated with `LARP_TABLE_WORDS=..-verify`:
/// [`WORD_COUNTS`] dwords the host makes. Dword 0 counts every word a thread found different
/// from its list word, dword [`count_slot`] the same for the one program.
pub const SLOT_WORD_COUNTS: u8 = 246;
/// Dwords of the counters at [`SLOT_WORD_COUNTS`].
pub const WORD_COUNTS: u32 = 1 << 12;

/// The dword among the counters of the program with hash `hash` (from 1 on; programs can
/// share one).
pub fn count_slot(hash: u64) -> u32 {
    1 + (hash % u64::from(WORD_COUNTS - 1)) as u32
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread: `LARP_BINDING_PLAN` and `LARP_TABLE_WORDS`.
    pub(super) static TEST_PLAN_READ: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    pub(super) static TEST_TABLE_WORDS: std::cell::Cell<Option<Option<WordRead>>> = const { std::cell::Cell::new(None) };
    /// For tests on this thread, with [`TEST_TABLE_WORDS`]: the `-verify` forms.
    pub(super) static TEST_WORDS_VERIFY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// How the words are read, and whether the program verifies them (`-verify`).
fn parse_words(value: Option<&str>) -> Option<(WordRead, bool)> {
    let value = value?.trim().to_ascii_lowercase();
    let (form, verify) = value.strip_suffix("-verify").map_or((value.as_str(), false), |form| (form, true));
    match form {
        "cs" => Some((WordRead::Guarded, verify)),
        "cs-free" => Some((WordRead::Free, verify)),
        _ => None,
    }
}

thread_local! {
    /// Inside [`without_words`] on this thread.
    static WORDS_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `f` with `LARP_TABLE_WORDS` read as unset on this thread: a translation made inside is
/// byte for byte the one of a run without the switch (the plain twin of a program with
/// words, `LARP_TABLE_WORDS_LIVE`).
pub fn without_words<R>(f: impl FnOnce() -> R) -> R {
    let was = WORDS_OFF.replace(true);
    let r = f();
    WORDS_OFF.set(was);
    r
}

fn words_switch() -> Option<(WordRead, bool)> {
    if WORDS_OFF.get() {
        return None;
    }
    #[cfg(test)]
    if let Some(m) = TEST_TABLE_WORDS.get() {
        return m.map(|read| (read, TEST_WORDS_VERIFY.get()));
    }
    static SET: OnceLock<Option<(WordRead, bool)>> = OnceLock::new();
    *SET.get_or_init(|| parse_words(dilih_core::env::var("LARP_TABLE_WORDS").ok().as_deref()))
}

/// `LARP_TABLE_WORDS`: how compute programs read their table words, if they do. The same at
/// translation and at the host's bind.
pub fn table_words() -> Option<WordRead> {
    words_switch().map(|w| w.0)
}

/// `LARP_TABLE_WORDS=..-verify`: programs with words compare them with their list words.
pub fn words_verify() -> bool {
    words_switch().is_some_and(|w| w.1)
}

/// `LARP_BINDING_PLAN=1`, or table words on: the lowering reads the plan.
pub fn plan_read() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_PLAN_READ.get() {
        return on || table_words().is_some();
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| dilih_core::switch::on("LARP_BINDING_PLAN")) || table_words().is_some()
}

/// Where the word of the descriptor at dword `first` of what `load` reads comes from; `a` the
/// load's traced address, `fetched` a per-lane load, `kind` what the code takes it for. None
/// for a descriptor outside tables and heaps.
pub(super) fn classify(x: &Parts, a: &Address, load: Site, fetched: bool, first: u8, kind: ViewKind) -> Option<Source> {
    let rp = x.native.layout.get(a.param)?;
    let table = rp.slot;
    let computed = |why| Some(Source::Computed { table, why });
    match rp.root {
        RootType::ResourceHeap => Some(Source::ViewHeap),
        RootType::SamplerHeap => Some(Source::SamplerHeap),
        RootType::Table => {
            if fetched || x.res.waterfall.loads.contains(&load) {
                return computed(Computed::PerLane);
            }
            if a.dynamic.is_some() {
                return computed(Computed::Index);
            }
            let plain = matches!(
                x.p.blocks.get(load.0).and_then(|b| b.insts.get(load.1)).map(|i| &i.fields),
                Some(Fields::Smem { soffset: Operand::Scalar { code: NULL, .. }, .. })
            );
            // (a view's descriptor is 8 dwords, a sampler's 4)
            let (dword, per) = (a.offset / 4 + u32::from(first), if kind == ViewKind::View { 8 } else { 4 });
            if !plain || !a.offset.is_multiple_of(4) || !dword.is_multiple_of(per) {
                return computed(Computed::Form);
            }
            Some(Source::Fixed { table, entry: dword / per, word: None })
        }
        _ => None,
    }
}

/// Why a compute program got no words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Excluded {
    /// It reads its user data from a spilled table.
    Spilled = 0,
    /// It is lowered as lane pairs, and the guarded read (or the verify form) adds a branch.
    LanePairs = 1,
    /// Its root signature has no room left for a word.
    RootBudget = 2,
    /// It reads no view at a fixed entry of a table.
    NoFixedEntry = 3,
    /// Its form with words did not lower (the plain form did).
    Lowering = 4,
}

/// What [`plan`] left out, for [`note`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Notes {
    pub excluded: Option<Excluded>,
    /// Fixed entries past `limit`.
    pub left: usize,
}

/// The plan of the program `x`, which reads user data at `row + zero` or not (`zero_row`).
/// `words`: for a compute program, how it reads its table words and the first user-data dword
/// free for them; `limit`: the words it may place; `lane_pairs`: the program is lowered as lane
/// pairs.
pub(super) fn plan(x: &Parts, zero_row: bool, words: Option<(WordRead, u32)>, limit: usize, lane_pairs: bool) -> (BindingPlan, Notes) {
    let scalar: HashMap<Site, Address> = x.res.scalar.iter().copied().collect();
    let mut plan = BindingPlan { zero_row, ..Default::default() };
    for d in &x.res.descriptors {
        let kind = if d.role == Role::Sampler { ViewKind::Sampler } else { ViewKind::View };
        for leaf in d.source.leaves() {
            let (load, first, fetched) = match leaf {
                resource::Source::Loaded { load, first } => (*load, *first, false),
                resource::Source::Fetched { load, first } => (*load, *first, true),
                _ => continue,
            };
            let (block, inst) = (load.0 as u32, load.1 as u32);
            if plan.access(block, inst, first).is_some() {
                continue;
            }
            let Some(source) = scalar.get(&load).and_then(|a| classify(x, a, load, fetched, first, kind)) else { continue };
            plan.accesses.push(Access { block, inst, first, kind, source });
        }
    }
    plan.accesses.sort_by_key(|a| (a.block, a.inst, a.first));
    let mut notes = Notes::default();
    let (Some((read, first_user)), HwStage::Cs) = (words, x.native.stage) else { return (plan, notes) };
    let layout = &x.native.layout;
    notes.excluded = if crate::spill::is_spilled(x.native) {
        Some(Excluded::Spilled)
    } else if lane_pairs && (read == WordRead::Guarded || words_verify()) {
        Some(Excluded::LanePairs)
    } else if limit == 0 {
        Some(Excluded::RootBudget)
    } else {
        None
    };
    if notes.excluded.is_some() {
        return (plan, notes);
    }
    // Each table's row: its one user-data dword (a table two parameters give is left out).
    let mut rows: Vec<TableRow> = Vec::new();
    let mut twice = Vec::new();
    for rp in layout.iter().filter(|rp| rp.root == RootType::Table) {
        let row = TableRow { table: rp.slot, user: u32::from(rp.user_data) };
        match rows.iter().find(|r| r.table == rp.slot) {
            Some(r) if *r != row => twice.push(rp.slot),
            Some(_) => {}
            None => rows.push(row),
        }
    }
    rows.retain(|r| !twice.contains(&r.table));
    notes.left = plan.place_words(&rows, first_user, limit);
    plan.word_read = read;
    if plan.words.words.is_empty() {
        notes.excluded = Some(Excluded::NoFixedEntry);
    }
    (plan, notes)
}

/// The words fewer a program of this root layout must ask for to fit its root signature (0: it
/// fits).
pub(super) fn words_over(root: RootLayout) -> usize {
    (root.cost() + RootLayout::RESERVE_DWORDS).saturating_sub(RootLayout::MAX_DWORDS) as usize
}

/// The user-data record of a word.
pub(super) fn user_data_of(w: WordPlace) -> UserData {
    UserData { index: w.user, slot: w.table, root: RootType::Other(USER_TABLE_WORD), dword: w.entry }
}

/// The words and their tables' rows as a translation's user-data records `user_data` give
/// them: what the host fills from ([`HostShader::binding_plan`]). The lowering checks that
/// they are its plan's before a program with words stands (`lower::lower`).
pub(super) fn of_records(user_data: &[UserData]) -> (Vec<WordPlace>, Vec<TableRow>) {
    let words: Vec<WordPlace> = user_data
        .iter()
        .filter(|u| u.root == RootType::Other(USER_TABLE_WORD))
        .map(|u| WordPlace { user: u.index, table: u.slot, entry: u.dword })
        .collect();
    let mut tables = Vec::new();
    for w in &words {
        let row = user_data.iter().find(|u| u.root == RootType::Table && u.slot == w.table && u.dword == 0);
        if let Some(row) = row.map(|u| TableRow { table: u.slot, user: u.index })
            && !tables.contains(&row)
        {
            tables.push(row);
        }
    }
    (words, tables)
}

impl HostShader {
    /// What the host needs of the program's binding plan: its word block, the rows of the
    /// tables it names and the root layout. (A translation is kept with its user-data
    /// records, the words among them; the accesses are the lowering's alone.)
    pub fn binding_plan(&self) -> BindingPlan {
        let (words, tables) = of_records(&self.user_data);
        BindingPlan {
            accesses: Vec::new(),
            tables,
            words: WordBlock { words },
            word_read: table_words().unwrap_or_default(),
            zero_row: self.user_data.iter().any(|u| u.root == RootType::Other(super::USER_ZERO)),
            root: RootLayout {
                user_dwords: self.user_data_dwords(),
                root_views: (self.root_cbvs.len() + self.root_srvs.len() + self.root_uavs.len()) as u32,
            },
        }
    }
}

/// Translation counts of this process (a translation served from the shader cache is not
/// counted): compute programs given words, the words, fixed entries past [`WORDS_MAX`] or cut
/// for the root signature, the programs left out by [`Excluded`], and the loads left on their
/// list read though their entry has a word ([`note_unproven`]).
static COUNTS: [AtomicU64; 9] = [const { AtomicU64::new(0) }; 9];

/// A load whose entry has a word keeps its list read: its address is not seen to be the
/// table's row plus the entry's place. (Counted at each lowering attempt, so a program's
/// loads can count more than once.)
pub(super) fn note_unproven() {
    COUNTS[8].fetch_add(1, Relaxed);
}

pub(super) fn note(plan: &BindingPlan, notes: Notes) {
    let words = plan.words.words.len() as u64;
    for (i, n) in [u64::from(words != 0), words, notes.left as u64].into_iter().enumerate() {
        COUNTS[i].fetch_add(n, Relaxed);
    }
    if let Some(why) = notes.excluded {
        COUNTS[3 + why as usize].fetch_add(1, Relaxed);
    }
}

/// [`TranslationCounts`] so far.
pub fn translation_counts() -> TranslationCounts {
    let n = |i: usize| COUNTS[i].load(Relaxed);
    TranslationCounts { programs: n(0), words: n(1), left: n(2), excluded: [n(3), n(4), n(5), n(6), n(7)], unproven: n(8) }
}

/// See [`translation_counts`]; `excluded` by [`Excluded`] (spilled, lane pairs, root budget, no
/// fixed entry, did not lower).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TranslationCounts {
    pub programs: u64,
    pub words: u64,
    pub left: u64,
    pub excluded: [u64; 5],
    /// Loads left on their list read though their entry has a word (per lowering attempt).
    pub unproven: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_switch_parses() {
        assert_eq!(parse_words(None), None);
        assert_eq!(parse_words(Some("0")), None);
        assert_eq!(parse_words(Some("1")), None);
        assert_eq!(parse_words(Some(" CS ")), Some((WordRead::Guarded, false)));
        assert_eq!(parse_words(Some("cs-free")), Some((WordRead::Free, false)));
        assert_eq!(parse_words(Some("cs-verify")), Some((WordRead::Guarded, true)));
        assert_eq!(parse_words(Some("cs-free-verify")), Some((WordRead::Free, true)));
        assert_eq!(parse_words(Some("verify")), None);
    }

    #[test]
    fn a_root_over_64_dwords_says_how_many_words_to_cut() {
        assert_eq!(words_over(RootLayout { user_dwords: 40, root_views: 8 }), 0);
        assert_eq!(words_over(RootLayout { user_dwords: 48, root_views: 8 }), 8);
    }
}

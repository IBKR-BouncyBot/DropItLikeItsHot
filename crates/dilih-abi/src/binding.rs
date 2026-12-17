//! The GPU binding ABI: what a translated program and the backend that binds it agree on.
//!
//! A translated program finds a view of a title table in three dependent steps: the table's
//! user-data dword (its *row value*, where the table's list lies) -> the list's word for the
//! entry -> the view. A [`BindingPlan`] says, per program, which of those list words have a
//! place fixed in the code ([`Source::Fixed`]) and which the program computes when it runs
//! ([`Source::Computed`]). For the fixed ones the backend can resolve the word when it binds
//! and hand it over in the program's root constants (a [`WordPlace`] of the [`WordBlock`]), so
//! the program reads the word with no read of the list before it.
//!
//! Plain data and pure functions: no Windows type, no environment read. The translator makes
//! the plan before it lowers a program; the backend reads it.

/// A list's word for one table entry: what the program makes its view handle of.
///
/// Today the word is the list's own (a view heap slot, or the place of a view's bytes with the
/// top bit set); the packed form with the view's shift in bits 28-29 belongs to the milestone
/// that hands words to mesh and pixel programs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct TableWord(pub u32);

impl TableWord {
    /// The backend could not resolve the word at this bind: a program with the guarded read
    /// takes its list read instead. No list holds this word (a slot is below 2^28, a place of
    /// bytes has bits 28-30 clear).
    pub const UNRESOLVED: TableWord = TableWord(u32::MAX);

    pub fn is_resolved(self) -> bool {
        self != Self::UNRESOLVED
    }
}

/// What a descriptor access names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewKind {
    /// An image, a buffer or constants.
    View,
    Sampler,
}

/// Where the word of a descriptor access comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    /// Entry `entry` of the table at root parameter `table`, a place fixed in the code.
    /// `word`: its place in the program's [`WordBlock`], if it has one.
    Fixed { table: u8, entry: u32, word: Option<u16> },
    /// An entry of the table at root parameter `table` the program picks when it runs: the
    /// list read, always.
    Computed { table: u8, why: Computed },
    /// An index into the one view heap the program computes itself.
    ViewHeap,
    /// The same into the sampler heap.
    SamplerHeap,
}

/// Why a table access has no fixed place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Computed {
    /// The address has a term the code computes.
    Index,
    /// Each lane loads its own entry (a vector load, a waterfall loop).
    PerLane,
    /// The load is of a form whose place the plan does not read (an offset register, a
    /// descriptor that does not begin at an entry).
    Form,
}

/// One descriptor load of the program: the instruction (`block`, `inst` in the translator's IR)
/// and the first dword of what it loads that is the descriptor's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Access {
    pub block: u32,
    pub inst: u32,
    pub first: u8,
    pub kind: ViewKind,
    pub source: Source,
}

/// The user-data dword that holds a table's row value (the place of its list, times 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TableRow {
    pub table: u8,
    pub user: u32,
}

/// A word the backend resolves at each bind: user-data dword `user` gets the list word of
/// entry `entry` of the table at root parameter `table`, or [`TableWord::UNRESOLVED`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WordPlace {
    pub user: u32,
    pub table: u8,
    pub entry: u32,
}

/// The program's resolved words. They lie in the user-data root constants, after the title's
/// own dwords: one root parameter, set once a bind, as before.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WordBlock {
    pub words: Vec<WordPlace>,
}

/// How a word read falls back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum WordRead {
    /// The program tests the word: [`TableWord::UNRESOLVED`] sends it to its list read.
    #[default]
    Guarded,
    /// The program takes the word as it is: the backend must give a usable one at every bind.
    Free,
}

/// What the program asks of its root signature, in dwords of the 64 a root signature has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RootLayout {
    /// The user-data root constants, the word block included (a multiple of 4).
    pub user_dwords: u32,
    /// Root views the program declares (constant, raw read, raw write), two dwords each at
    /// most.
    pub root_views: u32,
}

impl RootLayout {
    /// A root signature's size.
    pub const MAX_DWORDS: u32 = 64;
    /// Kept free for what the backend adds on its own (its constants for a replaced program).
    pub const RESERVE_DWORDS: u32 = 8;

    /// An upper bound of the root signature's cost.
    pub fn cost(&self) -> u32 {
        self.user_dwords + 2 * self.root_views
    }

    /// Whether a one-stage root signature of this layout fits with the reserve.
    pub fn fits(&self) -> bool {
        self.cost() + Self::RESERVE_DWORDS <= Self::MAX_DWORDS
    }
}

/// A program's bindings, as far as the backend and the lowering need them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BindingPlan {
    /// Every descriptor load the code makes through a heap or a table, in code order.
    pub accesses: Vec<Access>,
    /// The tables whose words are in the block, with their rows.
    pub tables: Vec<TableRow>,
    pub words: WordBlock,
    pub word_read: WordRead,
    /// User data is read at `row + zero`, a dword the backend sets to 0 (the fix for NVIDIA's
    /// graphics pipelines): every read of the user-data root constants, the words too.
    pub zero_row: bool,
    pub root: RootLayout,
}

impl BindingPlan {
    /// The access at this load.
    pub fn access(&self, block: u32, inst: u32, first: u8) -> Option<&Access> {
        self.accesses.iter().find(|a| (a.block, a.inst, a.first) == (block, inst, first))
    }

    /// The place of the word of an access, if it has one.
    pub fn word(&self, a: &Access) -> Option<WordPlace> {
        match a.source {
            Source::Fixed { word: Some(k), .. } => self.words.words.get(usize::from(k)).copied(),
            _ => None,
        }
    }

    /// Gives each fixed view access of a table with a known row a word, in code order, from
    /// user-data dword `first_user` on, `limit` words at most (one per table entry). Returns
    /// how many fixed entries got none.
    pub fn place_words(&mut self, rows: &[TableRow], first_user: u32, limit: usize) -> usize {
        let mut left = 0;
        for a in &mut self.accesses {
            let Source::Fixed { table, entry, word } = &mut a.source else { continue };
            if a.kind != ViewKind::View {
                continue;
            }
            let Some(row) = rows.iter().find(|r| r.table == *table) else { continue };
            let words = &mut self.words.words;
            let at = match words.iter().position(|w| (w.table, w.entry) == (*table, *entry)) {
                Some(at) => at,
                None if words.len() < limit => {
                    words.push(WordPlace { user: first_user + words.len() as u32, table: *table, entry: *entry });
                    if !self.tables.contains(row) {
                        self.tables.push(*row);
                    }
                    words.len() - 1
                }
                None => {
                    left += 1;
                    continue;
                }
            };
            *word = Some(at as u16);
        }
        left
    }

    /// The plan with no word block: every access reads its list.
    pub fn without_words(mut self) -> Self {
        for a in &mut self.accesses {
            if let Source::Fixed { word, .. } = &mut a.source {
                *word = None;
            }
        }
        self.tables.clear();
        self.words.words.clear();
        self
    }
}

/// Where a table's list lies in the list view a stage is bound with: `byte` its first byte
/// there, `len` its words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListPlace {
    pub table: u8,
    pub byte: u64,
    pub len: u32,
}

/// A table's row value for a list at `byte` of the list view (what the backend puts in the
/// table's user-data dword).
pub fn row_value(byte: u64) -> Option<u32> {
    u32::try_from(byte.checked_mul(8)?).ok()
}

/// The backend's resolution of a word: the one list of `table` among `lists` and `entry` in
/// it, as (list, entry). None where the program's own read is not sure to land there: no list
/// or two of the table, a list not on a dword, an entry past its end, or a row value that
/// does not fit.
pub fn resolve(lists: &[ListPlace], table: u8, entry: u32) -> Option<(usize, u32)> {
    let mut of_table = lists.iter().enumerate().filter(|(_, l)| l.table == table);
    let (at, l) = of_table.next()?;
    if of_table.next().is_some() || l.byte % 4 != 0 || entry >= l.len {
        return None;
    }
    row_value(l.byte + 4 * u64::from(entry))?;
    Some((at, entry))
}

/// The list read as a translated program makes it: from row value `row` and `entry`, the
/// dword of the list view it loads, as (list, entry in it). None where that dword is in no
/// list.
pub fn list_read(lists: &[ListPlace], row: u32, entry: u32) -> Option<(usize, u32)> {
    let byte = u64::from(row.wrapping_add(entry.wrapping_mul(32)) >> 5) << 2;
    lists.iter().enumerate().find_map(|(at, l)| {
        let k = byte.checked_sub(l.byte)?;
        (k % 4 == 0 && k / 4 < u64::from(l.len)).then_some((at, (k / 4) as u32))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed(inst: u32, table: u8, entry: u32) -> Access {
        Access { block: 0, inst, first: 0, kind: ViewKind::View, source: Source::Fixed { table, entry, word: None } }
    }

    #[test]
    fn words_are_placed_once_an_entry_in_code_order() {
        let mut plan = BindingPlan {
            accesses: vec![
                fixed(0, 1, 2),
                fixed(1, 1, 0),
                fixed(2, 1, 2),
                Access { kind: ViewKind::Sampler, ..fixed(3, 1, 5) },
                Access { source: Source::Computed { table: 1, why: Computed::Index }, ..fixed(4, 1, 0) },
                fixed(5, 7, 0),
                Access { source: Source::ViewHeap, ..fixed(6, 0, 0) },
            ],
            ..Default::default()
        };
        let rows = [TableRow { table: 1, user: 4 }];
        assert_eq!(plan.place_words(&rows, 8, 16), 0);
        assert_eq!(
            plan.words.words,
            [WordPlace { user: 8, table: 1, entry: 2 }, WordPlace { user: 9, table: 1, entry: 0 }]
        );
        assert_eq!(plan.tables, rows);
        let word = |inst| plan.word(plan.access(0, inst, 0).unwrap()).map(|w| w.user);
        // the two reads of entry 2 share a word; a sampler, a computed entry, a table with no
        // row and a heap index get none
        assert_eq!([word(0), word(1), word(2), word(3), word(4), word(5), word(6)], [
            Some(8),
            Some(9),
            Some(8),
            None,
            None,
            None,
            None
        ]);
        assert!(plan.access(1, 0, 0).is_none());
    }

    #[test]
    fn the_limit_leaves_entries_on_their_list_read() {
        let mut plan = BindingPlan { accesses: (0..5).map(|k| fixed(k, 1, k)).collect(), ..Default::default() };
        assert_eq!(plan.place_words(&[TableRow { table: 1, user: 0 }], 4, 3), 2);
        assert_eq!(plan.words.words.len(), 3);
        assert!(matches!(plan.accesses[3].source, Source::Fixed { word: None, .. }));
        let plain = plan.clone().without_words();
        assert!(plain.words.words.is_empty() && plain.tables.is_empty());
        assert!(plain.accesses.iter().all(|a| matches!(a.source, Source::Fixed { word: None, .. })));
        assert_eq!(plain.accesses.len(), plan.accesses.len());
    }

    #[test]
    fn root_layout_counts_against_64_dwords() {
        let fits = RootLayout { user_dwords: 40, root_views: 8 };
        assert_eq!(fits.cost(), 56);
        assert!(fits.fits());
        assert!(!RootLayout { user_dwords: 44, root_views: 8 }.fits());
    }

    #[test]
    fn the_unresolved_word_is_no_list_word() {
        assert!(!TableWord::UNRESOLVED.is_resolved());
        // a slot, and bytes in the heap view at the largest offset
        assert!(TableWord(0x0fff_ffff).is_resolved() && TableWord(0x8fff_ffff).is_resolved());
    }

    const LISTS: [ListPlace; 3] = [
        ListPlace { table: 2, byte: 64, len: 4 },
        ListPlace { table: 5, byte: 80, len: 2 },
        ListPlace { table: 9, byte: 90, len: 2 },
    ];

    #[test]
    fn resolution_names_the_tables_list_and_entry() {
        assert_eq!(resolve(&LISTS, 2, 3), Some((0, 3)));
        assert_eq!(resolve(&LISTS, 5, 0), Some((1, 0)));
        // past the list's end, a table with no list, a list not on a dword
        assert_eq!(resolve(&LISTS, 2, 4), None);
        assert_eq!(resolve(&LISTS, 3, 0), None);
        assert_eq!(resolve(&LISTS, 9, 0), None);
        // two lists of one table
        let twice = [LISTS[0], ListPlace { byte: 128, ..LISTS[0] }];
        assert_eq!(resolve(&twice, 2, 0), None);
        // a row value past 32 bits
        assert_eq!(resolve(&[ListPlace { table: 1, byte: 1 << 29, len: 1 }], 1, 0), None);
    }

    #[test]
    fn the_programs_list_read_lands_where_the_resolution_does() {
        for l in &LISTS[..2] {
            let row = row_value(l.byte).unwrap();
            for entry in 0..l.len {
                assert_eq!(list_read(&LISTS, row, entry), resolve(&LISTS, l.table, entry));
            }
        }
        // one past table 2's list is table 5's first word: the read lands there, the
        // resolution refuses it
        assert_eq!(list_read(&LISTS, row_value(64).unwrap(), 4), Some((1, 0)));
        // a row value that is another list's: a difference a verify pass sees
        assert_ne!(list_read(&LISTS, row_value(80).unwrap(), 0), resolve(&LISTS, 2, 0));
        // outside every list
        assert_eq!(list_read(&LISTS, row_value(4096).unwrap(), 0), None);
    }
}

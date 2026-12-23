//! `LARP_CS_TABLE_ROOTS=1` (compute) and `LARP_GFX_TABLE_ROOTS=1` (vertex, pixel and mesh
//! programs), both off by default: a view table's word at an entry the code fixes is read from
//! a root constant buffer the host binds at the table's list (`b<table>` in
//! [`TABLE_ROOT_SPACE`], `cbufferLoadLegacy` at a constant row) in place of a raw load from the
//! stage's lists (`t<SLOT_TABLES>`) at an address made of the table's user-data dword. A part
//! of `Lower` kept in its own file to keep `lower.rs` under the repository's file size limit.
//!
//! The idea is larp-more-better v0.4.1's flat tables (`W11-FLAT-TABLE-ULDC` and, for graphics,
//! `LARP_GFX_ULDC_S3`; `load_flat_table_slot` and `uldc_flat_for` of its
//! `crates/larp-shader/src/emit/lower.rs`, commit 97d0b6f, GPL-3.0-or-later). Ours keeps the
//! word as it is (the view's shift is still read by slot) and bounds the rows read: the host's
//! dword for the table ([`USER_TABLE_ROOT`], `slot` the table's root parameter) says the rows
//! of 16 bytes from the bound address (on 256 bytes) to the list's first word, bits 0..4, and the
//! rows of the list from there, bits 4..17. An entry past them reads the null slot that ends
//! the title's; the row the card loads is held to the last of them.

#[allow(clippy::wildcard_imports)]
use super::*;
use crate::emit::shader::{TABLE_ROOTS_MAX, USER_TABLE_ROOT};

thread_local! {
    /// How many tables [`select`] may take, set by `roots::lower_with_roots`; `None`: none.
    pub(super) static TABLE_ROOTS_CAP: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    /// [`without_table_roots`] holds on this thread.
    static UNTABLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` (translations on this thread) with no table read through a root constant buffer,
/// whatever the switches say: the translation of a program whose table-root form the host
/// refused (`crate::emit::translate_untabled`).
pub(in crate::emit) fn without_table_roots<R>(f: impl FnOnce() -> R) -> R {
    let was = UNTABLED.replace(true);
    let r = f();
    UNTABLED.set(was);
    r
}

/// The view table (root parameter) and entry a non-sampler descriptor load at `load`, dword
/// `first`, reads, when the code fixes both: a load at a constant offset from a table's
/// user-data dword, on an entry's first dword, not a waterfall loop's.
fn fixed(x: &Parts, a: &Address, load: Site, first: u8) -> Option<(u8, u32)> {
    if a.dynamic.is_some() || x.res.waterfall.loads.contains(&load) {
        return None;
    }
    let rp = x.native.layout.get(a.param)?;
    if rp.root != RootType::Table {
        return None;
    }
    let total = a.offset.checked_add(4 * u32::from(first))?;
    total.is_multiple_of(32).then_some((rp.slot, total / 32))
}

/// The view tables whose words a program reads through root constant buffers: those with the
/// most fixed-entry descriptor loads first, at most `cap` ([`TABLE_ROOTS_MAX`] at most). None
/// with the stage's switch off.
pub(super) fn select(x: &Parts, cap: usize) -> std::collections::BTreeSet<u8> {
    let on = match x.native.stage {
        HwStage::Cs => crate::emit::cs_table_roots(),
        HwStage::Vs | HwStage::Ps | HwStage::Ms => crate::emit::gfx_table_roots(),
        _ => false,
    };
    if !on || cap == 0 || UNTABLED.get() {
        return Default::default();
    }
    let scalar: HashMap<Site, Address> = x.res.scalar.iter().copied().collect();
    let mut sites: BTreeMap<u8, u32> = BTreeMap::new();
    for d in &x.res.descriptors {
        if d.role == Role::Sampler {
            continue;
        }
        let Source::Loaded { load, first } = d.source else {
            continue;
        };
        if let Some((table, _)) = scalar.get(&load).and_then(|a| fixed(x, a, load, first)) {
            *sites.entry(table).or_default() += 1;
        }
    }
    let mut ranked: Vec<(u8, u32)> = sites.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    ranked.into_iter().take(cap.min(TABLE_ROOTS_MAX)).map(|(table, _)| table).collect()
}

impl Lower<'_> {
    /// The root constant buffer of table `table`'s list, made in the entry block with what the
    /// host's dword says of it: the handle, the rows to skip, the last row it may be read at,
    /// and the rows of the list.
    fn table_root(&mut self, table: u8) -> (V, V, V, V) {
        if let Some(&found) = self.table_root_vals.get(&table) {
            return found;
        }
        let h = self.s.table_root_handle(table);
        // (the host makes the stage's lists, the table's among them, when the stage declares
        // them: whether or not anything else reads them)
        self.s.root_srv_handle(crate::emit::shader::SLOT_TABLES);
        let word = self.host_word(RootType::Other(USER_TABLE_ROOT), table, 0);
        let e = self.s.entry;
        let (k15, k4, k_rows, k1) = (self.s.m.i32(15), self.s.m.i32(4), self.s.m.i32(0x1fff), self.s.m.i32(1));
        let skip = self.s.m.bin(e, Bin::And, word, k15);
        let rows = self.s.m.bin(e, Bin::LShr, word, k4);
        let rows = self.s.m.bin(e, Bin::And, rows, k_rows);
        let end = self.s.m.bin(e, Bin::Add, skip, rows);
        let last = self.s.m.bin(e, Bin::Sub, end, k1);
        let found = (h, skip, last, rows);
        self.table_root_vals.insert(table, found);
        found
    }

    /// The heap slot the view table word at dword `first` of the descriptor load at `load`
    /// (address `a`) names, read through the table's root constant buffer, in the current
    /// block; none where the table takes none ([`select`]) or the code does not fix the entry.
    pub(super) fn table_root_word(&mut self, a: &Address, load: Site, first: u8) -> Option<V> {
        if self.table_roots.is_empty() {
            return None;
        }
        let (table, entry) = fixed(self.x, a, load, first)?;
        if !self.table_roots.contains(&table) {
            return None;
        }
        let (h, skip, last, rows) = self.table_root(table);
        let c = self.cur;
        let i32t = self.s.t.i32;
        let row = self.s.m.i32(entry >> 2);
        let at = self.s.m.bin(c, Bin::Add, skip, row);
        let at = self.s.op(c, "binary.i32", Attr::ReadNone, i32t, 40, &[at, last]);
        let r = self.s.op(c, "cbufferLoadLegacy.i32", Attr::ReadOnly, self.s.t.cbuf_ret, 59, &[h, at]);
        let ok = self.s.m.cmp(c, pred::IULT, row, rows);
        let word = self.s.m.extract(c, r, entry & 3);
        let null = self.s.m.i32(crate::emit::shader::view_title_limit());
        Some(self.s.m.select(c, ok, word, null))
    }

    /// The tables lowered through root constant buffers (for [`Lowered`]).
    pub(super) fn table_roots_made(&self) -> Vec<u8> {
        self.table_root_vals.keys().copied().collect::<std::collections::BTreeSet<u8>>().into_iter().collect()
    }
}

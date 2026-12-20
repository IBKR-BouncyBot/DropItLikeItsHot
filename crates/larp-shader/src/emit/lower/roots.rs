//! `LARP_CS_CONST_ROOTS` (on by default since 1.5 RC5; `=0` turns it off): a compute program reads the constants of up to
//! [`CONST_ROOTS_MAX`] constant views at fixed places of its descriptor tables through root
//! constant buffers (`b<n>` in [`CONST_ROOT_SPACE`], `cbufferLoadLegacy`) in place of raw loads
//! through the heap view or a view made for them at each bind. A part of `Lower` kept in its
//! own file to keep `lower.rs` under the repository's file size limit.
//!
//! The idea and the selection follow larp-more-better v0.4.1's promoted constant buffers
//! (`W11-PROMO-CBV-ULDC`, `crates/larp-shader/src/emit/lower.rs` `select_promo_cbvs`, commit
//! 97d0b6f, GPL-3.0-or-later): a constant view loaded from a fixed table entry, read only by
//! scalar loads (never by an image instruction, a buffer store or atomic), ranked by its load
//! sites. The bounds below are this translator's own.
//!
//! What the host does at each bind (`larp-gpu` `draw.rs`, `const_roots`): it finds where the
//! view's constants lie from the table's list (the heap view's offset, or the raw view it made
//! of them), binds the root constant buffer at that address taken down to 256 bytes, and puts a
//! dword in the user data ([`USER_CONST_ROOT`], one per view, `slot` its register): bits 0..4
//! the rows (16 bytes) from the bound address to the view's first byte, bits 4..17 the rows the
//! view may be read at from there, at least 1. Where it cannot it binds 64 KiB of zeros and
//! says 0 rows to skip and 4096 to read. A row at or past the readable rows reads 0, as the raw
//! view the program reads otherwise reads 0 past its bytes, and the row the card loads is held
//! to the last readable one, so no load reaches past memory the host said is there.

#[allow(clippy::wildcard_imports)]
use super::*;
use crate::emit::ConstRoot;
use crate::emit::shader::{CONST_ROOT_REACH, CONST_ROOTS_MAX, USER_CONST_ROOT};

thread_local! {
    /// How many views [`select`] may take, set by [`lower_with_roots`] (whose retry under the
    /// root signature's budget lowers it); `None`: none (a lowering outside it).
    pub(super) static CONST_ROOTS_CAP: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// The table entry (root parameter of the table, entry) a descriptor `src` is loaded from, when
/// the place is fixed in the code: a load at a constant offset from a table's user-data dword,
/// on an entry's first dword, not a waterfall loop's.
pub(super) fn fixed_entry(x: &Parts, scalar: &HashMap<Site, Address>, src: &Source) -> Option<(u8, u32)> {
    let Source::Loaded { load, first } = src else {
        return None;
    };
    if x.res.waterfall.loads.contains(load) {
        return None;
    }
    let a = scalar.get(load)?;
    if a.dynamic.is_some() {
        return None;
    }
    let rp = x.native.layout.get(a.param)?;
    if rp.root != RootType::Table {
        return None;
    }
    let total = a.offset.checked_add(4 * u32::from(*first))?;
    if !total.is_multiple_of(32) {
        return None;
    }
    // A constant view the layout names there, and nothing else at that entry.
    let at = |u: &&UsedResource| u.root == RootType::Table && u.user_data == rp.user_data && u.table_offset_dwords == total / 4;
    let mut named = x.native.used.iter().filter(at);
    let first_named = named.next()?;
    if first_named.kind != ResourceType::Cbv || named.any(|u| u.kind != ResourceType::Cbv) {
        return None;
    }
    Some((rp.slot, total / 32))
}

/// The constant views of a compute program read through root constant buffers: at most `cap`,
/// those with the most scalar loads first (then the most dwords, then by place), each with the
/// end of the bytes its loads at fixed offsets reach. None but in compute, and none with the
/// switch off.
pub(super) fn select(x: &Parts, cap: usize) -> Vec<ConstRoot> {
    if x.native.stage != HwStage::Cs || cap == 0 || !crate::emit::cs_const_roots() {
        return Vec::new();
    }
    let scalar: HashMap<Site, Address> = x.res.scalar.iter().copied().collect();
    #[derive(Default)]
    struct Seen {
        sites: u32,
        dwords: u32,
        end: u32,
        out: bool,
    }
    let mut seen: BTreeMap<(u8, u32), Seen> = BTreeMap::new();
    for d in &x.res.descriptors {
        if d.role == Role::Sampler {
            continue;
        }
        let Some(key) = fixed_entry(x, &scalar, &d.source) else {
            continue;
        };
        let inst = &x.p.blocks[d.site.0].insts[d.site.1];
        let s = seen.entry(key).or_default();
        match &inst.fields {
            Fields::Image { .. } => s.out = true,
            Fields::Buffer { .. } if inst.name().contains("store") || inst.name().contains("atomic") => s.out = true,
            Fields::Smem { data: Some(Operand::Scalar { .. }), offset, soffset, .. } => {
                let Some(rest) = inst.name().strip_prefix("s_buffer_load_dword") else {
                    continue;
                };
                let count = match rest {
                    "" => 1u32,
                    "x2" => 2,
                    "x4" => 4,
                    "x8" => 8,
                    "x16" => 16,
                    _ => continue,
                };
                // (loads at a computed offset keep their raw form and do not count)
                if !matches!(soffset, Operand::Scalar { code: NULL, .. }) || *offset < 0 {
                    continue;
                }
                let base = *offset as u32;
                let Some(end) = base.checked_add(4 * count) else {
                    continue;
                };
                if !base.is_multiple_of(4) || end > CONST_ROOT_REACH {
                    continue;
                }
                s.sites += 1;
                s.dwords += count;
                s.end = s.end.max(end);
            }
            _ => {}
        }
    }
    let mut ranked: Vec<((u8, u32), Seen)> = seen.into_iter().filter(|(_, s)| !s.out && s.sites > 0).collect();
    ranked.sort_by(|a, b| b.1.sites.cmp(&a.1.sites).then(b.1.dwords.cmp(&a.1.dwords)).then(a.0.cmp(&b.0)));
    ranked
        .into_iter()
        .take(cap.min(CONST_ROOTS_MAX))
        .enumerate()
        .map(|(reg, ((table, entry), s))| ConstRoot { table, entry, reg: reg as u8, max_bytes: s.end })
        .collect()
}

impl Lower<'_> {
    /// The root constant buffer of view `reg` ([`select`]), made in the entry block with what
    /// the host's dword says of it: the handle, the rows to skip, the last row it may be read
    /// at, and the rows it may be read at.
    fn const_root(&mut self, reg: u8) -> (V, V, V, V) {
        if let Some(&found) = self.const_root_vals.get(&reg) {
            return found;
        }
        let h = self.s.const_root_handle(reg);
        // (the host finds the view's constants from the table's list: the stage declares its
        // lists whether or not anything else reads them)
        self.s.root_srv_handle(crate::emit::shader::SLOT_TABLES);
        let word = self.host_word(RootType::Other(USER_CONST_ROOT), reg, 0);
        let e = self.s.entry;
        let (k15, k4, k_rows, k1) = (self.s.m.i32(15), self.s.m.i32(4), self.s.m.i32(0x1fff), self.s.m.i32(1));
        let skip = self.s.m.bin(e, Bin::And, word, k15);
        let rows = self.s.m.bin(e, Bin::LShr, word, k4);
        let rows = self.s.m.bin(e, Bin::And, rows, k_rows);
        let end = self.s.m.bin(e, Bin::Add, skip, rows);
        let last = self.s.m.bin(e, Bin::Sub, end, k1);
        let found = (h, skip, last, rows);
        self.const_root_vals.insert(reg, found);
        found
    }

    /// `s_buffer_load_dword*` of `count` dwords at fixed byte `base` of a constant view that
    /// reads through a root constant buffer ([`select`]): the dwords written to `code..`. False
    /// (nothing lowered) where the view is not one of them or the bytes reach past what was
    /// selected for it.
    pub(super) fn const_root_load(&mut self, inst: &Inst, src: &Source, base: u32, count: u32, code: u8) -> bool {
        if self.const_roots.is_empty() || !base.is_multiple_of(4) {
            return false;
        }
        let Some(key) = fixed_entry(self.x, &self.scalar, src) else {
            return false;
        };
        let Some(&root) = self.const_roots.get(&key) else {
            return false;
        };
        if base.checked_add(4 * count).is_none_or(|end| end > root.max_bytes) {
            return false;
        }
        self.note_constants(src, Some(base + 4 * count));
        let (h, skip, last, rows) = self.const_root(root.reg);
        let c = self.cur;
        let i32t = self.s.t.i32;
        let zero = self.s.m.i32(0);
        let mut loaded: HashMap<u32, (V, V)> = HashMap::new();
        for k in 0..count {
            let byte = base + 4 * k;
            let row = byte >> 4;
            let (r, ok) = match loaded.get(&row) {
                Some(&found) => found,
                None => {
                    let n = self.s.m.i32(row);
                    let at = self.s.m.bin(c, Bin::Add, skip, n);
                    let at = self.s.op(c, "binary.i32", Attr::ReadNone, i32t, 40, &[at, last]);
                    let r = self.s.op(c, "cbufferLoadLegacy.i32", Attr::ReadOnly, self.s.t.cbuf_ret, 59, &[h, at]);
                    let ok = self.s.m.cmp(c, pred::IULT, n, rows);
                    loaded.insert(row, (r, ok));
                    (r, ok)
                }
            };
            let x = self.s.m.extract(c, r, (byte >> 2) & 3);
            let x = self.s.m.select(c, ok, x, zero);
            self.write(inst, Reg::S(code + k as u8), x, None);
        }
        true
    }

    /// The views lowered through root constant buffers, by register (for [`Lowered`]).
    pub(super) fn const_roots_made(&self) -> Vec<ConstRoot> {
        let mut made: Vec<ConstRoot> = self.const_roots.values().filter(|r| self.const_root_vals.contains_key(&r.reg)).copied().collect();
        made.sort_unstable_by_key(|r| r.reg);
        made
    }
}

/// [`lower_planned`] with the views [`select`] takes and the tables
/// [`super::tableroots::select`] takes, as many as the root signature has room for beside what
/// the program asks of it otherwise (two dwords each; the user-data dwords counted already):
/// within 56 dwords for a compute program, which has the root signature to itself, 32 for a
/// stage of a graphics pipeline, whose other stage takes 31 at most without them (all of the
/// bench route's 27k translations). Tables give way first, then views.
pub(super) fn lower_with_roots(parts: &Parts, plan: &dilih_abi::binding::BindingPlan) -> Result<Lowered, ShaderError> {
    use super::tableroots::TABLE_ROOTS_CAP;
    use dilih_abi::binding::RootLayout;
    let budget = if parts.native.stage == HwStage::Cs { RootLayout::MAX_DWORDS - RootLayout::RESERVE_DWORDS } else { 32 };
    let (mut views, mut tables) = (CONST_ROOTS_MAX, super::super::shader::TABLE_ROOTS_MAX);
    loop {
        CONST_ROOTS_CAP.set(Some(views));
        TABLE_ROOTS_CAP.set(Some(tables));
        let lowered = lower_planned(parts, plan);
        CONST_ROOTS_CAP.set(None);
        TABLE_ROOTS_CAP.set(None);
        let l = lowered?;
        let (v, t) = (l.const_roots.len(), l.table_roots.len());
        if v + t == 0 || words::root_layout(&l).cost() + 2 * (v + t) as u32 <= budget {
            return Ok(l);
        }
        if t > 0 {
            tables = t - 1;
        } else {
            views = v - 1;
        }
    }
}

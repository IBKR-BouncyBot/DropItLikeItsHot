//! What the lowering reads of the program's binding plan (`super::super::binding`,
//! `dilih_abi::binding`), a part of `Lower` kept in its own file to keep `lower.rs` under the
//! repository's file size limit.
//!
//! With `LARP_BINDING_PLAN=1` the plan says which heap or table a descriptor's index is made
//! for and whether user data is read at `row + zero`; without it the layout says so as before,
//! and tests check on every lowering that both say the same. With `LARP_TABLE_WORDS` a view at
//! a planned place takes its word from the user-data dword the host resolved.

use dilih_abi::binding::{BindingPlan, RootLayout, Source as Planned, ViewKind, WordPlace, WordRead};

#[allow(clippy::wildcard_imports)]
use super::*;

/// What a lowered program asks of its root signature.
pub(super) fn root_layout(l: &Lowered) -> RootLayout {
    RootLayout {
        user_dwords: l.user_data.iter().map(|u| u.index + 1).max().unwrap_or(0).next_multiple_of(4),
        root_views: (l.root_cbvs.len() + l.root_srvs.len() + l.root_uavs.len()) as u32,
    }
}

/// `l` with the plan it was lowered with (kept for tests).
#[cfg_attr(not(test), allow(unused_mut, unused_variables))]
pub(super) fn planned(l: Lowered, mut plan: BindingPlan) -> Lowered {
    #[cfg(test)]
    let l = {
        plan.root = root_layout(&l);
        Lowered { plan, ..l }
    };
    l
}

/// The first user-data dword past everything the plain form `l` of the program reads and
/// everything its layout names.
pub(super) fn first_free(x: &Parts, l: &Lowered) -> u32 {
    let read = l.user_data.iter().map(|u| u.index + 1).max().unwrap_or(0);
    let laid = x.native.layout.iter().map(|e| u32::from(e.user_data) + e.sgprs).max().unwrap_or(0);
    read.max(laid)
}

/// Whether `with`, the program lowered with the words of `plan`, differs from its plain form
/// `plain` in its words alone: every other user-data dword is where it was and the root views
/// are the same (a replacement written against the plain program binds the same; the verify
/// form adds its counters), and the records the host will read give back the plan's words and
/// rows (`binding::of_records`).
pub(super) fn agrees(plain: &Lowered, with: &Lowered, plan: &BindingPlan) -> bool {
    use super::super::binding::{SLOT_WORD_COUNTS, USER_TABLE_WORD, of_records};
    let others: Vec<&UserData> = with.user_data.iter().filter(|u| u.root != RootType::Other(USER_TABLE_WORD)).collect();
    let views = |l: &Lowered| {
        let sorted = |v: &[u8]| {
            let mut v: Vec<u8> = v.iter().copied().filter(|&s| s != SLOT_WORD_COUNTS).collect();
            v.sort_unstable();
            v
        };
        (sorted(&l.root_cbvs), sorted(&l.root_srvs), sorted(&l.root_uavs))
    };
    others.len() == plain.user_data.len()
        && others.iter().zip(&plain.user_data).all(|(a, b)| *a == b)
        && views(plain) == views(with)
        && of_records(&with.user_data) == (plan.words.words.clone(), plan.tables.clone())
}

impl Lower<'_> {
    /// Whether user-data rows add the host's zero ([`user_zero_wanted`]).
    pub(super) fn zero_row(&self) -> bool {
        let wanted = user_zero_wanted(self.x.native.stage);
        if cfg!(test) {
            assert_eq!(self.plan.zero_row, wanted, "the plan's zero row");
        }
        if self.plan_read { self.plan.zero_row } else { wanted }
    }

    /// The root parameter type the index of the descriptor at dword `first` of the load at
    /// `load` (address `a`; `fetched`: each lane's own) is made for: a table's list, the view
    /// heap or the sampler heap.
    pub(super) fn heap_root(&self, a: &Address, load: Site, fetched: bool, first: u8, sampler: bool) -> Result<RootType, Why> {
        const WHY: Why = "a descriptor outside the heaps";
        let laid = match self.x.native.layout.get(a.param).map(|p| p.root) {
            Some(root @ (RootType::Table | RootType::ResourceHeap | RootType::SamplerHeap)) => Ok(root),
            _ => Err(WHY),
        };
        if !self.plan_read && !cfg!(test) {
            return laid;
        }
        // (a load no descriptor of the program names is classed here as the plan would)
        let kind = if sampler { ViewKind::Sampler } else { ViewKind::View };
        let source = match self.plan.access(load.0 as u32, load.1 as u32, first) {
            Some(access) => Some(access.source),
            None => super::super::binding::classify(self.x, a, load, fetched, first, kind),
        };
        let planned = source
            .map(|s| match s {
                Planned::Fixed { .. } | Planned::Computed { .. } => RootType::Table,
                Planned::ViewHeap => RootType::ResourceHeap,
                Planned::SamplerHeap => RootType::SamplerHeap,
            })
            .ok_or(WHY);
        if cfg!(test) {
            assert_eq!(planned, laid, "the plan's source of the descriptor load at {load:?}");
        }
        if self.plan_read { planned } else { laid }
    }

    /// The host-resolved word of the view at this load, if the plan gives it one: its index in
    /// the word block and its place.
    pub(super) fn word_place(&self, load: Site, first: u8) -> Option<(usize, WordPlace)> {
        let access = self.plan.access(load.0 as u32, load.1 as u32, first)?;
        let Planned::Fixed { word: Some(k), .. } = access.source else { return None };
        if access.kind != ViewKind::View {
            return None;
        }
        Some((usize::from(k), self.plan.word(access)?))
    }

    /// The list word of entry `w.entry` of the table of `w`, read in `block` as
    /// [`Self::heap_slot`] reads it at the table's row plus the entry's place.
    fn list_word(&mut self, block: usize, k: usize, w: WordPlace) -> V {
        let at = self.s.m.i32(32 * w.entry);
        let addr = self.s.m.bin(block, Bin::Add, self.word_rows[k].1, at);
        let here = std::mem::replace(&mut self.cur, block);
        let listed = self.heap_slot(RootType::Table, addr, false);
        self.cur = here;
        listed
    }

    /// Reads the plan's words where the program begins, before the code of its first block
    /// `first`: each word once, from its user-data dword.
    ///
    /// Guarded, the entry block ends in one branch: where any word is
    /// `TableWord::UNRESOLVED`, a block of its own reads every such word's list word, and a
    /// phi in the block that follows joins the two. The code is lowered from that block on, so
    /// every use of a word lies behind its phi, whatever block the lowering was in when it
    /// asked. (Until this was so the test was made where a descriptor was loaded and split the
    /// block there: instructions the caller went on putting into the first half read the phi
    /// of the second, a forward reference, and the translator refused every real program with
    /// such a load.)
    ///
    /// With `-verify` every list word is read in the entry block and compared: a thread
    /// that finds a difference adds their number to the counters at
    /// [`binding::SLOT_WORD_COUNTS`], in a block of its own. A guarded program then takes the
    /// list word by a select, with no other branch.
    pub(super) fn words_prologue(&mut self, first: usize) -> Result<(), Why> {
        use super::super::binding;
        let plan = self.plan;
        if plan.words.words.is_empty() {
            return Ok(());
        }
        let layout = &self.x.native.layout;
        let mut params = Vec::new();
        for w in &plan.words.words {
            let of_table = |rp: &crate::native::RootParam| rp.root == RootType::Table && rp.slot == w.table;
            params.push(layout.iter().position(of_table).ok_or("a table word of no table")?);
        }
        let (verify, guarded) = (binding::words_verify(), plan.word_read == WordRead::Guarded);
        if (verify || guarded) && !self.x.p.blocks[first].preds.is_empty() {
            return Err("table words: the program's first block is a join");
        }
        // Declared though, unguarded, not read: the host makes a stage's lists (the upkeep of
        // its tables' views) for a program that declares them.
        self.s.root_srv_handle(super::super::shader::SLOT_TABLES);
        let entry = self.s.entry;
        let mut words = Vec::new();
        for (w, param) in plan.words.words.iter().zip(params) {
            // (the row's record too: the host resolves no word of a table whose row it does
            // not send)
            let Val::I32(row) = self.user(param, 0) else { return Err("a table word of no table") };
            self.word_rows.push((u32::from(self.x.native.layout[param].user_data) - self.user_first(), row));
            words.push(self.user_at(w.user));
        }
        let unresolved = self.s.m.i32(dilih_abi::binding::TableWord::UNRESOLVED.0);
        let i32t = self.s.t.i32;
        let or = |s: &mut Lower, a: Option<V>, b: V| Some(a.map_or(b, |a| s.s.m.bin(entry, Bin::Or, a, b)));
        if verify {
            let mut differ: Option<V> = None;
            for (k, w) in plan.words.words.iter().enumerate() {
                let listed = self.list_word(entry, k, *w);
                let mut bad = self.s.m.cmp(entry, pred::NE, words[k], listed);
                if guarded {
                    let none = self.s.m.cmp(entry, pred::EQ, words[k], unresolved);
                    words[k] = self.s.m.select(entry, none, listed, words[k]);
                    let f = self.s.m.bool(false);
                    bad = self.s.m.select(entry, none, f, bad);
                }
                let bad = self.s.m.cast(entry, Cast::ZExt, bad, i32t);
                differ = Some(differ.map_or(bad, |d| self.s.m.bin(entry, Bin::Add, d, bad)));
            }
            let differ = differ.expect("a word");
            let zero = self.s.m.i32(0);
            let any = self.s.m.cmp(entry, pred::NE, differ, zero);
            let (count, join) = (self.s.m.new_block(), self.s.m.new_block());
            self.s.m.terminate(entry, Term::CondBr(any, count, join));
            let h = self.s.root_uav_handle(binding::SLOT_WORD_COUNTS);
            let iu = self.s.m.undef(i32t);
            for slot in [0, binding::count_slot(crate::emit::by_hash::current_hash())] {
                let byte = self.s.m.i32(slot * 4);
                // dx.op.atomicBinOp (78), add.
                self.s.op(count, "atomicBinOp.i32", Attr::NoUnwind, i32t, 78, &[h, zero, byte, iu, iu, differ]);
            }
            self.s.m.terminate(count, Term::Br(join));
            (self.block[first], self.cur) = (Some(join), join);
        } else if guarded {
            // (root constants: every lane takes the same arm)
            let tests: Vec<V> = words.iter().map(|&w| self.s.m.cmp(entry, pred::EQ, w, unresolved)).collect();
            let any = tests.iter().fold(None, |any, &t| or(self, any, t)).expect("a word");
            let (slow, join) = (self.s.m.new_block(), self.s.m.new_block());
            self.s.m.terminate(entry, Term::CondBr(any, slow, join));
            for (k, w) in plan.words.words.iter().enumerate() {
                let listed = self.list_word(slow, k, *w);
                let read = self.s.m.select(slow, tests[k], listed, words[k]);
                let phi = self.s.m.phi(join, i32t);
                self.s.m.set_phi(phi, vec![(words[k], entry), (read, slow)]);
                words[k] = phi;
            }
            self.s.m.terminate(slow, Term::Br(join));
            (self.block[first], self.cur) = (Some(join), join);
        }
        self.word_vals = words;
        Ok(())
    }

    /// The list word of the view whose host-resolved word is word `k` of the plan, `w`, for a
    /// load that reads its list at `addr` ([`Self::heap_slot`]): the word read where the
    /// program begins ([`Self::words_prologue`]), if `addr` is seen to be the table's row plus
    /// the entry's place, which is where the host resolved the word and where the prologue
    /// reads the list; else the list read at `addr`, as without words.
    pub(super) fn word_or_list(&mut self, k: usize, w: WordPlace, addr: V) -> V {
        let (root, offset) = self.s.m.plus_constants(addr);
        let proven = offset == 32 * w.entry
            && self.word_rows.get(k).is_some_and(|&(row, _)| self.user_vals.get(&root) == Some(&row));
        match self.word_vals.get(k) {
            Some(&word) if proven => word,
            _ => {
                super::super::binding::note_unproven();
                self.heap_slot(RootType::Table, addr, false)
            }
        }
    }
}

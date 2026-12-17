//! `LARP_FIRE_WALK_COUNT=1` (off by default): the entity fire programs' list walks counted
//! (`by_hash::FIRE_LISTS`, `by_hash::fire_walk_count`).
//!
//! In each counted loop of those programs (their only ones: the walks of the fire volume list),
//! the loop's header adds, for the lanes of the host wave that are there, three numbers to the
//! loop's four dwords of the root UAV `u<SLOT_FIRE_COUNTS> space1`, a buffer of ours that the
//! host reads (`crate::firecount` in larp-gpu). A program has [`FIRE_COUNT_LOOPS`] loops' dwords
//! (its walks in their order; the emissive resolves have a second loop, the hair's two walks),
//! a loop past those adding to the last:
//!
//! - dword 0: walks begun (lanes whose count of rounds is 0);
//! - dword 1: rounds walked (every lane there);
//! - dword 2: walks on their last round before the loop limit (`LARP_FIRE_FIX`'s rounds, or the
//!   compute stage's): a walk that the limit stopped, unless its list happened to end on that
//!   very round;
//! - dword 3, of a program's first loop only: the lanes that started the program (its threads
//!   run; a fire tile is a group of 64), added once at its start ([`Lower::count_fire_entry`]).
//!
//! One lane of the wave adds each (`WaveActiveBallot` counted, `WaveReadLaneFirst` of the lane
//! index picks it), and only a count that is not zero (most rounds add the rounds alone), so a
//! round costs the wave three ballots and, in one lane, one to three atomic adds. The host keeps
//! the buffer in the card's memory where it can (`crate::firecount` in larp-gpu): in the PC's
//! memory every add crossed the bus, about a microsecond each one behind the other, and with
//! fire over a quarter of the picture that alone held the card for seconds a frame (issue #409,
//! 1.5 RC2: 0.4 fps, 2,293 ms on the GPU at 1.9 million walks of 11.7 rounds a frame).
//! A part of `Lower` kept in its own file to keep `lower.rs` under the repository's file size
//! limit.

#[allow(clippy::wildcard_imports)]
use super::*;

/// The root UAV the counts go to (`u245 space1`; the slots above are the host's own).
pub const SLOT_FIRE_COUNTS: u8 = 245;
/// Loops of a program with dwords of their own.
pub const FIRE_COUNT_LOOPS: u32 = 2;
/// Dwords a loop has in the buffer: a program's loops are at [`FIRE_COUNT_LOOPS`] times this
/// times its place in `by_hash::FIRE_LISTS`, in their order.
pub const FIRE_COUNT_STRIDE: u32 = 4;

#[cfg(test)]
thread_local! {
    /// For tests on this thread: what [`counting`] gives, whatever the switch and the hash say.
    pub(in crate::emit) static TEST_PLACE: std::cell::Cell<Option<Option<usize>>> = const { std::cell::Cell::new(None) };
}

/// Whether the program being lowered on this thread counts its walks, and its place among the
/// fire list programs.
pub(super) fn counting() -> Option<usize> {
    #[cfg(test)]
    if let Some(place) = TEST_PLACE.get() {
        return place;
    }
    if !crate::emit::by_hash::fire_walk_count() {
        return None;
    }
    crate::emit::by_hash::fire_index(crate::emit::by_hash::current_hash())
}

impl Lower<'_> {
    /// (`LARP_FIRE_WALK_COUNT`) At the top of the header of loop `header`, after its joins:
    /// the counts of the lanes there, by its round counter `count`. Ends in a block of its own
    /// (`self.cur`). Nothing outside the fire list programs, or with the switch off.
    pub(super) fn count_fire_round(&mut self, header: usize, count: V) {
        let Some(place) = counting() else { return };
        if self.s.threads.is_none() || self.s.mesh.is_some() || self.s.pixel || self.waterfall_loop(header) {
            return;
        }
        // the loop's place among the program's walks: its header's among those of the others
        let mut walks: Vec<usize> = self.counters.keys().copied().filter(|&h| !self.waterfall_loop(h)).collect();
        walks.sort_by_key(|&h| self.rpo[h]);
        let ordinal = walks.iter().position(|&h| h == header).unwrap_or(0).min(FIRE_COUNT_LOOPS as usize - 1) as u32;
        let c = self.cur;
        let i32t = self.s.t.i32;
        let four = self.s.m.named_struct("dx.types.fouri32", vec![i32t; 4]);
        let limit = self.iteration_limit(header);
        let (zero, one) = (self.s.m.i32(0), self.s.m.i32(1));
        let last = self.s.m.bin(c, Bin::Sub, limit, one);
        let begun = self.s.m.cmp(c, pred::EQ, count, zero);
        let yes = self.s.m.bool(true);
        let at_last = self.s.m.cmp(c, pred::EQ, count, last);
        // the lanes there of each test: the four dwords of its ballot counted
        let lanes = |l: &mut Self, bit: V| {
            let b = l.s.op(c, "waveActiveBallot", Attr::NoUnwind, four, 116, &[bit]);
            let mut n = zero;
            for k in 0..4 {
                let word = l.s.m.extract(c, b, k);
                let bits = l.s.op(c, "unaryBits.i32", Attr::ReadNone, i32t, 31, &[word]);
                n = l.s.m.bin(c, Bin::Add, n, bits);
            }
            n
        };
        let counts = [lanes(self, begun), lanes(self, yes), lanes(self, at_last)];
        let first = (place as u32 * FIRE_COUNT_LOOPS + ordinal) * FIRE_COUNT_STRIDE;
        self.add_fire_counts(first, &counts.into_iter().enumerate().map(|(k, n)| (k as u32, n)).collect::<Vec<_>>());
    }

    /// (`LARP_FIRE_WALK_COUNT`) At the program's start (`self.cur`, the entry): the lanes there,
    /// added to dword 3 of the program's first loop (its threads run). Ends in a block of its own
    /// (`self.cur`). Nothing outside the fire list programs, or with the switch off.
    pub(super) fn count_fire_entry(&mut self) {
        let Some(place) = counting() else { return };
        if self.s.threads.is_none() || self.s.mesh.is_some() || self.s.pixel {
            return;
        }
        let c = self.cur;
        let i32t = self.s.t.i32;
        let four = self.s.m.named_struct("dx.types.fouri32", vec![i32t; 4]);
        let yes = self.s.m.bool(true);
        let b = self.s.op(c, "waveActiveBallot", Attr::NoUnwind, four, 116, &[yes]);
        let mut n = self.s.m.i32(0);
        for k in 0..4 {
            let word = self.s.m.extract(c, b, k);
            let bits = self.s.op(c, "unaryBits.i32", Attr::ReadNone, i32t, 31, &[word]);
            n = self.s.m.bin(c, Bin::Add, n, bits);
        }
        self.add_fire_counts(place as u32 * FIRE_COUNT_LOOPS * FIRE_COUNT_STRIDE, &[(3, n)]);
    }

    /// One lane of the wave adds each wave-wide count `n` that is not zero to dword `first + k`
    /// of the counts. Begins in `self.cur`, ends in a block of its own (`self.cur`).
    fn add_fire_counts(&mut self, first: u32, counts: &[(u32, V)]) {
        let c = self.cur;
        let i32t = self.s.t.i32;
        let zero = self.s.m.i32(0);
        self.s.flags |= flags::WAVE_OPS;
        let lane = self.s.op(c, "waveGetLaneIndex", Attr::ReadOnly, i32t, 111, &[]);
        let lead = self.s.op(c, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[lane]);
        let elected = self.s.m.cmp(c, pred::EQ, lane, lead);
        let (mut at, join) = (self.s.m.new_block(), self.s.m.new_block());
        self.s.m.terminate(c, Term::CondBr(elected, at, join));
        let h = self.s.root_uav_handle(SLOT_FIRE_COUNTS);
        let iu = self.s.m.undef(i32t);
        for &(k, n) in counts {
            // (the count is the wave's: a uniform branch)
            let some = self.s.m.cmp(at, pred::NE, n, zero);
            let (add, next) = (self.s.m.new_block(), self.s.m.new_block());
            self.s.m.terminate(at, Term::CondBr(some, add, next));
            let byte = self.s.m.i32((first + k) * 4);
            // dx.op.atomicBinOp (78), add.
            self.s.op(add, "atomicBinOp.i32", Attr::NoUnwind, i32t, 78, &[h, zero, byte, iu, iu, n]);
            self.s.m.terminate(add, Term::Br(next));
            at = next;
        }
        self.s.m.terminate(at, Term::Br(join));
        self.cur = join;
    }

    /// Whether the loop headed by IR block `header` is a waterfall loop (`resource::Waterfall`:
    /// the console's loop over the lanes' own descriptors, which the lowering takes as one
    /// round, each lane with its own): one of its compares lies in the loop. Such loops have
    /// a round counter like any other but are no walk.
    fn waterfall_loop(&self, header: usize) -> bool {
        let p = self.x.p;
        let preds = |n: usize| p.blocks[n].preds.iter().copied().filter(|&q| self.block[q].is_some());
        // the natural loop of the header's back edges
        let mut inside: std::collections::HashSet<usize> = [header].into_iter().collect();
        let mut work: Vec<usize> = preds(header).filter(|&q| self.rpo[header] <= self.rpo[q]).collect();
        while let Some(n) = work.pop() {
            if inside.insert(n) {
                work.extend(preds(n));
            }
        }
        self.x.res.waterfall.compares.iter().any(|&(b, _)| inside.contains(&b))
    }
}

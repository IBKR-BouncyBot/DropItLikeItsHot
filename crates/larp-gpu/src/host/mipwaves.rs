//! `LARP_MIPS_SEND_FAST=1` (off by default; larpcity/larp #4404 by
//! RodriMora, by way of vodka v0.5.0): [`Host::mips_send`]'s list recorded
//! with
//!
//! - a texture's entry found by a map once a send has [`SEEN_MAP_FROM`]
//!   textures or more (a linear search below that, as before: world entry
//!   and scene cuts send thousands of ops over a thousand or more
//!   textures, and the search alone took 1.7–2.4 ms a send);
//! - the copies in waves ([`waves`]): every barrier a wave needs in one
//!   `ResourceBarrier` call ahead of its copies, a new wave only where a
//!   texture's copy state changes (a destination read as a source, or the
//!   reverse). Before, each upload and card copy made its own barrier call
//!   (up to 116 in one send).
//!
//! The copies run in the order they were queued; each texture has the same
//! states, in the same order, as before; every texture ends in its resting
//! state. A copy of a texture into itself (which `crate::mips` never queues)
//! is skipped, said once, where the old way moved one texture to two states.
//!
//! A child module of `host`, split out of it to keep that file under the
//! asset policy's size limit.

use std::collections::HashMap;
use std::sync::Arc;

use windows::Win32::Graphics::Direct3D12::*;

use crate::cpuports::{self as ports, MIPS_SEND};
use crate::mips::Op;
use crate::texevents::Hosted;

use super::{mipstat, transition};

/// Textures in one send from which they are found by a map.
const SEEN_MAP_FROM: usize = 96;

/// A texture of one send: its host copy and the state the list left it in.
pub(super) struct Seen {
    pub(super) hosted: Arc<Hosted>,
    pub(super) texture: ID3D12Resource,
    pub(super) state: D3D12_RESOURCE_STATES,
}

/// The entries of one send's textures, found by a search or, past
/// [`SEEN_MAP_FROM`], by a map of their [`Hosted`]'s address.
#[derive(Default)]
struct Index(Option<HashMap<usize, usize>>);

impl Index {
    /// `hosted`'s entry in `seen`, added if new; `None` for a texture the
    /// host had no memory for (no copy, no state).
    fn find(&mut self, seen: &mut Vec<Seen>, hosted: &Arc<Hosted>) -> Option<usize> {
        let key = Arc::as_ptr(hosted) as usize;
        let found = match &self.0 {
            Some(map) => map.get(&key).copied(),
            None => seen.iter().position(|s| Arc::ptr_eq(&s.hosted, hosted)),
        };
        if found.is_some() {
            return found;
        }
        let texture = hosted.texture(crate::texevents::Maker::Drain)?.clone();
        let state = if hosted.ready() { hosted.rest() } else { D3D12_RESOURCE_STATE_COPY_DEST };
        let i = seen.len();
        seen.push(Seen { hosted: hosted.clone(), texture, state });
        match &mut self.0 {
            Some(map) => {
                map.insert(key, i);
            }
            None if seen.len() >= SEEN_MAP_FROM => {
                self.0 = Some(seen.iter().enumerate().map(|(i, s)| (Arc::as_ptr(&s.hosted) as usize, i)).collect());
            }
            None => {}
        }
        Some(i)
    }
}

/// One upload or card copy, by its textures' entries.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    Upload(usize),
    Copy { from: usize, into: usize },
}

/// A barrier of [`waves`]: entry, state before, state after.
type Move = (usize, D3D12_RESOURCE_STATES, D3D12_RESOURCE_STATES);

/// What [`waves`] did.
#[derive(Default, Debug, PartialEq, Eq)]
struct WaveCounts {
    waves: u64,
    /// Steps that needed a barrier: the old way's barrier calls.
    old_calls: u64,
}

/// Splits `steps` into waves and hands each to `wave` with the barriers
/// that go ahead of it and its steps' indices, in order. A wave ends where
/// a step needs a texture of the wave in another copy state than the wave
/// has it in. `states` (each entry's state now) ends as the last wave left
/// them. A copy of an entry into itself is skipped (no state holds both).
fn waves(states: &mut [D3D12_RESOURCE_STATES], steps: &[Step], mut wave: impl FnMut(&[Move], &[usize])) -> WaveCounts {
    // Per entry: the wave that last used it (0: none) and its state there.
    let mut used: Vec<(u32, D3D12_RESOURCE_STATES)> = states.iter().map(|&s| (0, s)).collect();
    let mut moves: Vec<Move> = Vec::new();
    let mut in_wave: Vec<usize> = Vec::new();
    let mut now = 1u32;
    let mut counts = WaveCounts::default();
    for (n, &step) in steps.iter().enumerate() {
        let (wanted, count) = match step {
            Step::Upload(i) => ([(i, D3D12_RESOURCE_STATE_COPY_DEST); 2], 1),
            Step::Copy { from, into } if from == into => continue,
            Step::Copy { from, into } => {
                ([(from, D3D12_RESOURCE_STATE_COPY_SOURCE), (into, D3D12_RESOURCE_STATE_COPY_DEST)], 2)
            }
        };
        let wanted = &wanted[..count];
        // (A texture the wave has in another state.)
        if wanted.iter().any(|&(i, s)| used[i].0 == now && used[i].1 != s) {
            wave(&moves, &in_wave);
            counts.waves += 1;
            moves.clear();
            in_wave.clear();
            now += 1;
        }
        let mut moved = false;
        for &(i, s) in wanted {
            if states[i] != s {
                moves.push((i, states[i], s));
                states[i] = s;
                moved = true;
            }
            used[i] = (now, s);
        }
        counts.old_calls += u64::from(moved);
        in_wave.push(n);
    }
    if !moves.is_empty() || !in_wave.is_empty() {
        wave(&moves, &in_wave);
        counts.waves += 1;
    }
    counts
}

/// Records `ops` into `list` as [`Host::mips_send`] does, in waves: the
/// textures' entries into `seen` (each left in its resting state), the
/// handles shown into `shows`, the upload buffers into `buffers`. Does not
/// close the list.
///
/// # Safety
/// `list` is open; the textures and buffers of `ops` live until the list
/// has run.
pub(super) unsafe fn record(
    list: &ID3D12GraphicsCommandList,
    ops: &[Op],
    seen: &mut Vec<Seen>,
    shows: &mut Vec<(u64, Arc<Hosted>)>,
    buffers: &mut Vec<Arc<crate::host::uploadpool::PooledUpload>>,
) {
    let mut index = Index::default();
    let mut steps: Vec<(Step, usize)> = Vec::with_capacity(ops.len());
    let mut self_copies = 0;
    for (n, op) in ops.iter().enumerate() {
        match op {
            Op::Upload { into, buffer, copies } => {
                mipstat::add(mipstat::UPLOADS, 1);
                mipstat::add(mipstat::UPLOAD_REGIONS, copies.len());
                buffers.push(buffer.clone());
                if let Some(i) = index.find(seen, into) {
                    steps.push((Step::Upload(i), n));
                }
            }
            Op::Copy { from, into, subresources } => {
                mipstat::add(mipstat::COPIES, 1);
                mipstat::add(mipstat::COPY_REGIONS, subresources.len());
                let (Some(f), Some(i)) = (index.find(seen, from), index.find(seen, into)) else {
                    continue;
                };
                if f == i {
                    self_copies += 1;
                    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                    if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                        tracing::warn!("mip handles: a card copy of a texture into itself skipped (LARP_MIPS_SEND_FAST; said once)");
                    }
                    continue;
                }
                steps.push((Step::Copy { from: f, into: i }, n));
            }
            Op::Shows { handle, hosted } => {
                let _ = index.find(seen, hosted);
                shows.push((*handle, hosted.clone()));
            }
        }
    }
    let mut states: Vec<D3D12_RESOURCE_STATES> = seen.iter().map(|s| s.state).collect();
    let only: Vec<Step> = steps.iter().map(|&(s, _)| s).collect();
    let mut barriers: Vec<D3D12_RESOURCE_BARRIER> = Vec::new();
    let mut calls = 0u64;
    let counts = waves(&mut states, &only, |moves, in_wave| {
        if !moves.is_empty() {
            barriers.clear();
            barriers.extend(moves.iter().map(|&(i, before, after)| transition(&seen[i].texture, before, after)));
            calls += 1;
            // SAFETY: the caller's.
            unsafe { list.ResourceBarrier(&barriers) };
        }
        for &k in in_wave {
            let (step, n) = steps[k];
            // SAFETY: the caller's; the locations name live resources and
            // subresources inside them.
            unsafe {
                match (step, &ops[n]) {
                    (Step::Upload(into), Op::Upload { buffer, copies, .. }) => {
                        for &(subresource, footprint) in copies {
                            let to = D3D12_TEXTURE_COPY_LOCATION {
                                pResource: std::mem::transmute_copy(&seen[into].texture),
                                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: subresource },
                            };
                            let from = D3D12_TEXTURE_COPY_LOCATION {
                                pResource: std::mem::transmute_copy(buffer.resource()),
                                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
                            };
                            list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                        }
                    }
                    (Step::Copy { from: f, into }, Op::Copy { subresources, .. }) => {
                        for &(source, destination) in subresources {
                            let to = D3D12_TEXTURE_COPY_LOCATION {
                                pResource: std::mem::transmute_copy(&seen[into].texture),
                                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: destination },
                            };
                            let from = D3D12_TEXTURE_COPY_LOCATION {
                                pResource: std::mem::transmute_copy(&seen[f].texture),
                                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: source },
                            };
                            list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                        }
                    }
                    _ => unreachable!("a step is made from its own op"),
                }
            }
        }
    });
    // Every texture of the list to its resting state.
    barriers.clear();
    for (i, s) in seen.iter_mut().enumerate() {
        let rest = s.hosted.rest();
        if states[i] != rest {
            barriers.push(transition(&s.texture, states[i], rest));
        }
        s.state = rest;
    }
    if !barriers.is_empty() {
        calls += 1;
        // SAFETY: the caller's.
        unsafe { list.ResourceBarrier(&barriers) };
    }
    MIPS_SEND.add(ports::MS_SENDS, 1);
    MIPS_SEND.add(ports::MS_OPS, ops.len() as u64);
    MIPS_SEND.add(ports::MS_MAPPED, u64::from(index.0.is_some()));
    MIPS_SEND.add(ports::MS_WAVES, counts.waves);
    MIPS_SEND.add(ports::MS_BARRIER_CALLS, calls);
    // (The old way's last call, to the resting states, is the same.)
    MIPS_SEND.add(ports::MS_OLD_CALLS, counts.old_calls + u64::from(!barriers.is_empty()));
    MIPS_SEND.add(ports::MS_SELF_COPIES, self_copies);
}

#[cfg(test)]
mod tests {
    use super::{Move, Step, WaveCounts, waves};
    use windows::Win32::Graphics::Direct3D12::*;

    const SRV: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE;
    const DST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_COPY_DEST;
    const SRC: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_COPY_SOURCE;

    type Wave = (Vec<Move>, Vec<usize>);

    fn run(initial: &[D3D12_RESOURCE_STATES], steps: &[Step]) -> (Vec<Wave>, Vec<D3D12_RESOURCE_STATES>, WaveCounts) {
        let mut states = initial.to_vec();
        let mut all = Vec::new();
        let counts = waves(&mut states, steps, |moves, in_wave| all.push((moves.to_vec(), in_wave.to_vec())));
        (all, states, counts)
    }

    /// The old way, one step at a time: each step's barriers, then its copy.
    fn one_by_one(initial: &[D3D12_RESOURCE_STATES], steps: &[Step]) -> Vec<(usize, D3D12_RESOURCE_STATES)> {
        let mut states = initial.to_vec();
        let mut history = Vec::new();
        for &step in steps {
            let wanted: Vec<(usize, D3D12_RESOURCE_STATES)> = match step {
                Step::Upload(i) => vec![(i, DST)],
                Step::Copy { from, into } if from == into => continue,
                Step::Copy { from, into } => vec![(from, SRC), (into, DST)],
            };
            for (i, s) in wanted {
                states[i] = s;
                history.push((i, s));
            }
        }
        history
    }

    #[test]
    fn disjoint_copies_and_uploads_are_one_wave() {
        let (w, states, counts) = run(
            &[SRV, DST, SRV, DST, SRV, DST, SRV],
            &[Step::Copy { from: 0, into: 1 }, Step::Copy { from: 2, into: 3 }, Step::Copy { from: 4, into: 5 }, Step::Upload(6)],
        );
        assert_eq!(w, vec![(vec![(0, SRV, SRC), (2, SRV, SRC), (4, SRV, SRC), (6, SRV, DST)], vec![0, 1, 2, 3])]);
        assert_eq!(states, vec![SRC, DST, SRC, DST, SRC, DST, DST]);
        assert_eq!(counts, WaveCounts { waves: 1, old_calls: 4 });
    }

    #[test]
    fn an_upload_then_a_copy_from_it_are_two_waves() {
        let (w, states, _) = run(&[DST, DST], &[Step::Upload(0), Step::Copy { from: 0, into: 1 }]);
        assert_eq!(w, vec![(vec![], vec![0]), (vec![(0, DST, SRC)], vec![1])]);
        assert_eq!(states, vec![SRC, DST]);
    }

    #[test]
    fn a_copy_then_an_upload_into_its_source_are_two_waves() {
        let (w, states, _) = run(&[SRV, DST], &[Step::Copy { from: 0, into: 1 }, Step::Upload(0)]);
        assert_eq!(w, vec![(vec![(0, SRV, SRC)], vec![0]), (vec![(0, SRC, DST)], vec![1])]);
        assert_eq!(states, vec![DST, DST]);
    }

    #[test]
    fn the_same_state_again_stays_in_the_wave() {
        let (w, states, _) = run(
            &[SRV, DST, DST],
            &[Step::Copy { from: 0, into: 1 }, Step::Copy { from: 0, into: 2 }, Step::Upload(1), Step::Upload(1)],
        );
        assert_eq!(w, vec![(vec![(0, SRV, SRC)], vec![0, 1, 2, 3])]);
        assert_eq!(states, vec![SRC, DST, DST]);
    }

    #[test]
    fn a_copy_into_itself_is_skipped() {
        let (w, states, _) =
            run(&[SRV, DST], &[Step::Upload(1), Step::Copy { from: 0, into: 0 }, Step::Copy { from: 1, into: 0 }]);
        assert_eq!(w, vec![(vec![], vec![0]), (vec![(1, DST, SRC), (0, SRV, DST)], vec![2])]);
        assert_eq!(states, vec![DST, SRC]);
    }

    /// Every texture passes through the same states in the same order as
    /// one step at a time, each step runs once and in order, and a wave
    /// never has a texture in two states.
    #[test]
    fn waves_keep_each_textures_states_and_the_steps_order() {
        // A small fixed pseudo-random mix over 6 textures.
        let mut x = 0x2545_f491_u32;
        let mut next = |n: u32| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x % n) as usize
        };
        for _ in 0..200 {
            let initial: Vec<_> = (0..6).map(|_| [SRV, DST, SRC][next(3)]).collect();
            let steps: Vec<Step> = (0..next(30) + 1)
                .map(|_| if next(3) == 0 { Step::Upload(next(6)) } else { Step::Copy { from: next(6), into: next(6) } })
                .collect();
            let (w, states, _) = run(&initial, &steps);
            let mut replay = initial.clone();
            let mut history = Vec::new();
            let mut order = Vec::new();
            for (moves, in_wave) in &w {
                for &(i, before, after) in moves {
                    assert_eq!(replay[i], before);
                    replay[i] = after;
                }
                // Within the wave each step finds its textures in the states it needs.
                for &k in in_wave {
                    match steps[k] {
                        Step::Upload(i) => {
                            assert_eq!(replay[i], DST);
                            history.push((i, DST));
                        }
                        Step::Copy { from, into } => {
                            assert_eq!(replay[from], SRC);
                            assert_eq!(replay[into], DST);
                            history.push((from, SRC));
                            history.push((into, DST));
                        }
                    }
                    order.push(k);
                }
            }
            assert_eq!(replay, states);
            let expected: Vec<usize> =
                (0..steps.len()).filter(|&k| !matches!(steps[k], Step::Copy { from, into } if from == into)).collect();
            assert_eq!(order, expected);
            assert_eq!(history, one_by_one(&initial, &steps));
        }
    }
}

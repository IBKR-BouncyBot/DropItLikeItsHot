//! An unchanged placed view can outlive its allocation across a renderer
//! reset. Keep watching it, but stop refreshing a loose CPU copy for a
//! range now partly owned by the GPU (adapted from upstream #5071, CREDITS.md).

use super::{Picked, Picks, View};
use crate::descriptor::host::{buffer_extent, buffer_range, buffer_watch};

impl Picks {
    /// Called only for slots absent from the write list, before either
    /// version of the heap pass takes the old pick out of its indexes.
    pub(super) fn defer_taken(&mut self, slot: u32, current: impl FnOnce() -> Option<View>) -> bool {
        let Some(pick) = self.slots.get(&slot) else { return false };
        let (start, end) = pick.watch;
        if end <= start
            || !crate::regions::touches_taken(start as usize, (end - start) as usize)
            || crate::shadow::keep_mirror(start, end)
        {
            return false;
        }
        // Check the live record too, including inline placed views. Ended
        // entries, different ranges and resource views must still resolve.
        let Some(view) = current() else { return false };
        if !matches!(&view, View::Placed(_, r, _) if r[0] == 1) {
            return false;
        }
        let Some((at, len)) = buffer_range(&view) else { return false };
        if len == 0
            || buffer_watch(at, len, buffer_extent(&view)) != pick.watch
            || !crate::regions::touches_taken(at as usize, len as usize)
        {
            return false;
        }
        if pick.copy.is_some() {
            let deferred = Picked { copy: None, watch: pick.watch, entry: pick.entry };
            self.take(slot);
            self.put(slot, deferred);
            static FIRST: std::sync::Once = std::sync::Once::new();
            FIRST.call_once(|| tracing::info!(slot, len, "taken view guard deferred a stale placed buffer view"));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{descriptor, regions, shadow};

    fn placed(address: u64, bytes: u32) -> View {
        let mut r = [0; 14];
        r[0] = 1; // buffer
        r[4] = bytes;
        let mut d = [0; 16];
        d[0] = 42; // R32_UINT
        d[1] = 1;
        d[2] = 5768; // default component mapping
        d[6] = bytes / 4;
        (d[10], d[11]) = (address as u32, (address >> 32) as u32);
        View::Placed(false, r, d)
    }

    #[test]
    fn only_a_live_straddling_placed_view_defers_and_keeps_its_watch() {
        const BASE: u64 = 0x7e30_1000_0000;
        let mut picks = Picks::default();
        let at = BASE + 192;
        let watch = (at, at + 124);
        picks.put(7, Picked { copy: None, watch, entry: Some(12) });
        assert!(!picks.defer_taken(7, || unreachable!()));
        for bytes in [264, 296] {
            assert!(regions::take(BASE as usize, bytes));
            shadow::register(1, BASE, bytes as u64);
            assert!(!picks.defer_taken(7, || None));
            assert!(!picks.defer_taken(7, || Some(View::Shader(0, None))));
            assert!(!picks.defer_taken(7, || Some(placed(at + 16, 124))));
            assert!(picks.defer_taken(7, || Some(placed(at, 124))));
            assert!(picks.by_entry.contains(&(12, 7)));
            let mut slots = Vec::new();
            picks.by_watch.meeting(&[(BASE, BASE + bytes as u64)], &mut slots);
            assert_eq!(slots, [7]);
            shadow::unregister(1, BASE);
            assert_eq!(regions::untake(BASE as usize), Some(BASE as usize + bytes));
            assert!(!picks.defer_taken(7, || unreachable!()));
        }
    }

    #[test]
    fn a_registered_owner_covering_the_whole_view_gets_the_normal_lookup() {
        const BASE: u64 = 0x7e30_1100_0000;
        let watch = (BASE + 48, BASE + 48 + 124);
        let mut picks = Picks::default();
        picks.put(7, Picked { copy: None, watch, entry: None });
        assert!(regions::take(BASE as usize, 196));
        shadow::register(1, BASE, 196);
        assert!(!picks.defer_taken(7, || unreachable!()));
        shadow::unregister(1, BASE);
        assert_eq!(regions::untake(BASE as usize), Some(BASE as usize + 196));
    }

    #[test]
    fn an_address_taken_again_is_judged_by_its_new_owner() {
        const BASE: u64 = 0x7e30_1200_0000;
        let at = BASE + 192;
        let mut picks = Picks::default();
        picks.put(7, Picked { copy: None, watch: (at, at + 124), entry: None });
        // The first owner straddles the view: deferred.
        assert!(regions::take(BASE as usize, 264));
        assert!(picks.defer_taken(7, || Some(placed(at, 124))));
        assert_eq!(regions::untake(BASE as usize), Some(BASE as usize + 264));
        // The same address taken again, ending where the view begins: the usual lookup.
        assert!(regions::take(BASE as usize, 192));
        assert!(!picks.defer_taken(7, || Some(placed(at, 124))));
        assert_eq!(regions::untake(BASE as usize), Some(BASE as usize + 192));
        // A new owner whose first byte is the view's last: deferred again.
        let last = at as usize + 123;
        assert!(regions::take(last, 64));
        assert!(picks.defer_taken(7, || Some(placed(at, 124))));
        assert_eq!(picks.views, 0);
        assert_eq!(regions::untake(last), Some(last + 64));
        // Released: nothing taken under the watch, not even the live record is read.
        assert!(!picks.defer_taken(7, || unreachable!()));
    }

    // Run separately with the switch off and on. Use a real D3D12 heap,
    // local bytes and the same view sizes as the recurring stale reads.
    #[test]
    #[ignore = "requires D3D12, run in isolation"]
    fn heap_pass_rechecks_an_untouched_slot_and_recovers_after_release() {
        use super::super::{HEAP_PICKS, State};
        use std::sync::atomic::Ordering::Relaxed;

        let mut records = [0u64; 256];
        let mut heap = descriptor::test_view_heap();
        heap.start = records.as_mut_ptr() as u64;
        let host = heap.host().unwrap();
        let list = crate::host::host().unwrap().new_list().unwrap();
        let data = [123u128; 32];
        let base = data.as_ptr() as usize;
        let at = base + 192;
        let handle = heap.handle(0).unwrap();
        let View::Placed(_, r, d) = placed(at as u64, 124) else { unreachable!() };
        descriptor::create_placed_srv(std::ptr::null_mut(), &r, &d, handle);
        host.mirror(0, handle, false);
        let pass = |frame| {
            State::heap_pass(&heap, host, &list, frame);
            let kept = HEAP_PICKS.lock().unwrap();
            let picks = &kept.as_ref().unwrap()[&(std::ptr::from_ref(host) as usize)];
            let pick = &picks.slots[&0];
            assert_eq!(pick.watch, (at as u64, at as u64 + 124));
            assert_eq!(picks.views, u32::from(pick.copy.is_some()));
            assert_eq!(picks.spans.len(), picks.views as usize);
            pick.copy.clone()
        };
        assert!(pass(1).is_some());
        assert!(pass(2).is_some()); // consume the first mirror's notification
        assert!(regions::take(base, 264));
        descriptor::stage::changed(base as u64, base as u64 + 264);
        let guarded = regions::taken_view_guard();
        let before = regions::STALE[0].load(Relaxed);
        if let Some((copy, from, to)) = pass(3) {
            copy.update(from as usize, (to - from) as usize);
        }
        let reads = regions::STALE[0].load(Relaxed) - before;
        eprintln!("taken view guard {guarded}, stale CPU reads {reads}");
        assert_eq!(reads, u64::from(!guarded));
        assert_eq!(pass(4).is_none(), guarded);
        // Even an identical descriptor copy must go through normal lookup.
        host.mirror(0, handle, false);
        if guarded {
            assert!(pass(5).is_some());
            descriptor::stage::changed(base as u64, base as u64 + 264);
            assert!(pass(6).is_none());
        }
        let end = regions::untake(base);
        shadow::let_go_taken(base as u64, end); // no shadow row left
        assert!(pass(7).is_some());
        list.close();
        list.release();
        std::hint::black_box(&data);
        std::hint::black_box(&records);
    }
}

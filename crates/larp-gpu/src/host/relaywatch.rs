//! The relay's wait for the card, sliced and said (#442): [`relay_wait_card`].

use std::sync::atomic::Ordering;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::WaitForSingleObject;

use super::{FINISHED, Host, STARTED, cardwait, fail, flights_of, line, say_flights, wait_card};

/// The relay's first look at a wait for the card that has not ended, in
/// milliseconds; then one look every [`RELAY_WATCH_EVERY_MS`].
const RELAY_WATCH_FIRST_MS: u32 = 5_000;
const RELAY_WATCH_EVERY_MS: u32 = 10_000;

/// The relay's wait for the first flight in the line: `queue`'s fence at
/// `target` (#442). The stall report names the wait `CardWait at <target>`.
/// Off the debugging aids and `LARP_CARD_WAIT` this was one wait with no
/// end and no line: a card that stopped (a hang Windows resets only after
/// `TdrDelay`, a queue held at a wait for a fence nothing signals) showed
/// only as "CardWait" in the stall report, 20 s later, before the title's
/// watchdog ended the run. Now the wait is taken in slices: past
/// [`RELAY_WATCH_FIRST_MS`], and every [`RELAY_WATCH_EVERY_MS`] after, a
/// warning says both queues' fences (reached and signalled), the device's
/// state and the flights in the air; the first time in a run also each
/// flight's lists and their pipelines ([`say_flights`]). A device found
/// removed ends the run through [`fail`] (the device-removed report, with
/// `LARP_D3D12_DRED`'s data where it is on). A fence found past the target
/// with the event not set is said and the wait left (the relay looks again).
/// `LARP_CARD_WAIT` keeps its own wait ([`wait_card`]).
pub(super) fn relay_wait_card(host: &Host, event: HANDLE, queue: usize, target: u64) {
    if cardwait::mode() != 0 {
        wait_card(event, "the relay");
        return;
    }
    let _noted = crate::stall::doing(crate::stall::Doing::CardWait, target);
    let started = std::time::Instant::now();
    let mut looks = 0u32;
    loop {
        let slice = if looks == 0 { RELAY_WATCH_FIRST_MS } else { RELAY_WATCH_EVERY_MS };
        // SAFETY: an event of ours.
        if unsafe { WaitForSingleObject(event, slice) } != windows::Win32::Foundation::WAIT_TIMEOUT {
            if looks > 0 {
                tracing::warn!(
                    "relay: the card reached {} fence {target} after all, {} ms after the wait began",
                    crate::queues::name(queue),
                    started.elapsed().as_millis()
                );
            }
            return;
        }
        looks += 1;
        // SAFETY: plain queries.
        let completed = host.fences.each_ref().map(|f| unsafe { f.GetCompletedValue() });
        let signalled = host.signalled.each_ref().map(|v| v.load(Ordering::Acquire));
        // SAFETY: a plain query.
        let removed = unsafe { host.device.GetDeviceRemovedReason() }.err();
        let (flights, lists, oldest, newest) = {
            let line = line();
            let f = flights_of(&line);
            (f.len(), f.iter().map(|f| f.order.len()).sum::<usize>(), f.first().map(|f| f.number), f.last().map(|f| f.number))
        };
        tracing::warn!(
            "relay: the card has not reached {} fence {target} for {} ms: {} {}; graphics fence reached {} of {} \
             signalled, compute {} of {}; device {}; {flights} flights in the air ({lists} lists, submissions {oldest:?} to \
             {newest:?}); submissions started {}, finished {}",
            crate::queues::name(queue),
            started.elapsed().as_millis(),
            crate::queues::name(queue),
            relay_reading(completed[queue], target, signalled[queue]),
            completed[crate::queues::GRAPHICS],
            signalled[crate::queues::GRAPHICS],
            completed[crate::queues::COMPUTE],
            signalled[crate::queues::COMPUTE],
            removed.as_ref().map_or_else(|| "not removed".to_owned(), |e| format!("removed: {e}")),
            STARTED.load(Ordering::Relaxed),
            FINISHED.load(Ordering::Relaxed),
        );
        static LISTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !LISTED.swap(true, Ordering::Relaxed) {
            let line = line();
            say_flights(&flights_of(&line), "relay: in the air", 1, false);
        }
        if removed.is_some() {
            fail(format_args!(
                "host GPU device removed while the relay waited for {} fence {target}",
                crate::queues::name(queue)
            ));
        }
        if completed[queue] >= target {
            tracing::warn!("relay: the fence passed {target} but its event was not set; looked again");
            return;
        }
    }
}

/// What a fence that `reached` of the `target` a wait is for, with
/// `signalled` sent to its queue, says of the card.
fn relay_reading(reached: u64, target: u64, signalled: u64) -> &'static str {
    if reached == u64::MAX {
        "fence at its removed-device value"
    } else if reached >= target {
        "fence past the target (the event was not set)"
    } else if target > signalled {
        "target past every value signalled (a wait nothing will end: a layer bug)"
    } else {
        "fence short of the target (the card has not finished the flight's work: a hang, or its queue held at a wait \
         for the other queue's fence)"
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_relay_reads_a_fence_it_waits_for() {
        assert!(super::relay_reading(u64::MAX, 5, 9).contains("removed-device"));
        assert!(super::relay_reading(5, 5, 9).contains("past the target"));
        assert!(super::relay_reading(3, 10, 9).contains("nothing will end"));
        assert!(super::relay_reading(3, 5, 9).contains("short of the target"));
    }

}

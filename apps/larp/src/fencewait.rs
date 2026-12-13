//! `LARP_FENCE_WAITONADDRESS=1` (off by default; larpcity/larp #4477 by
//! ExzoTikStyle, merged upstream as 25234f619, carried in vodka v0.5.0): the
//! title's wait for a fence to reach a value spins on the value. Detoured, it
//! looks once, spins 64 times, then sleeps in `WaitOnAddress` (1 ms at most
//! a time) on the fence's value, which `larp_gpu`'s `fence::set` wakes. A
//! wait it cannot read the same way (another comparison, a context, no or
//! an unaligned value, a fence at `u64::MAX`) runs the title's own.
//!
//! Every [`LINE_EVERY`] a line says how the waits ended: at the first look,
//! in the spin, woken, or at a 1 ms timeout (a value written elsewhere than
//! `fence::set` ends its waits by timeouts only), and how many fell back.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static DEFAULT_COMPARE: AtomicUsize = AtomicUsize::new(0);

/// How the waits ended since the start: at the first look, in the spin,
/// woken, after a timeout; the timeouts slept; waits left to the title's own.
static FAST: AtomicU64 = AtomicU64::new(0);
static SPIN: AtomicU64 = AtomicU64::new(0);
static WOKEN: AtomicU64 = AtomicU64::new(0);
static TIMED_OUT: AtomicU64 = AtomicU64::new(0);
static TIMEOUTS: AtomicU64 = AtomicU64::new(0);
static FALLBACKS: AtomicU64 = AtomicU64::new(0);

const LINE_EVERY: Duration = Duration::from_secs(60);

/// Installs the detour on the build we have it for, with
/// `LARP_FENCE_WAITONADDRESS=1`, or with a live file (`LARP_LIVE_FILE`,
/// `larp_core::live`), which may turn the switch on later: the detour then
/// calls the title's own wait while the switch is off. Call before the
/// title runs.
pub fn install(blake3_hex: &str, base: usize) {
    let on = larp_hle::wait_on_address_on();
    if !on && !larp_core::live::enabled() {
        return;
    }
    let Some(hook) = larp_game::hooks::hooks(blake3_hex).and_then(|h| h.fence_wait) else {
        if on {
            tracing::warn!("hook: no fence wait for this build (LARP_FENCE_WAITONADDRESS): the title's own spins");
        } else {
            tracing::info!("live switches: no fence wait for this build; LARP_FENCE_WAITONADDRESS cannot go on");
        }
        return;
    };
    DEFAULT_COMPARE.store(base + hook.default_compare, Ordering::Relaxed);
    let f = hook.wait;
    // SAFETY: this build's entry and its bytes are known, and the title has
    // not started yet.
    match unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, detour as *const () as usize, &ORIGINAL) } {
        Ok(()) => {
            if on {
                tracing::info!("hook: the title's fence wait sleeps on the value (LARP_FENCE_WAITONADDRESS=1)");
            } else {
                tracing::info!("hook: the title's fence wait detoured for the live file; its own while LARP_FENCE_WAITONADDRESS is off");
            }
            let _ = std::thread::Builder::new().name("larp-fencewait-line".into()).spawn(|| {
                loop {
                    std::thread::sleep(LINE_EVERY);
                    line();
                }
            });
        }
        Err(error) => tracing::warn!(%error, "hook: the title's fence wait could not be detoured (LARP_FENCE_WAITONADDRESS)"),
    }
}

/// The waits' line, counts since the last one.
fn line() {
    static LAST: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
    let now = [&FAST, &SPIN, &WOKEN, &TIMED_OUT, &TIMEOUTS, &FALLBACKS].map(|c| c.load(Ordering::Relaxed));
    let d: [u64; 6] = std::array::from_fn(|i| now[i].saturating_sub(LAST[i].swap(now[i], Ordering::Relaxed)));
    tracing::info!(
        "cpu ports: LARP_FENCE_WAITONADDRESS last {} s: title fence waits ended at the first look {}, in the spin {}, \
         woken {}, after a 1 ms timeout {} ({} timeouts slept); left to the title's own {}",
        LINE_EVERY.as_secs(),
        d[0],
        d[1],
        d[2],
        d[3],
        d[4],
        d[5],
    );
}

#[repr(C)]
struct FenceDesc {
    context: usize,
    compare: usize,
}

/// The title's comparison: `observed` has reached `expected`, the counter
/// wrapping.
fn reached(observed: u64, expected: u64) -> bool {
    observed.wrapping_sub(expected) & 0x0080_0000_0000_0000 == 0
}

extern "system" fn detour(obj: *const c_void, expected: u64, desc: *const FenceDesc, mode: u8) {
    let original = || {
        type Original = extern "system" fn(*const c_void, u64, *const FenceDesc, u8);
        // SAFETY: the detour saved the original, of this signature.
        let original: Original = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
        original(obj, expected, desc, mode);
    };
    // Put in for the live file with the switch off now: the title's own, not counted.
    if !larp_hle::wait_on_address_on() {
        return original();
    }
    let fallback = || {
        FALLBACKS.fetch_add(1, Ordering::Relaxed);
        original();
    };
    if obj.is_null() || desc.is_null() {
        return fallback();
    }
    // SAFETY: the title passes a live descriptor for the call.
    let desc = unsafe { &*desc };
    if desc.context != 0 || desc.compare != DEFAULT_COMPARE.load(Ordering::Relaxed) {
        return fallback();
    }
    type Address = extern "system" fn(*const c_void) -> u64;
    // SAFETY: the title's fence is one of ours (`larp_gpu`'s `fence`), whose
    // table has the value's address at 0x60.
    let address: Address = unsafe {
        let table = *obj.cast::<*const usize>();
        std::mem::transmute(*table.add(0x60 / size_of::<usize>()))
    };
    let at = address(obj);
    if at == 0 || at & 7 != 0 {
        return fallback();
    }
    // SAFETY: the fence's aligned value, alive for the call.
    let value = unsafe { &*(at as *const AtomicU64) };
    let mut observed = value.load(Ordering::Acquire);
    if observed == u64::MAX {
        return fallback();
    }
    if reached(observed, expected) {
        FAST.fetch_add(1, Ordering::Relaxed);
        return;
    }
    for _ in 0..64 {
        std::hint::spin_loop();
        observed = value.load(Ordering::Acquire);
        if observed == u64::MAX {
            return fallback();
        }
        if reached(observed, expected) {
            SPIN.fetch_add(1, Ordering::Relaxed);
            return;
        }
    }
    loop {
        // SAFETY: the fence's aligned value, and a local of the same size.
        let woken = unsafe { larp_hle::wait_on_address(at as *const c_void, (&raw const observed).cast(), 8, 1) };
        observed = value.load(Ordering::Acquire);
        if observed == u64::MAX {
            return fallback();
        }
        if reached(observed, expected) {
            (if woken { &WOKEN } else { &TIMED_OUT }).fetch_add(1, Ordering::Relaxed);
            return;
        }
        if !woken {
            TIMEOUTS.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::reached;

    #[test]
    fn waits_use_the_titles_wrapping_comparison() {
        assert!(reached(42, 42));
        assert!(!reached(41, 42));
        assert!(reached(1, u64::MAX - 1));
        assert!(!reached(0x0080_0000_0000_0000, 0));
    }
}

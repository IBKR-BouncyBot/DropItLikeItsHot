//! `LARP_PIPELINE_WAIT_BOOST=1` (off by default; after vodka v0.5.0's
//! lesson, skuza-oss: a list thread waited seconds in the driver's pipeline
//! creation while the compiler threads ran below it): a pipeline worker
//! (below normal priority) making a pipeline a title thread waits for runs
//! at normal priority until it has made it, then goes back to the priority
//! it had. Aimed at the one make that held a draw for 76 s (#301).
//!
//! Workers say what they make ([`making`]) and title threads what they wait
//! for ([`waits`]), under one lock: whichever comes second raises the
//! worker, and the worker puts its own priority back when the make ends.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

use windows_sys::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, GetThreadPriority, OpenThread, SetThreadPriority,
    THREAD_PRIORITY_NORMAL, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SET_INFORMATION,
};

use crate::cpuports::{self as ports, PIPELINE_BOOST};

use super::Pending;

/// A worker making a pipeline: its thread's handle (as an address), its
/// priority before a raise, and when it was raised.
struct Maker {
    thread: usize,
    raised: Option<(i32, Instant)>,
}

#[derive(Default)]
struct Boost {
    /// By pipeline: the worker making it.
    making: HashMap<usize, Maker>,
    /// By pipeline: title threads waiting for it.
    waited: HashMap<usize, u32>,
}

static BOOST: Mutex<Option<Boost>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Boost) -> R) -> R {
    f(BOOST.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Boost::default))
}

fn key(p: &Pending) -> usize {
    std::ptr::from_ref(p) as usize
}

/// This thread's handle with the rights to read and set its priority,
/// opened once per thread (workers live as long as the process).
fn this_thread() -> Option<usize> {
    thread_local! {
        static OWN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }
    let own = OWN.get();
    if own != 0 {
        return Some(own);
    }
    // SAFETY: a plain call for this thread's own id.
    let handle = unsafe {
        OpenThread(THREAD_SET_INFORMATION | THREAD_QUERY_LIMITED_INFORMATION, 0, GetCurrentThreadId())
    } as usize;
    (handle != 0).then(|| {
        OWN.set(handle);
        handle
    })
}

/// Raises `m`'s thread to normal priority if it is below it.
fn raise(m: &mut Maker) {
    if m.raised.is_some() {
        return;
    }
    // SAFETY: a handle of a worker thread that lives as long as the process.
    let before = unsafe { GetThreadPriority(m.thread as _) };
    if before >= THREAD_PRIORITY_NORMAL {
        return;
    }
    // SAFETY: as above.
    if unsafe { SetThreadPriority(m.thread as _, THREAD_PRIORITY_NORMAL) } != 0 {
        m.raised = Some((before, Instant::now()));
        PIPELINE_BOOST.add(ports::PB_RAISED, 1);
    }
}

/// A worker makes `p` while this lives (`None` with the switch off).
pub(super) fn making(p: &Pending) -> Option<Making> {
    if !ports::pipeline_wait_boost() {
        return None;
    }
    let thread = this_thread()?;
    let key = key(p);
    with(|b| {
        let mut m = Maker { thread, raised: None };
        if b.waited.get(&key).is_some_and(|&n| n > 0) {
            raise(&mut m);
        }
        b.making.insert(key, m);
    });
    Some(Making(key))
}

/// [`making`]'s guard: the make ended; a raised worker goes back.
pub(super) struct Making(usize);

impl Drop for Making {
    fn drop(&mut self) {
        let raised = with(|b| b.making.remove(&self.0)).and_then(|m| m.raised);
        if let Some((before, at)) = raised {
            // SAFETY: a plain call on this thread.
            unsafe { SetThreadPriority(GetCurrentThread(), before) };
            let ms = u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX);
            PIPELINE_BOOST.add(ports::PB_RAISED_MS, ms);
            PIPELINE_BOOST.most(ports::PB_LONGEST_MS, ms);
        }
    }
}

/// A title thread waits for `p` while this lives (`None` with the switch
/// off): a worker making it is raised.
pub(super) fn waits(p: &Pending) -> Option<Waiting> {
    if !ports::pipeline_wait_boost() {
        return None;
    }
    let key = key(p);
    let found = with(|b| {
        *b.waited.entry(key).or_insert(0) += 1;
        let Some(m) = b.making.get_mut(&key) else { return false };
        raise(m);
        true
    });
    PIPELINE_BOOST.add(if found { ports::PB_WAITS_ON_WORKER } else { ports::PB_WAITS_ELSE }, 1);
    Some(Waiting(key))
}

/// [`waits`]' guard.
pub(super) struct Waiting(usize);

impl Drop for Waiting {
    fn drop(&mut self) {
        with(|b| {
            if let Some(n) = b.waited.get_mut(&self.0) {
                *n -= 1;
                if *n == 0 {
                    b.waited.remove(&self.0);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Maker, raise, this_thread};
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_NORMAL,
    };

    /// A thread below normal is raised to normal once, and what it had is
    /// kept for putting back.
    #[test]
    fn a_worker_below_normal_is_raised_once() {
        std::thread::spawn(|| {
            // SAFETY: plain calls on this thread.
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
            let mut m = Maker { thread: this_thread().expect("a handle"), raised: None };
            raise(&mut m);
            assert_eq!(m.raised.map(|r| r.0), Some(THREAD_PRIORITY_BELOW_NORMAL));
            // SAFETY: as above.
            assert_eq!(unsafe { GetThreadPriority(GetCurrentThread()) }, THREAD_PRIORITY_NORMAL);
            let at = m.raised;
            raise(&mut m);
            assert_eq!(m.raised, at);
            // SAFETY: as above.
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
        })
        .join()
        .unwrap();
    }

    /// One at normal or above is left as it is.
    #[test]
    fn a_worker_at_normal_is_left() {
        std::thread::spawn(|| {
            let mut m = Maker { thread: this_thread().expect("a handle"), raised: None };
            raise(&mut m);
            assert!(m.raised.is_none());
        })
        .join()
        .unwrap();
    }
}

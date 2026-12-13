//! Fences: a 64-bit value and the events waiting for it. Nothing runs on a
//! GPU yet, so only signals (the title's, later our queues') move one.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::object::{self, E_NOTIMPL, FENCE, HRESULT, Iid, Object, S_OK, Table, This, guid};
use crate::resource::PAGEABLE_IIDS;

pub(crate) const FENCE_IIDS: [Iid; 4] = [
    guid(
        0x0a753dcf,
        0xc4d8,
        0x4b91,
        [0xad, 0xf6, 0xbe, 0x5a, 0x60, 0xd9, 0x5a, 0x76],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
struct Fence {
    object: Object,
    /// Titles also read it straight from memory, at the fence's GPU
    /// address.
    value: AtomicU64,
    flags: u32,
    /// Events to set once the value reaches theirs (handles as integers).
    waiters: Mutex<Vec<(u64, usize)>>,
}

fn fence<'a>(this: This) -> &'a Fence {
    // SAFETY: called from fence methods only.
    unsafe { &*this.cast::<Fence>() }
}

pub(crate) extern "system" fn create(
    _: This,
    initial: u64,
    flags: u32,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    tracing::debug!(initial, flags, "fence: made");
    let fence = Box::new(Fence {
        object: Object::new(&FUNCTIONS),
        value: AtomicU64::new(initial),
        flags,
        waiters: Mutex::new(Vec::new()),
    });
    object::hand_out(FENCE, fence, iid, &FENCE_IIDS, out)
}

fn set_event(event: usize) {
    // SAFETY: the title passed an event handle.
    unsafe { windows_sys::Win32::System::Threading::SetEvent(event as *mut c_void) };
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    object::answer(
        FENCE,
        iid,
        object::is(iid, &FENCE_IIDS).then_some(this),
        out,
    )
}
extern "system" fn release(this: This) -> u32 {
    object::release_boxed::<Fence>(this)
}

/// A reference of the layer's own to a [`Fence`], held while a queue holds a wait or a signal of
/// it (or a signal behind the flights): the title may release its own reference first, and the
/// fence is freed with the last (larpcity/larp #3033, egemego; GPL-3.0-or-later).
pub(crate) struct FenceRef(usize);

impl FenceRef {
    /// Takes a reference of its own to `this`, a live fence.
    pub(crate) fn retain(this: This) -> Self {
        object::add_ref(this);
        Self(this as usize)
    }

    pub(crate) fn as_this(&self) -> This {
        self.0 as This
    }

    pub(crate) fn addr(&self) -> usize {
        self.0
    }
}

impl Drop for FenceRef {
    fn drop(&mut self) {
        release(self.as_this());
    }
}
/// The title's call: the value. The return address is the caller's place
/// for `LARP_WAIT_PROFILE` (`crate::waitprof`), on the stack only here.
#[unsafe(naked)]
extern "system" fn completed(_this: This) -> u64 {
    core::arch::naked_asm!("mov rdx, [rsp]", "jmp {from}", from = sym completed_from)
}

/// [`completed`] called from `caller`.
extern "system" fn completed_from(this: This, caller: usize) -> u64 {
    let _zone = larp_tracy::zone_fine!("fence: completed value");
    crate::waitprof::polled(caller);
    fence(this).value.load(Ordering::Acquire)
}
/// The value, for the layer's own looks.
pub(crate) fn value(this: This) -> u64 {
    fence(this).value.load(Ordering::Acquire)
}
extern "system" fn set_event_on_completion(this: This, value: u64, event: *mut c_void) -> HRESULT {
    let _zone = larp_tracy::zone!("fence: SetEventOnCompletion");
    let fence = fence(this);
    let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
    let current = fence.value.load(Ordering::Acquire);
    if current >= value {
        if !event.is_null() {
            crate::waitprof::asked(event as usize, value, current, true);
            set_event(event as usize);
        }
        return S_OK;
    }
    if event.is_null() {
        // With submissions sent to the card and not waited for
        // (`crate::host::late`) the signal may be behind them: they are
        // settled, which sets it.
        if crate::host::late() {
            drop(waiters);
            // `LARP_SUBMIT_AHEAD`: the signal may be in a call not run yet.
            crate::submitahead::drain(crate::submitahead::Drain::Fence);
            crate::host::settle_for_fence();
            if fence.value.load(Ordering::Acquire) >= value {
                return S_OK;
            }
            tracing::warn!(value, "fence: a blocking wait (no event) is not implemented; refused");
            return E_NOTIMPL;
        }
        // shortcut: a null event means "block until reached"; nothing can
        // reach it while no GPU work runs, so fail instead of hanging.
        tracing::warn!(value, "fence: a blocking wait (no event) is not implemented; refused");
        return E_NOTIMPL;
    }
    crate::waitprof::asked(event as usize, value, current, false);
    waiters.push((value, event as usize));
    #[cfg(feature = "diagnostics")]
    crate::copystat::fence_asked(event as usize);
    S_OK
}
/// Moves the fence to `value` and sets the events that waited for it.
pub(crate) fn set(this: This, value: u64) {
    let fence = fence(this);
    let mut waiters = fence.waiters.lock().unwrap_or_else(|e| e.into_inner());
    fence.value.store(value, Ordering::Release);
    // (`LARP_FENCE_WAITONADDRESS`: the title's waits sleep on the value)
    if wait_on_address_on() {
        wake_address((&raw const fence.value).cast());
    }
    crate::framewaits::reached(this as usize, value);
    // `LARP_WAIT_PROFILE`: the events about to be set, before they are.
    if crate::waitprof::on() {
        let events: Vec<usize> = waiters.iter().filter(|w| w.0 <= value).map(|w| w.1).collect();
        crate::waitprof::set(&events);
    }
    waiters.retain(|&(wanted, event)| {
        let reached = wanted <= value;
        if reached {
            set_event(event);
            #[cfg(feature = "diagnostics")]
            crate::copystat::fence_set(event);
        }
        !reached
    });
}
pub(crate) extern "system" fn signal(this: This, value: u64) -> HRESULT {
    set(this, value);
    // A queue may have waited for it: what it held runs now.
    crate::queue::release_held(false, crate::queue::Releaser::Fence);
    S_OK
}

/// `LARP_FENCE_WAITONADDRESS=1` (off by default; larpcity/larp #4477 by
/// ExzoTikStyle, merged upstream as 25234f619): the title's spinning fence
/// wait is detoured (`larp`'s `fencewait`) to sleep in `WaitOnAddress` on
/// the fence's value, and [`set`] wakes it. Read once, unless the live file
/// names it (`larp_core::live`): with a live file the detour is put in at
/// start and calls the title's own wait while the switch is off; a wait
/// asleep when it goes off ends at its 1 ms timeout.
pub fn wait_on_address_on() -> bool {
    larp_core::live::FENCE_WAITONADDRESS.on_or(wait_on_address_env)
}

fn wait_on_address_env() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_FENCE_WAITONADDRESS");
        if on {
            tracing::info!("fences: the title's fence waits sleep on the value (LARP_FENCE_WAITONADDRESS=1)");
        }
        on
    })
}

type WakeAddress = unsafe extern "system" fn(*const c_void);
type WaitAddress = unsafe extern "system" fn(*const c_void, *const c_void, usize, u32) -> i32;

/// `WakeByAddressAll` and `WaitOnAddress`, looked up once (`None` where the
/// system has none).
struct AddressWait {
    wake: Option<WakeAddress>,
    wait: Option<WaitAddress>,
}

fn address_wait() -> &'static AddressWait {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
    static API: std::sync::OnceLock<AddressWait> = std::sync::OnceLock::new();
    API.get_or_init(|| {
        let name = windows::core::w!("api-ms-win-core-synch-l1-2-0.dll");
        // SAFETY: NUL-terminated library and procedure names; a loaded API
        // set stays for the life of the process.
        unsafe {
            let mut module = GetModuleHandleW(name.as_ptr());
            if module.is_null() {
                module = LoadLibraryW(name.as_ptr());
            }
            if module.is_null() {
                return AddressWait { wake: None, wait: None };
            }
            type Procedure = unsafe extern "system" fn() -> isize;
            AddressWait {
                wake: GetProcAddress(module, c"WakeByAddressAll".as_ptr().cast())
                    .map(|proc| std::mem::transmute::<Procedure, WakeAddress>(proc)),
                wait: GetProcAddress(module, c"WaitOnAddress".as_ptr().cast())
                    .map(|proc| std::mem::transmute::<Procedure, WaitAddress>(proc)),
            }
        }
    })
}

/// Wakes every thread waiting on `addr` ([`wait_on_address`]).
pub(crate) fn wake_address(addr: *const c_void) {
    if let Some(wake) = address_wait().wake {
        // SAFETY: the address is only a key for waking blocked threads.
        unsafe { wake(addr) };
    }
}

/// Sleeps until the `size` bytes at `addr` differ from those at `cmp`, a
/// wake ([`wake_address`]) or `timeout_ms`; whether it was woken (`false`:
/// the timeout, or no `WaitOnAddress`, slept as a timeout).
///
/// # Safety
///
/// `addr` and `cmp` are valid, readable and aligned for `size` bytes for
/// the whole call, and `size` is 1, 2, 4 or 8.
pub unsafe fn wait_on_address(addr: *const c_void, cmp: *const c_void, size: usize, timeout_ms: u32) -> bool {
    if let Some(wait) = address_wait().wait {
        // SAFETY: the caller's.
        unsafe { wait(addr, cmp, size, timeout_ms) != 0 }
    } else {
        std::thread::sleep(std::time::Duration::from_millis(u64::from(timeout_ms)));
        false
    }
}

extern "system" fn creation_flags(this: This) -> u32 {
    fence(this).flags
}
/// Where the value lives (GPU addresses are CPU addresses).
extern "system" fn gpu_address(this: This) -> u64 {
    (&raw const fence(this).value) as u64
}

/// IUnknown 3, object 4, device child 1, fence 3, fence 1 (2, a console
/// one among them).
static FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<FENCE, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = object::parent_device as *const (); // 0x38
    f[8] = completed as *const (); // 0x40
    f[9] = set_event_on_completion as *const (); // 0x48
    f[10] = signal as *const (); // 0x50
    f[11] = creation_flags as *const (); // 0x58
    f[12] = gpu_address as *const (); // 0x60
    Table(f)
};

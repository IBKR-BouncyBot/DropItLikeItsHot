//! Native 5K DLAA + Ultra GI. The title's WC heap uses 32-bit offsets.
//! Route large, owned render textures at their creation call, before the
//! original allocator can run out of space. The title still owns each
//! resource and sends its address back after its last use. No extra
//! addresses enter the title's offset map or the WC demand pager.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use larp_game::hooks::{CallSite, Capacities};

const MIB: usize = 1 << 20;
const CAPACITY: usize = 1024 * MIB;
const ALIGN: usize = 64 << 10;
const MIN: usize = 8 * MIB;

type Allocate = extern "system" fn(u8, u8, usize, usize) -> usize;
static ROUTE: OnceLock<Route> = OnceLock::new();

struct Route {
    owner: usize,
    original: Allocate,
    pool: OnceLock<Option<Pool>>,
}

struct Pool {
    base: usize,
    slots: Mutex<Slots>,
}

#[derive(Default)]
struct Slots {
    // At most 128 entries. A gap between live ranges is immediately
    // reusable, including across several adjacent releases.
    live: BTreeMap<usize, usize>,
    used: usize,
    allocations: usize,
    releases: usize,
    misses: usize,
}

impl Slots {
    fn take(&mut self, size: usize) -> Option<usize> {
        if !(MIN..=CAPACITY).contains(&size) || !size.is_multiple_of(ALIGN) {
            return None;
        }
        let mut start = 0;
        for (&offset, &len) in &self.live {
            if offset - start >= size {
                break;
            }
            start = offset + len;
        }
        if size > CAPACITY - start {
            return None;
        }
        self.live.insert(start, size);
        self.used += size;
        self.allocations += 1;
        Some(start)
    }

    fn give_back(&mut self, offset: usize) -> bool {
        let Some(size) = self.live.remove(&offset) else {
            return false;
        };
        self.used -= size;
        self.releases += 1;
        true
    }
}

impl Pool {
    fn reserve() -> Option<Self> {
        let Some(base) = larp_hle::modules::xmem::reserve_texture_pool(CAPACITY) else {
            tracing::warn!("5K texture pool unavailable, using the primary WC heap");
            return None;
        };
        tracing::info!("5K texture pool committed 1024 MiB separately from the primary WC heap");
        Some(Self {
            base,
            slots: Mutex::new(Slots::default()),
        })
    }

    fn take(&self, size: usize, bind: u16) -> Option<usize> {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        let Some(offset) = slots.take(size) else {
            slots.misses += 1;
            if slots.misses.is_power_of_two() {
                tracing::warn!(
                    size,
                    used = slots.used,
                    misses = slots.misses,
                    "5K texture pool full, using primary WC heap"
                );
            }
            return None;
        };
        if slots.allocations <= 8 || slots.allocations.is_power_of_two() {
            tracing::info!(
                size,
                bind,
                used = slots.used,
                allocations = slots.allocations,
                "5K texture pool allocation"
            );
        }
        Some(self.base + offset)
    }

    fn release(&self, at: usize) -> bool {
        let offset = at.wrapping_sub(self.base);
        if offset >= CAPACITY {
            return false;
        }
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        if !slots.give_back(offset) {
            // Never send an interior or already released pool address to
            // the title's allocator. Its offset would be out of range.
            tracing::error!(offset, "5K texture pool received an invalid release");
        } else if slots.releases.is_power_of_two() {
            tracing::info!(
                used = slots.used,
                releases = slots.releases,
                "5K texture pool release"
            );
        }
        true
    }
}

impl Route {
    fn release(&self, owner: usize, at: usize) -> bool {
        owner == self.owner
            && self
                .pool
                .get()
                .and_then(Option::as_ref)
                .is_some_and(|p| p.release(at))
    }

    fn allocate(&self, bind: u16, flags: u8, init: usize, size: usize, align: usize) -> usize {
        let gpu = (flags >> 3) & 3;
        let cpu = flags & 3;
        // Only a dedicated, uninitialized colour target or UAV in WC.
        // Excludes private depth (0x40), coherent, borrowed and loaded
        // textures. Round the backing span up to a page, including any
        // 128-byte rounding for odd GPU kinds in xmem_alloc_gpu_memory.
        // Pass the exact original size to the title on fallback.
        if init == 0
            && matches!(bind, 0x28 | 0x88)
            && cpu <= 1
            && align == ALIGN
            && (MIN..=CAPACITY).contains(&size)
            && let Some(pool) = self.pool.get_or_init(Pool::reserve)
            && let Some(at) = pool.take(size.next_multiple_of(ALIGN), bind)
        {
            return at;
        }
        (self.original)(gpu, cpu, size, align)
    }
}

pub(super) fn release(owner: usize, at: usize) -> bool {
    ROUTE.get().is_some_and(|r| r.release(owner, at))
}

/// The checked call already passes the size and alignment in R8/R9.
/// Forward the texture and initial data instead of the two kinds
/// (recovered below). Tail-call using the same shadow space.
///
/// # Safety
/// Only for the tex_create_d3d_resource call with a live texture in RSI
/// and its initial data pointer in RDI.
#[unsafe(naked)]
unsafe extern "system" fn texture_alloc(_: u8, _: u8, _: usize, _: usize) -> usize {
    core::arch::naked_asm!("mov rcx, rsi", "mov rdx, rdi", "jmp {}", sym allocate);
}

extern "system" fn allocate(texture: usize, init: usize, size: usize, align: usize) -> usize {
    // SAFETY: RSI points to the live texture. These are the bind word
    // and the flags read by this routine immediately before the call.
    let (bind, flags) = unsafe {
        (
            ((texture + 0x0e) as *const u16).read_unaligned(),
            *((texture + 0x10) as *const u8),
        )
    };
    ROUTE
        .get()
        .map_or(0, |r| r.allocate(bind, flags, init, size, align))
}

fn matches_site(site: &CallSite, target: usize) -> bool {
    let [opcode, a, b, c, d] = site.bytes;
    opcode == 0xe8
        && (site.rva + 5).checked_add_signed(i32::from_le_bytes([a, b, c, d]) as isize)
            == Some(target)
}

/// Called for native DLAA with Ultra GI only after both WC hooks, the enlarged
/// 5120x2880 heap and the extended DLAA alias table were installed.
pub(super) fn install(hash: &str, base: usize, c: &Capacities) {
    let Some(p) = larp_game::hooks::hooks(hash).and_then(|h| h.pieces.as_ref()) else {
        return;
    };
    let site = &c.texture_alloc;
    let target = p.calls.alloc_gpu_memory;
    if !matches_site(site, target) {
        tracing::warn!("5K texture pool disabled, unexpected texture allocator");
        return;
    }
    // SAFETY: the exact image's xmem_alloc_gpu_memory and its four integer arguments.
    let original = unsafe { std::mem::transmute::<usize, Allocate>(base + target) };
    if ROUTE
        .set(Route {
            owner: base + c.wc_heap_allocator,
            original,
            pool: OnceLock::new(),
        })
        .is_err()
    {
        return;
    }
    // SAFETY: the hash-specific site in mapped code is checked by call_site.
    // No thread of the title runs yet. The thunk preserves all nonvolatile
    // registers and the return address. Nothing can use the pool on error.
    match unsafe {
        larp_loader::call_site(
            base + site.rva,
            &site.bytes,
            texture_alloc as *const () as usize,
        )
    } {
        Ok(()) => {
            tracing::info!("LARP_5K_GI_MEMORY: separate WC texture allocation enabled")
        }
        Err(e) => tracing::warn!("5K texture pool disabled, creation call unchanged: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNER: usize = 0x1122;
    const BASE: usize = 1 << 34;

    #[test]
    fn only_the_verified_texture_allocation_call() {
        let hooks = larp_game::hooks::hooks(
            "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93",
        )
        .unwrap();
        let mut site = hooks.capacities.unwrap().texture_alloc;
        let target = hooks.pieces.unwrap().calls.alloc_gpu_memory;
        assert!(matches_site(&site, target));
        site.bytes[1] ^= 1;
        assert!(!matches_site(&site, target));
    }

    // A distinguishable answer including all four arguments so fallback
    // tests catch an altered size, alignment or memory kind.
    extern "system" fn original(gpu: u8, cpu: u8, size: usize, align: usize) -> usize {
        (1 << 63) | ((gpu as usize) << 60) | ((cpu as usize) << 58) | (align << 32) | size
    }

    fn route(pool: Option<Pool>) -> Route {
        Route {
            owner: OWNER,
            original,
            pool: OnceLock::from(pool),
        }
    }

    fn fake_pool() -> Pool {
        Pool {
            base: BASE,
            slots: Mutex::new(Slots::default()),
        }
    }

    #[test]
    fn only_dedicated_wc_targets_and_only_the_wc_owner() {
        let r = route(Some(fake_pool()));
        for (bind, flags, init, size, align) in [
            (0x48, 0, 0, MIN, ALIGN), // private depth
            (0x88, 2, 0, MIN, ALIGN), // GPU coherent
            (0x28, 3, 0, MIN, ALIGN),
            (0x28, 8, 1, MIN, ALIGN), // initialized or placed
            (0x28, 1, 0, MIN - 1, ALIGN),
            (0x88, 0, 0, CAPACITY + 1, ALIGN),
            (0x88, 0, 0, usize::MAX, ALIGN),
            (0x88, 0, 0, MIN, 16),
            (0x28, 0, 0, MIN, ALIGN * 2),
        ] {
            assert_eq!(
                r.allocate(bind, flags, init, size, align),
                original(flags >> 3 & 3, flags & 3, size, align)
            );
        }
        let a = r.allocate(0x28, 9, 0, MIN, ALIGN);
        assert_eq!(a, BASE);
        assert!(!r.release(OWNER + 1, a));
        assert!(!r.release(OWNER, a - 1));
        assert!(!r.release(OWNER, BASE + CAPACITY));
        assert!(r.release(OWNER, a + 1)); // swallowed, still live
        assert_eq!(r.allocate(0x88, 0, 0, MIN, ALIGN), BASE + MIN);
        assert!(r.release(OWNER, a));
        assert!(r.release(OWNER, a)); // duplicate must stay out of primary free
        assert_eq!(r.allocate(0x88, 0, 0, MIN, ALIGN), BASE);
    }

    #[test]
    fn exact_crash_requests_recycle_and_exhaustion_preserves_original_arguments() {
        let r = route(Some(fake_pool()));
        let a = r.allocate(0x28, 0, 0, 60_293_120, ALIGN);
        let b = r.allocate(0x88, 1, 0, 17_694_720, ALIGN);
        let c = r.allocate(0x88, 9, 0, 78_340_096, ALIGN);
        assert_eq!(a, BASE);
        assert_eq!(b, a + 60_293_120);
        assert_eq!(c, b + 17_694_720);
        let next = c + 78_340_096usize.next_multiple_of(ALIGN);
        assert_eq!(r.allocate(0x28, 1, 0, BASE + CAPACITY - next, ALIGN), next);
        for route in [&r, &route(None)] {
            assert_eq!(
                route.allocate(0x88, 0x19, 0, 78_340_096, ALIGN),
                original(3, 1, 78_340_096, ALIGN)
            );
        }
        for at in [c, a, next, b] {
            assert!(r.release(OWNER, at));
        }
        assert_eq!(r.allocate(0x88, 0, 0, CAPACITY, ALIGN), BASE);
        assert!(r.release(OWNER, BASE));
    }

    #[test]
    fn concurrent_allocations_remain_disjoint_until_release() {
        let r = route(Some(fake_pool()));
        let barrier = std::sync::Barrier::new(8);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    for _ in 0..32 {
                        let at = r.allocate(0x88, 1, 0, CAPACITY / 8, ALIGN);
                        assert!((BASE..BASE + CAPACITY).contains(&at));
                        barrier.wait();
                        assert!(r.release(OWNER, at));
                        barrier.wait();
                    }
                });
            }
        });
        let slots = r
            .pool
            .get()
            .unwrap()
            .as_ref()
            .unwrap()
            .slots
            .lock()
            .unwrap();
        assert_eq!(
            (slots.used, slots.allocations, slots.releases),
            (0, 256, 256)
        );
    }

    #[test]
    #[ignore = "commits 1 GiB of host memory for this test process"]
    fn native_texture_abi_and_windows_backing() {
        // Exercise the real calling convention with a synthetic texture.
        // No title image or renderer is loaded.
        let r = Route {
            owner: OWNER,
            original,
            pool: OnceLock::new(),
        };
        assert!(ROUTE.set(r).is_ok());
        let request = |bind: u16, init: usize, size: usize| {
            let mut texture = [0u8; 32];
            texture[0x0e..0x10].copy_from_slice(&bind.to_le_bytes());
            texture[0x10] = 0x19;
            let at: usize;
            // SAFETY: supply the call site's live registers and Win64
            // shadow space. The thunk tail-calls the Rust allocator.
            unsafe {
                core::arch::asm!(
                    "sub rsp, 32",
                    "call {thunk}",
                    "add rsp, 32",
                    thunk = sym texture_alloc,
                    in("rsi") texture.as_ptr(), in("rdi") init,
                    in("r8") size, in("r9") ALIGN, lateout("rax") at,
                    clobber_abi("system"),
                );
            }
            at
        };
        assert_eq!(request(0x88, 1, MIN), original(3, 1, MIN, ALIGN));
        assert_eq!(request(0x48, 0, MIN), original(3, 1, MIN, ALIGN));
        assert!(ROUTE.get().unwrap().pool.get().is_none());
        let a = request(0x28, 0, 60_293_120);
        let b = request(0x88, 0, 17_694_720);
        let c = request(0x88, 0, 78_340_096);
        assert!((1 << 32..1 << 40).contains(&a));
        assert!(a.is_multiple_of(2 * MIB) && a + CAPACITY <= 1 << 40);
        assert_eq!(b, a + 60_293_120);
        assert_eq!(c, b + 17_694_720);
        for at in [b, a, c] {
            assert_eq!(super::super::wc_heap_free(OWNER as u64, at as u64), 0);
        }
        assert_eq!(request(0x88, 0, CAPACITY), a);
        // SAFETY: the live slot covers the full committed pool. Ask for
        // the pages we touched using room for every 4 KiB page.
        unsafe {
            (a as *mut u8).write_volatile(1);
            ((a + CAPACITY - 1) as *mut u8).write_volatile(2);
            let mut pages = vec![0usize; CAPACITY / 4096];
            let mut count = pages.len();
            let mut granularity = 0;
            let result = windows_sys::Win32::System::Memory::GetWriteWatch(
                0,
                a as *const _,
                CAPACITY,
                pages.as_mut_ptr().cast(),
                &mut count,
                &mut granularity,
            );
            assert_eq!(result, 0);
            assert!(pages[..count].contains(&a));
            assert!(pages[..count].contains(&(a + CAPACITY - granularity as usize)));
        }
        assert!(release(OWNER, a));
    }
}

//! The pipeline cache's policy (`LARP_PIPELINE_CACHE`, off by default).
//!
//! A host pipeline held made keeps the driver's code for it in the PC's
//! memory. A long session draws with ever more of them and, without this,
//! gives back only those the pipeline chunks know to be far away. With the
//! cache on, while more are held than the [`Budget`] (a count or bytes),
//! those unused the longest are released ([`plan`]) down to a tenth under
//! it: only ones idle for the set minutes, never one in flight or pinned.
//! A released pipeline's blob stays on disk; its next use makes it again
//! from the blob, which the [`Counters`] count (a release made in vain).

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// What one held host pipeline costs in the driver, about (the 1.3 cache:
/// 695 MB in 5,180 blobs).
// shortcut: one flat estimate per pipeline, so the byte budget is a second
// count; take the blob's own size once the blobs move into this crate.
pub const EST_BYTES: u64 = 134 * 1024;

/// The most pipelines held, by count and by bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    pub count: usize,
    pub bytes: u64,
}

impl Budget {
    /// The profile for a system with `gb` GB of memory to plan with: a
    /// sixteenth of it for held pipelines, at least 256 MB and at most 4 GB
    /// (12 GB: 768 MB, about 5,900 pipelines), and at most 20,000 pipelines.
    pub fn for_system(gb: u64) -> Budget {
        let bytes = (gb.saturating_mul(1 << 30) / 16).clamp(256 << 20, 4 << 30);
        Budget { count: 20_000, bytes }
    }
}

/// The cache's settings, read from the switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub budget: Budget,
    /// Unused this long before a release, seconds.
    pub idle_secs: u64,
    /// Compute pipelines, bakes and quad mask variants are released too.
    pub all_kinds: bool,
}

impl Settings {
    /// `None` with `LARP_PIPELINE_CACHE` off. `ram_gb`: the PC's memory, for
    /// the profile unless `LARP_PIPELINE_CACHE_RAM_GB` gives another.
    pub fn read(ram_gb: u64) -> Option<Settings> {
        use dilih_core::switch::{on, parsed};
        if !on("LARP_PIPELINE_CACHE") {
            return None;
        }
        Some(Settings::of(
            ram_gb,
            parsed("LARP_PIPELINE_CACHE_RAM_GB"),
            parsed("LARP_PIPELINE_CACHE_MAX"),
            parsed("LARP_PIPELINE_CACHE_MB"),
            parsed("LARP_PIPELINE_CACHE_IDLE_MIN"),
            on("LARP_PIPELINE_CACHE_ALL_KINDS"),
        ))
    }

    /// [`Settings::read`]'s rule; a budget value of 0 is as unset, idle minutes of 0 are none.
    pub fn of(ram_gb: u64, system_gb: Option<u64>, count: Option<usize>, mb: Option<u64>, idle_min: Option<u64>, all_kinds: bool) -> Settings {
        let mut budget = Budget::for_system(system_gb.filter(|&g| g > 0).unwrap_or(ram_gb));
        if let Some(n) = count.filter(|&n| n > 0) {
            budget.count = n;
        }
        if let Some(mb) = mb.filter(|&m| m > 0) {
            budget.bytes = mb.saturating_mul(1 << 20);
        }
        Settings { budget, idle_secs: idle_min.unwrap_or(5).saturating_mul(60), all_kinds }
    }
}

/// One held pipeline, as the policy sees it.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    /// When it was last used, on the caller's clock (frames).
    pub last_used: u64,
    pub bytes: u64,
    /// A command list not finished on the card may still be bound to it.
    pub in_flight: bool,
    /// Never released by the cache (a kind left out, or wanted near the player).
    pub pinned: bool,
}

/// Which of `held` (every pipeline held now) to release: none while both
/// the count and the bytes are within `budget`; else those last used at
/// `idle_cutoff` or before, the longest unused first, until both are a
/// tenth under the budget. Never one in flight or pinned, so what is held
/// may stay over the budget. Indices into `held`.
pub fn plan(held: &[Entry], budget: Budget, idle_cutoff: u64) -> Vec<usize> {
    let mut count = held.len();
    let mut bytes: u64 = held.iter().map(|e| e.bytes).sum();
    if count <= budget.count && bytes <= budget.bytes {
        return Vec::new();
    }
    let (count_to, bytes_to) = (budget.count - budget.count / 10, budget.bytes - budget.bytes / 10);
    let mut idle: Vec<usize> =
        (0..held.len()).filter(|&i| !held[i].in_flight && !held[i].pinned && held[i].last_used <= idle_cutoff).collect();
    idle.sort_by_key(|&i| held[i].last_used);
    let mut release = Vec::new();
    for i in idle {
        if count <= count_to && bytes <= bytes_to {
            break;
        }
        count -= 1;
        bytes -= held[i].bytes;
        release.push(i);
    }
    release
}

/// What the cache did, for the line every minute.
#[derive(Debug, Default)]
pub struct Counters {
    /// Held at the last look, and their bytes (an estimate).
    pub held: AtomicU64,
    pub held_bytes: AtomicU64,
    /// Released by the cache since the start.
    pub released: AtomicU64,
    /// Made again after the cache released them (the thrash count), and
    /// what making them again took: total and longest, µs.
    pub remade: AtomicU64,
    pub remake_us: AtomicU64,
    pub remake_max_us: AtomicU64,
}

impl Counters {
    pub const fn new() -> Counters {
        Counters {
            held: AtomicU64::new(0),
            held_bytes: AtomicU64::new(0),
            released: AtomicU64::new(0),
            remade: AtomicU64::new(0),
            remake_us: AtomicU64::new(0),
            remake_max_us: AtomicU64::new(0),
        }
    }

    /// A look: `held` pipelines of `bytes`, `released` of them now.
    pub fn looked(&self, held: u64, bytes: u64, released: u64) {
        self.held.store(held, Relaxed);
        self.held_bytes.store(bytes, Relaxed);
        self.released.fetch_add(released, Relaxed);
    }

    /// A pipeline the cache released was made again, in `us` µs.
    pub fn remade(&self, us: u64) {
        self.remade.fetch_add(1, Relaxed);
        self.remake_us.fetch_add(us, Relaxed);
        self.remake_max_us.fetch_max(us, Relaxed);
    }

    /// "held H (about M MB), released R, made again T (S ms, longest L ms)".
    pub fn line(&self) -> String {
        format!(
            "held {} (about {} MB), released {}, made again {} ({:.0} ms, longest {:.1} ms)",
            self.held.load(Relaxed),
            self.held_bytes.load(Relaxed) >> 20,
            self.released.load(Relaxed),
            self.remade.load(Relaxed),
            self.remake_us.load(Relaxed) as f64 / 1e3,
            self.remake_max_us.load(Relaxed) as f64 / 1e3,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(last_used: u64) -> Entry {
        Entry { last_used, bytes: 100, in_flight: false, pinned: false }
    }

    const ROOMY: Budget = Budget { count: 1000, bytes: u64::MAX };

    #[test]
    fn within_the_budget_nothing_is_released_however_idle() {
        let held: Vec<Entry> = (0..10).map(e).collect();
        assert_eq!(plan(&held, Budget { count: 10, bytes: 1000 }, u64::MAX), Vec::<usize>::new());
        assert_eq!(plan(&[], Budget { count: 0, bytes: 0 }, u64::MAX), Vec::<usize>::new());
    }

    #[test]
    fn over_the_count_the_longest_unused_go_first_down_to_a_tenth_under() {
        // Last used at 50, 10, 40, 20, ... : eleven held, ten allowed, so down to nine.
        let held: Vec<Entry> = [50, 10, 40, 20, 30, 60, 70, 80, 90, 100, 110].map(e).to_vec();
        assert_eq!(plan(&held, Budget { count: 10, ..ROOMY }, 1000), vec![1, 3]);
    }

    #[test]
    fn only_the_idle_are_released() {
        let held: Vec<Entry> = [50, 10, 40, 20, 30].map(e).to_vec();
        // Budget of one: all would go, but only those last used at 20 or before are idle.
        assert_eq!(plan(&held, Budget { count: 1, ..ROOMY }, 20), vec![1, 3]);
        assert_eq!(plan(&held, Budget { count: 1, ..ROOMY }, 5), Vec::<usize>::new());
    }

    #[test]
    fn one_in_flight_or_pinned_is_never_released() {
        let mut held: Vec<Entry> = [10, 20, 30, 40].map(e).to_vec();
        held[0].in_flight = true;
        held[1].pinned = true;
        // Over the budget by everything, idle cutoff past all: the two stay.
        assert_eq!(plan(&held, Budget { count: 0, bytes: 0 }, u64::MAX), vec![2, 3]);
    }

    #[test]
    fn over_the_bytes_alone_releases_down_to_a_tenth_under_them() {
        let mut held: Vec<Entry> = [10, 20, 30, 40].map(e).to_vec();
        held[1].bytes = 500;
        // 800 bytes held, 700 allowed: under 630 after the first two.
        assert_eq!(plan(&held, Budget { count: 1000, bytes: 700 }, u64::MAX), vec![0, 1]);
        assert_eq!(plan(&held, Budget { count: 1000, bytes: 800 }, u64::MAX), Vec::<usize>::new());
    }

    #[test]
    fn the_profile_follows_the_systems_memory() {
        assert_eq!(Budget::for_system(12).bytes, 768 << 20);
        assert_eq!(Budget::for_system(12).bytes / EST_BYTES, 5868);
        assert_eq!(Budget::for_system(2).bytes, 256 << 20, "at least");
        assert_eq!(Budget::for_system(64).bytes, 4 << 30);
        assert_eq!(Budget::for_system(256).bytes, 4 << 30, "at most");
        assert_eq!(Budget::for_system(64).count, 20_000);
    }

    #[test]
    fn the_values_given_win_over_the_profile() {
        let s = Settings::of(64, None, None, None, None, false);
        assert_eq!((s.budget, s.idle_secs, s.all_kinds), (Budget::for_system(64), 300, false));
        let s = Settings::of(64, Some(12), Some(3000), None, Some(2), true);
        assert_eq!((s.budget, s.idle_secs, s.all_kinds), (Budget { count: 3000, bytes: 768 << 20 }, 120, true));
        assert_eq!(Settings::of(64, Some(0), Some(0), Some(512), Some(0), false).budget.bytes, 512 << 20);
        assert_eq!(Settings::of(64, None, None, None, Some(0), false).idle_secs, 0);
    }

    #[test]
    fn the_cache_is_off_unless_asked_for() {
        // (The process's environment: the tests set no switch.)
        if dilih_core::env::var_os("LARP_PIPELINE_CACHE").is_none() {
            assert_eq!(Settings::read(64), None);
        }
        assert_eq!(dilih_core::switch::find("LARP_PIPELINE_CACHE").map(|s| s.default), Some("0"));
    }

    #[test]
    fn the_counters_make_the_line() {
        let c = Counters::new();
        c.looked(5000, 5000 * EST_BYTES, 12);
        c.looked(4988, 4988 * EST_BYTES, 3);
        c.remade(1500);
        c.remade(500);
        assert_eq!(c.line(), "held 4988 (about 652 MB), released 15, made again 2 (2 ms, longest 1.5 ms)");
    }
}

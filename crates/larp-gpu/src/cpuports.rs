//! CPU-side ports from other larp forks and upstream larpcity/larp pull
//! requests (GPL-3.0-or-later; vodka by skuza-oss, Nerr), each off by
//! default behind a switch of its own: unset, nothing here changes what
//! the layer does. Each switch that is on says what it did in a line every
//! [`LINE_EVERY`] ([`second`]), with counts, so a run shows that it ran.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// How often the switches' lines are written.
const LINE_EVERY: Duration = Duration::from_secs(60);

/// An opt-in switch `var` (`1`, `on`, ...: `larp_core::switch`), read once;
/// on, `what` is said once.
fn switch(cell: &OnceLock<bool>, var: &str, what: &str) -> bool {
    *cell.get_or_init(|| {
        let on = larp_core::switch::on(var);
        if on {
            tracing::info!("cpu ports: {what} ({var}=1)");
        }
        on
    })
}

/// Counters of one switch, taken (and zeroed) by its line.
pub(crate) struct Counts<const N: usize>([AtomicU64; N]);

impl<const N: usize> Counts<N> {
    pub(crate) const fn new() -> Self {
        Counts([const { AtomicU64::new(0) }; N])
    }

    #[inline]
    pub(crate) fn add(&self, i: usize, n: u64) {
        self.0[i].fetch_add(n, Relaxed);
    }

    /// The counts since the last take.
    pub(crate) fn take(&self) -> [u64; N] {
        std::array::from_fn(|i| self.0[i].swap(0, Relaxed))
    }

    /// Counter `i` is at least `n` (a most since the last take).
    pub(crate) fn most(&self, i: usize, n: u64) {
        self.0[i].fetch_max(n, Relaxed);
    }
}

// --- `LARP_MIPS_SEND_FAST` / `LARP_MIP_TRIM_FRAME` --------------------------

/// `LARP_MIPS_SEND_FAST=1` (larpcity/larp #4404, RodriMora): `Host::mips_send`
/// finds a texture's entry by a map once a send has many, and records its
/// copies in waves, one barrier call each (`host::mipwaves`).
pub(crate) fn mips_send_fast() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    // (Live: `larp_core::live`; each send takes one way or the other whole.)
    larp_core::live::MIPS_SEND_FAST
        .on_or(|| switch(&ON, "LARP_MIPS_SEND_FAST", "mip handles' sends: map lookup and copies in barrier waves"))
}

/// `LARP_MIP_TRIM_FRAME=1` (larpcity/larp #3035, Anon0ne): the kept mip
/// store's look at the card's memory is taken once a title frame, not at
/// every submission (`crate::mips::submission`).
pub(crate) fn mip_trim_frame() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    // (Live: a flip at most looks at the store once more in a frame.)
    larp_core::live::MIP_TRIM_FRAME
        .on_or(|| switch(&ON, "LARP_MIP_TRIM_FRAME", "kept mip store trimmed once a frame, not every submission"))
}

/// [`mips_send_fast`]'s counts: sends, ops, sends whose lookups moved to a
/// map, waves, barrier calls, barrier calls the old way would have made,
/// copies of a texture into itself skipped.
pub(crate) static MIPS_SEND: Counts<7> = Counts::new();
pub(crate) const MS_SENDS: usize = 0;
pub(crate) const MS_OPS: usize = 1;
pub(crate) const MS_MAPPED: usize = 2;
pub(crate) const MS_WAVES: usize = 3;
pub(crate) const MS_BARRIER_CALLS: usize = 4;
pub(crate) const MS_OLD_CALLS: usize = 5;
pub(crate) const MS_SELF_COPIES: usize = 6;

/// [`mip_trim_frame`]'s counts: submissions that looked, and that skipped.
pub(crate) static MIP_TRIM: Counts<2> = Counts::new();
pub(crate) const MT_LOOKED: usize = 0;
pub(crate) const MT_SKIPPED: usize = 1;

fn mips_lines() {
    if mips_send_fast() {
        let c = MIPS_SEND.take();
        tracing::info!(
            "cpu ports: LARP_MIPS_SEND_FAST last {} s: {} sends with ops, {} ops, {} sends looked up by a map; {} waves, \
             {} barrier calls (the old way {}), {} copies of a texture into itself skipped",
            LINE_EVERY.as_secs(),
            c[MS_SENDS],
            c[MS_OPS],
            c[MS_MAPPED],
            c[MS_WAVES],
            c[MS_BARRIER_CALLS],
            c[MS_OLD_CALLS],
            c[MS_SELF_COPIES],
        );
    }
    if mip_trim_frame() {
        let c = MIP_TRIM.take();
        tracing::info!(
            "cpu ports: LARP_MIP_TRIM_FRAME last {} s: the kept store looked at {} times, {} submissions skipped (same frame)",
            LINE_EVERY.as_secs(),
            c[MT_LOOKED],
            c[MT_SKIPPED],
        );
    }
}

// --- `LARP_TEX_EARLY=guarded` -----------------------------------------------

/// `LARP_TEX_EARLY=guarded` (`crate::texearly`): early makings the card's
/// check let through, and those it left to the drain.
pub(crate) static TEX_GUARD: Counts<2> = Counts::new();
pub(crate) const TG_PASSED: usize = 0;
pub(crate) const TG_NO_ROOM: usize = 1;

fn tex_guard_line() {
    if crate::texearly::guarded() {
        let c = TEX_GUARD.take();
        tracing::info!(
            "cpu ports: LARP_TEX_EARLY=guarded last {} s: {} textures made early with room on the card, {} left to their \
             drain for want of room",
            LINE_EVERY.as_secs(),
            c[TG_PASSED],
            c[TG_NO_ROOM],
        );
    }
}

// --- `LARP_LOCK_TRIMS` --------------------------------------------------------

/// `LARP_LOCK_TRIMS=1` (from vodka v0.5.0, skuza-oss: abd2817, 15624f2,
/// 45c0aaf): small trims of shared locks and cache lines on the draw path,
/// as one switch:
///
/// - a title texture's host copy, once made, is found without its lock
///   (`crate::resource` `hosted`: a write-once mirror of it);
/// - a bind back to a pipeline its list already had skips the list's
///   notes of it, as `LARP_BIND_FAST=1` does (`crate::bindfast`);
/// - the draw and dispatch counts are kept per thread ([`Sharded`]), and
///   the table constant views' counts only where a line shows them
///   (diagnostics builds, or debug logging on).
pub(crate) fn lock_trims() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    // (Live: the mirror is only read with it on and is the locked copy's; the draw counts are summed
    // over both ways; a bind noted again after a flip only keeps its pipeline twice.)
    larp_core::live::LOCK_TRIMS.on_or(|| {
        switch(&ON, "LARP_LOCK_TRIMS", "host copies found without their lock, pipeline notes once a list, draw counts per thread")
    })
}

/// Counters a thread each adds to its own of [`SHARDS`] cache lines (by
/// the order threads first count), summed when read.
pub(crate) struct Sharded<const N: usize>([Shard<N>; SHARDS]);

const SHARDS: usize = 16;

#[repr(align(128))]
struct Shard<const N: usize>([AtomicU64; N]);

impl<const N: usize> Sharded<N> {
    pub(crate) const fn new() -> Self {
        Sharded([const { Shard([const { AtomicU64::new(0) }; N]) }; SHARDS])
    }

    #[inline]
    pub(crate) fn add(&self, i: usize, n: u64) {
        self.0[shard()].0[i].fetch_add(n, Relaxed);
    }

    /// Counter `i`, over every thread.
    pub(crate) fn sum(&self, i: usize) -> u64 {
        self.0.iter().map(|s| s.0[i].load(Relaxed)).sum()
    }

    /// The counts since the last take, zeroed.
    pub(crate) fn take(&self) -> [u64; N] {
        std::array::from_fn(|i| self.0.iter().map(|s| s.0[i].swap(0, Relaxed)).sum())
    }
}

/// This thread's shard.
#[inline]
fn shard() -> usize {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    thread_local! {
        static AT: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
    }
    AT.with(|at| {
        let mut i = at.get();
        if i == usize::MAX {
            i = (NEXT.fetch_add(1, Relaxed) as usize) % SHARDS;
            at.set(i);
        }
        i
    })
}

/// [`lock_trims`]' counts: host copies found without the lock, with it;
/// binds whose list notes were skipped.
pub(crate) static LOCK_TRIMS: Sharded<3> = Sharded::new();
pub(crate) const LT_HOSTED_FAST: usize = 0;
pub(crate) const LT_HOSTED_LOCKED: usize = 1;
pub(crate) const LT_NOTES_SKIPPED: usize = 2;

fn lock_trims_line() {
    if lock_trims() {
        static LAST: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
        let c = LOCK_TRIMS.take();
        let [draws, dispatches] = [crate::draw::drawn(), crate::draw::dispatched()];
        let draws = draws.saturating_sub(LAST[0].swap(draws, Relaxed));
        let dispatches = dispatches.saturating_sub(LAST[1].swap(dispatches, Relaxed));
        tracing::info!(
            "cpu ports: LARP_LOCK_TRIMS last {} s: host copies found without their lock {}, with it {}; pipeline binds \
             whose list notes were skipped {}; draws {} and dispatches {} counted per thread",
            LINE_EVERY.as_secs(),
            c[LT_HOSTED_FAST],
            c[LT_HOSTED_LOCKED],
            c[LT_NOTES_SKIPPED],
            draws,
            dispatches,
        );
    }
}

// --- `LARP_PIPELINE_WAIT_BOOST` ----------------------------------------------

/// `LARP_PIPELINE_WAIT_BOOST=1`: a pipeline worker making a pipeline a
/// title thread waits for runs at normal priority until it is made
/// (`pipeline::make::boost`); the stall watch prints every thread's stack at
/// its first report (20 s without a frame), not only at its second
/// (`crate::stall`).
pub(crate) fn pipeline_wait_boost() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    // (Live: a raised worker's guard puts it back whatever the switch says by then.)
    larp_core::live::PIPELINE_WAIT_BOOST.on_or(|| {
        switch(
            &ON,
            "LARP_PIPELINE_WAIT_BOOST",
            "a pipeline worker the title waits for runs at normal priority; stacks at the first stall report",
        )
    })
}

/// [`pipeline_wait_boost`]'s counts: workers raised, title waits that found
/// a worker making their pipeline, the other title waits, ms raised in
/// all, the longest raise.
pub(crate) static PIPELINE_BOOST: Counts<5> = Counts::new();
pub(crate) const PB_RAISED: usize = 0;
pub(crate) const PB_WAITS_ON_WORKER: usize = 1;
pub(crate) const PB_WAITS_ELSE: usize = 2;
pub(crate) const PB_RAISED_MS: usize = 3;
pub(crate) const PB_LONGEST_MS: usize = 4;

fn pipeline_boost_line() {
    if pipeline_wait_boost() {
        let c = PIPELINE_BOOST.take();
        tracing::info!(
            "cpu ports: LARP_PIPELINE_WAIT_BOOST last {} s: title waits for a pipeline a worker was making {}, other \
             title waits {}; workers raised to normal {}, {} ms raised in all, the longest {} ms",
            LINE_EVERY.as_secs(),
            c[PB_WAITS_ON_WORKER],
            c[PB_WAITS_ELSE],
            c[PB_RAISED],
            c[PB_RAISED_MS],
            c[PB_LONGEST_MS],
        );
    }
}

// --- `LARP_DRIVERCACHE_INDEX` ------------------------------------------------

/// `LARP_DRIVERCACHE_INDEX=1`: the driver cache's looks (`crate::drivercache`)
/// skip each allocation of the address space whole.
pub(crate) fn drivercache_index() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    switch(&ON, "LARP_DRIVERCACHE_INDEX", "driver shader cache looks skip each allocation whole")
}

/// One look of [`drivercache_index`]: its line (a look runs once a minute,
/// `LARP_DRIVER_CACHE_TRIM`).
pub(crate) fn drivercache_look(queries: u64, took: Duration, views: usize) {
    static LOOKS: AtomicU64 = AtomicU64::new(0);
    let look = LOOKS.fetch_add(1, Relaxed) + 1;
    tracing::info!(
        "cpu ports: LARP_DRIVERCACHE_INDEX look {look}: {queries} regions asked about in {:.1} ms, {views} views of the \
         driver's cache found",
        took.as_secs_f64() * 1e3,
    );
}

// --- the lines ----------------------------------------------------------------

/// The frame line's second (`host::meter`): every [`LINE_EVERY`], the line
/// of each switch that is on.
pub(crate) fn second() {
    static START: OnceLock<Instant> = OnceLock::new();
    static LAST: AtomicU64 = AtomicU64::new(0);
    let s = START.get_or_init(Instant::now).elapsed().as_secs();
    let last = LAST.load(Relaxed);
    if s < last + LINE_EVERY.as_secs() || LAST.compare_exchange(last, s, Relaxed, Relaxed).is_err() {
        return;
    }
    mips_lines();
    tex_guard_line();
    lock_trims_line();
    pipeline_boost_line();
}

#[cfg(test)]
mod tests {
    use super::{Counts, Sharded};

    #[test]
    fn sharded_counts_add_up_over_threads() {
        static S: Sharded<2> = Sharded::new();
        std::thread::scope(|scope| {
            for _ in 0..24 {
                scope.spawn(|| {
                    for _ in 0..1000 {
                        S.add(0, 1);
                    }
                    S.add(1, 2);
                });
            }
        });
        assert_eq!(S.sum(0), 24_000);
        assert_eq!(S.take(), [24_000, 48]);
        assert_eq!(S.sum(0), 0);
    }

    #[test]
    fn counts_are_taken_and_zeroed() {
        let c: Counts<2> = Counts::new();
        c.add(0, 3);
        c.add(1, 1);
        c.add(0, 2);
        assert_eq!(c.take(), [5, 1]);
        assert_eq!(c.take(), [0, 0]);
    }
}

#[cfg(test)]
mod live_tests {
    use larp_core::live;

    /// The converted switches follow the live table (`LARP_LIVE_FILE`), and
    /// read their environment again when it names them no more.
    #[test]
    fn converted_switches_flip_through_the_live_table() {
        let flips: [(&live::Switch, fn() -> bool); 13] = [
            (&live::LOCK_TRIMS, super::lock_trims),
            (&live::MIPS_SEND_FAST, super::mips_send_fast),
            (&live::PIPELINE_WAIT_BOOST, super::pipeline_wait_boost),
            (&live::PRESENT_FAST, crate::perf_flags::present_fast),
            (&live::UPLOAD_POOL, crate::host::uploadpool::on),
            (&live::DESC_SWEEP_OUTSIDE, crate::descriptor::stage::sweep_outside),
            (&live::NATIVE_DRAWS_LIVE, crate::shader_replace::native_live),
            (&live::TABLE_WORDS_LIVE, crate::descriptor::words::live_on),
            (&live::MESH_FOLD_LIVE, crate::meshfold::live_on),
            (&live::TILED_CB_LOCAL_LIVE, crate::tiledcb::live_on),
            (&live::OPT_SKIP_UNTOUCHED_LISTS, crate::perf_flags::skip_untouched_lists),
            (&live::LMB_PASSES_LIVE, crate::lmbpasses::live_on),
            (&live::OWN_DENOISER_LIVE, crate::denoise::live_on),
        ];
        for (switch, read) in flips {
            let env = read();
            live::force(switch, Some(1));
            assert!(read(), "{} on", switch.name());
            live::force(switch, Some(0));
            assert!(!read(), "{} off", switch.name());
            live::force(switch, Some(1));
            assert!(read(), "{} on again", switch.name());
            live::force(switch, None);
            assert_eq!(read(), env, "{} back to its environment", switch.name());
        }
    }

    /// `LARP_TEX_EARLY`'s three values, and a file line read through the
    /// table as the game's reader does.
    #[test]
    fn tex_early_modes_flip_through_the_live_table() {
        live::force(&live::TEX_EARLY, Some(2));
        assert!(crate::texearly::on() && crate::texearly::guarded());
        live::force(&live::TEX_EARLY, Some(1));
        assert!(crate::texearly::on() && !crate::texearly::guarded());
        live::force(&live::TEX_EARLY, Some(0));
        assert!(!crate::texearly::on());
        live::force(&live::TEX_EARLY, None);

        assert!(live::load("LARP_TEX_EARLY=guarded\nLARP_LOCK_TRIMS=1\n", live::ALL).is_empty());
        let lines = live::apply(live::ALL, "T");
        assert!(crate::texearly::guarded() && super::lock_trims());
        assert!(lines.iter().any(|l| l.starts_with("live switch: LARP_LOCK_TRIMS ") && l.ends_with(" -> 1 at T")), "{lines:?}");
        live::load("", live::ALL);
        live::apply(live::ALL, "T");
        assert_eq!(live::TEX_EARLY.get(), None);
        assert_eq!(live::LOCK_TRIMS.get(), None);
    }
}

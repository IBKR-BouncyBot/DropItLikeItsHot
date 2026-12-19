//! `LARP_YOUNG_WAIT` (#442, off by default): host memory made since the flights in the air were
//! sent, and the wait for them before a view slot is made ([`born`], [`settle_young`]).

use std::sync::OnceLock;
use std::sync::atomic::Ordering;

use super::{Late, WHY_SYNC, late, line, relay_wait};

/// What [`born`] is told of: a heap made for placed textures (or a texture with a heap of its
/// own); a heap of ours; a committed texture; a committed buffer.
pub(crate) const BORN_TEXTURE_HEAP: usize = 0;
pub(crate) const BORN_HEAP: usize = 1;
pub(crate) const BORN_TEXTURE: usize = 2;
pub(crate) const BORN_BUFFER: usize = 3;

/// Host memory was made since the flights in the air were last waited for ([`settle_young`]).
static YOUNG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// [`born`]'s count by kind; then [`settle_young`]'s waits and their microseconds.
static YOUNG_STATS: [std::sync::atomic::AtomicU64; 6] = [const { std::sync::atomic::AtomicU64::new(0) }; 6];

/// `LARP_YOUNG_WAIT` (#442; from larp-amd-linux, thomas oussoul, a6acea8cb): `0` (the default)
/// no wait; `1` for heaps and committed textures; `2` for committed buffers too. Read once.
pub(crate) fn young_wait() -> u8 {
    static ON: OnceLock<u8> = OnceLock::new();
    *ON.get_or_init(|| {
        let n = young_mode(dilih_core::env::var("LARP_YOUNG_WAIT").ok().as_deref());
        if n != 0 {
            tracing::info!(
                n,
                "host: before a title slot is written after host memory was made, the submissions in the air are \
                 waited for (LARP_YOUNG_WAIT: 0 never, 1 heaps and committed textures, 2 committed buffers too)"
            );
        }
        n
    })
}

/// `LARP_YOUNG_WAIT`'s value read: `1` or `2` (trimmed), anything else `0`.
fn young_mode(value: Option<&str>) -> u8 {
    match value.map(str::trim) {
        Some("1") => 1,
        Some("2") => 2,
        _ => 0,
    }
}

/// Host memory of its own was made (a heap, a committed resource): memory at an address the card
/// has not had. A submission already running is not ordered after the driver's mapping of it
/// (Direct3D 12 makes the submissions sent afterwards wait for that), and the title rewrites
/// slots between its submissions without waiting for the first ([`late`](super::late)): a running list that
/// picks such a slot reads memory its page tables may not hold yet. On an RX 9070 XT under RADV
/// such reads were page faults at addresses no resource had, then a ring timeout (vkd3d-proton's
/// descriptor checks: "use before alloc"); #442's RX 7900 XT under Windows stopped with a page
/// fault in the driver's timeout report, its memory at 60%. Noted, for [`settle_young`].
pub(crate) fn born(kind: usize) {
    let wait = young_wait();
    if wait == 0 || (kind == BORN_BUFFER && wait < 2) {
        return;
    }
    YOUNG_STATS[kind].fetch_add(1, Ordering::Relaxed);
    YOUNG.store(true, Ordering::Release);
}

/// Before a title slot of a host heap is made: if host memory was made since the last such wait
/// ([`born`]), the submissions now in the air are waited for, so that none of them reads through
/// the slot a resource in memory it has no mapping of. Once for each making of memory, whatever
/// the slot shows: a few times a minute while the title streams. Called with no lock of the
/// slot's held (the thread that lands flights releases what they held).
pub(crate) fn settle_young() {
    if !YOUNG.load(Ordering::Acquire) || !late() {
        return;
    }
    // Not on the threads that land flights or act on their landing: they would wait for
    // themselves. The next making on another thread waits instead.
    if matches!(std::thread::current().name(), Some("larp-relay" | "larp-land" | "larp-late-wait")) {
        return;
    }
    if !YOUNG.swap(false, Ordering::AcqRel) {
        return;
    }
    let last = line().line.iter().filter_map(|item| if let Late::Run(f) = item { Some(f.number) } else { None }).max();
    let Some(last) = last else { return };
    let began = std::time::Instant::now();
    relay_wait(WHY_SYNC, |line| !line.line.iter().any(|item| matches!(item, Late::Run(f) if f.number <= last)));
    let n = YOUNG_STATS[4].fetch_add(1, Ordering::Relaxed) + 1;
    let us = YOUNG_STATS[5].fetch_add(began.elapsed().as_micros() as u64, Ordering::Relaxed);
    if n.is_power_of_two() || n.is_multiple_of(256) {
        let c = |i: usize| YOUNG_STATS[i].load(Ordering::Relaxed);
        tracing::info!(
            waits = n,
            ms_in_all = us / 1000,
            texture_heaps = c(BORN_TEXTURE_HEAP),
            heaps = c(BORN_HEAP),
            committed_textures = c(BORN_TEXTURE),
            committed_buffers = c(BORN_BUFFER),
            "host: waits for the submissions in the air before a slot was made after host memory was made \
             (LARP_YOUNG_WAIT)"
        );
    }
}

/// With `LARP_YOUNG_WAIT` on, its counts for the memory watch's lines (the minimal log keeps those):
/// the waits, their milliseconds, and the makings of memory that asked for one.
pub(crate) fn young_note() -> Option<String> {
    if young_wait() == 0 {
        return None;
    }
    let c = |i: usize| YOUNG_STATS[i].load(Ordering::Relaxed);
    Some(format!(
        "LARP_YOUNG_WAIT waits {} ({} ms in all) for {} texture heaps, {} heaps, {} committed textures, {} committed buffers \
         made",
        c(4),
        c(5) / 1000,
        c(BORN_TEXTURE_HEAP),
        c(BORN_HEAP),
        c(BORN_TEXTURE),
        c(BORN_BUFFER)
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn young_wait_reads_one_and_two_and_nothing_else() {
        assert_eq!(super::young_mode(None), 0);
        assert_eq!(super::young_mode(Some(" 1 ")), 1);
        assert_eq!(super::young_mode(Some("2")), 2);
        assert_eq!(super::young_mode(Some("on")), 0);
        assert_eq!(super::young_mode(Some("0")), 0);
    }
}

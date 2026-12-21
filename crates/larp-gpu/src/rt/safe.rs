//! `LARP_RT_BUILD_SAFE` (off by default; issue #444, the AMD RDNA 2 page fault inside
//! `BuildRaytracingAccelerationStructure`): checks and orderings around the host's structure
//! builds that D3D12 asks for and that NVIDIA's cards forgive. Each part can be had alone
//! (`check,clamp,scratch,source,serial`, joined by `,` or `+`), or all with `1`.
//!
//! - **`check`**: what a build is handed is checked before it is recorded. A destination not
//!   on 256 bytes (D3D12's `D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BYTE_ALIGNMENT`) or running
//!   past the end of the buffer it lies in is refused; a geometry with indices but no vertices
//!   (the build would read its vertices at address 0) refuses its structure; a 16- or 32-bit
//!   index count that is not a multiple of three is cut to one (the build takes whole
//!   triangles); the console's packed indices and quantised positions are decoded with
//!   `LARP_RT_SANITIZE`'s checks (an index past the vertices gives a degenerate triangle, a
//!   coordinate that is not finite an inactive one).
//! - **`clamp`**: the title's 16- and 32-bit index buffers are copied through a pass of ours
//!   ([`CLAMP`]) and the build reads the copy: a triangle naming a vertex at or past its
//!   geometry's vertex count is made 0 0 0. D3D12 wants every index below `VertexCount`; a build
//!   that follows such an index reads past the end of the vertex buffer's copy.
//! - **`scratch`**: in one build call the builds have no barrier between them, so two whose
//!   scratch or destination ranges meet would write the same bytes at once. Such a build gets a
//!   barrier before it. The buffer of the title's scratch is also held by the list by name.
//! - **`source`**: an update (`PERFORM_UPDATE`, or `LARP_RT_REFIT`'s) reads the structure it
//!   updates, and a clone copy its source. A structure's newest full write is marked when its
//!   list is submitted; an update recorded where that write is neither submitted nor earlier on
//!   the same list (the title records lists on several threads, and a list may be submitted
//!   after another recorded later, or never) is made a full build, which reads no source; a copy
//!   is refused there. With it `LARP_RT_UPDATE_CHECK`'s check is on too (an update of a
//!   structure built with other flags or geometry is a full build). A full build in place of an
//!   update that would not fit the structure's bytes is refused (the structure is not built this
//!   time).
//! - **`serial`**: a barrier on all UAV writes before every build and after the last, and no
//!   call overlaps another (`LARP_RT_PARALLEL_BUILDS` not used): the builds run one at a time.
//!   A tool to tell an ordering fault from an input fault, not a fix to ship.
//!
//! A line once a minute counts what each part did ([`log`]).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use super::valid::{ListKey, Mark};

/// The switch's parts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Safe {
    pub(super) check: bool,
    pub(super) clamp: bool,
    pub(super) scratch: bool,
    pub(super) source: bool,
    pub(super) serial: bool,
}

impl Safe {
    const ALL: Safe = Safe { check: true, clamp: true, scratch: true, source: true, serial: true };

    fn any(self) -> bool {
        self != Safe::default()
    }
}

/// `LARP_RT_BUILD_SAFE`'s value: unset, empty, `0` or `off` none; `1`, `on` or `all` every part;
/// else the parts by name, joined by `,` or `+` (any case). `Err`: a word that is not a part.
fn parse(text: Option<&str>) -> Result<Safe, String> {
    let text = text.map(|t| t.trim().to_ascii_lowercase()).unwrap_or_default();
    match text.as_str() {
        "" | "0" | "off" => return Ok(Safe::default()),
        "1" | "on" | "all" => return Ok(Safe::ALL),
        _ => {}
    }
    let mut safe = Safe::default();
    for word in text.split([',', '+']).map(str::trim).filter(|w| !w.is_empty()) {
        match word {
            "check" => safe.check = true,
            "clamp" => safe.clamp = true,
            "scratch" => safe.scratch = true,
            "source" => safe.source = true,
            "serial" => safe.serial = true,
            _ => return Err(text.clone()),
        }
    }
    Ok(safe)
}

/// The switch, read once (said once when on).
pub(super) fn safe() -> Safe {
    static SAFE: OnceLock<Safe> = OnceLock::new();
    *SAFE.get_or_init(|| {
        let text = dilih_core::env::var("LARP_RT_BUILD_SAFE").ok();
        let safe = parse(text.as_deref()).unwrap_or_else(|bad| {
            tracing::warn!("LARP_RT_BUILD_SAFE={bad} is not 0, 1 or parts of check, clamp, scratch, source, serial; off");
            Safe::default()
        });
        if safe.any() {
            tracing::info!(
                check = safe.check,
                clamp = safe.clamp,
                scratch = safe.scratch,
                source = safe.source,
                serial = safe.serial,
                "host ray tracing: LARP_RT_BUILD_SAFE: build inputs checked (check), index buffers clamped to their \
                 vertices (clamp), builds of a call sharing bytes ordered (scratch), updates and copies only over a \
                 structure built by then (source), builds one at a time (serial); a line once a minute"
            );
        }
        safe
    })
}

/// Whether work recorded now on the list `on` finds the place of a structure whose newest full
/// write is `mark` built: none known (`None`: built before the tracking, or kept built), the
/// write submitted, or recorded on that list before.
pub(super) fn usable(mark: Option<&Arc<Mark>>, on: ListKey) -> bool {
    mark.is_none_or(|m| m.submitted() || (on != (0, 0) && m.on() == on))
}

/// Whether any of the half-open ranges `a` meets any of `b`.
pub(super) fn meet(a: &[(u64, u64)], b: &[(u64, u64)]) -> bool {
    a.iter().any(|&(s1, e1)| b.iter().any(|&(s2, e2)| s1 < e2 && s2 < e1))
}

/// Why a destination is refused ([`dest_fault`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DestFault {
    Unaligned,
    PastBuffer,
}

/// What is wrong with a structure of `need` bytes at card address `dest`, in a buffer at `base`
/// of `width` bytes: not on 256 bytes, or past the buffer's end.
pub(super) fn dest_fault(dest: u64, need: u64, base: u64, width: u64) -> Option<DestFault> {
    if !dest.is_multiple_of(256) {
        return Some(DestFault::Unaligned);
    }
    let end = base.saturating_add(width);
    (dest < base || dest.saturating_add(need) > end).then_some(DestFault::PastBuffer)
}

/// A 16- or 32-bit index count as the build takes it: whole triangles.
pub(super) fn whole_triangles(indices: u32) -> u32 {
    indices / 3 * 3
}

/// Thread groups [`CLAMP`] is dispatched with for `count` indices of `size` bytes (two 16-bit
/// indices a thread, one 32-bit); `None` past D3D12's 65535 groups (left unclamped, counted).
pub(super) fn clamp_groups(count: u32, size: u32) -> Option<u32> {
    let threads = if size == 2 { count.div_ceil(2) } else { count };
    let groups = threads.div_ceil(64).max(1);
    (groups <= 65535).then_some(groups)
}

/// The bytes [`CLAMP`] writes for `count` indices of `size` bytes, on 256 bytes.
pub(super) fn clamp_bytes(count: u32, size: u32) -> u64 {
    (u64::from(count) * u64::from(size)).next_multiple_of(4).next_multiple_of(256)
}

/// The title's 16- or 32-bit indices (`size` bytes each, `count` of them, at `bias` bytes into t0)
/// written to u0 in the same format, a triangle with any index at or past `limit` (its
/// geometry's vertex count) as 0 0 0, and a last triangle cut short (`count` not a multiple of
/// three) too. Two 16-bit indices a thread (one dword), one 32-bit.
pub(super) const CLAMP: &str = r"
cbuffer C : register(b0) { uint count; uint size; uint bias; uint limit; };
ByteAddressBuffer ib : register(t0);
RWByteAddressBuffer outb : register(u0);
uint index_at(uint k) {
    if (size == 2u) {
        uint a = bias + 2u * k;
        return (ib.Load(a & ~3u) >> ((a & 2u) * 8u)) & 0xFFFFu;
    }
    return ib.Load(bias + 4u * k);
}
uint kept(uint k) {
    uint t = k / 3u * 3u;
    if (t + 2u >= count) return 0u;
    if (index_at(t) >= limit || index_at(t + 1u) >= limit || index_at(t + 2u) >= limit) return 0u;
    return index_at(k);
}
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (size == 2u) {
        uint k = 2u * id.x;
        if (k >= count) return;
        uint lo = kept(k);
        uint hi = k + 1u < count ? kept(k + 1u) : 0u;
        outb.Store(4u * id.x, lo | (hi << 16));
    } else {
        uint k = id.x;
        if (k >= count) return;
        outb.Store(4u * k, kept(k));
    }
}
";

/// [`CLAMP`]'s pass, made at its first use; `None` where it does not compile (counted).
pub(super) fn clamp_pass() -> Option<&'static super::Pass> {
    struct Made(Option<super::Pass>);
    // SAFETY: D3D12 objects are free-threaded; the pass is only bound.
    unsafe impl Send for Made {}
    // SAFETY: as above.
    unsafe impl Sync for Made {}
    static PASS: OnceLock<Made> = OnceLock::new();
    PASS.get_or_init(|| Made(crate::host::host().and_then(|h| super::pass(&h.device, "clamped indices", CLAMP, &super::DECODE_ROOT))))
        .0
        .as_ref()
}

/// What each part did since the line.
pub(super) const S_DEST_UNALIGNED: usize = 0;
pub(super) const S_DEST_PAST: usize = 1;
pub(super) const S_NO_VERTICES: usize = 2;
pub(super) const S_INDICES_CUT: usize = 3;
pub(super) const S_CLAMPED: usize = 4;
pub(super) const S_CLAMP_SKIPPED: usize = 5;
pub(super) const S_SHARED: usize = 6;
pub(super) const S_UPDATE_UNBUILT: usize = 7;
pub(super) const S_UPDATE_OTHER: usize = 8;
pub(super) const S_FULL_TOO_LARGE: usize = 9;
pub(super) const S_LAYER_SCRATCH: usize = 10;
pub(super) const S_COPY_UNBUILT: usize = 11;
pub(super) const S_SERIAL: usize = 12;
pub(super) const S_BUILDS: usize = 13;
const COUNTS: usize = 14;
static S: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

pub(super) fn count(at: usize, n: u64) {
    S[at].fetch_add(n, Ordering::Relaxed);
}

/// Whether a minute's counts `s` show anything the switch changed.
fn fired(s: &[u64]) -> bool {
    s.iter().enumerate().any(|(i, &n)| i != S_BUILDS && n > 0)
}

/// Once a minute while on: the counts since the last line (a warning when anything was refused,
/// adjusted or ordered, so a short log shows it).
pub(super) fn log() {
    if !safe().any() {
        return;
    }
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let now = std::time::Instant::now();
        match *last {
            None => {
                *last = Some(now);
                return;
            }
            Some(at) if now.duration_since(at).as_secs() < 60 => return,
            Some(_) => *last = Some(now),
        }
    }
    let s: Vec<u64> = S.iter().map(|c| c.swap(0, Ordering::Relaxed)).collect();
    let line = format!(
        "LARP_RT_BUILD_SAFE in the last minute: builds recorded {}; check: destinations refused not on 256 bytes {}, \
         past their buffer {}, structures refused with indices but no vertices {}, index counts cut to whole \
         triangles {}; clamp: index buffers clamped {}, left as they were (too long or no pass) {}; scratch: \
         barriers between builds of a call sharing bytes {}; source: updates made full builds, the structure not \
         built by then {}, built with other flags or geometry {}, full builds refused as larger than the \
         structure's bytes {}, given the layer's scratch {}, copies refused, the source not built by then {}; \
         serial: builds run alone {}",
        s[S_BUILDS],
        s[S_DEST_UNALIGNED],
        s[S_DEST_PAST],
        s[S_NO_VERTICES],
        s[S_INDICES_CUT],
        s[S_CLAMPED],
        s[S_CLAMP_SKIPPED],
        s[S_SHARED],
        s[S_UPDATE_UNBUILT],
        s[S_UPDATE_OTHER],
        s[S_FULL_TOO_LARGE],
        s[S_LAYER_SCRATCH],
        s[S_COPY_UNBUILT],
        s[S_SERIAL],
    );
    if fired(&s) {
        tracing::warn!("{line}");
    } else {
        tracing::info!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_reads_its_parts() {
        assert_eq!(parse(None), Ok(Safe::default()));
        for off in ["", "0", " off ", "OFF"] {
            assert_eq!(parse(Some(off)), Ok(Safe::default()), "{off}");
        }
        for all in ["1", "on", "all", " ALL "] {
            assert_eq!(parse(Some(all)), Ok(Safe::ALL), "{all}");
        }
        assert_eq!(parse(Some("check")), Ok(Safe { check: true, ..Safe::default() }));
        assert_eq!(
            parse(Some("source+scratch, clamp")),
            Ok(Safe { source: true, scratch: true, clamp: true, ..Safe::default() })
        );
        assert_eq!(parse(Some("serial,")), Ok(Safe { serial: true, ..Safe::default() }));
        assert!(parse(Some("check,fast")).is_err());
        assert!(parse(Some("2")).is_err());
    }

    #[test]
    fn a_source_is_usable_once_submitted_or_earlier_on_the_same_list() {
        let a: ListKey = (0x1000, 7);
        let b: ListKey = (0x2000, 3);
        assert!(usable(None, a), "nothing tracked: built");
        let m = Mark::new(a);
        assert!(usable(Some(&m), a), "recorded earlier on the same list");
        assert!(!usable(Some(&m), b), "another list, not submitted");
        assert!(!usable(Some(&m), (0x1000, 8)), "the same list after a reset is another recording");
        m.submit();
        assert!(usable(Some(&m), b));
        assert!(usable(Some(&Mark::done()), b));
        // (a list with no key finds nothing of its own)
        assert!(!usable(Some(&Mark::new((0, 0))), (0, 0)));
    }

    #[test]
    fn ranges_meet_when_they_share_a_byte() {
        assert!(!meet(&[(0x100, 0x200)], &[(0x200, 0x300)]));
        assert!(meet(&[(0x100, 0x200)], &[(0x1ff, 0x300)]));
        assert!(meet(&[(0x0, 0x10), (0x400, 0x500)], &[(0x480, 0x490)]));
        assert!(!meet(&[], &[(0, 1)]));
    }

    #[test]
    fn a_destination_is_on_256_bytes_and_inside_its_buffer() {
        let (base, width) = (0x10_0000u64, 0x1_0000u64);
        assert_eq!(dest_fault(base, 0x1_0000, base, width), None);
        assert_eq!(dest_fault(base + 0x100, 0x100, base, width), None);
        assert_eq!(dest_fault(base + 0x80, 0x100, base, width), Some(DestFault::Unaligned));
        assert_eq!(dest_fault(base + 0xFF00, 0x200, base, width), Some(DestFault::PastBuffer));
        assert_eq!(dest_fault(base - 0x100, 0x100, base, width), Some(DestFault::PastBuffer));
        assert_eq!(dest_fault(u64::MAX - 0xFF, 0x1000, base, width), Some(DestFault::PastBuffer));
    }

    #[test]
    fn index_counts_and_clamp_sizes() {
        assert_eq!(whole_triangles(0), 0);
        assert_eq!(whole_triangles(5), 3);
        assert_eq!(whole_triangles(6), 6);
        assert_eq!(clamp_groups(0, 2), Some(1));
        assert_eq!(clamp_groups(128, 2), Some(1));
        assert_eq!(clamp_groups(129, 2), Some(2));
        assert_eq!(clamp_groups(65, 4), Some(2));
        assert_eq!(clamp_groups(65535 * 64, 4), Some(65535));
        assert_eq!(clamp_groups(65535 * 64 + 1, 4), None);
        assert_eq!(clamp_groups(65535 * 128, 2), Some(65535));
        assert_eq!(clamp_bytes(3, 2), 256);
        assert_eq!(clamp_bytes(129, 2), 512);
        assert_eq!(clamp_bytes(64, 4), 256);
    }

    #[test]
    fn the_line_warns_only_when_a_part_did_something() {
        let mut s = vec![0u64; COUNTS];
        s[S_BUILDS] = 500;
        assert!(!fired(&s));
        s[S_UPDATE_UNBUILT] = 1;
        assert!(fired(&s));
    }
}

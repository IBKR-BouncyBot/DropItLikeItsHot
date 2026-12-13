//! The title's alias pool on the host: its resources' host copies share
//! memory where the title has them share physical pages.
//!
//! The title's render targets, the other textures its passes write and its
//! pass-lifetime buffers lie in one reservation, the alias pool, whose
//! address pages show few physical pages: resources whose passes do not
//! overlap are given the same pages.
//! A drive as a Series S had 1,739 MiB of addresses over 360 MiB of pages.
//! A host copy of memory of its own for each resource holds what the
//! addresses come to, not what the pages do: 1,072 MiB for the 530
//! resources used in one run, 1,645 for all 644.
//!
//! Here the pool's resources are placed in one heap, and two of them
//! overlap in it only if the title has them share a physical page. That
//! restriction is what makes the title's own records enough: the title
//! takes a resource into use by a barrier from the undefined layout, with
//! the discard flag or a clear behind it for a texture, and at that barrier
//! puts every resource that shares a page with it back to undefined
//! (`crate::barriers` passes them unchanged), which is what D3D12 asks of
//! resources that share memory. Two resources the title does not have
//! share get no such barriers between them, however far apart their passes
//! are, so they never overlap here. The title's pages cannot be followed
//! page by page: it gives a resource pages that are not next to each
//! other, and a placed resource is one range of its heap. So the layer
//! packs them itself under the restriction, which came to 387 MiB for
//! those 530 resources and 476 for the 644.
//!
//! **The members** are the title's objects at addresses in the pool
//! ([`member`], at `crate::resource` `create_at_address`; [`gone`] at their
//! end). The title places the pool and creates every object of it before
//! any is used, at start-up and again at a frame reset, where it frees the
//! reservation and takes a new one.
//!
//! **The layout** of a reservation is made at the first host copy asked
//! for in it ([`texture`], [`buffer`]): each member's size and alignment
//! from the device, the physical pages under it from `larp_hle`
//! (`crate::regions::pool_pages`), the members packed largest first at the
//! lowest offset where everything they would overlap shares a page with
//! them, and a heap of what that comes to. A host whose heaps hold one kind
//! of resource gets a heap for targets, one for other textures and one for
//! buffers. A member made after the layout, or whose description is not
//! the one laid out, gets memory of its own as before (counted).
//!
//! **Two rules on overlaps**, off by default ([`Rules`], [`pack`]): two
//! members that share a page overlap by no more than the title bytes they
//! have in common (`LARP_ALIAS_OVERLAP_LIMIT=1`, [`allowed_overlap`]), and
//! the shoreline's two float textures, which the title overlaps only in
//! part, do not overlap at all (`LARP_SHORELINE_ALIAS_SPLIT=1`,
//! [`incompatible_float_alias`]). Both are for coloured fringes along water
//! and object edges.
//!
//! A placed resource holds its heap (private data), so a layout whose
//! reservation the title freed is dropped here and its heap goes with the
//! last resource in it.
//!
//! Sharing is for a card that has no room for a host copy each
//! (`crate::cardmem::share_pool`); with room, nothing here is used.
//!
//! Lock order: [`STATE`] is taken under a texture's own lock
//! (`crate::resource` `hosted`); a buffer's copy asks for its place with no
//! lock of `crate::shadow`'s held. Under it only the reservations' lock
//! (`crate::regions`) is taken, and `larp_hle`'s table of pages is
//! asked without waiting for it. A place is fixed per member and nothing
//! is reserved by asking: a copy made and let go unused (another thread's
//! was stored first) leaves nothing behind.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_HEAP_DESC, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
    D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES, D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES, D3D12_HEAP_FLAG_NONE,
    D3D12_HEAP_FLAGS, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER,
    D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_RESOURCE_HEAP_TIER_2, ID3D12Heap,
    ID3D12Resource,
};

const PAGE: usize = 64 << 10;

/// A title object at an address of the pool.
struct Member {
    /// The object (several may be made at one address; the last is the
    /// member).
    object: usize,
    /// The end of its title memory.
    end: usize,
    /// Its host copy's description (a buffer's: its bytes on 64 KiB), and
    /// the formats a texture's host copy is made castable to
    /// (`crate::formatviews::casts_for`).
    desc: D3D12_RESOURCE_DESC,
    casts: Box<[u32]>,
}

/// Where a member's host copy lies.
struct Place {
    heap: usize,
    offset: u64,
    desc: D3D12_RESOURCE_DESC,
}

/// A reservation's layout.
struct Layout {
    range: (usize, usize),
    /// Which placement of the pool it is of
    /// (`crate::regions::pool_placements`).
    placement: u64,
    heaps: Vec<ID3D12Heap>,
    places: HashMap<usize, Place>,
}

#[derive(Default)]
struct State {
    /// By address.
    members: BTreeMap<usize, Member>,
    layouts: Vec<Layout>,
    /// Reservations (with their placement) no heap could be made for: not
    /// tried again.
    refused: Vec<(usize, usize, u64)>,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for State {}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

// Since the start.
const LAID_OUT: usize = 0;
const PLACED_TEXTURES: usize = 1;
const PLACED_BUFFERS: usize = 2;
/// A host copy asked for at a pool address that the layout does not have
/// (made after it), and one whose description is not the one laid out.
const LATE: usize = 3;
const UNLIKE: usize = 4;
/// The pages could not be asked without waiting; a heap was refused; a
/// placement was refused (the caller then makes the copy on its own).
const BUSY: usize = 5;
const NO_HEAP: usize = 6;
const REFUSED: usize = 7;
const COUNTS: usize = 8;
static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
/// Of the layout made last: members, the bytes of a host copy each, the
/// heaps' bytes.
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// The title made `object`, of host description `desc`, at `[address,
/// end)` (a buffer's: its bytes on 64 KiB): a member, if the address is in
/// the pool.
/// `casts`: the formats a texture's host copy is made castable to.
pub(crate) fn member(object: usize, address: usize, end: usize, desc: D3D12_RESOURCE_DESC, casts: Box<[u32]>) {
    if crate::regions::pool_range_of(address).is_none() {
        return;
    }
    state().get_or_insert_with(State::default).members.insert(address, Member { object, end, desc, casts });
}

/// `object` at `address` ended.
pub(crate) fn gone(object: usize, address: usize) {
    let mut g = state();
    let Some(s) = g.as_mut() else { return };
    if s.members.get(&address).is_some_and(|m| m.object == object) {
        s.members.remove(&address);
    }
}

/// Where the host copy of the texture at `address`, of host description
/// `desc`, is placed: the heap and the offset. `None`: it is made with
/// memory of its own.
pub(crate) fn texture(address: usize, desc: &D3D12_RESOURCE_DESC) -> Option<(ID3D12Heap, u64)> {
    let found = place(address, desc);
    if found.is_some() {
        COUNT[PLACED_TEXTURES].fetch_add(1, Relaxed);
    }
    found
}

/// As [`texture`], for the host copy of the buffer at `address` of `size`
/// bytes (on 64 KiB).
pub(crate) fn buffer(address: usize, size: u64) -> Option<(ID3D12Heap, u64)> {
    let found = place(address, &buffer_desc(size));
    if found.is_some() {
        COUNT[PLACED_BUFFERS].fetch_add(1, Relaxed);
    }
    found
}

/// A placement the host refused: the caller made the copy on its own.
pub(crate) fn refused() {
    COUNT[REFUSED].fetch_add(1, Relaxed);
}

/// `resource`, placed in `heap`, holds it until the host destroys it.
/// `false` where it cannot be made to (said once): the caller lets the
/// resource go and makes the copy on its own.
pub(crate) fn hold(resource: &ID3D12Resource, heap: &ID3D12Heap) -> bool {
    // {8E0B2F64-6C1D-4E57-9A33-51D0C7A4E2B9}
    const KEY: windows::core::GUID = windows::core::GUID::from_u128(0x8e0b2f64_6c1d_4e57_9a33_51d0c7a4e2b9);
    // SAFETY: a plain call on a live object; the host takes a reference of
    // its own to the heap and releases it when it destroys the resource.
    match unsafe { resource.SetPrivateDataInterface(&KEY, heap) } {
        Ok(()) => true,
        Err(e) => {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| tracing::warn!(error = %e, "alias pool: a resource placed in its heap could not be made to hold the heap: made on its own (said once)"));
            false
        }
    }
}

/// The description of a host buffer of `size` bytes, as
/// `Host::uav_buffer_from` makes it.
pub(crate) fn buffer_desc(size: u64) -> D3D12_RESOURCE_DESC {
    use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_TEXTURE_LAYOUT_ROW_MAJOR};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(1),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    }
}

fn same(a: &D3D12_RESOURCE_DESC, b: &D3D12_RESOURCE_DESC) -> bool {
    (a.Dimension, a.Width, a.Height, a.DepthOrArraySize, a.MipLevels, a.Format, a.SampleDesc.Count, a.SampleDesc.Quality, a.Flags)
        == (b.Dimension, b.Width, b.Height, b.DepthOrArraySize, b.MipLevels, b.Format, b.SampleDesc.Count, b.SampleDesc.Quality, b.Flags)
}

fn place(address: usize, desc: &D3D12_RESOURCE_DESC) -> Option<(ID3D12Heap, u64)> {
    let range = crate::regions::pool_range_of(address)?;
    if !crate::cardmem::share_pool() {
        return None;
    }
    let placement = crate::regions::pool_placements();
    let mut g = state();
    let s = g.as_mut()?;
    if !s.layouts.iter().any(|l| l.range == range && l.placement == placement) {
        // The layouts of placements before this one go, and of reservations
        // the title freed: their heaps stay with what is still placed in
        // them.
        let live = crate::regions::pool_ranges();
        s.layouts.retain(|l| l.placement == placement && live.contains(&l.range));
        s.refused.retain(|r| r.2 == placement && live.contains(&(r.0, r.1)));
        if s.refused.contains(&(range.0, range.1, placement)) {
            return None;
        }
        match lay_out(&s.members, range, placement) {
            Ok(layout) => s.layouts.push(layout),
            Err(Why::Busy) => {
                COUNT[BUSY].fetch_add(1, Relaxed);
                return None;
            }
            Err(Why::NoHeap) => {
                COUNT[NO_HEAP].fetch_add(1, Relaxed);
                s.refused.push((range.0, range.1, placement));
                return None;
            }
        }
    }
    let layout = s.layouts.iter().find(|l| l.range == range && l.placement == placement)?;
    let Some(place) = layout.places.get(&address) else {
        COUNT[LATE].fetch_add(1, Relaxed);
        return None;
    };
    if !same(&place.desc, desc) {
        COUNT[UNLIKE].fetch_add(1, Relaxed);
        return None;
    }
    Some((layout.heaps[place.heap].clone(), place.offset))
}

enum Why {
    Busy,
    NoHeap,
}

/// Which heap a resource of `desc` goes in on a host whose heaps hold one
/// kind: targets, other textures, buffers.
fn kind(desc: &D3D12_RESOURCE_DESC) -> usize {
    if desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
        2
    } else if (desc.Flags & (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL)).0 != 0 {
        0
    } else {
        1
    }
}

/// The layout of reservation `range`, the pool's `placement`th, for
/// `members` (module comment).
fn lay_out(members: &BTreeMap<usize, Member>, range: (usize, usize), placement: u64) -> Result<Layout, Why> {
    let host = crate::host::host().ok_or(Why::NoHeap)?;
    let pages = crate::regions::pool_pages(range.0, range.1).ok_or(Why::Busy)?;
    // (The pages come in address order.)
    let under = |from: usize, to: usize| {
        let first = pages.partition_point(|p| p.0 < from & !(PAGE - 1));
        pages[first..].iter().take_while(move |p| p.0 < to).map(|p| p.1)
    };
    let one_heap = crate::hostcaps::of(&host.device).heap_tier >= D3D12_RESOURCE_HEAP_TIER_2.0;
    let rules = Rules { overlap_limit: overlap_limit(), shoreline_split: shoreline_split() };
    // The title's bytes of a member on each page under it, for the rules
    // that ask (none does unless switched on: then nothing is gathered).
    let spans_of = |from: usize, to: usize| -> Vec<Span> {
        if !rules.any() {
            return Vec::new();
        }
        let first = pages.partition_point(|p| p.0 < from & !(PAGE - 1));
        pages[first..].iter().take_while(|p| p.0 < to).map(|p| (p.1, from.max(p.0) - p.0, to.min(p.0 + PAGE) - p.0)).collect()
    };
    let mut ones: Vec<One> = Vec::new();
    let mut by_page: HashMap<[usize; 2], Vec<usize>> = HashMap::new();
    for (&address, m) in members.range(range.0..range.1) {
        // One the title gave no pages has no memory of the pool's.
        let mut any = false;
        for page in under(address, m.end) {
            by_page.entry(page).or_default().push(ones.len());
            any = true;
        }
        if !any {
            continue;
        }
        let (size, alignment) = if m.desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
            (m.desc.Width.next_multiple_of(PAGE as u64), PAGE as u64)
        } else {
            // SAFETY: a plain query on a live device.
            let info = unsafe { host.device.GetResourceAllocationInfo(0, &[m.desc]) };
            if info.SizeInBytes == u64::MAX || info.Alignment == 0 {
                by_page.values_mut().for_each(|v| v.retain(|&i| i != ones.len()));
                continue;
            }
            // What it takes made castable, where the host says: no less
            // than that.
            let castable = castable_info(host, &m.desc, &m.casts);
            (
                info.SizeInBytes.max(castable.map_or(0, |c| c.0)),
                info.Alignment.max(castable.map_or(0, |c| c.1)).max(PAGE as u64),
            )
        };
        ones.push(One {
            address,
            desc: m.desc,
            size,
            alignment,
            heap: if one_heap { 0 } else { kind(&m.desc) },
            bytes: (m.end - address) as u64,
            spans: spans_of(address, m.end),
        });
    }
    let mut shares: Vec<Vec<bool>> = vec![vec![false; ones.len()]; ones.len()];
    for there in by_page.values() {
        for &i in there {
            for &j in there {
                shares[i][j] = i != j;
            }
        }
    }
    let heaps_n = if one_heap { 1 } else { 3 };
    let Packing { offsets, placed, split, limited } = pack(&ones, &mut shares, heaps_n, rules);
    if rules.any() {
        tracing::info!(
            overlap_limit = rules.overlap_limit,
            shoreline_split = rules.shoreline_split,
            shoreline_pairs_split = split,
            overlaps_refused_by_limit = limited,
            "alias pool: {:#x}+{:#x} laid out with the overlap rules switched on",
            range.0,
            range.1 - range.0,
        );
    }
    let flags: [D3D12_HEAP_FLAGS; 3] = if one_heap {
        [D3D12_HEAP_FLAG_NONE; 3]
    } else {
        [D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES, D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS]
    };
    let mut heaps: Vec<ID3D12Heap> = Vec::new();
    let mut held = 0u64;
    for (n, there) in placed.iter().enumerate() {
        let top = there.iter().map(|p| p.1).max().unwrap_or(0).max(PAGE as u64).next_multiple_of(PAGE as u64);
        let alignment = there.iter().map(|p| ones[p.2].alignment).max().unwrap_or(PAGE as u64);
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: top.next_multiple_of(alignment),
            Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
            Alignment: alignment,
            Flags: flags[n],
        };
        let mut heap: Option<ID3D12Heap> = None;
        // SAFETY: plain creation.
        let made = unsafe { host.device.CreateHeap(&desc, &mut heap) };
        let Some(heap) = made.as_ref().ok().and(heap) else {
            tracing::warn!(
                error = ?made.err(),
                bytes = desc.SizeInBytes,
                "alias pool: no heap for its host copies: each gets memory of its own"
            );
            return Err(Why::NoHeap);
        };
        crate::hostmem::heap(crate::hostmem::Pool::AliasPool, &heap);
        if alias_residency_high() {
            high_residency(host, &heap);
        }
        crate::host::name(&heap, || format!("the alias pool {:#x}+{:#x}, heap {n}", range.0, range.1 - range.0));
        held += desc.SizeInBytes;
        heaps.push(heap);
    }
    let own: u64 = ones.iter().map(|o| o.size).sum();
    COUNT[LAID_OUT].fetch_add(1, Relaxed);
    LAST[0].store(ones.len() as u64, Relaxed);
    LAST[1].store(own, Relaxed);
    LAST[2].store(held, Relaxed);
    tracing::debug!(
        "alias pool: {:#x}+{:#x} laid out on the host: {} members of {} with pages under them, {} MB with memory of its \
         own each, {} MB in {} heap(s), members overlapping only where the title has them share a page",
        range.0,
        range.1 - range.0,
        ones.len(),
        members.range(range.0..range.1).count(),
        own >> 20,
        held >> 20,
        heaps.len(),
    );
    let places = ones
        .iter()
        .enumerate()
        .map(|(i, o)| (o.address, Place { heap: o.heap, offset: offsets[i], desc: o.desc }))
        .collect();
    Ok(Layout { range, placement, heaps, places })
}

/// The title's bytes of a member on one page: the page's name and the
/// member's first and end byte in it.
type Span = ([usize; 2], usize, usize);

/// A member as laid out ([`lay_out`], [`pack`]).
struct One {
    address: usize,
    desc: D3D12_RESOURCE_DESC,
    /// Its host copy's bytes and alignment.
    size: u64,
    alignment: u64,
    heap: usize,
    /// Its title bytes, and those on each page under it (gathered only for
    /// the [`Rules`] switched on).
    bytes: u64,
    spans: Vec<Span>,
}

/// What the packing holds to beyond "overlap only where the title has two
/// members share a page" (1.4's layout, both off).
#[derive(Clone, Copy, Default)]
struct Rules {
    /// `LARP_ALIAS_OVERLAP_LIMIT=1` ([`overlap_limit`]).
    overlap_limit: bool,
    /// `LARP_SHORELINE_ALIAS_SPLIT=1` ([`shoreline_split`]).
    shoreline_split: bool,
}

impl Rules {
    fn any(self) -> bool {
        self.overlap_limit || self.shoreline_split
    }
}

/// [`pack`]'s result.
struct Packing {
    /// Each member's offset in its heap.
    offsets: Vec<u64>,
    /// Each heap's members: (from, to, member).
    placed: Vec<Vec<(u64, u64, usize)>>,
    /// Shoreline pairs kept apart ([`Rules::shoreline_split`]).
    split: usize,
    /// Offsets passed over because an overlap there went past the limit
    /// ([`Rules::overlap_limit`]).
    limited: usize,
}

/// The members `ones` packed in `heaps_n` heaps: largest first, each at the
/// lowest offset (0, or the end of one placed) where everything placed that
/// it would overlap shares a page with it (`shares`). With
/// [`Rules::shoreline_split`] a shoreline pair the title overlaps only in
/// part is first taken out of `shares` ([`incompatible_float_alias`]); with
/// [`Rules::overlap_limit`] two that share overlap by no more than
/// [`allowed_overlap`] of their common title bytes. Both off: 1.4's packing.
fn pack(ones: &[One], shares: &mut [Vec<bool>], heaps_n: usize, rules: Rules) -> Packing {
    let common = if rules.any() { common_bytes(ones) } else { Vec::new() };
    let mut split = 0;
    if rules.shoreline_split {
        for i in 0..ones.len() {
            for j in i + 1..ones.len() {
                if shares[i][j]
                    && incompatible_float_alias((&ones[i].desc, ones[i].bytes), (&ones[j].desc, ones[j].bytes), common[i][j])
                {
                    shares[i][j] = false;
                    shares[j][i] = false;
                    split += 1;
                }
            }
        }
    }
    let shares = &*shares;
    let mut limited = 0;
    let mut order: Vec<usize> = (0..ones.len()).collect();
    order.sort_by_key(|&i| (std::cmp::Reverse(ones[i].size), ones[i].address));
    let mut placed: Vec<Vec<(u64, u64, usize)>> = vec![Vec::new(); heaps_n];
    let mut ends: Vec<Vec<u64>> = vec![vec![0]; heaps_n];
    let mut offsets = vec![0u64; ones.len()];
    for &i in &order {
        let one = &ones[i];
        let there = &mut placed[one.heap];
        let mut fits = |at: u64, from: u64, to: u64, j: usize| {
            if to <= at || from >= at + one.size {
                return true;
            }
            if !shares[i][j] {
                return false;
            }
            if !rules.overlap_limit {
                return true;
            }
            let other = &ones[j];
            let within = to.min(at + one.size) - from.max(at)
                <= allowed_overlap(common[i][j], one.bytes, one.size, other.bytes, other.size);
            limited += usize::from(!within);
            within
        };
        let at = ends[one.heap]
            .iter()
            .map(|&end| end.next_multiple_of(one.alignment))
            .find(|&at| there.iter().all(|&(from, to, j)| fits(at, from, to, j)))
            .unwrap_or(0);
        offsets[i] = at;
        there.push((at, at + one.size, i));
        let end = at + one.size;
        let ends = &mut ends[one.heap];
        if let Err(spot) = ends.binary_search(&end) {
            ends.insert(spot, end);
        }
    }
    Packing { offsets, placed, split, limited }
}

/// The title bytes each two of `ones` have in common: on the same page, at
/// the same bytes of it.
fn common_bytes(ones: &[One]) -> Vec<Vec<u64>> {
    let mut on_page: HashMap<[usize; 2], Vec<(usize, usize, usize)>> = HashMap::new();
    for (i, one) in ones.iter().enumerate() {
        for &(page, from, to) in &one.spans {
            on_page.entry(page).or_default().push((i, from, to));
        }
    }
    let mut common = vec![vec![0u64; ones.len()]; ones.len()];
    for there in on_page.values() {
        for &(i, a0, a1) in there {
            for &(j, b0, b1) in there {
                if i != j && a1.min(b1) > a0.max(b0) {
                    common[i][j] += (a1.min(b1) - a0.max(b0)) as u64;
                }
            }
        }
    }
    common
}

/// The most host bytes two members that share `common` title bytes may
/// overlap by: `common` scaled to each one's host copy (`bytes` title bytes
/// to `size` host bytes), the smaller of the two (larpcity/larp #1816).
fn allowed_overlap(common: u64, bytes_a: u64, size_a: u64, bytes_b: u64, size_b: u64) -> u64 {
    let scaled = |bytes: u64, size: u64| (u128::from(common.min(bytes)) * u128::from(size) / u128::from(bytes.max(1))) as u64;
    scaled(bytes_a, size_a).min(scaled(bytes_b, size_b))
}

/// Whether `a` and `b` are the shoreline pair: a 2D RGBA32F texture of
/// unordered access only and a 2D R11G11B10 float one that is a render
/// target and unordered access (vodka PR #443, rison1337).
fn is_shoreline_float_pair(a: &D3D12_RESOURCE_DESC, b: &D3D12_RESOURCE_DESC) -> bool {
    use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS};
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R32G32B32A32_FLOAT};
    let (storage, target) = match (a.Format, b.Format) {
        (DXGI_FORMAT_R32G32B32A32_FLOAT, DXGI_FORMAT_R11G11B10_FLOAT) => (a, b),
        (DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R32G32B32A32_FLOAT) => (b, a),
        _ => return false,
    };
    storage.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && target.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && storage.Flags == D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
        && target.Flags == (D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)
}

/// Whether `a` and `b` (each with its title bytes), which have `common`
/// title bytes, must not overlap on the host: the shoreline pair overlapped
/// in part. The shoreline pass writes the RGBA32F texture (`691c456b95e4519f`)
/// and a later pass samples it (`ee153b918d4ef2c9`); on the console the
/// packed-float target lies over part of it. On the host both have layouts
/// of their own that the driver does not show, so the target's writes land
/// in other texels of the first than on the console: a coloured fringe
/// along shorelines, even with the overlap at the title's own bytes (vodka
/// PR #443, rison1337; vodka issues #295, #322). Overlapped whole, they
/// are left to share.
fn incompatible_float_alias((a, bytes_a): (&D3D12_RESOURCE_DESC, u64), (b, bytes_b): (&D3D12_RESOURCE_DESC, u64), common: u64) -> bool {
    if common >= bytes_a && common >= bytes_b {
        return false;
    }
    is_shoreline_float_pair(a, b)
}

/// `LARP_ALIAS_OVERLAP_LIMIT=1` (off by default; read once): two members of
/// the alias pool that share a page overlap on the host by no more than the
/// title bytes they have in common, scaled to the host copies
/// ([`allowed_overlap`]). They share a page, but most only part of it, and
/// the title reads the rest of a resource's bytes on (across a barrier from
/// the undefined layout too); an overlap past those bytes wrote over them:
/// red, blue or purple outlines along water and object edges. From vodka
/// (skuza-oss, issue #215), itself larpcity/larp #1816 (hasmangreg,
/// ivorycrayon).
fn overlap_limit() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_ALIAS_OVERLAP_LIMIT").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("alias pool: members overlap by no more than the bytes the title has them share (LARP_ALIAS_OVERLAP_LIMIT=1)");
        }
        on
    })
}

/// `LARP_SHORELINE_ALIAS_SPLIT=1` (off by default; read once): the
/// shoreline pair the title overlaps only in part does not overlap on the
/// host ([`incompatible_float_alias`]). From vodka PR #443 (rison1337).
fn shoreline_split() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_SHORELINE_ALIAS_SPLIT").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("alias pool: the shoreline's float pair kept apart where the title overlaps it in part (LARP_SHORELINE_ALIAS_SPLIT=1)");
        }
        on
    })
}

/// The size and alignment of a texture of `desc` made castable to `casts`,
/// where there are any and the host has the call that says.
fn castable_info(host: &crate::host::Host, desc: &D3D12_RESOURCE_DESC, casts: &[u32]) -> Option<(u64, u64)> {
    use windows::Win32::Graphics::Direct3D12::{D3D12_MIP_REGION, D3D12_RESOURCE_DESC1, ID3D12Device12};
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
    use windows::core::Interface;
    if casts.is_empty() {
        return None;
    }
    let device: ID3D12Device12 = host.device.cast().ok()?;
    let desc1 = D3D12_RESOURCE_DESC1 {
        Dimension: desc.Dimension,
        Alignment: desc.Alignment,
        Width: desc.Width,
        Height: desc.Height,
        DepthOrArraySize: desc.DepthOrArraySize,
        MipLevels: desc.MipLevels,
        Format: desc.Format,
        SampleDesc: desc.SampleDesc,
        Layout: desc.Layout,
        Flags: desc.Flags,
        SamplerFeedbackMipRegion: D3D12_MIP_REGION::default(),
    };
    let formats: Vec<DXGI_FORMAT> = casts.iter().map(|&f| DXGI_FORMAT(f as i32)).collect();
    let (count, list) = (formats.len() as u32, formats.as_ptr());
    // SAFETY: one description, its one list of `count` formats.
    let info = unsafe { device.GetResourceAllocationInfo3(0, 1, &desc1, Some(&count), Some(&list), None) };
    (info.SizeInBytes != u64::MAX && info.Alignment != 0).then_some((info.SizeInBytes, info.Alignment))
}

/// The diagnostics report's line.
#[cfg(feature = "diagnostics")]
pub(crate) fn report() {
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].load(Relaxed));
    let members = state().as_ref().map_or(0, |s| s.members.len());
    tracing::debug!(
        "memory of the alias pool, shared on the host (on: {}): {members} title objects in it now; layouts made {}, the last \
         of {} members, {} MB with memory of its own each, {} MB in its heaps; host copies placed in a heap since the start: \
         {} textures, {} buffers; made with memory of their own: {} not in the layout (made after it), {} of another \
         description than laid out, {} whose placement the host refused (each expected 0); layouts put off because the \
         pages' table was busy {}, heaps refused {}",
        u8::from(crate::cardmem::share_pool()),
        c[LAID_OUT],
        LAST[0].load(Relaxed),
        LAST[1].load(Relaxed) >> 20,
        LAST[2].load(Relaxed) >> 20,
        c[PLACED_TEXTURES],
        c[PLACED_BUFFERS],
        c[LATE],
        c[UNLIKE],
        c[REFUSED],
        c[BUSY],
        c[NO_HEAP],
    );
}

/// `LARP_ALIAS_RESIDENCY=high` (off by default; larpcity/larp #2073): the alias pool's heaps
/// (targets and pass-lifetime buffers, used every frame) get the system's high residency
/// priority, so that under the card's budget it moves other memory out first.
fn alias_residency_high() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("LARP_ALIAS_RESIDENCY").is_ok_and(|v| v.trim().eq_ignore_ascii_case("high"))
    })
}

fn high_residency(host: &crate::host::Host, heap: &ID3D12Heap) {
    use windows::core::Interface;
    if let Ok(device) = host.device.cast::<windows::Win32::Graphics::Direct3D12::ID3D12Device1>()
        && let Ok(pageable) = heap.cast::<windows::Win32::Graphics::Direct3D12::ID3D12Pageable>()
    {
        let objects = [Some(pageable)];
        let priorities = [windows::Win32::Graphics::Direct3D12::D3D12_RESIDENCY_PRIORITY_HIGH];
        // SAFETY: one live heap and its priority.
        let _ = unsafe { device.SetResidencyPriority(1, objects.as_ptr(), priorities.as_ptr()) };
    }
}

#[cfg(test)]
mod overlap_tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_FLAG_NONE,
    };
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R32G32B32A32_FLOAT};

    const P: usize = PAGE;

    fn storage() -> D3D12_RESOURCE_DESC {
        D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        }
    }

    fn target() -> D3D12_RESOURCE_DESC {
        D3D12_RESOURCE_DESC {
            Format: DXGI_FORMAT_R11G11B10_FLOAT,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS | D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..storage()
        }
    }

    /// A member over title pages `pages` (names [0, n]), its bytes from
    /// `from` in the first to `to` in the last, of host size `size`.
    fn one(address: usize, desc: D3D12_RESOURCE_DESC, pages: &[usize], from: usize, to: usize, size: u64) -> One {
        let last = pages.len() - 1;
        let spans = pages
            .iter()
            .enumerate()
            .map(|(n, &p)| ([0, p], if n == 0 { from } else { 0 }, if n == last { to } else { P }))
            .collect::<Vec<_>>();
        let bytes = spans.iter().map(|s| (s.2 - s.1) as u64).sum();
        One { address, desc, size, alignment: P as u64, heap: 0, bytes, spans }
    }

    fn shares_of(ones: &[One]) -> Vec<Vec<bool>> {
        let n = ones.len();
        let mut shares = vec![vec![false; n]; n];
        for i in 0..n {
            for j in 0..n {
                shares[i][j] = i != j && ones[i].spans.iter().any(|a| ones[j].spans.iter().any(|b| a.0 == b.0));
            }
        }
        shares
    }

    fn overlap(p: &Packing, ones: &[One], i: usize, j: usize) -> u64 {
        let (a, b) = (p.offsets[i], p.offsets[j]);
        (a + ones[i].size).min(b + ones[j].size).saturating_sub(a.max(b))
    }

    // From vodka PR #443 (rison1337).
    #[test]
    fn shoreline_float_views_cannot_share_a_partial_allocation() {
        let (storage, target) = (storage(), target());
        let full = 4 << 20;
        let part = 960 << 10;
        assert!(incompatible_float_alias((&storage, full), (&target, part), part));
        assert!(incompatible_float_alias((&target, part), (&storage, full), part));
        assert!(!incompatible_float_alias((&storage, full), (&target, full), full));
        let mask = D3D12_RESOURCE_DESC { Format: DXGI_FORMAT_R8_UNORM, ..target };
        assert!(!incompatible_float_alias((&storage, full), (&mask, part), part));
        let sampled = D3D12_RESOURCE_DESC { Flags: D3D12_RESOURCE_FLAG_NONE, ..target };
        assert!(!incompatible_float_alias((&storage, full), (&sampled, part), part));
    }

    // From vodka (larpcity/larp #1816).
    #[test]
    fn allowed_overlap_scales_common_console_bytes_to_host_size() {
        // 1 MiB shared of a 4 MiB (host 4 MiB) and a 2 MiB (host 3 MiB) member: min(1, 1.5) MiB.
        assert_eq!(allowed_overlap(1 << 20, 4 << 20, 4 << 20, 2 << 20, 3 << 20), 1 << 20);
        // No common bytes: no overlap, even where pages touch.
        assert_eq!(allowed_overlap(0, 4 << 20, 4 << 20, 2 << 20, 2 << 20), 0);
        // All of the smaller one in common: up to its host size.
        assert_eq!(allowed_overlap(2 << 20, 4 << 20, 4 << 20, 2 << 20, 2 << 20), 2 << 20);
        // A host copy larger than the title's bytes gets the overlap scaled up.
        assert_eq!(allowed_overlap(1 << 20, 1 << 20, 2 << 20, 1 << 20, 2 << 20), 2 << 20);
        // Zero title bytes do not divide by zero.
        assert_eq!(allowed_overlap(0, 0, 1 << 20, 0, 1 << 20), 0);
    }

    #[test]
    fn common_bytes_are_the_same_bytes_of_the_same_page() {
        let d = D3D12_RESOURCE_DESC::default();
        // 0: pages 1, 2 (all of them). 1: the second half of page 2 and page 3.
        // 2: the first quarter of page 2. 3: page 9.
        let ones = [
            one(0, d, &[1, 2], 0, P, 2 * P as u64),
            one(1, d, &[2, 3], P / 2, P, 2 * P as u64),
            one(2, d, &[2], 0, P / 4, P as u64),
            one(3, d, &[9], 0, P, P as u64),
        ];
        let c = common_bytes(&ones);
        assert_eq!(c[0][1], (P / 2) as u64);
        assert_eq!(c[1][0], (P / 2) as u64);
        assert_eq!(c[0][2], (P / 4) as u64);
        // 1 and 2 share page 2 but not a byte of it.
        assert_eq!(c[1][2], 0);
        assert_eq!(c[3], [0, 0, 0, 0]);
    }

    /// 1.4's packing, kept here as it was, to hold [`pack`] to it with the
    /// rules off.
    fn pack_14(ones: &[One], shares: &[Vec<bool>], heaps_n: usize) -> (Vec<u64>, Vec<Vec<(u64, u64, usize)>>) {
        let mut order: Vec<usize> = (0..ones.len()).collect();
        order.sort_by_key(|&i| (std::cmp::Reverse(ones[i].size), ones[i].address));
        let mut placed: Vec<Vec<(u64, u64, usize)>> = vec![Vec::new(); heaps_n];
        let mut ends: Vec<Vec<u64>> = vec![vec![0]; heaps_n];
        let mut offsets = vec![0u64; ones.len()];
        for &i in &order {
            let one = &ones[i];
            let there = &mut placed[one.heap];
            let at = ends[one.heap]
                .iter()
                .map(|&end| end.next_multiple_of(one.alignment))
                .find(|&at| there.iter().all(|&(from, to, j)| to <= at || from >= at + one.size || shares[i][j]))
                .unwrap_or(0);
            offsets[i] = at;
            there.push((at, at + one.size, i));
            let end = at + one.size;
            let ends = &mut ends[one.heap];
            if let Err(spot) = ends.binary_search(&end) {
                ends.insert(spot, end);
            }
        }
        (offsets, placed)
    }

    /// Random pools: members of random formats (shoreline pairs among
    /// them) over random pages, host copies larger or smaller.
    fn random_pools(mut each: impl FnMut(Vec<One>)) {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for _ in 0..300 {
            let n = 2 + rnd(24) as usize;
            let pool = 2 + rnd(24) as usize;
            let ones = (0..n)
                .map(|k| {
                    let count = 1 + rnd(6) as usize;
                    let start = rnd(pool as u64) as usize;
                    let pages: Vec<usize> = (start..start + count).collect();
                    let from = rnd(4) as usize * P / 4;
                    let to = (1 + rnd(4) as usize) * P / 4;
                    let to = if count == 1 { to.max(from + P / 4) } else { to };
                    let desc = match rnd(3) {
                        0 => storage(),
                        1 => target(),
                        _ => D3D12_RESOURCE_DESC::default(),
                    };
                    let mut o = one(k * 16 * P, desc, &pages, from, to, 0);
                    let tiles = (o.bytes.div_ceil(P as u64) + rnd(3)).saturating_sub(1).max(1);
                    o.size = tiles * P as u64;
                    o.heap = rnd(2) as usize;
                    o
                })
                .collect();
            each(ones);
        }
    }

    #[test]
    fn with_the_rules_off_the_packing_is_1_4s() {
        random_pools(|ones| {
            let shares = shares_of(&ones);
            let mut mine = shares.clone();
            let p = pack(&ones, &mut mine, 2, Rules::default());
            let (offsets, placed) = pack_14(&ones, &shares, 2);
            assert_eq!(p.offsets, offsets);
            assert_eq!(p.placed, placed);
            assert_eq!(mine, shares, "shares untouched");
            assert_eq!((p.split, p.limited), (0, 0));
        });
    }

    #[test]
    fn the_shoreline_pair_overlaps_with_the_split_off_and_not_with_it_on() {
        // The RGBA32F texture over pages 1-4; the packed-float target over
        // the first half of page 1 only: they share a page, in part.
        let ones = [one(0, storage(), &[1, 2, 3, 4], 0, P, 4 * P as u64), one(1, target(), &[1], 0, P / 2, P as u64)];
        let shares = shares_of(&ones);
        assert!(shares[0][1]);

        let mut off = shares.clone();
        let p = pack(&ones, &mut off, 1, Rules::default());
        assert_eq!(p.offsets, [0, 0], "1.4: the target lies over the start of the texture");
        assert!(overlap(&p, &ones, 0, 1) > 0);

        let mut on = shares.clone();
        let p = pack(&ones, &mut on, 1, Rules { shoreline_split: true, ..Rules::default() });
        assert_eq!(p.split, 1);
        assert!(!on[0][1] && !on[1][0]);
        assert_eq!(overlap(&p, &ones, 0, 1), 0);
        assert_eq!(p.offsets, [0, 4 * P as u64]);

        // Overlapped whole (same pages, same bytes) they still share.
        let whole = [one(0, storage(), &[1], 0, P, P as u64), one(1, target(), &[1], 0, P, P as u64)];
        let mut s = shares_of(&whole);
        let p = pack(&whole, &mut s, 1, Rules { shoreline_split: true, ..Rules::default() });
        assert_eq!(p.split, 0);
        assert_eq!(p.offsets, [0, 0]);
    }

    #[test]
    fn with_the_split_on_no_shoreline_pair_is_overlapped_in_part() {
        random_pools(|ones| {
            let mut shares = shares_of(&ones);
            let rules = Rules { shoreline_split: true, ..Rules::default() };
            let p = pack(&ones, &mut shares, 2, rules);
            let common = common_bytes(&ones);
            for i in 0..ones.len() {
                for j in 0..ones.len() {
                    if i != j
                        && ones[i].heap == ones[j].heap
                        && incompatible_float_alias((&ones[i].desc, ones[i].bytes), (&ones[j].desc, ones[j].bytes), common[i][j])
                    {
                        assert_eq!(overlap(&p, &ones, i, j), 0, "shoreline pair {i}, {j} overlaps");
                    }
                }
            }
        });
    }

    #[test]
    fn the_limit_holds_an_overlap_to_the_common_bytes() {
        // 0: pages 1-2, all of them. 1: the last quarter of page 2 and page 3.
        // They have a quarter page in common; 1.4 lays 1 over 0 at 0.
        let d = D3D12_RESOURCE_DESC::default();
        let ones = [one(0, d, &[1, 2], 0, P, 2 * P as u64), one(1, d, &[2, 3], 3 * P / 4, P, 2 * P as u64)];
        let shares = shares_of(&ones);
        let p = pack(&ones, &mut shares.clone(), 1, Rules::default());
        assert_eq!(overlap(&p, &ones, 0, 1), 2 * P as u64);
        let p = pack(&ones, &mut shares.clone(), 1, Rules { overlap_limit: true, ..Rules::default() });
        let allowed = allowed_overlap((P / 4) as u64, ones[0].bytes, ones[0].size, ones[1].bytes, ones[1].size);
        assert!(overlap(&p, &ones, 0, 1) <= allowed);
        assert!(p.limited > 0);
    }

    #[test]
    fn with_the_limit_on_every_overlap_is_within_its_pairs_bound() {
        random_pools(|ones| {
            let mut shares = shares_of(&ones);
            let rules = Rules { overlap_limit: true, shoreline_split: true };
            let p = pack(&ones, &mut shares, 2, rules);
            let common = common_bytes(&ones);
            for i in 0..ones.len() {
                for j in 0..ones.len() {
                    if i == j || ones[i].heap != ones[j].heap {
                        continue;
                    }
                    let o = overlap(&p, &ones, i, j);
                    if o > 0 {
                        assert!(shares[i][j], "{i} and {j} overlap without sharing");
                        let (a, b) = (&ones[i], &ones[j]);
                        assert!(o <= allowed_overlap(common[i][j], a.bytes, a.size, b.bytes, b.size), "{i}, {j}: {o}");
                    }
                }
            }
        });
    }
}

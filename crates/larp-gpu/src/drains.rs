//! `LARP_DRAIN_COUNT=1` (C15): what may drain the card, counted per frame
//! and said every 30 s (`gpu drains:`), for the GPU revision's A/B:
//!
//! - the title's `Barrier` calls and their global / texture entries, the
//!   title's waits for earlier work (full barriers), the layer's own waits
//!   (before / between / after copies on the card, before / after the clamp);
//! - switches between graphics work (draws, mesh dispatches, indirect
//!   draws) and compute work (dispatches) inside a host list: NVIDIA drains
//!   the pipe at each on one queue;
//! - per host queue: host lists submitted, `submit` calls, draws and dispatches
//!   (how much of the title's work runs on the compute host queue: the case
//!   for async compute, C17).
//!
//! - (C18) the compute segments of host lists: runs of dispatches between
//!   draws, their dispatches and groups, whether a wait for graphics work
//!   stands before them, and how many draws follow before the first barrier
//!   that waits for compute work (the window a compute queue could run the
//!   segment beside the graphics work in): `gpu compute segments:`.
//!
//! - (C20) host-side state changes NVIDIA may drain at, per frame: view heap sets (and those that
//!   stand right before an indirect draw), root signature and pipeline sets, mesh/vertex pipeline
//!   switches between draws, indirect draws.
//! - (C20, `LARP_BARRIER_NEED=1` with the counter on) whether each title barrier orders anything:
//!   per host list, the buffer ranges and textures the draws and dispatches since the last broad
//!   barrier read or wrote ([`Need`]); a title buffer entry whose range none of them touched, and a
//!   texture entry with no layout change on a texture none touched, orders nothing recorded in the
//!   list. `gpu barrier need:` says how many calls were wholly such.
//!
//! - (C25, `LARP_BARRIER_TAGS=1` with the counter on) each title barrier call counted under the last
//!   pipeline that could store (buffer, by address, texture) in its host list since the barrier
//!   before it (`(no store since barrier)`, `(list start)` otherwise): its stages' container hashes, as
//!   [`crate::cardzones::pipeline`] names them. Every 30 s the whole table (since the start) is written
//!   to `LARP_BARRIER_TAGS_FILE` (tab-separated); offline the hashes join the shader tables
//!   (`harita-veri/bariyer`). Costs a lock per barrier call: CPU numbers of such a run are not comparable.
//! - (C26, same switch) the rest of the map: (1) the layer's own waits (copies, clamp) and the title's
//!   full waits are tagged too, each row by kind; (2) a barrier at a list's start is resolved at
//!   submission to the producer left unordered at the end of the list submitted before it on the same
//!   host queue (`prev list`); (3) each barrier's consumer, the first pipeline bound after it in the
//!   list (`(list end)` if none), into `<file>-pairs.tsv` as producer → consumer counts. A list's rows
//!   are kept in the list and flushed at submission: one global lock per list, not per barrier.
//!
//! Nothing changes with it off but one relaxed load per counted call.

use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

pub(crate) mod hooks;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_DRAIN_COUNT").is_ok_and(|v| v.trim() == "1"))
}

/// `LARP_BARRIER_TAGS=1` (with [`on`]): title barriers by the pipeline that stored before them (C25).
pub(crate) fn tags_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| on() && std::env::var("LARP_BARRIER_TAGS").is_ok_and(|v| v.trim() == "1"))
}

/// (C26) Where a barrier's producer was found.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Origin {
    /// A pipeline that could store, in this list since its last barrier.
    InList(&'static str),
    /// Nothing in this list could store since its last barrier.
    NoStore,
    /// No barrier yet in this list: resolved at submission ([`Origin::resolve`]).
    ListStart,
}

impl Origin {
    /// (origin column, producer column) of the table.
    fn columns(self, prev: Option<&'static str>) -> (&'static str, &'static str) {
        match self {
            Origin::InList(p) => ("in list", p),
            Origin::NoStore => ("in list", "(no store since barrier)"),
            Origin::ListStart => match prev {
                Some(p) => ("prev list", p),
                None => ("prev list", "(no store left unordered)"),
            },
        }
    }
}

/// (C28) Sentinel layout values for [`TagScope`] when a barrier has no texture entry or multiple distinct
/// layout pairs.
pub(crate) const LAYOUT_NONE: u32 = u32::MAX;
pub(crate) const LAYOUT_MIXED: u32 = u32::MAX - 1;

/// (C28) A barrier's sync, access and texture layout transitions, OR'd across its entries.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct TagScope {
    pub(crate) before: u32,
    pub(crate) after: u32,
    pub(crate) access_before: u32,
    pub(crate) access_after: u32,
    pub(crate) layout_before: u32,
    pub(crate) layout_after: u32,
}

impl TagScope {
    pub(crate) const fn global(before: u32, after: u32, access_before: u32, access_after: u32) -> Self {
        Self { before, after, access_before, access_after, layout_before: LAYOUT_NONE, layout_after: LAYOUT_NONE }
    }
}

/// (C29) One target resource named by a barrier call.
#[derive(Clone, Debug)]
pub(crate) enum BarrierTarget {
    Buffer { from: u64, to: u64 },
    Texture { resource: usize, id: String },
    Global,
}

/// (C29) Buffer ranges and textures read/written by one draw, dispatch, or copy/clear op.
#[derive(Default)]
pub(crate) struct TagTouch {
    pub(crate) write_bufs: Vec<(u64, u64)>,
    pub(crate) read_bufs: Vec<(u64, u64)>,
    pub(crate) write_texs: Vec<usize>,
    pub(crate) read_texs: Vec<usize>,
    pub(crate) unknown_addr: bool,
    pub(crate) unknown_bindless: bool,
}

fn size_bucket(len: u64) -> &'static str {
    match len {
        0..=4096 => "buf:<=4K",
        4097..=65536 => "buf:<=64K",
        65537..=1_048_576 => "buf:<=1M",
        1_048_577..=16_777_216 => "buf:<=16M",
        _ => "buf:>16M",
    }
}

fn summarize_targets(targets: &[BarrierTarget]) -> String {
    let mut tex_id: Option<&str> = None;
    let mut tex_count = 0usize;
    let mut max_buf = 0u64;
    let mut has_buf = false;
    for t in targets {
        match t {
            BarrierTarget::Texture { id, .. } => {
                if tex_id.is_none() {
                    tex_id = Some(id.as_str());
                }
                tex_count += 1;
            }
            BarrierTarget::Buffer { from, to } => {
                has_buf = true;
                max_buf = max_buf.max(to.saturating_sub(*from));
            }
            BarrierTarget::Global => {}
        }
    }
    if let Some(id) = tex_id {
        if tex_count == 1 { id.to_owned() } else { format!("{id}+{}", tex_count - 1) }
    } else if has_buf {
        size_bucket(max_buf).to_owned()
    } else {
        "global".to_owned()
    }
}

fn trust_label(write_v: bool, read_v: bool, w_unk: u8, c_unk: u8) -> &'static str {
    match (write_v, read_v) {
        (true, true) => "verified",
        (true, false) if c_unk != 0 => "write_verified_cons_unknown",
        (false, true) if w_unk != 0 => "read_verified_prod_unknown",
        (true, false) => "write_only",
        (false, true) => "read_only",
        (false, false) if (w_unk | c_unk) & 1 != 0 => "addr_unknown",
        (false, false) if (w_unk | c_unk) & 2 != 0 => "bindless_unknown",
        (false, false) => "unmatched",
    }
}

/// (C26, C28, C29) One barrier of a list, kept until the list is submitted.
#[derive(Clone, Debug)]
struct TagRow {
    kind: &'static str,
    origin: Origin,
    scope: TagScope,
    uav_only: bool,
    works: u32,
    stored: u32,
    groups: u64,
    /// The first pipeline or op after it ([`ListWork::tag_touch`]).
    consumer: Option<&'static str>,
    /// (C29) Target resources of this barrier for data-dependency verification.
    targets: Vec<BarrierTarget>,
    target_id: String,
    write_verified: bool,
    read_verified: bool,
    write_unknown: u8,
    consumer_unknown: u8,
}

/// (C25) A host list's work since its last barrier, (C26, C28, C29) and its barriers so far.
#[derive(Default)]
struct TagState {
    /// The last pipeline or op that could write since the last barrier.
    producer: Option<&'static str>,
    /// (C28) The first pipeline or op in this list: resolves trailing barriers left by earlier lists on the
    /// same host queue.
    first_consumer: Option<&'static str>,
    /// A barrier was recorded in this list (else earlier lists' work is what it orders).
    barrier_seen: bool,
    /// Since the last barrier: draws and dispatches, of these by pipelines that could store, groups.
    works: u32,
    stored: u32,
    groups: u64,
    /// (C29) Per-resource writers since the last broad barrier: `(from, to, writer)` and `(resource, writer)`.
    buf_writes: Vec<(u64, u64, &'static str)>,
    tex_writes: Vec<(usize, &'static str)>,
    unknown_addr: bool,
    unknown_bindless: bool,
    /// (C30) Memory value waits recorded in this list `(address, reference)`, matched at submission.
    value_waits: Vec<(u64, u64)>,
    /// (C26) The list's barriers; those from `waiting` on still wait for a consumer.
    rows: Vec<TagRow>,
    waiting: usize,
}

const TAG_COLUMNS: usize = 7;
const TAG_NAMES: [&str; TAG_COLUMNS] =
    ["calls", "uav_only_calls", "orders_compute", "orders_graphics", "works_since", "stores_since", "groups_since"];
type TagKey = (&'static str, &'static str, &'static str);
type PendingItem = (TagKey, TagScope, String, &'static str, (i32, i32));
/// (C25, C26) By (kind, origin, producer), since the start.
static TAGS: Mutex<Option<std::collections::HashMap<TagKey, [u64; TAG_COLUMNS]>>> = Mutex::new(None);
/// (C26) By (kind, origin, producer, consumer): calls.
static PAIRS: Mutex<Option<std::collections::HashMap<(TagKey, &'static str), u64>>> = Mutex::new(None);
/// (C28) By (kind, origin, producer, consumer, scope): calls.
static SCOPES: Mutex<Option<std::collections::HashMap<(TagKey, &'static str, TagScope), u64>>> = Mutex::new(None);
/// (C29) By (kind, origin, producer, consumer, target_id, trust): calls.
static LINKS: Mutex<Option<std::collections::HashMap<(TagKey, &'static str, String, &'static str), u64>>> = Mutex::new(None);
/// (C30) By (cell_x, cell_y, producer, consumer, target_kind): calls. `i32::MIN` = unknown cell.
static CELLS: Mutex<Option<std::collections::HashMap<(i32, i32, &'static str, &'static str, &'static str), u64>>> =
    Mutex::new(None);
/// (C30) Cross-queue waits: (kind, from_queue, to_queue, why, from_producer) -> calls.
static XQUEUE: Mutex<Option<std::collections::HashMap<(&'static str, &'static str, &'static str, &'static str, &'static str), u64>>> =
    Mutex::new(None);
/// (C30) Per host queue: producer propagated from the other queue via a cross-queue wait.
static QUEUE_XPROD: Mutex<[Option<&'static str>; 2]> = Mutex::new([None; 2]);
/// (C30) Title fence signals `(fence, value) -> (from_queue, from_producer)` (bounded).
static FENCE_SIGS: Mutex<Option<std::collections::HashMap<(usize, u64), (usize, Option<&'static str>)>>> = Mutex::new(None);
/// (C30) Bottom-of-pipe memory value writes `address -> (value, producer)` (bounded).
static VAL_WRITES: Mutex<Option<std::collections::HashMap<u64, (u64, Option<&'static str>)>>> = Mutex::new(None);
/// (C26) Per host queue: the producer the last submitted list left unordered (stored after its last barrier).
static QUEUE_LAST: Mutex<[Option<&'static str>; 2]> = Mutex::new([None; 2]);
/// (C31) Per host queue: per-resource writes left unordered at the end of the last submitted list, so
/// list-start barriers on the next list can verify their data link across list boundaries.
#[derive(Default)]
struct QueueTailWrites {
    bufs: Vec<(u64, u64, &'static str)>,
    texs: Vec<(usize, &'static str)>,
}
static QUEUE_LAST_WRITES: Mutex<[QueueTailWrites; 2]> =
    Mutex::new([QueueTailWrites { bufs: Vec::new(), texs: Vec::new() }, QueueTailWrites { bufs: Vec::new(), texs: Vec::new() }]);
/// (C28, C29, C30) Per host queue: trailing barriers from earlier lists waiting for the next list's first consumer.
static QUEUE_PENDING: Mutex<[Vec<PendingItem>; 2]> = Mutex::new([Vec::new(), Vec::new()]);
const MAX_PENDING_PER_QUEUE: usize = 4096;

fn target_kind_of(target_id: &str) -> &'static str {
    if target_id.starts_with("mip:") {
        "mip"
    } else if target_id.starts_with("tex:") {
        "tex"
    } else if target_id.starts_with("buf:") {
        "buf"
    } else {
        "global"
    }
}

fn why_name(why: usize) -> &'static str {
    match why {
        crate::queues::WHY_TITLE => "title_value",
        crate::queues::WHY_SHARED => "shared_resource",
        crate::queues::WHY_SEND => "layer_send",
        crate::queues::WHY_UNTOLD => "untold_heap",
        crate::queues::WHY_SETUP => "setup_list",
        crate::queues::WHY_FETCH => "relay_fetch",
        _ => "other",
    }
}

fn record_xqueue(kind: &'static str, from_q: usize, to_q: usize, why: &'static str, from_prod: Option<&'static str>) {
    let from_name = crate::queues::name(from_q);
    let to_name = crate::queues::name(to_q);
    let prod_str = from_prod.unwrap_or("(none)");
    let mut xq = XQUEUE.lock().unwrap_or_else(|e| e.into_inner());
    *xq.get_or_insert_with(Default::default).entry((kind, from_name, to_name, why, prod_str)).or_insert(0) += 1;
    if from_prod.is_some() && from_q != to_q {
        let mut xp = QUEUE_XPROD.lock().unwrap_or_else(|e| e.into_inner());
        xp[to_q.min(1)] = from_prod;
    }
}

/// (C30) Host queue `to_queue` was told to wait for the other host queue (`Host::order`).
pub(crate) fn tag_host_order(to_queue: usize, why: usize) {
    if !tags_on() {
        return;
    }
    let to_q = to_queue.min(1);
    let from_q = crate::queues::other(to_q);
    let from_prod = QUEUE_LAST.lock().unwrap_or_else(|e| e.into_inner())[from_q];
    record_xqueue("host_order", from_q, to_q, why_name(why), from_prod);
}

/// (C30) Title queue signalled a D3D12 fence.
pub(crate) fn tag_title_fence_signal(queue_kind: u32, fence: usize, value: u64) {
    if !tags_on() {
        return;
    }
    let from_q = crate::queues::for_kind(queue_kind);
    let from_prod = QUEUE_LAST.lock().unwrap_or_else(|e| e.into_inner())[from_q];
    let mut sigs = FENCE_SIGS.lock().unwrap_or_else(|e| e.into_inner());
    let map = sigs.get_or_insert_with(Default::default);
    if map.len() >= 256 {
        map.clear();
    }
    map.insert((fence, value), (from_q, from_prod));
}

/// (C30) Title queue waited on a D3D12 fence.
pub(crate) fn tag_title_fence_wait(queue_kind: u32, fence: usize, value: u64) {
    if !tags_on() {
        return;
    }
    let to_q = crate::queues::for_kind(queue_kind);
    let matched = FENCE_SIGS.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|m| m.remove(&(fence, value)));
    if let Some((from_q, from_prod)) = matched {
        record_xqueue("title_fence", from_q, to_q, "fence", from_prod);
    }
}

/// (C30) Bottom-of-pipe memory value write recorded in a list.
pub(crate) fn tag_value_write(address: u64, value: u64, producer: Option<&'static str>) {
    if !tags_on() {
        return;
    }
    let mut vw = VAL_WRITES.lock().unwrap_or_else(|e| e.into_inner());
    let map = vw.get_or_insert_with(Default::default);
    if map.len() >= 256 {
        map.clear();
    }
    map.insert(address, (value, producer));
}

/// (C28, C29, C30) Resolves any pending trailing barriers on `queue` with `consumer`.
fn resolve_pending(queue: usize, consumer: &'static str) {
    let resolved: Vec<PendingItem> = {
        let mut pend = QUEUE_PENDING.lock().unwrap_or_else(|e| e.into_inner());
        if pend[queue].is_empty() {
            return;
        }
        std::mem::take(&mut pend[queue])
    };
    let mut pairs = PAIRS.lock().unwrap_or_else(|e| e.into_inner());
    let pairs = pairs.get_or_insert_with(Default::default);
    let mut scopes = SCOPES.lock().unwrap_or_else(|e| e.into_inner());
    let scopes = scopes.get_or_insert_with(Default::default);
    let mut links = LINKS.lock().unwrap_or_else(|e| e.into_inner());
    let links = links.get_or_insert_with(Default::default);
    let mut cells = CELLS.lock().unwrap_or_else(|e| e.into_inner());
    let cells = cells.get_or_insert_with(Default::default);
    for (key, scope, target_id, trust, cell) in resolved {
        let tkind = target_kind_of(&target_id);
        *pairs.entry((key, consumer)).or_insert(0) += 1;
        *scopes.entry((key, consumer, scope)).or_insert(0) += 1;
        *links.entry((key, consumer, target_id, trust)).or_insert(0) += 1;
        *cells.entry((cell.0, cell.1, key.2, consumer, tkind)).or_insert(0) += 1;
    }
}

/// (C28) Present on the graphics queue: resolves any trailing barriers waiting for a consumer there.
pub(crate) fn tag_present() {
    if tags_on() {
        resolve_pending(0, "op:present");
    }
}

/// (C26, C28, C29, C30) A list's tag state at its submission to host queue `queue`, in submission order: the
/// rows into the tables, list-start barriers resolved to what the list before it on that queue (or a
/// cross-queue wait) left unordered, and trailing barriers from earlier lists resolved to this list's first
/// consumer.
fn flush_tags(queue: usize, t: &mut TagState) {
    // Match any memory value waits recorded in this list against recent bottom-of-pipe writes.
    if !t.value_waits.is_empty() {
        let waits = std::mem::take(&mut t.value_waits);
        let vw = VAL_WRITES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(map) = vw.as_ref() {
            for (addr, _ref_val) in waits {
                if let Some(&(_, prod)) = map.get(&addr) {
                    record_xqueue("value_wait", crate::queues::other(queue), queue, "mem_value", prod);
                }
            }
        }
    }
    if let Some(first) = t.first_consumer {
        resolve_pending(queue, first);
    }
    let mut last = QUEUE_LAST.lock().unwrap_or_else(|e| e.into_inner());
    let prev = last[queue];
    // What this list leaves unordered for the next one.
    if t.producer.is_some() {
        last[queue] = t.producer;
    } else if t.barrier_seen {
        last[queue] = None;
    }
    drop(last);
    // (C31) Swap in this list's tail writes for the next list, keeping the previous list's tail writes
    // for resolving list-start barriers below.
    let prev_writes = {
        let mut lw = QUEUE_LAST_WRITES.lock().unwrap_or_else(|e| e.into_inner());
        let old = std::mem::take(&mut lw[queue]);
        if !t.buf_writes.is_empty() || !t.tex_writes.is_empty() {
            lw[queue].bufs = std::mem::take(&mut t.buf_writes);
            lw[queue].texs = std::mem::take(&mut t.tex_writes);
        } else if !t.barrier_seen {
            // List had no broad barrier and no new writes: carry old writes forward.
            lw[queue].bufs = old.bufs.clone();
            lw[queue].texs = old.texs.clone();
        }
        old
    };
    let xprod = QUEUE_XPROD.lock().unwrap_or_else(|e| e.into_inner())[queue].take();
    if t.rows.is_empty() {
        return;
    }
    let cell = crate::place::cell_xy_fast().unwrap_or((i32::MIN, i32::MIN));
    let mut tags = TAGS.lock().unwrap_or_else(|e| e.into_inner());
    let tags = tags.get_or_insert_with(Default::default);
    let mut pairs = PAIRS.lock().unwrap_or_else(|e| e.into_inner());
    let pairs = pairs.get_or_insert_with(Default::default);
    let mut scopes = SCOPES.lock().unwrap_or_else(|e| e.into_inner());
    let scopes = scopes.get_or_insert_with(Default::default);
    let mut links = LINKS.lock().unwrap_or_else(|e| e.into_inner());
    let links = links.get_or_insert_with(Default::default);
    let mut cells = CELLS.lock().unwrap_or_else(|e| e.into_inner());
    let cells = cells.get_or_insert_with(Default::default);
    let mut new_pending: Vec<PendingItem> = Vec::new();
    for mut r in t.rows.drain(..) {
        let mut matched_prev: Option<&'static str> = None;
        if r.origin == Origin::ListStart && !r.write_verified {
            for bt in &r.targets {
                match bt {
                    BarrierTarget::Buffer { from, to } => {
                        if let Some(&(_, _, w)) = prev_writes.bufs.iter().rev().find(|&&(a, z, _)| a < *to && *from < z) {
                            matched_prev = Some(w);
                            break;
                        }
                    }
                    BarrierTarget::Texture { resource, .. } => {
                        if let Some(&(_, w)) = prev_writes.texs.iter().rev().find(|&&(res, _)| res == *resource) {
                            matched_prev = Some(w);
                            break;
                        }
                    }
                    BarrierTarget::Global => {}
                }
            }
            if matched_prev.is_some() {
                r.write_verified = true;
            }
        }
        let (origin, producer) = match (r.origin, matched_prev, prev, xprod) {
            (Origin::ListStart, Some(mp), _, _) => ("prev list", mp),
            (Origin::ListStart, None, None, Some(xp)) => ("cross-queue", xp),
            _ => r.origin.columns(prev),
        };
        let key = (r.kind, origin, producer);
        let row = tags.entry(key).or_insert([0; TAG_COLUMNS]);
        row[0] += 1;
        row[1] += u64::from(r.uav_only);
        row[2] += u64::from(r.scope.before & ORDERS_COMPUTE != 0);
        row[3] += u64::from(r.scope.before & ORDERS_GRAPHICS != 0);
        row[4] += u64::from(r.works);
        row[5] += u64::from(r.stored);
        row[6] += r.groups;
        let trust = trust_label(r.write_verified, r.read_verified, r.write_unknown, r.consumer_unknown);
        if let Some(consumer) = r.consumer {
            let tkind = target_kind_of(&r.target_id);
            *pairs.entry((key, consumer)).or_insert(0) += 1;
            *scopes.entry((key, consumer, r.scope)).or_insert(0) += 1;
            *links.entry((key, consumer, r.target_id, trust)).or_insert(0) += 1;
            *cells.entry((cell.0, cell.1, producer, consumer, tkind)).or_insert(0) += 1;
        } else {
            new_pending.push((key, r.scope, r.target_id, trust, cell));
        }
    }
    if !new_pending.is_empty() {
        let mut pend = QUEUE_PENDING.lock().unwrap_or_else(|e| e.into_inner());
        let q = &mut pend[queue];
        for item in new_pending {
            if q.len() >= MAX_PENDING_PER_QUEUE {
                let (key, scope, target_id, trust, c) = q.remove(0);
                let tkind = target_kind_of(&target_id);
                *pairs.entry((key, "(list end)")).or_insert(0) += 1;
                *scopes.entry((key, "(list end)", scope)).or_insert(0) += 1;
                *links.entry((key, "(list end)", target_id, trust)).or_insert(0) += 1;
                *cells.entry((c.0, c.1, key.2, "(list end)", tkind)).or_insert(0) += 1;
            }
            q.push(item);
        }
    }
}

/// (C25) The tag of a pipeline: its stages by container hash (cached on the pipeline).
pub(crate) fn tag_of(p: &crate::pipeline::host::HostPipeline) -> &'static str {
    match crate::cardzones::pipeline(p) {
        std::borrow::Cow::Borrowed(s) => s,
        std::borrow::Cow::Owned(s) => Box::leak(s.into_boxed_str()),
    }
}

fn fmt_layout(l: u32) -> String {
    match l {
        LAYOUT_NONE => "-".to_owned(),
        LAYOUT_MIXED => "mixed".to_owned(),
        v => v.to_string(),
    }
}

/// (C25, C28) The whole table, written over `LARP_BARRIER_TAGS_FILE` plus `-pairs.tsv` and `-scopes.tsv`.
fn write_tags(frames_total: u64) {
    let Some(path) = std::env::var_os("LARP_BARRIER_TAGS_FILE") else { return };
    let rows: Vec<(TagKey, [u64; TAG_COLUMNS])> = {
        let g = TAGS.lock().unwrap_or_else(|e| e.into_inner());
        g.iter().flatten().map(|(k, v)| (*k, *v)).collect()
    };
    let mut text = format!("# frames {frames_total}\nkind\torigin\ttag\t{}\n", TAG_NAMES.join("\t"));
    for ((kind, origin, tag), v) in rows {
        text.push_str(&format!("{kind}\t{origin}\t{tag}"));
        for c in v {
            text.push('\t');
            text.push_str(&c.to_string());
        }
        text.push('\n');
    }
    let path = std::path::PathBuf::from(&path);
    write_over(&path, &text);
    // Include a non-destructive snapshot of still-pending trailing barriers as `(list end)`.
    let pending_snap: Vec<PendingItem> = {
        let pend = QUEUE_PENDING.lock().unwrap_or_else(|e| e.into_inner());
        pend[0].iter().chain(&pend[1]).cloned().collect()
    };
    let mut pairs_map: std::collections::HashMap<(TagKey, &'static str), u64> = {
        let g = PAIRS.lock().unwrap_or_else(|e| e.into_inner());
        g.iter().flatten().map(|(k, v)| (*k, *v)).collect()
    };
    for (key, _, _, _, _) in &pending_snap {
        *pairs_map.entry((*key, "(list end)")).or_insert(0) += 1;
    }
    let mut text = format!("# frames {frames_total}\nkind\torigin\ttag\tconsumer\tcalls\n");
    for (((kind, origin, tag), consumer), n) in pairs_map {
        text.push_str(&format!("{kind}\t{origin}\t{tag}\t{consumer}\t{n}\n"));
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    write_over(&path.with_file_name(format!("{stem}-pairs.tsv")), &text);
    let mut scopes_map: std::collections::HashMap<(TagKey, &'static str, TagScope), u64> = {
        let g = SCOPES.lock().unwrap_or_else(|e| e.into_inner());
        g.iter().flatten().map(|(k, v)| (*k, *v)).collect()
    };
    for (key, scope, _, _, _) in &pending_snap {
        *scopes_map.entry((*key, "(list end)", *scope)).or_insert(0) += 1;
    }
    let mut text = format!(
        "# frames {frames_total}\nkind\torigin\ttag\tconsumer\tsync_before\tsync_after\taccess_before\taccess_after\tlayout_before\tlayout_after\tcalls\n"
    );
    for (((kind, origin, tag), consumer, s), n) in scopes_map {
        text.push_str(&format!(
            "{kind}\t{origin}\t{tag}\t{consumer}\t{:#x}\t{:#x}\t{:#x}\t{:#x}\t{}\t{}\t{n}\n",
            s.before,
            s.after,
            s.access_before,
            s.access_after,
            fmt_layout(s.layout_before),
            fmt_layout(s.layout_after),
        ));
    }
    write_over(&path.with_file_name(format!("{stem}-scopes.tsv")), &text);
    let mut links_map: std::collections::HashMap<(TagKey, &'static str, String, &'static str), u64> = {
        let g = LINKS.lock().unwrap_or_else(|e| e.into_inner());
        g.iter().flatten().map(|(k, v)| (k.clone(), *v)).collect()
    };
    let mut cells_map: std::collections::HashMap<(i32, i32, &'static str, &'static str, &'static str), u64> = {
        let g = CELLS.lock().unwrap_or_else(|e| e.into_inner());
        g.iter().flatten().map(|(k, v)| (*k, *v)).collect()
    };
    for (key, _, target_id, trust, cell) in pending_snap {
        let tkind = target_kind_of(&target_id);
        *links_map.entry((key, "(list end)", target_id, trust)).or_insert(0) += 1;
        *cells_map.entry((cell.0, cell.1, key.2, "(list end)", tkind)).or_insert(0) += 1;
    }
    let mut text = format!("# frames {frames_total}\nkind\torigin\ttag\tconsumer\ttarget\ttrust\tcalls\n");
    for (((kind, origin, tag), consumer, target_id, trust), n) in links_map {
        text.push_str(&format!("{kind}\t{origin}\t{tag}\t{consumer}\t{target_id}\t{trust}\t{n}\n"));
    }
    write_over(&path.with_file_name(format!("{stem}-links.tsv")), &text);
    let mut text = format!("# frames {frames_total}\ncell_x\tcell_y\ttag\tconsumer\ttarget_kind\tcalls\n");
    for ((cx, cy, tag, consumer, tkind), n) in cells_map {
        if cx == i32::MIN {
            text.push_str(&format!("-\t-\t{tag}\t{consumer}\t{tkind}\t{n}\n"));
        } else {
            text.push_str(&format!("{cx}\t{cy}\t{tag}\t{consumer}\t{tkind}\t{n}\n"));
        }
    }
    write_over(&path.with_file_name(format!("{stem}-cells.tsv")), &text);
    let xq_rows: Vec<((&'static str, &'static str, &'static str, &'static str, &'static str), u64)> = {
        let g = XQUEUE.lock().unwrap_or_else(|e| e.into_inner());
        g.iter().flatten().map(|(k, v)| (*k, *v)).collect()
    };
    let mut text = format!("# frames {frames_total}\nkind\tfrom_queue\tto_queue\twhy\tfrom_producer\tcalls\n");
    for ((kind, from_q, to_q, why, from_prod), n) in xq_rows {
        text.push_str(&format!("{kind}\t{from_q}\t{to_q}\t{why}\t{from_prod}\t{n}\n"));
    }
    write_over(&path.with_file_name(format!("{stem}-xqueue.tsv")), &text);
}

fn write_over(path: &std::path::Path, text: &str) {
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

/// `LARP_BARRIER_NEED=1` (with [`on`]): the barrier need sets ([`Need`]).
pub(crate) fn need_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| on() && std::env::var("LARP_BARRIER_NEED").is_ok_and(|v| v.trim() == "1"))
}

pub(crate) const TITLE_CALLS: usize = 0;
pub(crate) const TITLE_GLOBALS: usize = 1;
pub(crate) const TITLE_TEXTURES: usize = 2;
pub(crate) const FULL: usize = 3;
pub(crate) const COPY_BEFORE: usize = 4;
pub(crate) const COPY_BETWEEN: usize = 5;
pub(crate) const COPY_AFTER: usize = 6;
pub(crate) const CLAMP_BEFORE: usize = 7;
pub(crate) const CLAMP_AFTER: usize = 8;
pub(crate) const SWITCHES: usize = 9;
pub(crate) const ORDERING_INDIRECT: usize = 10;
pub(crate) const WIDENED: usize = 11;
pub(crate) const HEAP_SETS: usize = 12;
pub(crate) const HEAP_SETS_BEFORE_INDIRECT: usize = 13;
pub(crate) const ROOT_SETS: usize = 14;
pub(crate) const PIPELINE_SETS: usize = 15;
pub(crate) const MESH_SWITCHES: usize = 16;
pub(crate) const INDIRECT_DRAWS: usize = 17;
pub(crate) const INDIRECT_DISPATCHES: usize = 18;
pub(crate) const CHAIN_NARROWED_CALLS: usize = 19;
pub(crate) const CHAIN_NARROWED_ENTRIES: usize = 20;
pub(crate) const BARRIERS_COALESCED: usize = 21;
pub(crate) const SYNC_AFTER_NARROWED: usize = 22;
pub(crate) const BARRIERS_ANY_ACCESS: usize = 23;
const N: usize = 24;
const NAMES: [&str; N] = [
    "title_barrier_calls",
    "title_globals",
    "title_textures",
    "full_waits",
    "copy_before",
    "copy_between",
    "copy_after",
    "clamp_before",
    "clamp_after",
    "gfx_compute_switches",
    "barriers_ordering_indirect",
    "barriers_widened",
    "heap_sets",
    "heap_sets_before_indirect",
    "root_sets",
    "pipeline_sets",
    "mesh_vertex_switches",
    "indirect_draws",
    "indirect_dispatches",
    "chain_narrowed_calls",
    "chain_narrowed_entries",
    "barriers_coalesced",
    "sync_after_narrowed",
    "barriers_any_access",
];

static COUNTS: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];
/// Per host queue: lists, submits, draws, dispatches.
static QUEUE: [[AtomicU64; 4]; 2] = [const { [const { AtomicU64::new(0) }; 4] }; 2];

pub(crate) fn add(what: usize, n: u64) {
    if on() {
        COUNTS[what].fetch_add(n, Relaxed);
    }
}

/// A host list's work, summed into its queue's at submission.
///
/// (A list is recorded by one thread at a time: the atomics are for `Sync`.)
#[derive(Default)]
pub(crate) struct ListWork {
    draws: AtomicU32,
    dispatches: AtomicU32,
    /// 0 none yet, 1 graphics, 2 compute.
    last: AtomicU8,
    /// The open segment: dispatches, groups, indirect dispatches, barriers inside.
    seg_dispatches: AtomicU32,
    seg_groups: AtomicU64,
    seg_indirect: AtomicU32,
    seg_inner: AtomicU32,
    /// The open segment began right after graphics work with no wait for it between.
    seg_free: AtomicU8,
    /// A barrier waiting for graphics work since the last draw.
    gfx_wait: AtomicU8,
    /// The closed segment whose window is open: its groups (+1, 0 none), draws since.
    window_groups: AtomicU64,
    window_draws: AtomicU32,
    /// (C20) A view heap set since the last draw or dispatch.
    heap_pending: AtomicU8,
    /// (C20) The last graphics pipeline: 0 none, 1 vertex, 2 mesh.
    gfx_pipeline: AtomicU8,
    /// (C20) What was touched since the last broad barrier ([`need_on`]).
    need: Mutex<Need>,
    /// (C20, bit method) No program that can store ran since the last barrier that orders its stage
    /// (compute, graphics): 1. 0 (also at a list's start: earlier lists' work) may have stored.
    clean: [AtomicU8; 2],
    /// (C25) Since the last barrier ([`tags_on`] only).
    tag: Mutex<TagState>,
    /// (C26) 1: a barrier waits for its consumer (lets binds skip the lock).
    tag_waiting: AtomicU8,
    /// (C28) 1: the list's first consumer has already been recorded.
    tag_first_seen: AtomicU8,
}

/// (C20, bit method) SyncBefore scopes that order compute work: all, all shading, compute, non-pixel.
pub(crate) const ORDERS_COMPUTE: u32 = 0x1 | 0x1000 | 0x80 | 0x2000;
/// ... graphics work: all, all shading, draw, vertex, pixel, non-pixel.
pub(crate) const ORDERS_GRAPHICS: u32 = 0x1 | 0x1000 | 0x2 | 0x8 | 0x10 | 0x2000;

/// (C20, bit method) Per 30 s: [title calls, calls whose every entry is UAV to UAV, of these the calls with
/// no store in the stages they order since the last barrier that ordered them].
static BITS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Why a host list's need sets do not know what was touched.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Unknown {
    /// Earlier lists' work: nothing orders it inside this list.
    ListStart,
    /// A shader reads or writes title memory by address.
    Memory,
    /// A view, root view or table not resolved to a range.
    View,
    /// A copy, resolve, clear or memory copy of the title's.
    Copy,
}
const UNKNOWNS: usize = 4;

/// (C20) What the draws and dispatches of a host list touched since its
/// last broad barrier (one whose SyncBefore names all work or all shading):
/// buffer ranges `[from, to)` and textures (title resources), read or
/// written. A set that does not know (`buffers`/`textures` none) holds
/// everything. Small: a few hundred entries between barriers at most, a
/// linear search.
#[derive(Debug)]
pub(crate) struct Need {
    buffers: Option<Vec<(u64, u64)>>,
    textures: Option<Vec<usize>>,
    /// Why the buffer set does not know (the first reason since the reset).
    why: Option<Unknown>,
    /// Draws and dispatches since the reset.
    work: u32,
}

impl Default for Need {
    fn default() -> Self {
        Need { buffers: None, textures: None, why: Some(Unknown::ListStart), work: 0 }
    }
}

impl Need {
    pub(crate) fn touch_buffer(&mut self, from: u64, len: u64) {
        if let Some(b) = &mut self.buffers {
            let to = from.saturating_add(len.max(1));
            // (merged into the last range when it continues it: views of one buffer in order)
            if let Some(last) = b.last_mut()
                && from <= last.1
                && to >= last.0
            {
                last.0 = last.0.min(from);
                last.1 = last.1.max(to);
            } else {
                b.push((from, to));
            }
        }
    }

    pub(crate) fn touch_texture(&mut self, resource: usize) {
        if let Some(t) = &mut self.textures
            && !t.contains(&resource)
        {
            t.push(resource);
        }
    }

    pub(crate) fn unknown(&mut self, why: Unknown, buffers: bool, textures: bool) {
        if buffers && self.buffers.take().is_some() {
            self.why = Some(why);
        }
        if textures {
            self.textures = None;
        }
    }

    /// Whether `[from, from + len)` may have been touched.
    pub(crate) fn buffer_touched(&self, from: u64, len: u64) -> bool {
        let to = from.saturating_add(len.max(1));
        self.buffers.as_ref().is_none_or(|b| b.iter().any(|&(a, z)| a < to && from < z))
    }

    /// Whether the buffer set knows what was touched.
    pub(crate) fn buffers_known(&self) -> bool {
        self.buffers.is_some()
    }

    pub(crate) fn texture_touched(&self, resource: usize) -> bool {
        self.textures.as_ref().is_none_or(|t| t.contains(&resource))
    }

    /// A broad barrier: what was touched before is ordered.
    fn reset(&mut self) {
        self.buffers = Some(self.buffers.take().unwrap_or_default());
        self.buffers.as_mut().map(Vec::clear);
        self.textures = Some(self.textures.take().unwrap_or_default());
        self.textures.as_mut().map(Vec::clear);
        self.why = None;
        self.work = 0;
    }
}

/// (C20) Barrier need, summed per 30 s: [calls, calls wholly unneeded, calls with no work since the reset,
/// buffer entries, buffer entries needed, buffer entries needed only because the set did not know, texture
/// entries, texture entries with a layout change, texture entries needed otherwise, binds looked at, views
/// resolved]; unknown buffer sets at a call by reason.
static NEED: [AtomicU64; 11] = [const { AtomicU64::new(0) }; 11];
static NEED_WHY: [AtomicU64; UNKNOWNS] = [const { AtomicU64::new(0) }; UNKNOWNS];
pub(crate) const NEED_BINDS: usize = 9;
pub(crate) const NEED_VIEWS: usize = 10;

pub(crate) fn need_add(what: usize, n: u64) {
    if need_on() {
        NEED[what].fetch_add(n, Relaxed);
    }
}

/// One title barrier call's verdict ([`ListWork::need_call`]).
#[derive(Default)]
pub(crate) struct Verdict {
    pub(crate) buffers: u32,
    pub(crate) buffers_needed: u32,
    pub(crate) buffers_unknown: u32,
    pub(crate) textures: u32,
    pub(crate) textures_layout: u32,
    pub(crate) textures_needed: u32,
}

impl Verdict {
    pub(crate) fn needed(&self) -> bool {
        self.buffers_needed + self.textures_layout + self.textures_needed > 0
    }
}

/// SyncBefore scopes after which the need sets start empty: all work, all shading.
pub(crate) const BROAD: u32 = 0x1 | 0x1000;

/// Barrier scopes before (SyncBefore) that wait for compute work.
const WAITS_COMPUTE: u32 = 0x1 | 0x80 | 0x1000 | 0x2000;
/// ... and for graphics work (all, draw, index, vertex, pixel, depth, target, all shading, non-pixel).
const WAITS_GRAPHICS: u32 = 0x1 | 0x2 | 0x4 | 0x8 | 0x10 | 0x20 | 0x40 | 0x1000 | 0x2000;

/// Segments: [segments, dispatches, groups, indirect dispatches, inner barriers, groups with no graphics wait
/// before], groups by window (draws before a wait for compute: 0, 1-9, 10-99, 100+, list end).
static SEG: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
static WINDOW: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
static WINDOW_N: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

impl ListWork {
    fn kind(&self, kind: u8) {
        let last = self.last.swap(kind, Relaxed);
        if last != 0 && last != kind {
            COUNTS[SWITCHES].fetch_add(1, Relaxed);
        }
    }

    fn close_window(&self, end: bool) {
        let g = self.window_groups.swap(0, Relaxed);
        if g == 0 {
            return;
        }
        let d = self.window_draws.swap(0, Relaxed);
        let b = if end { 4 } else { match d { 0 => 0, 1..=9 => 1, 10..=99 => 2, _ => 3 } };
        WINDOW[b].fetch_add(g - 1, Relaxed);
        WINDOW_N[b].fetch_add(1, Relaxed);
    }

    fn close_segment(&self) {
        let d = self.seg_dispatches.swap(0, Relaxed);
        if d == 0 {
            return;
        }
        let g = self.seg_groups.swap(0, Relaxed);
        SEG[0].fetch_add(1, Relaxed);
        SEG[1].fetch_add(u64::from(d), Relaxed);
        SEG[2].fetch_add(g, Relaxed);
        SEG[3].fetch_add(u64::from(self.seg_indirect.swap(0, Relaxed)), Relaxed);
        SEG[4].fetch_add(u64::from(self.seg_inner.swap(0, Relaxed)), Relaxed);
        if self.seg_free.swap(0, Relaxed) == 1 {
            SEG[5].fetch_add(g, Relaxed);
        }
        self.window_groups.store(g + 1, Relaxed);
        self.window_draws.store(0, Relaxed);
    }

    /// A draw (graphics work) was recorded.
    pub(crate) fn draw(&self) {
        if on() {
            self.draws.fetch_add(1, Relaxed);
            if self.last.load(Relaxed) == 2 {
                self.close_segment();
            } else if self.window_groups.load(Relaxed) != 0 {
                self.window_draws.fetch_add(1, Relaxed);
            }
            self.gfx_wait.store(0, Relaxed);
            self.kind(1);
            self.work_done();
        }
    }

    fn work_done(&self) {
        self.heap_pending.store(0, Relaxed);
        if tags_on() {
            self.tag_state().works += 1;
        }
        if need_on() {
            self.need().work += 1;
        }
    }

    /// (C20) Before an indirect draw is recorded: whether a view heap set stands right before it.
    pub(crate) fn before_indirect(&self) {
        if on() && self.heap_pending.load(Relaxed) == 1 {
            COUNTS[HEAP_SETS_BEFORE_INDIRECT].fetch_add(1, Relaxed);
        }
    }

    /// A dispatch (compute work) of `groups` groups (0: indirect, not known) was recorded.
    pub(crate) fn dispatch(&self, groups: u64) {
        if on() {
            self.dispatches.fetch_add(1, Relaxed);
            if self.last.load(Relaxed) != 2 {
                // a segment begins: the window of the one before ends here (compute after compute)
                self.close_window(false);
                let free = self.gfx_wait.load(Relaxed) == 0 && self.last.load(Relaxed) == 1;
                self.seg_free.store(u8::from(free), Relaxed);
            }
            self.seg_dispatches.fetch_add(1, Relaxed);
            self.seg_groups.fetch_add(groups, Relaxed);
            if tags_on() {
                self.tag_state().groups += groups;
            }
            if groups == 0 {
                self.seg_indirect.fetch_add(1, Relaxed);
            }
            self.kind(2);
            self.work_done();
        }
    }

    /// A barrier with these scopes before (SyncBefore, all entries or'ed) was recorded.
    pub(crate) fn barrier(&self, before: u32) {
        if !on() {
            return;
        }
        if self.last.load(Relaxed) == 2 {
            self.seg_inner.fetch_add(1, Relaxed);
        }
        if before & WAITS_COMPUTE != 0 {
            self.close_window(false);
        }
        if before & WAITS_GRAPHICS != 0 {
            self.gfx_wait.store(1, Relaxed);
        }
        if tags_on() {
            let mut t = self.tag_state();
            t.producer = None;
            t.barrier_seen = true;
            t.works = 0;
            t.stored = 0;
            t.groups = 0;
            if before & BROAD != 0 {
                t.buf_writes.clear();
                t.tex_writes.clear();
                t.unknown_addr = false;
                t.unknown_bindless = false;
            }
        }
    }

    fn tag_state(&self) -> std::sync::MutexGuard<'_, TagState> {
        self.tag.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// (C25) A bound pipeline that can store ([`tags_on`] only; the caller checks).
    pub(crate) fn tag_store(&self, tag: &'static str) {
        let mut t = self.tag_state();
        t.producer = Some(tag);
        t.stored += 1;
    }

    /// (C30) Last writer recorded in this list so far (for `write32`/`write64` cross-queue tagging).
    pub(crate) fn last_producer(&self) -> Option<&'static str> {
        self.tag_state().producer
    }

    /// (C30) A memory value wait recorded in this list, matched against recent writes at submission.
    pub(crate) fn tag_value_wait(&self, address: u64, reference: u64) {
        if tags_on() {
            let mut t = self.tag_state();
            if t.value_waits.len() < 64 {
                t.value_waits.push((address, reference));
            }
        }
    }

    /// (C29) Records what a bound pipeline or op reads and writes: verifies any waiting barriers' consumer
    /// data dependency, and records the writer per buffer range / texture for upcoming barriers.
    pub(crate) fn tag_touch(&self, tag: &'static str, touch: &TagTouch) {
        if !tags_on() {
            return;
        }
        let c_unk = u8::from(touch.unknown_addr) | (u8::from(touch.unknown_bindless) << 1);
        let mut t = self.tag_state();
        if t.first_consumer.is_none() {
            t.first_consumer = Some(tag);
            self.tag_first_seen.store(1, Relaxed);
        }
        if self.tag_waiting.swap(0, Relaxed) != 0 {
            let from = t.waiting;
            for r in &mut t.rows[from..] {
                r.consumer = Some(tag);
                r.consumer_unknown = c_unk;
                r.read_verified = r.targets.iter().any(|bt| match bt {
                    BarrierTarget::Buffer { from, to } => touch
                        .read_bufs
                        .iter()
                        .chain(&touch.write_bufs)
                        .any(|&(a, z)| a < *to && *from < z),
                    BarrierTarget::Texture { resource, .. } => {
                        touch.read_texs.contains(resource) || touch.write_texs.contains(resource)
                    }
                    BarrierTarget::Global => false,
                });
            }
            t.waiting = t.rows.len();
        }
        const MAX_WRITES: usize = 1024;
        for &(from, to) in &touch.write_bufs {
            if t.buf_writes.len() < MAX_WRITES {
                t.buf_writes.push((from, to, tag));
            }
        }
        for &res in &touch.write_texs {
            if let Some(slot) = t.tex_writes.iter_mut().find(|(r, _)| *r == res) {
                slot.1 = tag;
            } else if t.tex_writes.len() < MAX_WRITES {
                t.tex_writes.push((res, tag));
            }
        }
        t.unknown_addr |= touch.unknown_addr;
        t.unknown_bindless |= touch.unknown_bindless;
    }

    /// (C29) A non-shader GPU op with its exact written/read resources.
    pub(crate) fn tag_op_touch(&self, op: &'static str, touch: &TagTouch) {
        if tags_on() {
            self.tag_touch(op, touch);
            self.tag_store(op);
        }
    }

    /// (C25, C28, C29) A barrier call (`kind` "title", "title legacy", "title full", or an own wait), before
    /// [`ListWork::barrier`] resets the state: resolves per-resource writer from `targets` when possible,
    /// falling back to the last writer in the list.
    pub(crate) fn tag_barrier(
        &self,
        kind: &'static str,
        scope: TagScope,
        uav_only: bool,
        targets: Vec<BarrierTarget>,
    ) {
        if !tags_on() {
            return;
        }
        let mut t = self.tag_state();
        let mut matched_writer: Option<&'static str> = None;
        for bt in &targets {
            match bt {
                BarrierTarget::Buffer { from, to } => {
                    if let Some(&(_, _, w)) = t.buf_writes.iter().rev().find(|&&(a, z, _)| a < *to && *from < z) {
                        matched_writer = Some(w);
                        break;
                    }
                }
                BarrierTarget::Texture { resource, .. } => {
                    if let Some(&(_, w)) = t.tex_writes.iter().rev().find(|&&(r, _)| r == *resource) {
                        matched_writer = Some(w);
                        break;
                    }
                }
                BarrierTarget::Global => {}
            }
        }
        let write_verified = matched_writer.is_some();
        let origin = match matched_writer.or(t.producer) {
            Some(p) => Origin::InList(p),
            None if t.barrier_seen => Origin::NoStore,
            None => Origin::ListStart,
        };
        let target_id = summarize_targets(&targets);
        let write_unknown = u8::from(t.unknown_addr) | (u8::from(t.unknown_bindless) << 1);
        let row = TagRow {
            kind,
            origin,
            scope,
            uav_only,
            works: t.works,
            stored: t.stored,
            groups: t.groups,
            consumer: None,
            targets,
            target_id,
            write_verified,
            read_verified: false,
            write_unknown,
            consumer_unknown: 0,
        };
        t.rows.push(row);
        self.tag_waiting.store(1, Relaxed);
    }

    /// (C20) A view heap set.
    pub(crate) fn heap_set(&self) {
        if on() {
            COUNTS[HEAP_SETS].fetch_add(1, Relaxed);
            self.heap_pending.store(1, Relaxed);
        }
    }

    /// (C20) A graphics pipeline set: whether it is a mesh one.
    pub(crate) fn graphics_pipeline(&self, mesh: bool) {
        if on() {
            let now = if mesh { 2 } else { 1 };
            let last = self.gfx_pipeline.swap(now, Relaxed);
            if last != 0 && last != now {
                COUNTS[MESH_SWITCHES].fetch_add(1, Relaxed);
            }
        }
    }

    /// (C20) An indirect execution was recorded (after its draw or dispatch was counted).
    pub(crate) fn indirect(&self, dispatch: bool) {
        if on() {
            COUNTS[if dispatch { INDIRECT_DISPATCHES } else { INDIRECT_DRAWS }].fetch_add(1, Relaxed);
        }
    }

    /// (C20, bit method) A bound program that can store (compute or graphics).
    pub(crate) fn stores(&self, compute: bool) {
        if on() {
            self.clean[usize::from(!compute)].store(0, Relaxed);
        }
    }

    /// (C20, bit method) A barrier with these SyncBefore scopes was recorded: the stages it orders start
    /// clean. Of a title call (`title`: whether every entry is UAV to UAV), counted first: whether it
    /// could be dropped, no store in the stages it orders since they were last ordered.
    pub(crate) fn bits(&self, before: u32, title: Option<bool>) {
        if !on() {
            return;
        }
        let [c, g] = [before & ORDERS_COMPUTE != 0, before & ORDERS_GRAPHICS != 0];
        if let Some(uav_only) = title {
            BITS[0].fetch_add(1, Relaxed);
            if uav_only {
                BITS[1].fetch_add(1, Relaxed);
                let stored = (c && self.clean[0].load(Relaxed) == 0) || (g && self.clean[1].load(Relaxed) == 0);
                if !stored {
                    BITS[2].fetch_add(1, Relaxed);
                }
            }
        }
        if c {
            self.clean[0].store(1, Relaxed);
        }
        if g {
            self.clean[1].store(1, Relaxed);
        }
    }

    /// (C20) The need sets, for a bind to fill ([`need_on`] only).
    pub(crate) fn need(&self) -> std::sync::MutexGuard<'_, Need> {
        self.need.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// (C20) A buffer range a bound shader reads or writes.
    pub(crate) fn touch_buffer(&self, from: u64, len: u64) {
        if need_on() {
            self.need().touch_buffer(from, len);
        }
    }

    /// (C20) A texture written or read by the title's copies, clears, resolves.
    pub(crate) fn touch_texture(&self, resource: usize) {
        if need_on() {
            self.need().touch_texture(resource);
        }
    }

    /// (C20) Something touched that the sets cannot name.
    pub(crate) fn touch_unknown(&self, why: Unknown, buffers: bool, textures: bool) {
        if need_on() {
            self.need().unknown(why, buffers, textures);
        }
    }

    /// (C20) A barrier of the layer's own or a full wait: broad when its SyncBefore names all work or all
    /// shading.
    pub(crate) fn need_wait(&self, before: u32) {
        if need_on() && before & BROAD != 0 {
            self.need().reset();
        }
    }

    /// (C20) A title barrier call: `verdict` filled by the caller from the sets ([`ListWork::need`]); `broad`
    /// whether a kept global entry's SyncBefore names all work or all shading.
    pub(crate) fn need_call(&self, need: &mut Need, verdict: &Verdict, broad: bool) {
        NEED[0].fetch_add(1, Relaxed);
        if !verdict.needed() {
            NEED[1].fetch_add(1, Relaxed);
        }
        if need.work == 0 {
            NEED[2].fetch_add(1, Relaxed);
        }
        NEED[3].fetch_add(u64::from(verdict.buffers), Relaxed);
        NEED[4].fetch_add(u64::from(verdict.buffers_needed), Relaxed);
        NEED[5].fetch_add(u64::from(verdict.buffers_unknown), Relaxed);
        NEED[6].fetch_add(u64::from(verdict.textures), Relaxed);
        NEED[7].fetch_add(u64::from(verdict.textures_layout), Relaxed);
        NEED[8].fetch_add(u64::from(verdict.textures_needed), Relaxed);
        if verdict.buffers > 0
            && let Some(why) = need.why
        {
            NEED_WHY[why as usize].fetch_add(1, Relaxed);
        }
        if broad {
            need.reset();
        }
    }

    /// The list ends (submitted to host queue `queue`, in submission order).
    fn end(&self, queue: usize) {
        if self.last.load(Relaxed) == 2 {
            self.close_segment();
        }
        self.close_window(true);
        self.gfx_wait.store(0, Relaxed);
        self.heap_pending.store(0, Relaxed);
        self.gfx_pipeline.store(0, Relaxed);
        // (the next list's start: earlier work is not ordered inside it)
        self.clean[0].store(0, Relaxed);
        self.clean[1].store(0, Relaxed);
        if need_on() {
            *self.need() = Need::default();
        }
        if tags_on() {
            let mut t = self.tag_state();
            flush_tags(queue, &mut t);
            let rows = std::mem::take(&mut t.rows);
            *t = TagState { rows, ..TagState::default() };
            self.tag_waiting.store(0, Relaxed);
            self.tag_first_seen.store(0, Relaxed);
        }
    }
}

/// `lists` were submitted to host queue `queue` in one call.
pub(crate) fn submitted<'a>(queue: usize, lists: impl Iterator<Item = &'a ListWork>) {
    if !on() {
        return;
    }
    let q = &QUEUE[queue.min(1)];
    q[1].fetch_add(1, Relaxed);
    for w in lists {
        w.end(queue.min(1));
        q[0].fetch_add(1, Relaxed);
        q[2].fetch_add(u64::from(w.draws.swap(0, Relaxed)), Relaxed);
        q[3].fetch_add(u64::from(w.dispatches.swap(0, Relaxed)), Relaxed);
        w.last.store(0, Relaxed);
    }
}

/// Once a second (the frame line's): the lines every 30 s, per frame.
pub(crate) fn second() {
    static LAST: Mutex<Option<(std::time::Instant, u64)>> = Mutex::new(None);
    if !on() {
        return;
    }
    let frame = crate::frame::current();
    let mut g = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let Some((at, f0)) = *g else {
        *g = Some((std::time::Instant::now(), frame));
        return;
    };
    if at.elapsed().as_secs() < 30 {
        return;
    }
    *g = Some((std::time::Instant::now(), frame));
    drop(g);
    if tags_on() {
        static FIRST: OnceLock<u64> = OnceLock::new();
        write_tags(frame.saturating_sub(*FIRST.get_or_init(|| f0)));
    }
    let frames = frame.saturating_sub(f0).max(1) as f64;
    let mut parts: Vec<String> = (0..N).map(|i| format!("{} {:.1}", NAMES[i], COUNTS[i].swap(0, Relaxed) as f64 / frames)).collect();
    for (q, name) in [(0, "graphics"), (1, "compute")] {
        let v: Vec<f64> = (0..4).map(|i| QUEUE[q][i].swap(0, Relaxed) as f64 / frames).collect();
        parts.push(format!("{name}_queue lists {:.1} submits {:.1} draws {:.0} dispatches {:.0}", v[0], v[1], v[2], v[3]));
    }
    tracing::info!(frames = frames as u64, "gpu drains: per frame [{}]", parts.join(", "));
    let b: Vec<u64> = BITS.iter().map(|c| c.swap(0, Relaxed)).collect();
    tracing::info!(
        frames = frames as u64,
        "gpu barrier bits: per frame title calls {:.1}, every entry UAV to UAV {:.1}, of these with no store in the stages they order since they were last ordered {:.1} ({:.0} % of all calls)",
        b[0] as f64 / frames,
        b[1] as f64 / frames,
        b[2] as f64 / frames,
        100.0 * b[2] as f64 / b[0].max(1) as f64,
    );
    let s: Vec<u64> = SEG.iter().map(|c| c.swap(0, Relaxed)).collect();
    let w: Vec<u64> = WINDOW.iter().map(|c| c.swap(0, Relaxed)).collect();
    let wn: Vec<u64> = WINDOW_N.iter().map(|c| c.swap(0, Relaxed)).collect();
    let all = w.iter().sum::<u64>().max(1) as f64;
    let pct = |i: usize| 100.0 * w[i] as f64 / all;
    tracing::info!(
        frames = frames as u64,
        "gpu compute segments: per frame segments {:.1}, dispatches {:.0} ({:.0} indirect, groups not known), groups {:.0}, \
         barriers inside {:.1}, groups with no wait for graphics before {:.0} %; groups by draws before the first wait for \
         compute: 0 {:.0} %, 1-9 {:.0} %, 10-99 {:.0} %, 100+ {:.0} %, to the list's end {:.0} % (segments {}/{}/{}/{}/{})",
        s[0] as f64 / frames,
        s[1] as f64 / frames,
        s[3] as f64 / frames,
        s[2] as f64 / frames,
        s[4] as f64 / frames,
        100.0 * s[5] as f64 / (s[2].max(1) as f64),
        pct(0),
        pct(1),
        pct(2),
        pct(3),
        pct(4),
        wn[0],
        wn[1],
        wn[2],
        wn[3],
        wn[4],
    );
    if need_on() {
        let n: Vec<u64> = NEED.iter().map(|c| c.swap(0, Relaxed)).collect();
        let why: Vec<u64> = NEED_WHY.iter().map(|c| c.swap(0, Relaxed)).collect();
        let f = |i: usize| n[i] as f64 / frames;
        tracing::info!(
            frames = frames as u64,
            "gpu barrier need: per frame title calls {:.1}, wholly unneeded {:.1} ({:.0} %), with no work since the last \
             broad barrier {:.1}; buffer entries {:.0}: needed {:.0} (of these {:.0} only because the set did not know: \
             list start {:.1}, memory by address {:.1}, view not resolved {:.1}, copy {:.1} calls); texture entries {:.0}: \
             layout change {:.0}, touched {:.0}, unneeded {:.0}; binds looked at {:.0}, views resolved {:.0}",
            f(0),
            f(1),
            100.0 * n[1] as f64 / n[0].max(1) as f64,
            f(2),
            f(3),
            f(4),
            f(5),
            why[0] as f64 / frames,
            why[1] as f64 / frames,
            why[2] as f64 / frames,
            why[3] as f64 / frames,
            f(6),
            f(7),
            f(8),
            (n[6].saturating_sub(n[7] + n[8])) as f64 / frames,
            f(9),
            f(10),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn need_starts_unknown_then_tracks_ranges() {
        let mut n = Need::default();
        assert!(n.buffer_touched(0x1000, 16));
        assert!(n.texture_touched(7));
        n.reset();
        assert!(!n.buffer_touched(0x1000, 16));
        assert!(!n.texture_touched(7));
        n.touch_buffer(0x1000, 0x100);
        n.touch_buffer(0x1100, 0x100); // merged
        assert_eq!(n.buffers.as_ref().map(Vec::len), Some(1));
        assert!(n.buffer_touched(0x11f0, 0x100));
        assert!(!n.buffer_touched(0x1200, 0x10));
        assert!(!n.buffer_touched(0x0f00, 0x100));
        assert!(n.buffer_touched(0x0f00, 0x101));
        n.touch_texture(7);
        assert!(n.texture_touched(7));
        assert!(!n.texture_touched(8));
    }

    #[test]
    fn need_unknown_holds_everything_until_reset() {
        let mut n = Need::default();
        n.reset();
        n.unknown(Unknown::Memory, true, false);
        assert!(n.buffer_touched(0xdead_0000, 4));
        assert!(!n.texture_touched(3));
        assert_eq!(n.why, Some(Unknown::Memory));
        n.reset();
        assert!(!n.buffer_touched(0xdead_0000, 4));
        assert_eq!(n.why, None);
    }

    #[test]
    fn list_start_barriers_resolve_to_the_previous_list() {
        let scope = TagScope::global(ORDERS_COMPUTE, ORDERS_COMPUTE, 0x4000, 0x4000);
        let row = |origin, consumer| TagRow {
            kind: "test kind",
            origin,
            scope,
            uav_only: false,
            works: 1,
            stored: 1,
            groups: 0,
            consumer,
            targets: Vec::new(),
            target_id: "global".to_owned(),
            write_verified: false,
            read_verified: false,
            write_unknown: 0,
            consumer_unknown: 0,
        };
        // list A: stores after its last barrier, so it leaves "cs a" unordered
        let mut a = TagState { producer: Some("cs a"), barrier_seen: true, ..TagState::default() };
        a.rows.push(row(Origin::NoStore, Some("cs x")));
        flush_tags(1, &mut a);
        assert!(a.rows.is_empty());
        // list B: a barrier at its start orders A's tail, and leaves its own trailing barrier pending
        let mut b = TagState::default();
        b.rows.push(row(Origin::ListStart, None));
        flush_tags(1, &mut b);
        let tags = TAGS.lock().unwrap();
        let tags = tags.as_ref().unwrap();
        assert_eq!(tags[&("test kind", "prev list", "cs a")][0], 1);
        assert_eq!(tags[&("test kind", "in list", "(no store since barrier)")][0], 1);
        // list C: its first consumer resolves B's trailing barrier forward
        let mut c = TagState { first_consumer: Some("cs next"), ..TagState::default() };
        flush_tags(1, &mut c);
        let pairs = PAIRS.lock().unwrap();
        let pairs = pairs.as_ref().unwrap();
        assert_eq!(pairs[&(("test kind", "prev list", "cs a"), "cs next")], 1);
        assert_eq!(pairs[&(("test kind", "in list", "(no store since barrier)"), "cs x")], 1);
        let scopes = SCOPES.lock().unwrap();
        let scopes = scopes.as_ref().unwrap();
        assert_eq!(scopes[&(("test kind", "prev list", "cs a"), "cs next", scope)], 1);
        // B and C neither stored nor had a barrier (C): A's tail stays the queue's
        assert_eq!(QUEUE_LAST.lock().unwrap()[1], Some("cs a"));
    }

    #[test]
    fn resource_writer_and_data_link_verified() {
        let mut t = TagState::default();
        // Shader A writes texture 101; Shader B writes texture 202 after it.
        t.tex_writes.push((101, "cs_write_a"));
        t.tex_writes.push((202, "cs_write_b"));
        t.producer = Some("cs_write_b");
        // Barrier targets texture 101 -> must credit cs_write_a, not cs_write_b.
        let targets = vec![BarrierTarget::Texture { resource: 101, id: "mip:deadbeef:7".to_owned() }];
        let matched = targets.iter().find_map(|bt| match bt {
            BarrierTarget::Texture { resource, .. } => t.tex_writes.iter().rev().find(|&&(r, _)| r == *resource).map(|&(_, w)| w),
            _ => None,
        });
        assert_eq!(matched, Some("cs_write_a"));
        assert_eq!(summarize_targets(&targets), "mip:deadbeef:7");
        assert_eq!(trust_label(true, true, 0, 0), "verified");
        assert_eq!(trust_label(false, false, 1, 0), "addr_unknown");
        assert_eq!(trust_label(false, false, 0, 2), "bindless_unknown");
        assert_eq!(trust_label(true, false, 0, 2), "write_verified_cons_unknown");
    }

    #[test]
    fn cross_queue_producer_and_cell_map_work() {
        let scope = TagScope::global(ORDERS_COMPUTE, ORDERS_GRAPHICS, 0x4000, 0x10);
        // Queue 1 (compute) leaves "cs_xprod" unordered; host_order propagates it to queue 0 (graphics).
        QUEUE_LAST.lock().unwrap()[1] = Some("cs_xprod");
        QUEUE_LAST.lock().unwrap()[0] = None;
        record_xqueue("host_order", 1, 0, "title_value", Some("cs_xprod"));
        let mut g = TagState::default();
        g.rows.push(TagRow {
            kind: "test_xq",
            origin: Origin::ListStart,
            scope,
            uav_only: false,
            works: 0,
            stored: 0,
            groups: 0,
            consumer: Some("ps_xcons"),
            targets: Vec::new(),
            target_id: "mip:cafebabe:3".to_owned(),
            write_verified: false,
            read_verified: false,
            write_unknown: 0,
            consumer_unknown: 0,
        });
        flush_tags(0, &mut g);
        let tags = TAGS.lock().unwrap();
        let tags = tags.as_ref().unwrap();
        assert_eq!(tags[&("test_xq", "cross-queue", "cs_xprod")][0], 1);
        let xq = XQUEUE.lock().unwrap();
        let xq = xq.as_ref().unwrap();
        assert_eq!(xq[&("host_order", "compute", "graphics", "title_value", "cs_xprod")], 1);
    }

    #[test]
    fn prev_list_writes_verify_list_start_barrier() {
        let scope = TagScope::global(ORDERS_COMPUTE, ORDERS_COMPUTE, 0x10, 0x10);
        // List A writes buffer range [0x10000, 0x10001) (e.g. Root::View with size 0 -> max(1))
        let mut a = TagState { producer: Some("cs_root_uav"), barrier_seen: true, ..TagState::default() };
        a.buf_writes.push((0x10000, 0x10001, "cs_root_uav"));
        flush_tags(1, &mut a);
        // List B starts with a barrier on [0x0, 0x20000) and a verified consumer read
        let mut b = TagState::default();
        b.rows.push(TagRow {
            kind: "test_c31",
            origin: Origin::ListStart,
            scope,
            uav_only: true,
            works: 0,
            stored: 0,
            groups: 0,
            consumer: Some("cs_next"),
            targets: vec![BarrierTarget::Buffer { from: 0x0, to: 0x20000 }],
            target_id: "buf:<=16M".to_owned(),
            write_verified: false,
            read_verified: true,
            write_unknown: 0,
            consumer_unknown: 0,
        });
        flush_tags(1, &mut b);
        let links = LINKS.lock().unwrap();
        let links = links.as_ref().unwrap();
        assert_eq!(
            links[&(("test_c31", "prev list", "cs_root_uav"), "cs_next", "buf:<=16M".to_owned(), "verified")],
            1
        );
    }

    #[test]
    fn zero_length_counts_as_one_byte() {
        let mut n = Need::default();
        n.reset();
        n.touch_buffer(0x2000, 0);
        assert!(n.buffer_touched(0x2000, 0));
        assert!(!n.buffer_touched(0x2001, 4));
    }
}

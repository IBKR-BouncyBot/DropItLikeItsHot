//! `LARP_DRAIN_COUNT` (`crate::drains`) on a title barrier call: its scopes
//! and targets for the barrier map (`LARP_BARRIER_TAGS`, C28-C29), whether
//! every entry is UAV to UAV (C20's bit method), and which entries order
//! something the list touched (`LARP_BARRIER_NEED`, C20). From 1.2.

use super::{
    ACCESS_UNORDERED_ACCESS, BufferRecord, FULL, GROUP_BUFFER, GROUP_TEXTURE, Global, Group, LAYOUT_DEPTH_STENCIL_WRITE,
    LAYOUT_RENDER_TARGET, LAYOUT_UNORDERED_ACCESS, MOST_GROUPS, MOST_RECORDS, Read, SYNC_ALL, SYNC_NONE, Texture,
    TextureRecord, Wait,
};
use crate::drains::TagScope;
use crate::host::HostList;

/// A global group (`D3D12_BARRIER_TYPE_GLOBAL`).
const GROUP_GLOBAL: u32 = 0;

/// (C28) OR'd sync/access scopes and texture layout pair of a title barrier call's kept entries.
pub(super) fn tag_scope(kept: &[Global], textures: &[Texture]) -> crate::drains::TagScope {
    let mut s = crate::drains::TagScope::global(0, 0, 0, 0);
    for g in kept {
        s.before |= g.sync[0];
        s.after |= g.sync[1];
        s.access_before |= g.access[0];
        s.access_after |= g.access[1];
    }
    for t in textures {
        s.before |= t.sync[0];
        s.after |= t.sync[1];
        s.access_before |= t.access[0];
        s.access_after |= t.access[1];
        if s.layout_before == crate::drains::LAYOUT_NONE {
            s.layout_before = t.layout[0];
            s.layout_after = t.layout[1];
        } else if s.layout_before != t.layout[0] || s.layout_after != t.layout[1] {
            s.layout_before = crate::drains::LAYOUT_MIXED;
            s.layout_after = crate::drains::LAYOUT_MIXED;
        }
    }
    s
}

/// (C29) Target buffer ranges and textures named by a title barrier call `(count, groups)`.
pub(super) fn tag_targets(count: u32, groups: *const u8) -> Vec<crate::drains::BarrierTarget> {
    use crate::drains::BarrierTarget;
    let mut out = Vec::new();
    if groups.is_null() || count > MOST_GROUPS {
        return out;
    }
    // SAFETY: as in `read`.
    let groups = unsafe { std::slice::from_raw_parts(groups.cast::<Group>(), count as usize) };
    for group in groups {
        if group.records.is_null() || group.count == 0 || group.count > MOST_RECORDS {
            continue;
        }
        match group.kind {
            GROUP_GLOBAL => out.push(BarrierTarget::Global),
            GROUP_BUFFER => {
                // SAFETY: as in `read`.
                let records =
                    unsafe { std::slice::from_raw_parts(group.records.cast::<BufferRecord>(), group.count as usize) };
                for r in records.iter().filter(|r| r.sync[0] != SYNC_NONE && r.sync[1] != SYNC_NONE) {
                    if let Some((data, len)) = crate::resource::buffer_bytes(r.resource as crate::object::This)
                        && r.offset < len
                    {
                        let from = data as u64 + r.offset;
                        let to = from.saturating_add(r.size.min(len - r.offset).max(1));
                        out.push(BarrierTarget::Buffer { from, to });
                    }
                }
            }
            GROUP_TEXTURE => {
                // SAFETY: as in `read`.
                let records =
                    unsafe { std::slice::from_raw_parts(group.records.cast::<TextureRecord>(), group.count as usize) };
                for r in records.iter().filter(|r| r.sync[0] != SYNC_NONE && r.sync[1] != SYNC_NONE) {
                    let id = crate::resource::tag_texture_id(r.resource as crate::object::This)
                        .unwrap_or_else(|| "tex:unknown".to_owned());
                    out.push(BarrierTarget::Texture { resource: r.resource, id });
                }
            }
            _ => {}
        }
    }
    out
}

/// (C20, bit method) Whether every entry of a title call `(count, groups)`
/// that the host keeps (SyncBefore and SyncAfter not NONE) orders unordered
/// access before against unordered access after (a buffer entry's accesses
/// UAV to UAV; a texture entry's too, in the UNORDERED_ACCESS layout on both
/// sides), and there is one: the only kind a "no store since" test may drop
/// (a read before, a layout change, need more). An unreadable call: no.
pub(super) fn uav_only(count: u32, groups: *const u8) -> bool {
    if groups.is_null() || count > MOST_GROUPS {
        return false;
    }
    // SAFETY: as in `read`.
    let groups = unsafe { std::slice::from_raw_parts(groups.cast::<Group>(), count as usize) };
    let uav = |access: [u32; 2]| access == [ACCESS_UNORDERED_ACCESS, ACCESS_UNORDERED_ACCESS];
    let mut any = false;
    for group in groups {
        if group.records.is_null() || group.count == 0 || group.count > MOST_RECORDS {
            return false;
        }
        match group.kind {
            GROUP_BUFFER => {
                // SAFETY: as in `read`.
                let records =
                    unsafe { std::slice::from_raw_parts(group.records.cast::<BufferRecord>(), group.count as usize) };
                for r in records.iter().filter(|r| r.sync[0] != SYNC_NONE && r.sync[1] != SYNC_NONE) {
                    if !uav(r.access) {
                        return false;
                    }
                    any = true;
                }
            }
            GROUP_TEXTURE => {
                // SAFETY: as in `read`.
                let records =
                    unsafe { std::slice::from_raw_parts(group.records.cast::<TextureRecord>(), group.count as usize) };
                for r in records.iter().filter(|r| r.sync[0] != SYNC_NONE && r.sync[1] != SYNC_NONE) {
                    if !uav(r.access) || r.layout != [LAYOUT_UNORDERED_ACCESS, LAYOUT_UNORDERED_ACCESS] {
                        return false;
                    }
                    any = true;
                }
            }
            _ => return false,
        }
    }
    any
}

/// (C20, `LARP_BARRIER_NEED=1`) Of a title call `(count, groups)` that
/// [`read`] read, which entries order something the list touched since its
/// last broad barrier (`need`, `crate::drains::Need`): a buffer entry whose
/// range (the title buffer's address plus the entry's offset, its size or
/// to the buffer's end) meets a touched range, or any when the set does not
/// know; a texture entry that changes the layout, or whose texture was
/// touched (a draw's targets are not in the set: a texture entry that
/// stays in a target or depth-write layout counts as needed). Entries the host drops (SyncBefore or SyncAfter NONE) are not
/// counted; a group read as `FULL` counts as one needed buffer entry.
pub(super) fn need_verdict(count: u32, groups: *const u8, need: &crate::drains::Need) -> crate::drains::Verdict {
    let mut v = crate::drains::Verdict::default();
    let unreadable = |v: &mut crate::drains::Verdict| {
        v.buffers += 1;
        v.buffers_needed += 1;
        v.buffers_unknown += 1;
    };
    if groups.is_null() || count > MOST_GROUPS {
        unreadable(&mut v);
        return v;
    }
    // SAFETY: as in `read`.
    let groups = unsafe { std::slice::from_raw_parts(groups.cast::<Group>(), count as usize) };
    let unknown_set = !need.buffers_known();
    for group in groups {
        if group.records.is_null() || group.count == 0 || group.count > MOST_RECORDS {
            unreadable(&mut v);
            continue;
        }
        match group.kind {
            GROUP_BUFFER => {
                // SAFETY: as in `read`.
                let records =
                    unsafe { std::slice::from_raw_parts(group.records.cast::<BufferRecord>(), group.count as usize) };
                for r in records {
                    if r.sync[0] == SYNC_NONE || r.sync[1] == SYNC_NONE {
                        continue;
                    }
                    v.buffers += 1;
                    let range = crate::resource::buffer_bytes(r.resource as crate::object::This).and_then(|(data, len)| {
                        (r.offset < len).then(|| (data as u64 + r.offset, r.size.min(len - r.offset)))
                    });
                    match range {
                        Some((from, len)) => {
                            if need.buffer_touched(from, len) {
                                v.buffers_needed += 1;
                                if unknown_set {
                                    v.buffers_unknown += 1;
                                }
                            }
                        }
                        None => unreadable(&mut v),
                    }
                }
            }
            GROUP_TEXTURE => {
                // SAFETY: as in `read`.
                let records =
                    unsafe { std::slice::from_raw_parts(group.records.cast::<TextureRecord>(), group.count as usize) };
                for r in records {
                    if r.sync[0] == SYNC_NONE || r.sync[1] == SYNC_NONE {
                        continue;
                    }
                    v.textures += 1;
                    if r.layout[0] != r.layout[1] {
                        v.textures_layout += 1;
                    } else if matches!(r.layout[0], LAYOUT_RENDER_TARGET | LAYOUT_DEPTH_STENCIL_WRITE)
                        || need.texture_touched(r.resource)
                    {
                        v.textures_needed += 1;
                    }
                }
            }
            _ => unreadable(&mut v),
        }
    }
    v
}

/// A wait of the layer's own ([`super::wait`]) with its barrier `g`: counted by kind, tagged, and the
/// list's segment, need and bit state told (1.2's order). Off: one load.
pub(super) fn own_wait(list: &HostList, wait: Wait, g: Global) {
    if !crate::drains::on() {
        return;
    }
    let (what, kind) = match wait {
        Wait::ClampAfter => (crate::drains::CLAMP_AFTER, "own clamp_after"),
        Wait::ClampBefore => (crate::drains::CLAMP_BEFORE, "own clamp_before"),
        Wait::CopyBefore => (crate::drains::COPY_BEFORE, "own copy_before"),
        Wait::BufferCopyBefore => (crate::drains::COPY_BEFORE, "own buffer_copy_before"),
        Wait::CopyBetween => (crate::drains::COPY_BETWEEN, "own copy_between"),
        Wait::CopyAfter => (crate::drains::COPY_AFTER, "own copy_after"),
        Wait::BufferCopyAfter => (crate::drains::COPY_AFTER, "own buffer_copy_after"),
        #[cfg(feature = "diagnostics")]
        Wait::Dump => (crate::drains::FULL, "own dump"),
    };
    crate::drains::add(what, 1);
    if crate::drains::tags_on() {
        let scope = TagScope::global(g.sync[0], g.sync[1], g.access[0], g.access[1]);
        list.work.tag_barrier(kind, scope, false, Vec::new());
    }
    told(list, g.sync[0]);
}

/// (`LARP_COPY_BATCH_BARRIERS`) The held wait after a copy and the wait before the next, recorded as one
/// copy-to-copy barrier `g`.
pub(super) fn joined(list: &HostList, g: Global) {
    if crate::drains::on() {
        crate::drains::add(crate::drains::COPY_BETWEEN, 1);
        told(list, g.sync[0]);
    }
}

/// The title's wait for earlier work ([`super::sync_wait`]).
pub(super) fn full_wait(list: &HostList) {
    if !crate::drains::on() {
        return;
    }
    crate::drains::add(crate::drains::FULL, 1);
    if crate::drains::tags_on() {
        let scope = TagScope::global(FULL.sync[0], FULL.sync[1], FULL.access[0], FULL.access[1]);
        list.work.tag_barrier("title full", scope, false, Vec::new());
    }
    told(list, SYNC_ALL);
}

fn told(list: &HostList, before: u32) {
    list.work.barrier(before);
    list.work.need_wait(before);
    list.work.bits(before, None);
}

/// A title `Barrier` call `(count, groups)` as [`super::read`] read it (`read`: its kept entries, after
/// the widening and Deep's refinement), recorded or buffered for the host.
pub(super) fn title_call(list: &HostList, count: u32, groups: *const u8, read: &Read) {
    if !crate::drains::on() {
        return;
    }
    crate::drains::add(crate::drains::TITLE_CALLS, 1);
    crate::drains::add(crate::drains::TITLE_GLOBALS, read.kept.len() as u64);
    crate::drains::add(crate::drains::TITLE_TEXTURES, read.textures.len() as u64);
    crate::drains::add(crate::drains::ORDERING_INDIRECT, u64::from(read.orders_indirect));
    crate::drains::add(crate::drains::WIDENED, u64::from(read.widened));
    let before = read.kept.iter().map(|g| g.sync[0]).chain(read.textures.iter().map(|t| t.sync[0])).fold(0, |a, b| a | b);
    let uav = uav_only(count, groups);
    if crate::drains::tags_on() {
        list.work.tag_barrier("title", tag_scope(&read.kept, &read.textures), uav, tag_targets(count, groups));
    }
    list.work.barrier(before);
    list.work.bits(before, Some(uav));
    if crate::drains::need_on() {
        let broad = read.kept.iter().any(|g| g.sync[0] & crate::drains::BROAD != 0);
        let mut need = list.work.need();
        let verdict = need_verdict(count, groups, &need);
        list.work.need_call(&mut need, &verdict, broad);
    }
}

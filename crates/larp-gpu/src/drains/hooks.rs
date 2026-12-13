//! One-line hooks for the title's list commands (`crate::list`) into the
//! drain counter's per-list state (`LARP_DRAIN_COUNT`, `LARP_BARRIER_NEED`,
//! `LARP_BARRIER_TAGS`): the copies, resolves and clears as producers and
//! consumers of the barrier map, and what they touched for the need sets.
//! Each checks its switch first: off, one relaxed load.

use super::{TagScope, TagTouch, Unknown, need_on, on, tags_on};
use crate::host::HostList;
use crate::object::This;

fn span(at: u64, len: u64) -> (u64, u64) {
    (at, at.saturating_add(len.max(1)))
}

/// A title resource as a buffer range or a texture (none for a null one).
fn side(r: This, bufs: &mut Vec<(u64, u64)>, texs: &mut Vec<usize>) {
    if r.is_null() {
        return;
    }
    match crate::resource::buffer_bytes(r) {
        Some((data, len)) => bufs.push(span(data as u64, len)),
        None => texs.push(r as usize),
    }
}

/// (C28) A legacy `ResourceBarrier` of the title's (UAV, aliasing, buffer): a full wait in the map.
pub(crate) fn legacy_barrier(list: &HostList) {
    if on() {
        const SYNC_ALL: u32 = 0x1;
        list.work.tag_barrier("title legacy", TagScope::global(SYNC_ALL, SYNC_ALL, 0, 0), false, Vec::new());
        list.work.barrier(SYNC_ALL);
    }
}

/// A copy of `len` bytes from address `src` to address `dst` (`op` names it in the map).
pub(crate) fn copy_bytes(list: &HostList, op: &'static str, dst: u64, src: u64, len: u64) {
    if tags_on() {
        let t = TagTouch { write_bufs: vec![span(dst, len)], read_bufs: vec![span(src, len)], ..TagTouch::default() };
        list.work.tag_op_touch(op, &t);
    }
    list.work.touch_buffer(dst, len);
    list.work.touch_buffer(src, len);
}

/// A copy from title resource `src` to `dst` (buffers or textures, either may be null). `whole`: the
/// need sets learn the resources (a whole-resource copy); otherwise the copy is not resolved for them.
pub(crate) fn copy_resources(list: &HostList, op: &'static str, dst: This, src: This, whole: bool) {
    if tags_on() {
        let mut t = TagTouch::default();
        side(dst, &mut t.write_bufs, &mut t.write_texs);
        side(src, &mut t.read_bufs, &mut t.read_texs);
        list.work.tag_op_touch(op, &t);
    }
    if !need_on() {
        return;
    }
    if !whole {
        list.work.touch_unknown(Unknown::Copy, true, true);
        return;
    }
    for r in [dst, src] {
        let (mut b, mut t) = (Vec::new(), Vec::new());
        side(r, &mut b, &mut t);
        for (from, to) in b {
            list.work.touch_buffer(from, to - from);
        }
        for x in t {
            list.work.touch_texture(x);
        }
    }
}

/// A resolve or clear: textures written and read.
pub(crate) fn textures(list: &HostList, op: &'static str, writes: &[usize], reads: &[usize]) {
    if tags_on() {
        let t = TagTouch { write_texs: writes.to_vec(), read_texs: reads.to_vec(), ..TagTouch::default() };
        list.work.tag_op_touch(op, &t);
    }
    for &x in writes.iter().chain(reads) {
        list.work.touch_texture(x);
    }
}

/// (C30) A wait of the list for a memory value.
pub(crate) fn value_wait(list: &HostList, address: u64, reference: u64) {
    if tags_on() {
        list.work.tag_value_wait(address, reference);
    }
}

/// (C30) A value write of the list (bottom of pipe), for the cross-queue map.
pub(crate) fn value_write(list: &HostList, address: u64, value: u64) {
    if tags_on() {
        super::tag_value_write(address, value, list.work.last_producer());
    }
}

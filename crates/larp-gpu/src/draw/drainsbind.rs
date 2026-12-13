//! `LARP_DRAIN_COUNT` (`crate::drains`) at a bound draw or dispatch: whether
//! its pipeline can store, (`LARP_BARRIER_TAGS`) the buffer ranges and
//! textures it reads and writes for the barrier map, and (`LARP_BARRIER_NEED`)
//! what it touched for the need sets. From 1.2's C20, C25-C31.

use larp_shader::RootType;

use super::{DEPTH_WRITE, Root, State};
use crate::descriptor::View;
use crate::host::HostList;
use crate::object::This;
use crate::pipeline::host::HostPipeline;

impl State {
    /// At the end of a bind (`State::bind`): the drain counter's notes of this draw or dispatch. Off: one load.
    pub(super) fn drain_bind(&self, list: &HostList, p: &HostPipeline, compute: bool) {
        if !crate::drains::on() {
            return;
        }
        // (buffer stores, raw-address stores and texture stores through unordered access)
        let uav_stores = p.stages.iter().any(|stage| {
            let t = stage.translated();
            t.stores || t.stores_by_address || t.stores_images
        });
        if uav_stores {
            list.work.stores(compute);
        }
        if crate::drains::tags_on() {
            let tag = crate::drains::tag_of(p);
            self.tag_touch(list, p, compute, tag);
            // (C28) Graphics draws with bound RTV/DSV also write, even without UAV stores.
            let target_writes = !compute && (!self.targets.is_empty() || (self.depth != 0 && self.depth_state == DEPTH_WRITE));
            if uav_stores || target_writes {
                list.work.tag_store(tag);
            }
        }
        if crate::drains::need_on() {
            self.need_touch(list, p, compute);
        }
    }

    /// (C29, `LARP_BARRIER_TAGS=1`) Collects buffer ranges and textures read/written by this draw or
    /// dispatch so barrier targets can be verified against actual resource producers and consumers.
    fn tag_touch(&self, list: &HostList, p: &HostPipeline, compute: bool, tag: &'static str) {
        let mut touch = crate::drains::TagTouch::default();
        let roots = self.roots_ref(compute);
        let heap = match self.heaps[0] {
            0 => None,
            h => Some(crate::descriptor::heap(h as This)),
        };
        if !compute {
            for &t in &self.targets {
                if t != 0 {
                    touch.write_texs.push(t);
                }
            }
            if self.depth != 0 {
                if self.depth_state == DEPTH_WRITE {
                    touch.write_texs.push(self.depth);
                } else {
                    touch.read_texs.push(self.depth);
                }
            }
        }
        for stage in &p.stages {
            let plan = &stage.plan;
            if plan.memory {
                touch.unknown_addr = true;
            }
            for &(slot, _) in stage.root_cbvs.iter().chain(&stage.root_srvs) {
                if slot < 240
                    && let Some(&Root::View(address, size)) = roots.get(usize::from(slot))
                    && address != 0
                {
                    touch.read_bufs.push((address, address.saturating_add(size.max(1))));
                }
            }
            for &(slot, _) in &stage.root_uavs {
                if slot < 240
                    && let Some(&Root::View(address, size)) = roots.get(usize::from(slot))
                    && address != 0
                {
                    let range = (address, address.saturating_add(size.max(1)));
                    touch.write_bufs.push(range);
                    touch.read_bufs.push(range);
                }
            }
            if plan.tables.is_empty() {
                continue;
            }
            let Some(heap) = heap.filter(|_| plan.lists) else {
                touch.unknown_bindless = true;
                continue;
            };
            for table_plan in &plan.tables {
                let Some(&Root::Table(table)) = roots.get(usize::from(table_plan.slot)) else {
                    continue;
                };
                if heap.index(table).is_none() {
                    continue;
                }
                let named = table_plan.named.iter().enumerate().filter(|(_, kind)| kind.is_some()).map(|(k, _)| k as u32);
                let picked = table_plan.indexed.iter().map(|index| {
                    let constant = self.user_value(compute, index.constant_slot, RootType::Constants, index.constant_dword);
                    index.byte_offset.wrapping_add(constant << index.shift) / 32
                });
                for k in named.chain(picked).chain(table_plan.halves.iter().copied()) {
                    let handle = table + u64::from(k) * 32;
                    if heap.index(handle).is_none() {
                        continue;
                    }
                    let view = crate::descriptor::staged_record(handle)
                        .and_then(|r| crate::descriptor::stage::find(&r, &self.live))
                        .map(|t| t.view().clone())
                        .or_else(|| crate::descriptor::view(handle));
                    let Some(view) = view else { continue };
                    let is_uav = matches!(view, View::Unordered(..));
                    if let Some((from, len)) = crate::descriptor::host::buffer_range(&view) {
                        let range = (from, from.saturating_add(len.max(1)));
                        touch.read_bufs.push(range);
                        if is_uav {
                            touch.write_bufs.push(range);
                        }
                        continue;
                    }
                    match view {
                        View::Constant(address, size) => {
                            touch.read_bufs.push((address, address.saturating_add(u64::from(size).max(1))));
                        }
                        View::Shader(r, _) => match crate::resource::buffer_bytes(r as This) {
                            Some((data, len)) => touch.read_bufs.push((data as u64, (data as u64).saturating_add(len.max(1)))),
                            None => touch.read_texs.push(r),
                        },
                        View::Unordered(r, _, _) => match crate::resource::buffer_bytes(r as This) {
                            Some((data, len)) => {
                                let range = (data as u64, (data as u64).saturating_add(len.max(1)));
                                touch.write_bufs.push(range);
                                touch.read_bufs.push(range);
                            }
                            None => {
                                touch.write_texs.push(r);
                                touch.read_texs.push(r);
                            }
                        },
                        View::Placed(..) => touch.unknown_bindless = true,
                        View::Sampler(_) | View::ConsoleSampler(_) => {}
                    }
                }
            }
        }
        list.work.tag_touch(tag, &touch);
    }

    /// (C20, `LARP_BARRIER_NEED=1`) What the stages of a bound draw or
    /// dispatch read and write, into the list's need sets
    /// (`crate::drains::Need`): the title's root views by their address and
    /// the size the engine stored (none stored: not known), and the views of
    /// the entries of its view tables the stages name, select by a root
    /// constant or move halves through, each resolved from its record (a
    /// buffer view by its range, a texture view by its resource, a view
    /// placed in memory without one: textures not known). A stage that
    /// finds title memory by address leaves the buffers not known. Read and
    /// written are not told apart: a barrier orders both. The layer's own
    /// root views (slots from 240 on) are not the title's.
    fn need_touch(&self, list: &HostList, p: &HostPipeline, compute: bool) {
        use crate::drains::Unknown;
        let mut need = list.work.need();
        let roots = self.roots_ref(compute);
        let heap = match self.heaps[0] {
            0 => None,
            h => Some(crate::descriptor::heap(h as This)),
        };
        let mut views = 0u64;
        for stage in &p.stages {
            let plan = &stage.plan;
            crate::drains::need_add(crate::drains::NEED_BINDS, 1);
            if plan.memory {
                need.unknown(Unknown::Memory, true, false);
            }
            for &(slot, _) in stage.root_cbvs.iter().chain(&stage.root_srvs).chain(&stage.root_uavs) {
                if slot >= 240 {
                    continue;
                }
                if let Some(&Root::View(address, size)) = roots.get(usize::from(slot)) {
                    if size > 0 {
                        need.touch_buffer(address, size);
                    } else {
                        need.unknown(Unknown::View, true, false);
                    }
                }
            }
            if plan.tables.is_empty() {
                continue;
            }
            let Some(heap) = heap.filter(|_| plan.lists) else {
                need.unknown(Unknown::View, true, true);
                continue;
            };
            for table_plan in &plan.tables {
                let Some(&Root::Table(table)) = roots.get(usize::from(table_plan.slot)) else {
                    continue;
                };
                // (a sampler table lies outside the view heap)
                if heap.index(table).is_none() {
                    continue;
                }
                let named = table_plan.named.iter().enumerate().filter(|(_, kind)| kind.is_some()).map(|(k, _)| k as u32);
                let picked = table_plan.indexed.iter().map(|index| {
                    let constant = self.user_value(compute, index.constant_slot, RootType::Constants, index.constant_dword);
                    index.byte_offset.wrapping_add(constant << index.shift) / 32
                });
                for k in named.chain(picked).chain(table_plan.halves.iter().copied()) {
                    let handle = table + u64::from(k) * 32;
                    if heap.index(handle).is_none() {
                        continue;
                    }
                    views += 1;
                    let view = crate::descriptor::staged_record(handle)
                        .and_then(|r| crate::descriptor::stage::find(&r, &self.live))
                        .map(|t| t.view().clone())
                        .or_else(|| crate::descriptor::view(handle));
                    let Some(view) = view else { continue };
                    if let Some((from, len)) = crate::descriptor::host::buffer_range(&view) {
                        need.touch_buffer(from, len);
                        continue;
                    }
                    match view {
                        View::Constant(address, size) => need.touch_buffer(address, u64::from(size)),
                        View::Shader(r, _) | View::Unordered(r, _, _) => {
                            match crate::resource::buffer_bytes(r as This) {
                                Some((data, len)) => need.touch_buffer(data as u64, len),
                                None => need.touch_texture(r),
                            }
                        }
                        View::Placed(..) => need.unknown(Unknown::View, false, true),
                        View::Sampler(_) | View::ConsoleSampler(_) => {}
                    }
                }
            }
        }
        drop(need);
        crate::drains::need_add(crate::drains::NEED_VIEWS, views);
    }
}

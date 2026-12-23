//! Progress marks (`LARP_GPU_MARKS=1`, off by default): which of the title's draws and
//! dispatches the card had begun and not finished when the device was removed.
//!
//! The device-removed data (`LARP_D3D12_DRED`) keeps one count a list: the operations done. On
//! an AMD card a hang (0x887A0006 with no page fault, #444) showed every list up to a point
//! done and the next not begun, at the start of a submission, in five of six removals on two
//! cards: whether the count is written when an operation is reached or when it has finished is
//! the driver's choice, so it does not say which work held the card. Here each draw and
//! dispatch of the title's lists is bracketed by two words the list writes itself
//! (`WriteBufferImmediate`): the command's number as it begins (`MARKER_IN`, written when the
//! card reaches it) and the number of the one before it as that one has finished
//! (`MARKER_OUT`, written once everything before it in the list has run); a list's close
//! writes its last command finished. A list with more begun than finished stood in the
//! commands between, which the removal report names with their programs ([`report`]).
//!
//! The words are in memory of the process's own ([`Ring`]: `VirtualAlloc`, opened as a heap,
//! `OpenExistingHeapFromAddress`), so they can be read after the device is gone; where that
//! cannot be made, a read-back buffer kept mapped. A list takes a slot of two words in a ring
//! at its first mark of a recording ([`OnList::command`]); the ring is long enough that a slot
//! is taken again only after its last use has run.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::Interface;

/// Slots in the ring: lists recorded before a slot comes round again.
const SLOTS: u32 = 1 << 16;

/// A slot's bytes: the command begun, the command finished (32 bits each).
const SLOT_BYTES: u64 = 8;

/// The ring's bytes (a whole number of 64 KiB, as a heap opened from an address must be).
const BYTES: u64 = SLOTS as u64 * SLOT_BYTES;

/// The lists in flight at a removal whose commands a report names, at most.
const NAMED: usize = 16;

/// Whether the marks are on (`LARP_GPU_MARKS`, asked once).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = dilih_core::switch::on("LARP_GPU_MARKS");
        if on {
            tracing::info!(
                "progress marks (LARP_GPU_MARKS): each draw and dispatch of the title's lists writes its number as \
                 the card begins it and as it has finished; a device removal names the commands begun and not \
                 finished"
            );
        }
        on
    })
}

/// The ring's memory: the buffer the lists write into, its card address and the words as the
/// CPU reads them.
struct Ring {
    _buffer: ID3D12Resource,
    _heap: Option<ID3D12Heap>,
    gpu: u64,
    words: *mut u32,
    /// Where the memory is: the process's own (true) or a read-back buffer's mapping.
    own: bool,
}

// SAFETY: the buffer and heap are free-threaded D3D12 objects; `words` points at memory that
// lives as long as the ring (never freed: the ring is made once), read and written with
// volatile accesses only.
unsafe impl Send for Ring {}
// SAFETY: as above.
unsafe impl Sync for Ring {}

impl Ring {
    /// The ring, made at the first ask; `None` where it could not be made (said once).
    fn get() -> Option<&'static Ring> {
        static RING: OnceLock<Option<Ring>> = OnceLock::new();
        RING.get_or_init(|| {
            let device = &crate::host::host()?.device;
            let ring = Ring::own(device).or_else(|| Ring::readback(device));
            match &ring {
                Some(r) => tracing::info!(
                    bytes = BYTES,
                    memory = if r.own {
                        "the process's own (read after a removal)"
                    } else {
                        "a read-back buffer kept mapped"
                    },
                    "progress marks (LARP_GPU_MARKS): the ring is made"
                ),
                None => tracing::warn!(
                    "progress marks (LARP_GPU_MARKS): no ring could be made; no marks are written"
                ),
            }
            ring
        })
        .as_ref()
    }

    /// The buffer's description: a buffer of the ring's bytes with `flags`.
    fn desc(flags: D3D12_RESOURCE_FLAGS) -> D3D12_RESOURCE_DESC {
        D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: BYTES,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: flags,
            ..Default::default()
        }
    }

    /// The ring in memory of the process's own, opened as a heap: it outlives the device.
    fn own(device: &ID3D12Device) -> Option<Ring> {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
        };
        let device3 = device.cast::<ID3D12Device3>().ok()?;
        // SAFETY: a fresh allocation of our own, released below if it is not used.
        let memory = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                BYTES as usize,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            )
        };
        if memory.is_null() {
            return None;
        }
        let made = (|| {
            // SAFETY: committed memory of ours, of the heap's size, which lives as long as the
            // ring (never freed once the ring is made).
            let heap: ID3D12Heap = unsafe { device3.OpenExistingHeapFromAddress(memory) }.ok()?;
            let desc = Ring::desc(D3D12_RESOURCE_FLAG_ALLOW_CROSS_ADAPTER);
            let mut buffer: Option<ID3D12Resource> = None;
            // SAFETY: a buffer at the start of the heap, of its size; the copy-destination state
            // is the one `WriteBufferImmediate` writes to.
            unsafe {
                device.CreatePlacedResource(
                    &heap,
                    0,
                    &desc,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    None,
                    &mut buffer,
                )
            }
            .ok()?;
            let buffer = buffer?;
            // SAFETY: a live buffer.
            let gpu = unsafe { buffer.GetGPUVirtualAddress() };
            Some(Ring {
                _buffer: buffer,
                _heap: Some(heap),
                gpu,
                words: memory.cast(),
                own: true,
            })
        })();
        if made.is_none() {
            // SAFETY: our allocation, used by nothing.
            unsafe { VirtualFree(memory, 0, MEM_RELEASE) };
        }
        made
    }

    /// The ring in a read-back buffer, mapped for good.
    fn readback(device: &ID3D12Device) -> Option<Ring> {
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_READBACK,
            ..Default::default()
        };
        let desc = Ring::desc(D3D12_RESOURCE_FLAG_NONE);
        let mut buffer: Option<ID3D12Resource> = None;
        // SAFETY: plain creation of a read-back buffer, in the state such a buffer must start in.
        unsafe {
            device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_COPY_DEST,
                None,
                &mut buffer,
            )
        }
        .ok()?;
        let buffer = buffer?;
        crate::hostmem::committed(crate::hostmem::Pool::Diagnostics, &heap, &buffer);
        let mut data = std::ptr::null_mut();
        // SAFETY: a read-back buffer, mapped whole and never unmapped.
        unsafe { buffer.Map(0, None, Some(&mut data)) }.ok()?;
        // SAFETY: a live buffer.
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        Some(Ring {
            _buffer: buffer,
            _heap: None,
            gpu,
            words: data.cast(),
            own: false,
        })
    }

    /// Word `i` of the ring.
    fn read(&self, i: u32) -> u32 {
        debug_assert!(u64::from(i) < BYTES / 4);
        // SAFETY: inside the ring; the card may write it at any time, so read once, as it is.
        unsafe { std::ptr::read_volatile(self.words.add(i as usize)) }
    }

    /// Word `i` of the ring set to `value`.
    fn write(&self, i: u32, value: u32) {
        debug_assert!(u64::from(i) < BYTES / 4);
        // SAFETY: inside the ring; a slot is written here only when it is taken, when no list
        // on the card uses it ([`SLOTS`]).
        unsafe { std::ptr::write_volatile(self.words.add(i as usize), value) }
    }
}

/// The next slot to take (taken modulo [`SLOTS`]).
static NEXT: AtomicU32 = AtomicU32::new(0);

/// A list's marks for its recording.
#[derive(Default)]
pub(crate) struct OnList {
    /// The slot taken, plus one (0: none yet this recording).
    slot: AtomicU32,
    /// The commands marked this recording: their kind and pipeline.
    commands: Mutex<Vec<(&'static str, usize)>>,
    /// The pipelines' names, asked at the first command of each.
    names: Mutex<HashMap<usize, Arc<str>>>,
}

/// What a list's slot said at a removal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Progress {
    /// No command begun.
    NotBegun,
    /// Every command finished, the close's mark written.
    Done,
    /// Commands `from..=to` (1-based) begun and not finished.
    InFlight { from: u32, to: u32 },
    /// Command `after` finished, the next not begun: the card stood between them (a barrier, a
    /// wait, or work of ours recorded between them).
    Between { after: u32 },
}

/// The progress of a list of `count` commands from its two words.
pub(crate) fn progress(begun: u32, finished: u32, count: u32) -> Progress {
    if begun == 0 && finished == 0 {
        Progress::NotBegun
    } else if finished >= count && begun <= finished {
        Progress::Done
    } else if begun > finished {
        Progress::InFlight {
            from: finished + 1,
            to: begun,
        }
    } else {
        Progress::Between { after: finished }
    }
}

impl OnList {
    /// Marks the next command of the list, `kind` running `pipeline` (`name` its programs, asked
    /// at the list's first command with it), before it is recorded: the last command's end, then
    /// this one's start. Nothing without the switch, or without the ring.
    pub(crate) fn command<'a>(
        &self,
        list: &ID3D12GraphicsCommandList7,
        kind: &'static str,
        pipeline: usize,
        name: impl FnOnce() -> Option<&'a str>,
    ) {
        if !on() {
            return;
        }
        let Some(ring) = Ring::get() else { return };
        let slot = self.slot(ring);
        let n = {
            let mut commands = self.commands.lock().unwrap_or_else(|e| e.into_inner());
            commands.push((kind, pipeline));
            commands.len() as u32
        };
        self.names
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(pipeline)
            .or_insert_with(|| Arc::from(name().unwrap_or("?")));
        let at = ring.gpu + u64::from(slot) * SLOT_BYTES;
        let params = [
            D3D12_WRITEBUFFERIMMEDIATE_PARAMETER {
                Dest: at + 4,
                Value: n - 1,
            },
            D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: at, Value: n },
        ];
        let modes = [
            D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_OUT,
            D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_IN,
        ];
        // SAFETY: an open list; the ring's buffer is in the copy-destination state for good.
        unsafe {
            list.WriteBufferImmediate(params.len() as u32, params.as_ptr(), Some(modes.as_ptr()))
        };
    }

    /// Before the list closes: its last command finished. Nothing if it marked none.
    pub(crate) fn close(&self, list: &ID3D12GraphicsCommandList7) {
        let slot = self.slot.load(Ordering::Relaxed);
        if slot == 0 {
            return;
        }
        let Some(ring) = Ring::get() else { return };
        let n = self
            .commands
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len() as u32;
        let params = [D3D12_WRITEBUFFERIMMEDIATE_PARAMETER {
            Dest: ring.gpu + u64::from(slot - 1) * SLOT_BYTES + 4,
            Value: n,
        }];
        let modes = [D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_OUT];
        // SAFETY: an open list, as above.
        unsafe { list.WriteBufferImmediate(1, params.as_ptr(), Some(modes.as_ptr())) };
    }

    /// The list is reset: nothing marked, no slot.
    pub(crate) fn reset(&self) {
        if self.slot.swap(0, Ordering::Relaxed) == 0 {
            return;
        }
        self.commands
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.names.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// The slot of this recording, taken (and its words zeroed) at the first mark.
    fn slot(&self, ring: &Ring) -> u32 {
        let had = self.slot.load(Ordering::Relaxed);
        if had != 0 {
            return had - 1;
        }
        let slot = NEXT.fetch_add(1, Ordering::Relaxed) % SLOTS;
        ring.write(2 * slot, 0);
        ring.write(2 * slot + 1, 0);
        self.slot.store(slot + 1, Ordering::Relaxed);
        slot
    }

    /// The list's progress as its words say now, with its command count; `None` if it marked
    /// nothing this recording.
    fn now(&self) -> Option<(Progress, u32)> {
        let slot = self.slot.load(Ordering::Relaxed).checked_sub(1)?;
        let ring = Ring::get()?;
        let count = self
            .commands
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len() as u32;
        Some((
            progress(ring.read(2 * slot), ring.read(2 * slot + 1), count),
            count,
        ))
    }

    /// Command `n` (1-based) as the report names it: its kind and programs.
    fn named(&self, n: u32) -> String {
        let commands = self.commands.lock().unwrap_or_else(|e| e.into_inner());
        let Some(&(kind, pipeline)) = commands.get(n.wrapping_sub(1) as usize) else {
            return format!("command {n}");
        };
        let names = self.names.lock().unwrap_or_else(|e| e.into_inner());
        format!("{kind} {}", names.get(&pipeline).map_or("?", |n| n))
    }
}

/// For the removal report: the lists `lists` (each with its place in the line of lists the
/// report names, `list i`) by their marks: how many finished, were not begun or stood between
/// two commands, and per list in flight the commands begun and not finished. Empty without the
/// switch.
pub(crate) fn report<'a>(lists: impl IntoIterator<Item = (usize, &'a OnList)>) -> String {
    if !on() {
        return String::new();
    }
    let Some(ring) = Ring::get() else {
        return "; progress marks (LARP_GPU_MARKS): no ring, no marks".to_owned();
    };
    let (mut done, mut not_begun, mut unmarked) = (0, 0, 0);
    let mut flying = Vec::new();
    let mut between = Vec::new();
    for (i, marks) in lists {
        match marks.now() {
            None => unmarked += 1,
            Some((Progress::Done, _)) => done += 1,
            Some((Progress::NotBegun, _)) => not_begun += 1,
            Some((Progress::InFlight { from, to }, count)) => {
                flying.push((i, from, to, count, marks))
            }
            Some((Progress::Between { after }, count)) => between.push((i, after, count, marks)),
        }
    }
    let mut text = format!(
        "; progress marks (LARP_GPU_MARKS, {}): lists finished {done}, not begun {not_begun}, with no draw or dispatch \
         {unmarked}, in flight {}, standing between two commands {}",
        if ring.own {
            "own memory"
        } else {
            "read-back memory"
        },
        flying.len(),
        between.len()
    );
    for (i, from, to, count, marks) in flying.iter().take(NAMED) {
        let shown: Vec<String> = (*from..=*to)
            .take(8)
            .map(|n| format!("{n}: {}", marks.named(n)))
            .collect();
        text.push_str(&format!(
            "; list {i}: commands {from}..={to} of {count} begun and not finished [{}{}]",
            shown.join(", "),
            if to - from >= 8 { ", ..." } else { "" }
        ));
    }
    for (i, after, count, marks) in between.iter().take(NAMED) {
        let next = if after < count {
            format!(", next {}: {}", after + 1, marks.named(after + 1))
        } else {
            String::new()
        };
        text.push_str(&format!(
            "; list {i}: stood after command {after} of {count} ({}){next}",
            marks.named(*after)
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list's two words read as its progress: nothing begun, all finished, commands in
    /// flight, and the card standing between two.
    #[test]
    fn progress_from_the_words() {
        assert_eq!(progress(0, 0, 5), Progress::NotBegun);
        assert_eq!(progress(5, 5, 5), Progress::Done);
        assert_eq!(progress(3, 2, 5), Progress::InFlight { from: 3, to: 3 });
        // several begun at once (work between barriers overlaps)
        assert_eq!(progress(4, 1, 5), Progress::InFlight { from: 2, to: 4 });
        // the first command begun, none finished
        assert_eq!(progress(1, 0, 5), Progress::InFlight { from: 1, to: 1 });
        assert_eq!(progress(3, 3, 5), Progress::Between { after: 3 });
        // the last begun and finished, the close's mark not yet written
        assert_eq!(progress(5, 4, 5), Progress::InFlight { from: 5, to: 5 });
    }

    /// The ring is a whole number of 64 KiB, as a heap opened from an address must be, and its
    /// slots fit it.
    #[test]
    fn ring_size() {
        assert_eq!(BYTES % (64 * 1024), 0);
        assert_eq!(u64::from(SLOTS) * SLOT_BYTES, BYTES);
    }

    /// Without the switch nothing is reported.
    #[test]
    fn no_report_without_the_switch() {
        if !on() {
            assert_eq!(report(std::iter::empty()), "");
        }
    }

    /// A list with no slot has no progress, and a reset leaves none.
    #[test]
    fn a_list_without_marks() {
        let marks = OnList::default();
        assert!(marks.now().is_none());
        marks.reset();
        assert!(marks.now().is_none());
        assert_eq!(marks.named(1), "command 1");
    }
}

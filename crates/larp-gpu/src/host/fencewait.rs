//! The host queues' fence waits and signals, for the removal report, and
//! `LARP_FENCE_WAIT_CHECK` (off by default; issue #444: on RX 6700 XT / 6900 XT the device was
//! removed as hung with the next submission's first list never started, its commands left out
//! or not).
//!
//! Every `ID3D12CommandQueue::Wait` and `Signal` the layer puts on its host queues (graphics,
//! compute, copy and `LARP_COPY_SCATTER=2`'s own) goes through [`wait`] and [`signal`]. Always
//! kept: per host queue the last fence it was told to wait for (the value, what the fence read
//! then and how far Signals of it had been sent) and the last it signalled; per fence the
//! highest value a Signal was sent for. The removal report names them ([`report`]).
//!
//! Each wait the layer puts on a queue is meant to be for a value whose Signal is on a queue
//! already (`Host::order`, `Host::behind_copies`, `Host::copies_behind_tiles`,
//! `Host::behind_fetch` say so). A wait for one that is not could only be met by work sent after
//! it, and if that work is behind the waiting queue the two never move: such a wait is counted
//! ("waits ahead of their Signal") whatever the switch says.
//!
//! The switch (read once):
//! - `1` (`on`, `check`): each wait is logged (the first 256, then one in 256; each ahead of its
//!   Signal always) with its queue, fence, value, what the fence read and how far its Signals
//!   were sent; a wait ahead of its Signal is refused (not put on the queue); each host queue's
//!   last commands (sends, waits, signals, tile mappings) are kept and listed at a removal.
//! - `cpu`: as `1`, and a wait between host queues is not put on the queue: the thread waits
//!   for the fence on the CPU (at most [`CPU_MOST`], then the wait goes on the queue as before).
//!   No queue then stands at a fence on the card: if a removal with a list that never started
//!   still comes, no wait between the layer's queues is why.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D12::{ID3D12CommandQueue, ID3D12Fence};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::Interface;

/// The host queues the record knows.
pub(crate) const GRAPHICS: usize = 0;
pub(crate) const COMPUTE: usize = 1;
pub(crate) const COPY: usize = 2;
/// `LARP_COPY_SCATTER=2`'s compute queue of its own.
pub(crate) const SCATTER: usize = 3;
const QUEUES: usize = 4;
const QUEUE_NAMES: [&str; QUEUES] = ["graphics", "compute", "copy", "scatter"];

/// The record's name of a host queue of `crate::queues` (graphics or compute).
pub(crate) fn of_host(queue: usize) -> usize {
    if queue == crate::queues::COMPUTE { COMPUTE } else { GRAPHICS }
}

/// What the switch asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    /// Logged, refused ahead of their Signal, the queues' last commands kept.
    Check,
    /// [`Mode::Check`], and waits made on the CPU.
    Cpu,
}

/// `LARP_FENCE_WAIT_CHECK`'s value as a [`Mode`].
pub(crate) fn parse(value: Option<&str>) -> Mode {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "check" | "true" | "yes") => Mode::Check,
        Some("cpu") => Mode::Cpu,
        _ => Mode::Off,
    }
}

/// The switch, read once (said once when on).
pub(crate) fn mode() -> Mode {
    static MODE: AtomicU8 = AtomicU8::new(u8::MAX);
    match MODE.load(Ordering::Relaxed) {
        0 => return Mode::Off,
        1 => return Mode::Check,
        2 => return Mode::Cpu,
        _ => {}
    }
    let mode = parse(dilih_core::env::var("LARP_FENCE_WAIT_CHECK").ok().as_deref());
    let code = match mode {
        Mode::Off => 0,
        Mode::Check => 1,
        Mode::Cpu => 2,
    };
    if MODE.swap(code, Ordering::Relaxed) == u8::MAX && mode != Mode::Off {
        tracing::info!(
            ?mode,
            "host queues: LARP_FENCE_WAIT_CHECK: each fence wait of the host queues logged (the first 256, then one in \
             256) with its fence, value, what the fence read and how far its Signals were sent; a wait ahead of its \
             Signal refused; each queue's last commands listed at a removal{}",
            if mode == Mode::Cpu { "; waits between host queues made on the CPU (at most 2 s each)" } else { "" }
        );
    }
    mode
}

/// The longest a [`Mode::Cpu`] wait stands on the CPU before the wait goes on the queue.
const CPU_MOST: std::time::Duration = std::time::Duration::from_secs(2);

/// How a wait was dealt with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum How {
    /// Put on the queue.
    Queue,
    /// Met on the CPU first (milliseconds stood): nothing put on the queue.
    Cpu(u32),
    /// Not met on the CPU within [`CPU_MOST`]: put on the queue after all.
    CpuThenQueue,
    /// Ahead of its Signal: not put on the queue (the switch on).
    Refused,
}

/// One thing a host queue was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// `ExecuteCommandLists` of this many lists.
    Sent(u32),
    /// A wait for `fence` to reach `value`; the fence read `read` then, and Signals of it had
    /// been sent up to `sent`.
    Wait { fence: &'static str, value: u64, read: u64, sent: u64, how: How },
    /// A signal of `fence` to `value`.
    Signal { fence: &'static str, value: u64 },
    /// `UpdateTileMappings` calls (unmaps or maps).
    Tiles { unmaps: bool },
}

/// How many of a queue's last commands are kept with the switch on.
const JOURNAL: usize = 48;

#[derive(Default)]
struct Queue {
    last_wait: Option<(Event, f64)>,
    last_signal: Option<(Event, f64)>,
    waits: u64,
    signals: u64,
    journal: VecDeque<(f64, Event)>,
}

struct Fence {
    raw: usize,
    name: &'static str,
    /// The highest value a Signal of it was sent for, and by which queue.
    sent: u64,
    by: usize,
    fence: Held,
}

/// A fence of the host's, kept for the report's reads (D3D12 objects are free-threaded).
struct Held(ID3D12Fence);
// SAFETY: D3D12 fences are free-threaded; only `GetCompletedValue` is called on it.
unsafe impl Send for Held {}

/// The record: per queue and per fence.
struct State {
    queues: [Queue; QUEUES],
    fences: Vec<Fence>,
    /// Waits for a value above every Signal of their fence sent so far.
    ahead: u64,
    logged: u64,
    started: Option<std::time::Instant>,
}

impl State {
    const fn new() -> State {
        State {
            queues: [const { Queue { last_wait: None, last_signal: None, waits: 0, signals: 0, journal: VecDeque::new() } }; QUEUES],
            fences: Vec::new(),
            ahead: 0,
            logged: 0,
            started: None,
        }
    }

    fn now(&mut self) -> f64 {
        self.started.get_or_insert_with(std::time::Instant::now).elapsed().as_secs_f64() * 1e3
    }

    fn fence(&mut self, fence: &ID3D12Fence, name: &'static str) -> &mut Fence {
        let raw = fence.as_raw() as usize;
        match self.fences.iter().position(|f| f.raw == raw) {
            Some(i) => &mut self.fences[i],
            None => {
                self.fences.push(Fence { raw, name, sent: 0, by: usize::MAX, fence: Held(fence.clone()) });
                self.fences.last_mut().expect("just pushed")
            }
        }
    }

    fn note(&mut self, queue: usize, event: Event, journal: bool) {
        let at = self.now();
        let q = &mut self.queues[queue.min(QUEUES - 1)];
        match event {
            Event::Wait { .. } => {
                q.waits += 1;
                q.last_wait = Some((event, at));
            }
            Event::Signal { .. } => {
                q.signals += 1;
                q.last_signal = Some((event, at));
            }
            _ => {}
        }
        if journal {
            if q.journal.len() == JOURNAL {
                q.journal.pop_front();
            }
            q.journal.push_back((at, event));
        }
    }
}

static STATE: Mutex<State> = Mutex::new(State::new());

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether a wait for `value` is ahead of every Signal sent for its fence (`sent`) and not met
/// already (`read`): only work sent after it could meet it.
pub(crate) fn ahead_of_signal(value: u64, read: u64, sent: u64) -> bool {
    value > read && value > sent
}

/// `queue.Signal(fence, value)` on host queue `which` ([`GRAPHICS`] and the others), recorded
/// once it is on the queue.
///
/// # Safety
///
/// As `ID3D12CommandQueue::Signal`: a live queue and fence.
pub(crate) unsafe fn signal(
    which: usize,
    queue: &ID3D12CommandQueue,
    fence: &ID3D12Fence,
    name: &'static str,
    value: u64,
) -> windows::core::Result<()> {
    // SAFETY: the caller's.
    unsafe { queue.Signal(fence, value) }?;
    let journal = mode() != Mode::Off;
    let mut s = state();
    let f = s.fence(fence, name);
    if value >= f.sent {
        f.sent = value;
        f.by = which;
    }
    s.note(which, Event::Signal { fence: name, value }, journal);
    Ok(())
}

/// `queue.Wait(fence, value)` on host queue `which`, recorded, and as the switch says: logged,
/// refused ahead of its Signal, or met on the CPU. Whether the queue was told to wait.
///
/// # Safety
///
/// As `ID3D12CommandQueue::Wait`: a live queue and fence.
pub(crate) unsafe fn wait(
    which: usize,
    queue: &ID3D12CommandQueue,
    fence: &ID3D12Fence,
    name: &'static str,
    value: u64,
) -> windows::core::Result<bool> {
    let mode = mode();
    // SAFETY: a plain query of a live fence.
    let read = unsafe { fence.GetCompletedValue() };
    let sent = {
        let mut s = state();
        s.fence(fence, name).sent
    };
    let ahead = ahead_of_signal(value, read, sent);
    let mut how = How::Queue;
    if ahead && mode != Mode::Off {
        how = How::Refused;
    } else if mode == Mode::Cpu && value > read {
        let stood = std::time::Instant::now();
        how = if cpu_wait(fence, value, CPU_MOST) {
            How::Cpu(stood.elapsed().as_millis().min(u128::from(u32::MAX)) as u32)
        } else {
            How::CpuThenQueue
        };
    }
    if matches!(how, How::Queue | How::CpuThenQueue) {
        // SAFETY: the caller's.
        unsafe { queue.Wait(fence, value) }?;
    }
    let event = Event::Wait { fence: name, value, read, sent, how };
    let (nth, say) = {
        let mut s = state();
        if ahead {
            s.ahead += 1;
        }
        s.note(which, event, mode != Mode::Off);
        s.logged += 1;
        (s.logged, mode != Mode::Off && (s.logged <= 256 || s.logged.is_multiple_of(256)))
    };
    let queue_name = QUEUE_NAMES[which.min(QUEUES - 1)];
    if ahead {
        static SAID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        if mode != Mode::Off || SAID.fetch_add(1, Ordering::Relaxed) < 8 {
            tracing::error!(
                queue = queue_name,
                fence = name,
                value,
                read,
                sent,
                ?how,
                "host queues: a wait for a fence value no Signal was sent for yet (only work sent after it could meet it){}",
                if mode == Mode::Off { "; LARP_FENCE_WAIT_CHECK=1 refuses such waits" } else { "" }
            );
        }
    } else if how == How::CpuThenQueue {
        tracing::error!(
            queue = queue_name,
            fence = name,
            value,
            read,
            sent,
            "host queues: LARP_FENCE_WAIT_CHECK=cpu: a fence not reached in 2 s on the CPU; the wait goes on the queue"
        );
    } else if say {
        tracing::info!(nth, queue = queue_name, fence = name, value, read, sent, ?how, "host queues: a fence wait (LARP_FENCE_WAIT_CHECK)");
    }
    Ok(matches!(how, How::Queue | How::CpuThenQueue))
}

/// Host queue `which` was sent `lists` lists (kept with the switch on).
pub(crate) fn sent(which: usize, lists: usize) {
    if mode() != Mode::Off {
        state().note(which, Event::Sent(lists.min(u32::MAX as usize) as u32), true);
    }
}

/// The graphics queue was sent tile mappings (kept with the switch on).
pub(crate) fn tiles(unmaps: bool) {
    if mode() != Mode::Off {
        state().note(GRAPHICS, Event::Tiles { unmaps }, true);
    }
}

/// Waits on the CPU, at most `most`, for `fence` to reach `value`: whether it did.
fn cpu_wait(fence: &ID3D12Fence, value: u64, most: std::time::Duration) -> bool {
    thread_local! {
        // SAFETY: a plain event of our own, kept for the thread's life.
        static EVENT: Option<HANDLE> = unsafe { CreateEventW(None, false, false, None) }.ok();
    }
    // SAFETY: a plain query of a live fence.
    let reached = || unsafe { fence.GetCompletedValue() } >= value;
    if reached() {
        return true;
    }
    let until = std::time::Instant::now() + most;
    EVENT.with(|event| {
        let Some(event) = *event else { return false };
        // SAFETY: a live fence and this thread's event.
        if unsafe { fence.SetEventOnCompletion(value, event) }.is_err() {
            return false;
        }
        loop {
            if reached() {
                return true;
            }
            let left = until.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return false;
            }
            // SAFETY: this thread's event.
            unsafe { WaitForSingleObject(event, left.as_millis().clamp(1, 1000) as u32) };
        }
    })
}

fn say(event: &Event) -> String {
    match *event {
        Event::Sent(n) => format!("sent {n} lists"),
        Event::Wait { fence, value, read, sent, how } => {
            let how = match how {
                How::Queue => "on the queue".to_owned(),
                How::Cpu(ms) => format!("met on the CPU in {ms} ms"),
                How::CpuThenQueue => "not met on the CPU in 2 s, then on the queue".to_owned(),
                How::Refused => "refused: ahead of its Signal".to_owned(),
            };
            let ahead = if ahead_of_signal(value, read, sent) { ", AHEAD OF ITS SIGNAL" } else { "" };
            format!("wait for the {fence} fence to reach {value} (it read {read}, Signals sent up to {sent}{ahead}; {how})")
        }
        Event::Signal { fence, value } => format!("signal of the {fence} fence to {value}"),
        Event::Tiles { unmaps } => format!("tile mappings ({})", if unmaps { "unmaps" } else { "maps" }),
    }
}

/// A fence's value as read: a removed device's fences read as all reached.
fn read_as(value: u64) -> String {
    if value == u64::MAX { "all reached (the device is removed)".to_owned() } else { value.to_string() }
}

/// For the removal report: per host queue that was given anything, the last fence wait and
/// signal (how long before the report), and per fence how far its Signals were sent and what it
/// reads; the waits ahead of their Signal. With the switch on each queue's last commands follow
/// on lines of their own.
pub(crate) fn report() -> String {
    let mut s = state();
    let now = s.now();
    let mut text = String::from("; host queues at the removal:");
    for (i, q) in s.queues.iter().enumerate() {
        if q.waits == 0 && q.signals == 0 && q.journal.is_empty() {
            continue;
        }
        let last = |e: &Option<(Event, f64)>| match e {
            Some((e, at)) => format!("{} ({:.1} ms before)", say(e), now - at),
            None => "none".to_owned(),
        };
        text.push_str(&format!(
            " {}: last {}, last {} ({} waits, {} signals);",
            QUEUE_NAMES[i],
            last(&q.last_wait),
            last(&q.last_signal),
            q.waits,
            q.signals
        ));
    }
    let fences: Vec<String> = s
        .fences
        .iter()
        .map(|f| {
            // SAFETY: a plain query of a live fence.
            let read = unsafe { f.fence.0.GetCompletedValue() };
            let by = QUEUE_NAMES.get(f.by).copied().unwrap_or("none");
            format!("{} sent {} (on the {by} queue) reads {}", f.name, f.sent, read_as(read))
        })
        .collect();
    text.push_str(&format!(" fences: {}; waits ahead of their Signal {}", fences.join(", "), s.ahead));
    if mode() == Mode::Off {
        text.push_str(" (LARP_FENCE_WAIT_CHECK=1 lists each queue's last commands)");
        return text;
    }
    for (i, q) in s.queues.iter_mut().enumerate() {
        if q.journal.is_empty() {
            continue;
        }
        let lines: Vec<String> = q.journal.iter().map(|(at, e)| format!("-{:.1} ms {}", now - at, say(e))).collect();
        tracing::error!("host queues at the removal: the {} queue's last {} commands, oldest first: {}", QUEUE_NAMES[i], lines.len(), lines.join("; "));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_reads_check_and_cpu() {
        assert_eq!(parse(None), Mode::Off);
        assert_eq!(parse(Some("0")), Mode::Off);
        assert_eq!(parse(Some("")), Mode::Off);
        assert_eq!(parse(Some("1")), Mode::Check);
        assert_eq!(parse(Some(" On ")), Mode::Check);
        assert_eq!(parse(Some("check")), Mode::Check);
        assert_eq!(parse(Some("CPU")), Mode::Cpu);
        assert_eq!(parse(Some("2")), Mode::Off);
    }

    #[test]
    fn a_wait_is_ahead_only_past_every_signal_sent_and_not_met() {
        // Signalled already: on a queue, met once it runs.
        assert!(!ahead_of_signal(10, 5, 10));
        assert!(!ahead_of_signal(10, 5, 12));
        // Reached already (a Signal of the CPU's, or one not recorded): nothing to wait for.
        assert!(!ahead_of_signal(10, 10, 0));
        // No Signal sent that far: only later work could meet it.
        assert!(ahead_of_signal(11, 5, 10));
        assert!(ahead_of_signal(1, 0, 0));
    }

    #[test]
    fn a_queue_keeps_its_last_wait_and_signal_and_a_short_journal() {
        let mut s = State::new();
        for v in 0..(JOURNAL as u64 + 5) {
            s.note(COPY, Event::Signal { fence: "copy", value: v }, true);
        }
        s.note(COPY, Event::Wait { fence: "tiles", value: 7, read: 6, sent: 7, how: How::Queue }, true);
        let q = &s.queues[COPY];
        assert_eq!(q.signals, JOURNAL as u64 + 5);
        assert_eq!(q.waits, 1);
        assert_eq!(q.journal.len(), JOURNAL);
        assert!(matches!(q.last_signal, Some((Event::Signal { value, .. }, _)) if value == JOURNAL as u64 + 4));
        assert!(matches!(q.journal.back(), Some((_, Event::Wait { fence: "tiles", value: 7, .. }))));
        // Without the switch nothing is journalled, the last ones are still kept.
        let mut s = State::new();
        s.note(GRAPHICS, Event::Wait { fence: "copy", value: 3, read: 2, sent: 3, how: How::Queue }, false);
        assert!(s.queues[GRAPHICS].journal.is_empty());
        assert!(s.queues[GRAPHICS].last_wait.is_some());
    }

    #[test]
    fn the_report_says_a_wait_ahead_of_its_signal() {
        let text = say(&Event::Wait { fence: "compute", value: 9, read: 4, sent: 8, how: How::Refused });
        assert!(text.contains("AHEAD OF ITS SIGNAL"), "{text}");
        assert!(text.contains("refused"), "{text}");
        let text = say(&Event::Wait { fence: "copy", value: 9, read: 4, sent: 9, how: How::Cpu(3) });
        assert!(!text.contains("AHEAD"), "{text}");
        assert_eq!(read_as(u64::MAX), "all reached (the device is removed)");
        assert_eq!(of_host(crate::queues::COMPUTE), COMPUTE);
        assert_eq!(of_host(crate::queues::GRAPHICS), GRAPHICS);
    }
}

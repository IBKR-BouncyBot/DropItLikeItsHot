//! `LARP_MOUSE_TRACE=1`: a CSV of the mouse's path from the device to the screen, to find where the
//! camera's jitter comes from (`logs\mouse-trace-<time>.csv`, beside `bin\`). Off by default; while
//! off every call is one relaxed load.
//!
//! Rows, by `kind`:
//! - `feed`: the native camera's feed at the game's input tick: the raw input events and counts that came
//!   since the last feed, the counts fed to the game (0 when aimed in: the look turns 1:1), aimed or not.
//! - `look`: the game's look ran: the turn it made (degrees, heading and pitch) before and after the turn
//!   cap, whether the cap cut it, and the counts the 1:1 aimed path took (`direct`).
//! - `present`: a present: the time since the last one, the frames generated to each of the title's.
//!
//! What to read: ticks fed 0 counts beside ticks fed double (events and ticks beating), a smooth feed
//! but an uneven `look` turn (the game smoothing or dropping input), or an even turn but uneven
//! presents (pacing).

use std::io::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::Instant;

static ON: AtomicU32 = AtomicU32::new(2); // 2: not read yet
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
static ROWS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static WRITER: AtomicBool = AtomicBool::new(false);
static RAW_EVENTS: AtomicU64 = AtomicU64::new(0);
static RAW_X: AtomicI64 = AtomicI64::new(0);
static RAW_Y: AtomicI64 = AtomicI64::new(0);
static LAST_PRESENT_NS: AtomicU64 = AtomicU64::new(0);

/// Whether the trace is on (`LARP_MOUSE_TRACE=1`).
#[inline]
pub fn on() -> bool {
    match ON.load(Relaxed) {
        0 => false,
        1 => true,
        _ => {
            let on = std::env::var("LARP_MOUSE_TRACE").is_ok_and(|v| v.trim() == "1");
            ON.store(u32::from(on), Relaxed);
            if on {
                START.get_or_init(Instant::now);
                start_writer();
            }
            on
        }
    }
}

fn ms() -> f64 {
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

fn push(row: String) {
    let mut rows = ROWS.lock().unwrap_or_else(|e| e.into_inner());
    // A writer that stopped keeps at most a minute or so of rows.
    if rows.len() < 400_000 {
        rows.push(row);
    }
}

/// A raw input mouse event (relative counts).
#[inline]
pub fn raw(dx: i32, dy: i32) {
    if !on() {
        return;
    }
    RAW_EVENTS.fetch_add(1, Relaxed);
    RAW_X.fetch_add(i64::from(dx), Relaxed);
    RAW_Y.fetch_add(i64::from(dy), Relaxed);
}

/// The native camera's feed at the game's input tick.
#[inline]
pub fn feed(fed_dx: i32, fed_dy: i32, aimed: bool) {
    if !on() {
        return;
    }
    let ev = RAW_EVENTS.swap(0, Relaxed);
    let (rx, ry) = (RAW_X.swap(0, Relaxed), RAW_Y.swap(0, Relaxed));
    push(format!("{:.3},feed,{ev},{rx},{ry},{fed_dx},{fed_dy},{},,,,,,,,,", ms(), u8::from(aimed)));
}

/// The game's look ran: its turn (radians) before and after the cap, and the 1:1 aimed counts.
#[inline]
pub fn look(before: (f32, f32), after: (f32, f32), capped: bool, direct: Option<(i32, i32)>) {
    if !on() {
        return;
    }
    let (ddx, ddy) = direct.unwrap_or((0, 0));
    push(format!(
        "{:.3},look,,,,,,{},{:.4},{:.4},{:.4},{:.4},{},{ddx},{ddy},,",
        ms(),
        u8::from(direct.is_some()),
        before.0.to_degrees(),
        before.1.to_degrees(),
        after.0.to_degrees(),
        after.1.to_degrees(),
        u8::from(capped),
    ));
}

/// A present.
#[inline]
pub fn present() {
    if !on() {
        return;
    }
    let now = START.get_or_init(Instant::now).elapsed().as_nanos() as u64;
    let last = LAST_PRESENT_NS.swap(now, Relaxed);
    let gap = if last == 0 { 0.0 } else { (now - last) as f64 / 1e6 };
    push(format!("{:.3},present,,,,,,,,,,,,,,{gap:.3},{}", now as f64 / 1e6, crate::dlssfg::generated_each()));
}

fn start_writer() {
    if WRITER.swap(true, Relaxed) {
        return;
    }
    let dir = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().and_then(|b| b.parent()).map(|r| r.join("logs")))
        .unwrap_or_else(|| std::path::PathBuf::from("logs"));
    let _ = std::fs::create_dir_all(&dir);
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let path = dir.join(format!("mouse-trace-{stamp}.csv"));
    let _ = std::thread::Builder::new().name("larp-mouse-trace".into()).spawn(move || {
        let Ok(file) = std::fs::File::create(&path) else {
            tracing::warn!(path = %path.display(), "mouse trace (LARP_MOUSE_TRACE=1): the file could not be made");
            return;
        };
        tracing::info!(path = %path.display(), "mouse trace (LARP_MOUSE_TRACE=1): writing the mouse's path a row an event");
        let mut out = std::io::BufWriter::new(file);
        let _ = writeln!(
            out,
            "t_ms,kind,raw_events,raw_dx,raw_dy,fed_dx,fed_dy,aimed,turn_h_deg,turn_p_deg,out_h_deg,out_p_deg,cut,direct_dx,direct_dy,present_gap_ms,generated_each"
        );
        loop {
            std::thread::sleep(std::time::Duration::from_millis(500));
            let rows = std::mem::take(&mut *ROWS.lock().unwrap_or_else(|e| e.into_inner()));
            for r in rows {
                let _ = writeln!(out, "{r}");
            }
            let _ = out.flush();
        }
    });
}

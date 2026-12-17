//! The card stamp (`LARP_CARD_STAMP`, off by default): the card's time
//! (`crate::cardzones`' timestamps) as totals by kind of work and by pass,
//! and as rows, in lines made to be compared between two runs: the same
//! keys in every run, one set of lines per report of the frame meter (5 s).
//!
//! `LARP_CARD_STAMP=1` (or `pass`): a timestamp where the draws change
//! their set of targets, where dispatches change program, and around the
//! layer's own work. A row is a pass, a compute program or a kind of the
//! layer's work. The cheap level, for a bench.
//!
//! `LARP_CARD_STAMP=2` (or `rows`): also a timestamp wherever the draws
//! change pipeline, and at the title's own copies, barriers, clears and
//! resolves (as `LARP_CARD_TIMES` marks them). A row is a pipeline in a
//! pass. Costs as `LARP_CARD_TIMES`' marks do; compare only with a run of
//! the same level.
//!
//! A pass is the title's named render phase where the layer knows it
//! (profiler builds), else the set of targets the draws go to (the first
//! target's size, the colour formats, the depth format: `draws @ 1707x960
//! f10,f28 d40`). Passes with the same targets are one pass.
//!
//! The lines (target `larp_gpu::cardstamp`, kept by the minimal log), all
//! tab-separated, `<n>` the window's number from 1:
//!
//! - `cardstamp window <n> v1 <level> <seconds> <frames> <ms a frame>
//!   <draws a frame> <timed ms a frame> <between lists ms a frame> <marks
//!   not taken a frame>`
//! - `cardstamp kind <n> <ms a frame> <stretches a frame> <calls a frame>
//!   <kind>`
//! - `cardstamp pass <n> <ms a frame> <stretches a frame> <calls a frame>
//!   <pass>`
//! - `cardstamp row <n> <ms a frame> <stretches a frame> <calls a frame>
//!   <kind> <pass> <name>`: the rows of [`ROW_MIN_MS`] or more, at most
//!   [`ROWS`]; the kind and pass totals hold every row. Calls are the
//!   draws, dispatches and other marked calls of the stretches: a row's
//!   time is compared at the same calls, not as it stands (two runs of one
//!   build differ by what their windows saw).
//! - `cardstamp copy <n> <key>=<value> ...`: what the CPU copied a frame, by
//!   path ([`COPY_KEYS`]).
//!
//! `xcl-harness`-side tools read them (docs/dev/MEASURE.md).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// The stamp's level: 0 off, 1 passes, 2 rows.
pub(crate) fn level() -> u8 {
    static LEVEL: OnceLock<u8> = OnceLock::new();
    *LEVEL.get_or_init(|| level_of(dilih_core::env::var("LARP_CARD_STAMP").ok().as_deref()))
}

/// [`level`] of the switch's text.
fn level_of(value: Option<&str>) -> u8 {
    match value.map(str::trim) {
        Some("1" | "pass") => 1,
        Some("2" | "rows") => 2,
        _ => 0,
    }
}

/// Whether the stamp is on.
#[inline(always)]
pub(crate) fn on() -> bool {
    level() != 0
}

/// Rows lighter than this, in ms a frame, are in the totals only.
const ROW_MIN_MS: f64 = 0.005;

/// The most rows a window logs.
const ROWS: usize = 600;

/// The kind of work a stretch's name says it is. The kinds are the stamp's
/// keys: a name that changes kind breaks comparisons with older runs.
pub(crate) fn kind(name: &str) -> &'static str {
    let layer = |prefixes: &[&str]| prefixes.iter().any(|p| name.starts_with(p));
    if name.starts_with("draws") {
        "draw"
    } else if name.starts_with("dispatches") {
        if name.contains("[traces]") { "dispatch, traces rays" } else { "dispatch" }
    } else if layer(&["layer: ray-tracing", "layer: position copies for the builds"]) {
        "rt build"
    } else if layer(&["layer: upscaler", "layer: DLSS", "layer: CAS", "layer: NIS", "layer: luma sharpening"]) {
        "upscaler"
    } else if name.starts_with("title: barriers") {
        "barrier"
    } else if name.starts_with("title: clear") {
        "clear"
    } else if name.starts_with("title: ") || name.starts_with("copies and clears") {
        "copy"
    } else if name.starts_with("list start") {
        "list start"
    } else if name.starts_with("layer: ") {
        if ["copies", "copy", "uploads", "bytes up"].iter().any(|w| name.contains(w)) { "layer copy" } else { "layer other" }
    } else {
        "other"
    }
}

/// One stretch name's time in a pass since the last window.
#[derive(Default, Clone, Copy)]
struct Time {
    ticks: u64,
    stretches: u64,
    calls: u64,
}

/// A queue's stretches since the last window, by pass (by the address of
/// its name: a pass's name is one string for the run) and name.
#[derive(Default)]
pub(crate) struct Table {
    passes: Vec<(Option<&'static str>, HashMap<String, Time>)>,
}

impl Table {
    /// A stretch of `ticks` and `calls` marked calls named `name` in `pass`
    /// (`None`: no named pass).
    pub(crate) fn add(&mut self, pass: Option<&'static str>, name: &str, ticks: u64, calls: u32) {
        let same = |a: Option<&str>, b: Option<&str>| a.map(str::as_ptr) == b.map(str::as_ptr);
        let at = match self.passes.iter().position(|(p, _)| same(*p, pass)) {
            Some(at) => at,
            None => {
                self.passes.push((pass, HashMap::new()));
                self.passes.len() - 1
            }
        };
        let names = &mut self.passes[at].1;
        let time = match names.get_mut(name) {
            Some(time) => time,
            None => names.entry(name.to_owned()).or_default(),
        };
        time.ticks += ticks;
        time.stretches += 1;
        time.calls += u64::from(calls);
    }

    /// The table's rows per frame over `frames`, ticks in milliseconds by
    /// `ms`, their names tagged `tag` (the queue), and the table emptied.
    fn rows(&mut self, tag: &str, frames: f64, ms: impl Fn(u64) -> f64) -> Vec<Row> {
        let mut rows = Vec::new();
        for (pass, names) in self.passes.drain(..) {
            for (name, time) in names {
                let kind = kind(&name);
                // Work in no named pass: dispatches are a pass by queue, the rest by kind.
                let pass = pass.map_or_else(|| format!("({kind}){tag}"), str::to_owned);
                rows.push(Row {
                    kind,
                    pass,
                    name: format!("{name}{tag}"),
                    ms: ms(time.ticks) / frames,
                    stretches: time.stretches as f64 / frames,
                    calls: time.calls as f64 / frames,
                });
            }
        }
        rows
    }
}

/// A row of a window: a name's time in a pass, per frame.
struct Row {
    kind: &'static str,
    pass: String,
    name: String,
    ms: f64,
    stretches: f64,
    calls: f64,
}

/// A window's facts for its first line.
struct Window {
    n: u64,
    level: u8,
    secs: f64,
    frames: f64,
    draws: f64,
    between: f64,
    full: f64,
}

/// A window's lines ([module](self)): the window, the kinds, the passes
/// and the rows, each sorted by key so that two runs' lines line up.
fn lines(w: &Window, rows: &mut Vec<Row>) -> Vec<String> {
    // Rows of one key on both queues' tables or under two phases' addresses: one row.
    rows.sort_by(|a, b| (&a.pass, &a.name).cmp(&(&b.pass, &b.name)));
    rows.dedup_by(|b, a| {
        let same = a.pass == b.pass && a.name == b.name;
        if same {
            (a.ms, a.stretches, a.calls) = (a.ms + b.ms, a.stretches + b.stretches, a.calls + b.calls);
        }
        same
    });
    let total = |key: fn(&Row) -> &str| {
        let mut sums: Vec<(&str, f64, f64, f64)> = Vec::new();
        for r in rows.iter() {
            match sums.iter_mut().find(|s| s.0 == key(r)) {
                Some(s) => (s.1, s.2, s.3) = (s.1 + r.ms, s.2 + r.stretches, s.3 + r.calls),
                None => sums.push((key(r), r.ms, r.stretches, r.calls)),
            }
        }
        sums.sort_by(|a, b| a.0.cmp(b.0));
        sums.into_iter().map(|(k, ms, n, calls)| format!("{ms:.4}\t{n:.2}\t{calls:.2}\t{k}")).collect::<Vec<_>>()
    };
    let (kinds, passes) = (total(|r| r.kind), total(|r| r.pass.as_str()));
    let timed: f64 = rows.iter().map(|r| r.ms).sum();
    let n = w.n;
    let mut out = vec![format!(
        "cardstamp window\t{n}\tv1\t{}\t{:.2}\t{:.0}\t{:.3}\t{:.0}\t{timed:.4}\t{:.4}\t{:.2}",
        ["off", "pass", "rows"][usize::from(w.level.min(2))],
        w.secs,
        w.frames,
        w.secs * 1e3 / w.frames.max(1.0),
        w.draws,
        w.between,
        w.full,
    )];
    out.extend(kinds.into_iter().map(|l| format!("cardstamp kind\t{n}\t{l}")));
    out.extend(passes.into_iter().map(|l| format!("cardstamp pass\t{n}\t{l}")));
    let mut heavy: Vec<&Row> = rows.iter().filter(|r| r.ms >= ROW_MIN_MS).collect();
    if heavy.len() > ROWS {
        heavy.sort_by(|a, b| b.ms.total_cmp(&a.ms));
        heavy.truncate(ROWS);
        heavy.sort_by(|a, b| (&a.pass, &a.name).cmp(&(&b.pass, &b.name)));
    }
    out.extend(
        heavy.iter().map(|r| format!("cardstamp row\t{n}\t{:.4}\t{:.2}\t{:.2}\t{}\t{}\t{}", r.ms, r.stretches, r.calls, r.kind, r.pass, r.name)),
    );
    out
}

/// The tables of the two host queues.
static TABLES: [Mutex<Table>; 2] = [const { Mutex::new(Table { passes: Vec::new() }) }; 2];

/// Host queue `queue`'s table, to add a landed list's stretches to.
pub(crate) fn table(queue: usize) -> std::sync::MutexGuard<'static, Table> {
    TABLES[queue].lock().unwrap_or_else(|e| e.into_inner())
}

/// The name of a set of targets as a pass, kept for the run: `text` is
/// asked for the first time `key` (the targets' addresses) is seen.
/// shortcut: a texture made again at an address in another size or format
/// keeps the old pass name until the table is full and emptied; key by the
/// textures' own ids if a pass is ever seen under a wrong size.
pub(crate) fn pass(key: u64, text: impl FnOnce() -> String) -> &'static str {
    thread_local! {
        static LAST: std::cell::Cell<(u64, &'static str)> = const { std::cell::Cell::new((0, "")) };
    }
    let last = LAST.get();
    if last.0 == key && !last.1.is_empty() {
        return last.1;
    }
    static BY_KEY: Mutex<Option<HashMap<u64, &'static str>>> = Mutex::new(None);
    // The names live for the run: one per distinct text, however many keys.
    static NAMES: Mutex<Option<HashMap<String, &'static str>>> = Mutex::new(None);
    let mut by_key = BY_KEY.lock().unwrap_or_else(|e| e.into_inner());
    let by_key = by_key.get_or_insert_with(Default::default);
    if by_key.len() >= 1 << 16 {
        by_key.clear();
    }
    let name = *by_key.entry(key).or_insert_with(|| {
        let text = format!("draws @ {}", text());
        let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
        let names = names.get_or_insert_with(Default::default);
        match names.get(&text) {
            Some(name) => name,
            None => {
                let name: &'static str = Box::leak(text.clone().into_boxed_str());
                names.insert(text, name);
                name
            }
        }
    });
    LAST.set((key, name));
    name
}

/// What the CPU copied, by path, since the last window ([`copied`]), in the
/// order of [`COPY_KEYS`].
static COPIED: [AtomicU64; COPY_KEYS.len()] = [const { AtomicU64::new(0) }; COPY_KEYS.len()];

/// The copy line's keys. `_n` a count a frame, `_mb` megabytes a frame,
/// `_ms` CPU milliseconds a frame.
const COPY_KEYS: [&str; 20] = [
    "title_memory_ms",
    "title_memory_mb",
    "copy_back_ms",
    "copy_back_mb",
    "heap_in_place_n",
    "heap_in_place_mb",
    "heap_queued_n",
    "heap_queued_mb",
    "objects_in_place_n",
    "objects_in_place_mb",
    "objects_queued_n",
    "objects_queued_mb",
    "taken_queued_n",
    "taken_queued_mb",
    "pieces_queued_n",
    "pieces_queued_mb",
    "copy_queue_lists_n",
    "copy_queue_signals_n",
    "graphics_queue_copies_n",
    "graphics_queue_copies_mb",
];

/// Where a path's first value is in [`COPY_KEYS`]: the submissions' copies
/// of title memory (microseconds, bytes), the copies back (microseconds,
/// bytes); then counts and bytes: the fed heap in place and queued, buffer
/// objects in place and queued, taken buffers, pieces; the copy queue's
/// lists and fence signals; copies on the graphics queue.
pub(crate) const TITLE_MEMORY: usize = 0;
pub(crate) const COPY_BACK: usize = 2;
pub(crate) const HEAP_IN_PLACE: usize = 4;
pub(crate) const HEAP_QUEUED: usize = 6;
pub(crate) const OBJECTS_IN_PLACE: usize = 8;
pub(crate) const OBJECTS_QUEUED: usize = 10;
pub(crate) const TAKEN_QUEUED: usize = 12;
pub(crate) const PIECES_QUEUED: usize = 14;
pub(crate) const COPY_QUEUE_LISTS: usize = 16;
pub(crate) const COPY_QUEUE_SIGNALS: usize = 17;
pub(crate) const GRAPHICS_QUEUE_COPIES: usize = 18;

/// With the stamp on: `a` and `b` more of the path at `at` and `at + 1`.
#[inline]
pub(crate) fn copied(at: usize, a: u64, b: u64) {
    if on() {
        COPIED[at].fetch_add(a, Relaxed);
        COPIED[at + 1].fetch_add(b, Relaxed);
    }
}

/// With the stamp on: `n` more of the single count at `at`.
#[inline]
pub(crate) fn counted(at: usize, n: u64) {
    if on() {
        COPIED[at].fetch_add(n, Relaxed);
    }
}

/// The copy line of `values` (as [`COPIED`]) over `frames`.
fn copy_line(n: u64, values: &[u64; COPY_KEYS.len()], frames: f64) -> String {
    let mut line = format!("cardstamp copy\t{n}");
    for (key, &v) in COPY_KEYS.iter().zip(values) {
        let per_frame = v as f64 / frames;
        let value = if key.ends_with("_ms") {
            per_frame / 1e3
        } else if key.ends_with("_mb") {
            per_frame / 1e6
        } else {
            per_frame
        };
        line += &format!("\t{key}={value:.4}");
    }
    line
}

/// At a report of the card's time with the stamp on: the window's lines.
/// `tables`: per host queue, what a tick of its clock is in milliseconds
/// (`None`: the queue's clock is not known, its table is dropped).
/// `frames` since the last report, `between` the ms a frame between lists
/// on both queues, `full` the marks a frame lists were too full to take.
pub(crate) fn report(hz: [Option<u64>; 2], frames: f64, between: f64, full: f64) {
    static LAST: Mutex<Option<(Instant, u64, u64)>> = Mutex::new(None);
    let (now, drawn) = (Instant::now(), crate::draw::drawn());
    let before = {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let n = last.map_or(0, |l| l.2 + 1);
        last.replace((now, drawn, n))
    };
    let mut rows = Vec::new();
    for (queue, hz) in hz.into_iter().enumerate() {
        let mut table = std::mem::take(&mut *table(queue));
        if let Some(hz) = hz {
            rows.extend(table.rows(["", " (compute queue)"][queue], frames, |ticks| ticks as f64 * 1e3 / hz as f64));
        }
    }
    let copies: [u64; COPY_KEYS.len()] = std::array::from_fn(|i| COPIED[i].swap(0, Relaxed));
    // The first report has no window behind it: what it holds is since the start.
    let Some((then, drawn_then, n)) = before else {
        return;
    };
    let n = n + 1;
    let window = Window {
        n,
        level: level(),
        secs: now.duration_since(then).as_secs_f64(),
        frames,
        draws: drawn.saturating_sub(drawn_then) as f64 / frames,
        between,
        full,
    };
    for line in lines(&window, &mut rows) {
        tracing::info!("{line}");
    }
    tracing::info!("{}", copy_line(n, &copies, frames));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        assert_eq!([None, Some("0"), Some(""), Some("yes")].map(level_of), [0; 4]);
        assert_eq!([Some("1"), Some("pass"), Some(" 2 "), Some("rows")].map(level_of), [1, 1, 2, 2]);
    }

    #[test]
    fn kinds_by_name() {
        for (name, k) in [
            ("draws: mesh a + pixel b", "draw"),
            ("draws @ 1707x960 f10 d40", "draw"),
            ("dispatches: compute a", "dispatch"),
            ("dispatches: compute a [traces]", "dispatch, traces rays"),
            ("layer: ray-tracing structure builds: top levels", "rt build"),
            ("layer: position copies for the builds", "rt build"),
            ("layer: upscaler (DLSS)", "upscaler"),
            ("layer: DLSS (Ray Reconstruction's guides and the evaluation)", "upscaler"),
            ("title: barriers (enhanced)", "barrier"),
            ("title: clear depth", "clear"),
            ("title: copy texture region", "copy"),
            ("title: resolve queries", "copy"),
            ("list start, before a draw or dispatch", "list start"),
            ("layer: texture uploads", "layer copy"),
            ("layer: the present's copy", "layer copy"),
            ("layer: preludes", "layer other"),
            ("layer: depth textures and their twins", "layer other"),
            ("something", "other"),
        ] {
            assert_eq!(kind(name), k, "{name}");
        }
    }

    #[test]
    fn window_lines_total_by_kind_and_pass() {
        let (gbuffer, shadow): (&'static str, &'static str) = ("draws @ 100x50 f10 d40", "draws @ 64x64 d40");
        let mut table = Table::default();
        // 10 frames; a tick is 0.01 ms.
        table.add(Some(gbuffer), "draws: mesh a + pixel b", 3000, 30);
        table.add(Some(gbuffer), "draws: mesh a + pixel b", 1000, 10);
        table.add(Some(gbuffer), "draws: mesh c + pixel d", 2000, 5);
        table.add(Some(shadow), "draws: mesh a + pixel b", 500, 5);
        table.add(None, "dispatches: compute e", 4000, 1);
        table.add(None, "title: barriers", 100, 2);
        // Too light for a row; in the totals all the same.
        table.add(None, "layer: preludes", 1, 1);
        let mut rows = table.rows("", 10.0, |t| t as f64 * 0.01);
        let mut compute = Table::default();
        compute.add(None, "dispatches: compute e", 1000, 1);
        rows.extend(compute.rows(" (compute queue)", 10.0, |t| t as f64 * 0.01));
        let w = Window { n: 3, level: 2, secs: 0.5, frames: 10.0, draws: 7000.0, between: 1.25, full: 0.0 };
        let out = lines(&w, &mut rows);
        assert_eq!(out[0], "cardstamp window\t3\tv1\trows\t0.50\t10\t50.000\t7000\t11.6010\t1.2500\t0.00");
        let of = |what: &str| -> Vec<&str> { out.iter().filter(|l| l.starts_with(what)).map(|l| &l[what.len()..]).collect() };
        assert_eq!(
            of("cardstamp kind\t3\t"),
[
                "0.1000\t0.10\t0.20\tbarrier",
                "5.0000\t0.20\t0.20\tdispatch",
                "6.5000\t0.40\t5.00\tdraw",
                "0.0010\t0.10\t0.10\tlayer other"
            ]
        );
        assert_eq!(
            of("cardstamp pass\t3\t"),
            [
                "0.1000\t0.10\t0.20\t(barrier)",
                "4.0000\t0.10\t0.10\t(dispatch)",
                "1.0000\t0.10\t0.10\t(dispatch) (compute queue)",
                "0.0010\t0.10\t0.10\t(layer other)",
                "6.0000\t0.30\t4.50\tdraws @ 100x50 f10 d40",
                "0.5000\t0.10\t0.50\tdraws @ 64x64 d40",
            ]
        );
        let rows = of("cardstamp row\t3\t");
        assert_eq!(rows.len(), 6, "{rows:?}");
        assert!(rows.contains(&"4.0000\t0.20\t4.00\tdraw\tdraws @ 100x50 f10 d40\tdraws: mesh a + pixel b"), "{rows:?}");
        assert!(rows.contains(&"0.5000\t0.10\t0.50\tdraw\tdraws @ 64x64 d40\tdraws: mesh a + pixel b"), "{rows:?}");
        assert!(rows.contains(&"1.0000\t0.10\t0.10\tdispatch\t(dispatch) (compute queue)\tdispatches: compute e (compute queue)"));
        // The table was emptied.
        assert!(table.rows("", 1.0, |t| t as f64).is_empty());
    }

    #[test]
    fn rows_are_capped_and_totals_are_not() {
        let mut table = Table::default();
        let names: Vec<String> = (0..ROWS + 7).map(|i| format!("dispatches: compute {i:04}")).collect();
        for name in &names {
            table.add(None, name, 100, 1);
        }
        let mut rows = table.rows("", 1.0, |t| t as f64 * 0.01);
        let w = Window { n: 1, level: 1, secs: 1.0, frames: 1.0, draws: 0.0, between: 0.0, full: 0.0 };
        let out = lines(&w, &mut rows);
        assert_eq!(out.iter().filter(|l| l.starts_with("cardstamp row")).count(), ROWS);
        assert!(out.contains(&format!("cardstamp kind\t1\t{:.4}\t{n:.2}\t{n:.2}\tdispatch", (ROWS + 7) as f64, n = (ROWS + 7) as f64)));
    }

    #[test]
    fn pass_names_are_one_string_per_text() {
        let a = pass(0x1000, || "8x8 f10".to_owned());
        let b = pass(0x2000, || "8x8 f10".to_owned());
        assert_eq!(a, "draws @ 8x8 f10");
        assert!(std::ptr::eq(a, b));
        // Known keys do not ask for the text again.
        assert!(std::ptr::eq(pass(0x1000, || unreachable!()), a));
    }

    #[test]
    fn copy_line_scales_by_unit() {
        let mut values = [0u64; COPY_KEYS.len()];
        (values[TITLE_MEMORY], values[TITLE_MEMORY + 1]) = (20_000, 30_000_000);
        (values[HEAP_IN_PLACE], values[HEAP_IN_PLACE + 1]) = (50, 5_000_000);
        values[COPY_QUEUE_LISTS] = 20;
        let line = copy_line(4, &values, 10.0);
        assert!(line.starts_with("cardstamp copy\t4\ttitle_memory_ms=2.0000\ttitle_memory_mb=3.0000\t"), "{line}");
        assert!(line.contains("\theap_in_place_n=5.0000\theap_in_place_mb=0.5000\t"), "{line}");
        assert!(line.contains("\tcopy_queue_lists_n=2.0000\t"), "{line}");
        assert_eq!(line.split('\t').count(), 2 + COPY_KEYS.len());
    }
}

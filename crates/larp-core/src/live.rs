//! Live switches: performance switches a bench flips while the game runs.
//!
//! `LARP_LIVE_FILE=<path>` (unset: nothing here runs, and every switch reads
//! its environment as before) names a file of lines `LARP_NAME=value`. A
//! thread of its own ([`start`]) reads the file again every second; what it
//! finds takes effect at the next frame boundary ([`frame`], the present),
//! so a bench can run one arm, then another, then the first again, without
//! a restart. A switch the file does not name reads its environment (or its
//! default) again. Blank lines and lines starting `#` are skipped.
//!
//! Each change says one line, `live switch: LARP_LOCK_TRIMS 0 -> 1 at
//! 2026-12-11T10:00:00.000Z` (target `larp_core::live`), which a bench's
//! grader cuts its run at. A value that falls back to the environment is
//! marked `(env)`.
//!
//! Only the switches in [`ALL`] are live: each is safe to flip at a frame
//! boundary (docs/SWITCHES.md, "Live switches", says why the others are
//! not). A reading function asks its [`Switch`] first ([`Switch::get`], one
//! atomic load, no lock and no allocation) and reads its environment only
//! when the file does not name it.
//!
//! `LARP_LIVE_TIME_RESET=1` (read once at start; off by default) also counts
//! each new text of the file (an arm flip: the bench writes `# arm B
//! (segment 3)` and the arm's lines), in force at the same frame as the
//! switches ([`flips`]); the game's clock hook ([`ClockReset`]) reads the
//! clock at the first flip and sets it back to that time at every later one,
//! so the lighting does not drift between arms.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Not named by the file: the switch's own environment or default.
const UNSET: i64 = i64::MIN;

/// How often the file is read.
const EVERY: Duration = Duration::from_secs(1);

/// The variable naming the file.
pub const FILE_VAR: &str = "LARP_LIVE_FILE";

/// One live switch: its name, how its values read, its default, and the
/// value the file gives it (in force, and waiting for the next frame).
pub struct Switch {
    name: &'static str,
    parse: fn(&str) -> Option<i64>,
    default: i64,
    /// The file's value in force ([`UNSET`]: none).
    value: AtomicI64,
    /// The file's value as last read, in force from the next [`frame`].
    pending: AtomicI64,
}

impl Switch {
    /// An on/off switch, off by default.
    pub const fn off(name: &'static str) -> Self {
        Self::new(name, 0, word)
    }

    /// An on/off switch, on by default.
    pub const fn on(name: &'static str) -> Self {
        Self::new(name, 1, word)
    }

    /// A switch whose values `parse` reads (`None`: not a value it takes).
    pub const fn new(name: &'static str, default: i64, parse: fn(&str) -> Option<i64>) -> Self {
        Switch {
            name,
            parse,
            default,
            value: AtomicI64::new(UNSET),
            pending: AtomicI64::new(UNSET),
        }
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    /// The file's value in force, `None` when the file does not name the
    /// switch (or there is no file).
    #[inline]
    pub fn get(&self) -> Option<i64> {
        let v = self.value.load(Ordering::Relaxed);
        (v != UNSET).then_some(v)
    }

    /// Whether the switch is on: the file's value (anything but 0), else
    /// `fallback` (the switch's own reading of its environment).
    #[inline]
    pub fn on_or(&self, fallback: impl FnOnce() -> bool) -> bool {
        match self.get() {
            Some(v) => v != 0,
            None => fallback(),
        }
    }

    /// The value its environment gives it, as this table reads values (for
    /// the change lines).
    fn env_value(&self) -> i64 {
        dilih_core::env::var(self.name)
            .ok()
            .and_then(|v| (self.parse)(&v))
            .unwrap_or(self.default)
    }
}

/// An on/off word ([`crate::switch`]'s): 1 or 0.
pub fn word(value: &str) -> Option<i64> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(1),
        "" | "0" | "off" | "false" | "no" => Some(0),
        _ => None,
    }
}

/// `LARP_TEX_EARLY`'s values: `guarded` or `2` is 2, else an on/off word.
pub fn tex_early(value: &str) -> Option<i64> {
    match value.trim().to_ascii_lowercase().as_str() {
        "guarded" | "2" => Some(2),
        other => word(other),
    }
}

pub static LOCK_TRIMS: Switch = Switch::off("LARP_LOCK_TRIMS");
pub static FENCE_WAITONADDRESS: Switch = Switch::off("LARP_FENCE_WAITONADDRESS");
pub static MIPS_SEND_FAST: Switch = Switch::off("LARP_MIPS_SEND_FAST");
pub static MIP_TRIM_FRAME: Switch = Switch::off("LARP_MIP_TRIM_FRAME");
pub static CARD_DIRTY_LOCKFREE: Switch = Switch::off("LARP_CARD_DIRTY_LOCKFREE");
pub static DESC_SWEEP_OUTSIDE: Switch = Switch::off("LARP_DESC_SWEEP_OUTSIDE");
pub static PRESENT_FAST: Switch = Switch::on("LARP_PRESENT_FAST");
pub static MERGE_RETRY: Switch = Switch::off("LARP_MERGE_RETRY");
pub static HEAP_PASS_STAMP_AFTER: Switch = Switch::off("LARP_HEAP_PASS_STAMP_AFTER");
pub static RT_UPDATE_CHECK: Switch = Switch::off("LARP_RT_UPDATE_CHECK");
pub static RT_UPDATE_NO_SIZE: Switch = Switch::off("LARP_RT_UPDATE_NO_SIZE");
pub static UPLOAD_POOL: Switch = Switch::on("LARP_UPLOAD_POOL");
pub static INDIRECT_SPLIT: Switch = Switch::on("LARP_INDIRECT_SPLIT");
pub static COPYAHEAD_RW: Switch = Switch::on("LARP_COPYAHEAD_RW");
pub static TEX_AHEAD: Switch = Switch::on("LARP_TEX_AHEAD");
pub static TEX_EARLY: Switch = Switch::new("LARP_TEX_EARLY", 0, tex_early);
pub static MIP_RETIRE_ONCE: Switch = Switch::off("LARP_MIP_RETIRE_ONCE");
pub static FG_COPIES_FREE_ONLY: Switch = Switch::off("LARP_FG_COPIES_FREE_ONLY");
pub static PIPELINE_WAIT_BOOST: Switch = Switch::off("LARP_PIPELINE_WAIT_BOOST");
pub static NATIVE_DRAWS_LIVE: Switch = Switch::on("LARP_NATIVE_DRAWS_LIVE");
pub static TABLE_WORDS_LIVE: Switch = Switch::on("LARP_TABLE_WORDS_LIVE");
pub static MESH_FOLD_LIVE: Switch = Switch::on("LARP_MESH_FOLD_LIVE");
pub static TILED_CB_LOCAL_LIVE: Switch = Switch::on("LARP_TILED_CB_LOCAL_LIVE");
pub static OPT_SKIP_UNTOUCHED_LISTS: Switch = Switch::on("LARP_OPT_SKIP_UNTOUCHED_LISTS");
pub static LMB_PASSES_LIVE: Switch = Switch::on("LARP_LMB_PASSES_LIVE");
pub static OWN_DENOISER_LIVE: Switch = Switch::on("LARP_OWN_DENOISER_LIVE");

/// Every live switch.
pub static ALL: &[&Switch] = &[
    &LOCK_TRIMS,
    &FENCE_WAITONADDRESS,
    &MIPS_SEND_FAST,
    &MIP_TRIM_FRAME,
    &CARD_DIRTY_LOCKFREE,
    &DESC_SWEEP_OUTSIDE,
    &PRESENT_FAST,
    &MERGE_RETRY,
    &HEAP_PASS_STAMP_AFTER,
    &RT_UPDATE_CHECK,
    &RT_UPDATE_NO_SIZE,
    &UPLOAD_POOL,
    &INDIRECT_SPLIT,
    &COPYAHEAD_RW,
    &TEX_AHEAD,
    &TEX_EARLY,
    &MIP_RETIRE_ONCE,
    &FG_COPIES_FREE_ONLY,
    &PIPELINE_WAIT_BOOST,
    &NATIVE_DRAWS_LIVE,
    &TABLE_WORDS_LIVE,
    &MESH_FOLD_LIVE,
    &TILED_CB_LOCAL_LIVE,
    &OPT_SKIP_UNTOUCHED_LISTS,
    &LMB_PASSES_LIVE,
    &OWN_DENOISER_LIVE,
];

/// The file was read with a change not yet in force.
static DIRTY: AtomicBool = AtomicBool::new(false);
/// One [`apply`] at a time (the present and, with no presents, the reader).
static APPLYING: Mutex<()> = Mutex::new(());
/// New texts of the file read (with [`time_reset`] on), and those in force.
static FLIPS_READ: AtomicU32 = AtomicU32::new(0);
static FLIPS: AtomicU32 = AtomicU32::new(0);

/// The variable of the clock reset at each arm flip.
pub const TIME_RESET_VAR: &str = "LARP_LIVE_TIME_RESET";

/// `LARP_LIVE_TIME_RESET=1` (read once; off by default): the game's clock is
/// set back to the session's start time at every arm flip ([`ClockReset`]).
pub fn time_reset() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on(TIME_RESET_VAR))
}

/// Arm flips in force: new texts of the live file put in force at a frame
/// (0 with [`time_reset`] off or no file).
pub fn flips() -> u32 {
    FLIPS.load(Ordering::Acquire)
}

/// The game's clock (hour, minute, second).
pub type Clock = (u32, u32, u32);

/// What [`ClockReset::step`] found to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockStep {
    /// No new flip, or the reset is off.
    Nothing,
    /// The first flip: the session's start time, read now.
    Captured(Clock),
    /// A later flip: set the clock to the start time.
    Reset(Clock),
    /// A flip, but the clock could not be read (not captured yet).
    Unreadable,
}

/// The clock reset at each arm flip: the clock read at the first flip seen
/// is the session's start; every later flip sets it back to that.
#[derive(Debug, Default)]
pub struct ClockReset {
    seen: u32,
    start: Option<Clock>,
}

impl ClockReset {
    pub const fn new() -> Self {
        ClockReset { seen: 0, start: None }
    }

    /// Once a game frame: `on` the switch, `flips` [`flips`], `clock` the
    /// game's clock now (`None`: not readable).
    pub fn step(&mut self, on: bool, flips: u32, clock: Option<Clock>) -> ClockStep {
        if !on || flips == self.seen {
            return ClockStep::Nothing;
        }
        self.seen = flips;
        match (self.start, clock) {
            (Some(start), _) => ClockStep::Reset(start),
            (None, Some(now)) => {
                self.start = Some(now);
                ClockStep::Captured(now)
            }
            (None, None) => ClockStep::Unreadable,
        }
    }
}

/// Whether a live file is set (`LARP_LIVE_FILE`): what must be set up at
/// start for a switch to flip later (a detour) is set up then.
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| dilih_core::env::var_os(FILE_VAR).is_some_and(|v| !v.is_empty()))
}

/// The switches that pick between a pipeline and its twin ([`twins`]).
static TWINNED: &[&Switch] = &[&NATIVE_DRAWS_LIVE, &TABLE_WORDS_LIVE, &MESH_FOLD_LIVE, &TILED_CB_LOCAL_LIVE, &LMB_PASSES_LIVE];

/// Whether the twins `switch` picks (`LARP_NATIVE_DRAWS_LIVE`, `LARP_TABLE_WORDS_LIVE`,
/// `LARP_MESH_FOLD_LIVE`, `LARP_TILED_CB_LOCAL_LIVE`, `LARP_LMB_PASSES_LIVE`) are made in this process, the game or a precompile: only when
/// something can run them ([`twins_for`]). Without them a program is translated once and its
/// pipeline made once, in the form in force, and every bind takes that one. The live file is
/// read once for this, at the first ask.
pub fn twins(switch: &Switch) -> bool {
    static TEXT: OnceLock<Option<String>> = OnceLock::new();
    let text = TEXT.get_or_init(|| {
        let path = dilih_core::env::var_os(FILE_VAR).filter(|v| !v.is_empty())?;
        std::fs::read_to_string(path).ok()
    });
    twins_for(switch, dilih_core::env::var(switch.name).ok().as_deref(), text.as_deref())
}

/// [`twins`]' rule: the switch is set in the environment to a value it takes (`0`: binds run
/// the twins; `1`: they are there for a live file to flip to), or the live file's text at
/// start (`file`; `None`: no file) names it. A live file that names it only later flips
/// nothing: a bench sets the switch in the environment too, for the run and its precompile.
pub fn twins_for(switch: &Switch, env: Option<&str>, file: Option<&str>) -> bool {
    let named = |line: &str| {
        let name = line.trim().trim_start_matches('\u{feff}').split_once('=').map(|(name, _)| name.trim());
        name.is_some_and(|n| n == switch.name || n.strip_prefix("DILIH_").is_some_and(|id| switch.name.strip_prefix("LARP_") == Some(id)))
    };
    env.is_some_and(|v| !v.trim().is_empty() && (switch.parse)(v).is_some()) || file.is_some_and(|text| text.lines().any(named))
}

/// Starts the reader of `LARP_LIVE_FILE`, if set (once; later calls do
/// nothing).
pub fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        let Some(path) = dilih_core::env::var_os(FILE_VAR).filter(|v| !v.is_empty()) else {
            return;
        };
        let path = std::path::PathBuf::from(path);
        let names: Vec<&str> = ALL.iter().map(|s| s.name).collect();
        tracing::info!(
            "live switches: {} read every {} s, in force at the next frame; live: {}",
            path.display(),
            EVERY.as_secs(),
            names.join(", ")
        );
        let spawned = std::thread::Builder::new().name("larp-live".into()).spawn(move || reader(&path));
        if let Err(error) = spawned {
            tracing::warn!(%error, "live switches: no reader thread; the file is not read");
        }
    });
}

/// The reader thread: the file every [`EVERY`]; a change waits for the next
/// frame, or is put in force here if no frame came for two reads.
fn reader(path: &std::path::Path) {
    let mut said: Vec<String> = Vec::new();
    let mut waited = 0u32;
    // The text last read (the first read is the start, not a flip).
    let mut last: Option<String> = None;
    loop {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                if time_reset() {
                    if last.as_ref().is_some_and(|l| *l != text) {
                        FLIPS_READ.fetch_add(1, Ordering::Relaxed);
                    }
                    last = Some(text.clone());
                }
                for problem in load(&text, ALL) {
                    if !said.contains(&problem) {
                        tracing::warn!("live switches: {problem}");
                        said.push(problem);
                    }
                }
            }
            // Not there yet (the bench writes it later): every switch reads its environment.
            Err(_) => {
                load("", ALL);
            }
        }
        if differs(ALL) || FLIPS_READ.load(Ordering::Relaxed) != FLIPS.load(Ordering::Relaxed) {
            DIRTY.store(true, Ordering::Release);
            waited += 1;
            if waited > 2 {
                apply_now();
            }
        } else {
            waited = 0;
        }
        std::thread::sleep(EVERY);
    }
}

/// At a frame boundary (the present): a change read from the file comes in
/// force. One atomic load when there is none.
#[inline]
pub fn frame() {
    if DIRTY.load(Ordering::Relaxed) {
        apply_now();
    }
}

fn apply_now() {
    let _one = APPLYING.lock().unwrap_or_else(|e| e.into_inner());
    if !DIRTY.swap(false, Ordering::Acquire) {
        return;
    }
    let at = utc_now();
    for line in apply(ALL, &at) {
        tracing::info!("{line}");
    }
    for s in TWINNED.iter().filter(|s| s.get() == Some(0) && !twins(s)) {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            tracing::warn!("live switches: {0}=0 flips nothing, no twins were made; set {0} in the environment at start (and at the precompile)", s.name);
        }
    }
    FLIPS.store(FLIPS_READ.load(Ordering::Relaxed), Ordering::Release);
}

/// Sets the waiting values of `table` from the file's `text`; every switch
/// it does not name reads its environment again. What it could not read.
pub fn load(text: &str, table: &[&Switch]) -> Vec<String> {
    let mut found = vec![UNSET; table.len()];
    let mut problems = Vec::new();
    for line in text.lines() {
        let line = line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            problems.push(format!("{line:?} is not NAME=value; skipped"));
            continue;
        };
        // The file may say `DILIH_<ID>` for `LARP_<ID>`, as the environment may.
        let larp_name = name.trim().strip_prefix("DILIH_").map(|id| format!("LARP_{id}"));
        let name = larp_name.as_deref().unwrap_or(name.trim());
        let Some(i) = table.iter().position(|s| s.name == name) else {
            problems.push(format!("{name} is not a live switch (set it at start); skipped"));
            continue;
        };
        match (table[i].parse)(value) {
            Some(v) => found[i] = v,
            None => problems.push(format!("{name}={:?} is not a value it takes; it reads its environment", value.trim())),
        }
    }
    for (s, v) in table.iter().zip(found) {
        s.pending.store(v, Ordering::Relaxed);
    }
    problems
}

/// Whether a value read differs from the one in force.
fn differs(table: &[&Switch]) -> bool {
    table
        .iter()
        .any(|s| s.pending.load(Ordering::Relaxed) != s.value.load(Ordering::Relaxed))
}

/// Puts the waiting values of `table` in force; a line for each change
/// ([`change_line`], `at` the time).
pub fn apply(table: &[&Switch], at: &str) -> Vec<String> {
    let mut lines = Vec::new();
    for s in table {
        let new = s.pending.load(Ordering::Relaxed);
        let old = s.value.swap(new, Ordering::Relaxed);
        if old != new {
            let env = s.env_value();
            let read = |v: i64| (v != UNSET).then_some(v);
            lines.push(change_line(s.name, read(old), read(new), env, at));
        }
    }
    lines
}

/// Sets the value in force of `switch` now (`None`: its environment), as a
/// file read and a frame would (tests, tools).
pub fn force(switch: &Switch, value: Option<i64>) {
    let v = value.unwrap_or(UNSET);
    switch.pending.store(v, Ordering::Relaxed);
    switch.value.store(v, Ordering::Relaxed);
}

/// `live switch: NAME old -> new at TIME`; a side that is the
/// environment's (`None`) shows `env`'s value marked `(env)`.
pub fn change_line(name: &str, old: Option<i64>, new: Option<i64>, env: i64, at: &str) -> String {
    let side = |v: Option<i64>| match v {
        Some(v) => v.to_string(),
        None => format!("{env} (env)"),
    };
    format!("live switch: {name} {} -> {} at {at}", side(old), side(new))
}

/// Now, as `YYYY-MM-DDTHH:MM:SS.mmmZ` (UTC).
pub fn utc_now() -> String {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    utc(d.as_millis() as u64)
}

/// Milliseconds since 1970 as `YYYY-MM-DDTHH:MM:SS.mmmZ`.
pub fn utc(ms: u64) -> String {
    let (secs, ms) = (ms / 1000, ms % 1000);
    let (days, rest) = (secs / 86_400, secs % 86_400);
    // Days to a civil date (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{ms:03}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // Switches of the tests' own, so the tests do not touch the game's.
    static A: Switch = Switch::off("LARP_LIVE_TEST_A");
    static B: Switch = Switch::on("LARP_LIVE_TEST_B");
    static MODE: Switch = Switch::new("LARP_LIVE_TEST_MODE", 0, tex_early);
    static ENV: Switch = Switch::off("LARP_LIVE_TEST_ENV");

    #[test]
    fn the_file_sets_named_switches_and_skips_what_it_cannot_read() {
        static T: [&Switch; 3] = [&A, &B, &MODE];
        let problems = load(
            "\u{feff}# arm B\n\nLARP_LIVE_TEST_A = 1\r\nLARP_LIVE_TEST_MODE=guarded\nLARP_NOT_LIVE=1\nnonsense\nLARP_LIVE_TEST_B=maybe\n",
            &T,
        );
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(problems[0].contains("LARP_NOT_LIVE is not a live switch"));
        assert!(problems[1].contains("not NAME=value"));
        assert!(problems[2].contains("LARP_LIVE_TEST_B=\"maybe\""));
        // Nothing in force before the frame.
        assert_eq!(A.get(), None);
        assert!(differs(&T));
        let lines = apply(&T, "T");
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(A.get(), Some(1));
        assert_eq!(MODE.get(), Some(2));
        assert_eq!(B.get(), None, "a value it does not take: its environment");
        assert!(!differs(&T));
        // The next read names none: all back to their environment.
        assert!(load("", &T).is_empty());
        let lines = apply(&T, "T");
        assert_eq!(lines.len(), 2);
        assert_eq!((A.get(), MODE.get()), (None, None));
        // The file may say `DILIH_<ID>` for `LARP_<ID>`.
        assert!(load("DILIH_LIVE_TEST_A=1", &T).is_empty());
        assert_eq!(A.pending.load(Ordering::Relaxed), 1);
        load("", &T);
    }

    #[test]
    fn a_switch_the_file_does_not_name_reads_its_environment() {
        static T: [&Switch; 1] = [&ENV];
        // SAFETY: a variable of this test's own; no other thread reads it.
        unsafe { std::env::set_var("LARP_LIVE_TEST_ENV", "1") };
        let read = || ENV.on_or(|| crate::switch::on("LARP_LIVE_TEST_ENV"));
        assert!(read(), "no file: the environment's 1");
        load("LARP_LIVE_TEST_ENV=0", &T);
        let lines = apply(&T, "2026-12-11T10:00:00.000Z");
        assert!(!read(), "the file's 0");
        assert_eq!(lines, ["live switch: LARP_LIVE_TEST_ENV 1 (env) -> 0 at 2026-12-11T10:00:00.000Z"]);
        load("", &T);
        let lines = apply(&T, "2026-12-11T10:01:00.000Z");
        assert!(read(), "dropped from the file: the environment's 1 again");
        assert_eq!(lines, ["live switch: LARP_LIVE_TEST_ENV 0 -> 1 (env) at 2026-12-11T10:01:00.000Z"]);
        // SAFETY: as above.
        unsafe { std::env::remove_var("LARP_LIVE_TEST_ENV") };
    }

    /// Twins are made only where something can run them: the switch set in the environment,
    /// or named by the live file at start.
    #[test]
    fn twins_are_made_only_when_their_switch_is_set_or_the_file_names_it() {
        let s = &MESH_FOLD_LIVE;
        assert!(!twins_for(s, None, None), "a player's run: no file, nothing set");
        assert!(!twins_for(s, None, Some("# base\nLARP_LOCK_TRIMS=1\n# LARP_MESH_FOLD_LIVE=0\n")), "a file that does not name it");
        assert!(twins_for(s, None, Some("# arm B\nLARP_MESH_FOLD_LIVE = 0\n")), "a file naming it");
        assert!(twins_for(s, None, Some("\u{feff}DILIH_MESH_FOLD_LIVE=1")), "by its other name");
        assert!(!twins_for(&TABLE_WORDS_LIVE, None, Some("LARP_MESH_FOLD_LIVE=0")), "another twin's switch");
        assert!(twins_for(s, Some("0"), None), "set to 0: binds run the twins");
        assert!(twins_for(s, Some("1"), None), "set to 1: twins ready for a flip");
        assert!(!twins_for(s, Some(""), None), "empty reads as unset");
        assert!(!twins_for(s, Some("maybe"), None), "not a value it takes");
    }

    #[test]
    fn change_lines() {
        assert_eq!(
            change_line("LARP_LOCK_TRIMS", Some(0), Some(1), 0, "2026-12-11T10:00:00.000Z"),
            "live switch: LARP_LOCK_TRIMS 0 -> 1 at 2026-12-11T10:00:00.000Z"
        );
        assert_eq!(
            change_line("LARP_UPLOAD_POOL", None, Some(0), 1, "X"),
            "live switch: LARP_UPLOAD_POOL 1 (env) -> 0 at X"
        );
        // No change, no line.
        static C: Switch = Switch::off("LARP_LIVE_TEST_C");
        static T: [&Switch; 1] = [&C];
        load("LARP_LIVE_TEST_C=1", &T);
        assert_eq!(apply(&T, "X").len(), 1);
        load("LARP_LIVE_TEST_C=on", &T);
        assert!(apply(&T, "X").is_empty());
    }

    /// The live file and the environment take the same on/off words.
    #[test]
    fn the_file_takes_the_words_the_environment_takes() {
        for value in ["1", "on", "true", "yes", " ON ", "1 ", "0", "off", "false", "no", "", " 0\r", "No "] {
            let env = dilih_core::switch::value_on("LARP_MERGE_RETRY", Some(std::ffi::OsStr::new(value)));
            assert_eq!(word(value), Some(i64::from(env)), "{value:?}");
        }
        // A word that is neither: the file does not take it (the switch then reads its
        // environment); in the environment it is on, with a warning.
        assert_eq!(word("maybe"), None);
    }

    #[test]
    fn words_and_modes() {
        assert_eq!(word(" ON "), Some(1));
        assert_eq!(word("0\r"), Some(0));
        assert_eq!(word("2"), None);
        assert_eq!(tex_early("Guarded"), Some(2));
        assert_eq!(tex_early("2"), Some(2));
        assert_eq!(tex_early("1"), Some(1));
        assert_eq!(tex_early("off"), Some(0));
    }

    #[test]
    fn the_clock_is_read_at_the_first_flip_and_set_back_at_the_others() {
        let mut r = ClockReset::new();
        assert_eq!(r.step(true, 0, Some((9, 0, 0))), ClockStep::Nothing, "no flip yet");
        assert_eq!(r.step(true, 1, Some((9, 30, 5))), ClockStep::Captured((9, 30, 5)));
        assert_eq!(r.step(true, 1, Some((9, 45, 0))), ClockStep::Nothing, "the same flip");
        assert_eq!(r.step(true, 2, Some((10, 42, 0))), ClockStep::Reset((9, 30, 5)));
        // Captured once: later flips keep the first time.
        assert_eq!(r.step(true, 3, Some((11, 0, 0))), ClockStep::Reset((9, 30, 5)));
        assert_eq!(r.step(true, 5, None), ClockStep::Reset((9, 30, 5)), "two flips in one frame: one reset");
    }

    #[test]
    fn the_clock_is_left_alone_with_the_switch_off() {
        let mut r = ClockReset::new();
        for flips in 0..4 {
            assert_eq!(r.step(false, flips, Some((12, 0, 0))), ClockStep::Nothing);
        }
        // Nothing captured while off.
        assert_eq!(r.step(true, 4, Some((15, 10, 0))), ClockStep::Captured((15, 10, 0)));
    }

    #[test]
    fn an_unreadable_clock_is_captured_at_the_next_flip() {
        let mut r = ClockReset::new();
        assert_eq!(r.step(true, 1, None), ClockStep::Unreadable);
        assert_eq!(r.step(true, 2, Some((8, 5, 0))), ClockStep::Captured((8, 5, 0)));
        assert_eq!(r.step(true, 3, Some((9, 0, 0))), ClockStep::Reset((8, 5, 0)));
    }

    #[test]
    fn utc_times() {
        assert_eq!(utc(0), "1970-01-01T00:00:00.000Z");
        // 2026-12-11T10:05:07.123Z
        assert_eq!(utc(1_796_983_507_123), "2026-12-11T10:05:07.123Z");
        // A leap day.
        assert_eq!(utc(951_782_400_000), "2000-02-29T00:00:00.000Z");
    }

    #[test]
    fn every_live_name_is_a_larp_switch_once() {
        let mut names: Vec<&str> = ALL.iter().map(|s| s.name()).collect();
        assert!(names.iter().all(|n| n.starts_with("LARP_")));
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), ALL.len());
        // And the registry marks exactly these as live.
        let live: Vec<&str> =
            dilih_core::switch::REGISTRY.iter().filter(|s| s.scope == dilih_core::switch::Scope::Live).map(|s| s.name).collect();
        assert_eq!(names, live);
    }

}

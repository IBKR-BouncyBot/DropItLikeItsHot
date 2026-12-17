//! One tracing setup for every binary.
//!
//! Filter with `LARP_LOG` (falls back to `RUST_LOG`), e.g.
//! `LARP_LOG=larp_loader=trace,info`. A plain release build logs info
//! and above whatever the filter asks for; a build with the `diagnostics`
//! feature can log every level and by default logs the layer's own debug
//! lines too.
//!
//! Without `LARP_LOG` a plain release build logs the minimal log: every info
//! line until the game world runs (the startup facts, loading), then only
//! warnings, errors and the targets of [`KEPT_IN_WORLD`] (the frame meter's
//! 5 s lines, the heartbeat, the memory watch, a few rare ones). The counters
//! behind the summary lines it drops stop counting then ([`summaries`]).
//! `LARP_LOG=full` (or `info`) logs every info line all along.
//!
//! A bare `warn` (the launcher's Log = Warnings only) keeps the performance
//! summaries at info ([`KEPT_AT_WARN`]: the heartbeat and the memory watch),
//! so every log says how the game ran; a filter with directives of its own
//! is taken as written. The first line says which level is on.
//!
//! # Levels
//!
//! - `error`: something failed and has consequences the layer cannot
//!   cover (the device is removed, a call with no fallback fails).
//! - `warn`: something went wrong or is not supported and the layer fell
//!   back in a way that may show (a feature refused, a file missing, a view
//!   left null). Once per kind, with a count if it repeats; never for an
//!   expected event.
//! - `info`, what a release build shows: what is running (build, console,
//!   title, device, the settings and switches in effect, the upscaler),
//!   milestones (the world is running, the title exited), and the periodic
//!   frame line with the presents' timing. A few dozen lines at the start,
//!   then a few lines each report.
//! - `debug`, what a diagnostics build shows: the periodic reports of
//!   counters, once-per-kind notes, the debugging switches' states, and
//!   events that come at most a few hundred times a run.
//! - `trace`: one line per object, call or frame beyond that; shown only
//!   when `LARP_LOG` asks for it.
//!
//! # Form
//!
//! - A message starts with its subject and a colon (`copy queue: ...`,
//!   `pipelines: ...`): the thing it is about, in plain words, not the
//!   module, which the target already names.
//! - Then what happened, in plain words. A report says what it counts and
//!   over what (`per frame`, `since the last line`).
//! - Every number has a label and a unit (`sent 12.3 MB/frame`,
//!   `waited 0.4 ms`); identifiers are fields (`hash=...`).
//! - No history and no commentary: no "as before", run names, or why the
//!   code is as it is. That is for comments.
//! - A count that shows a wrong premise when it is not 0 says `expected 0`.
//! - A long report continues on lines indented two spaces; no line much
//!   past 200 characters.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use tracing::Level;
use tracing::subscriber::Interest;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// The most verbose level this build can log.
const CAP: LevelFilter = if cfg!(feature = "diagnostics") {
    LevelFilter::TRACE
} else {
    LevelFilter::INFO
};

/// The full log (`LARP_LOG=full`): info, and in a diagnostics build the
/// debug lines of the layer's own crates (every target starting `larp`).
const DEFAULT: &str = if cfg!(feature = "diagnostics") {
    "info,larp=debug"
} else {
    "info"
};

/// Whether the log without `LARP_LOG` is the minimal one: in a plain release
/// build. A diagnostics build logs in full, its debug lines being its point.
const MINIMAL_BY_DEFAULT: bool = !cfg!(feature = "diagnostics");

/// The targets a bare `warn` still logs at info: the performance summaries,
/// a few lines an hour (the heartbeat: frames, 1% low, long frames, memory,
/// the first a minute into the world and then every 5 minutes; the memory
/// watch: its line every 10 minutes, budget changes, trims, the exit summary),
/// and this module's header line. Not the frame meter's 5 s lines
/// (`larp_gpu::host::meter`): two long lines every 5 s, and the target has
/// other info lines.
pub const KEPT_AT_WARN: &[&str] = &["larp_gpu::heartbeat", "larp_gpu::memwatch", "larp_core::logging"];

/// The targets the minimal log keeps at every level once the world runs
/// (each with the targets under it, `target::...`): this module's lines, the
/// frame meter's 5 s fps and present-times lines, the heartbeat, the memory
/// watch, live switch changes (`LARP_LIVE_FILE`), the input script's line
/// (`LARP_INPUT_SCRIPT`), the upscaler's and frame generation's rare
/// feature lines, the present's rare swap chain lines, the table words'
/// counts (`LARP_TABLE_WORDS`), the World page's weather and time of day
/// lines (target `weather`: a clock set or set back, a weather set), and the
/// own denoiser's (`LARP_OWN_DENOISER`, off by default; a few dozen lines a
/// run at most: whether its passes were made and run). Warnings and errors
/// pass from every target.
pub const KEPT_IN_WORLD: &[&str] = &[
    "larp_core::logging",
    "larp_gpu::host::meter",
    "larp_gpu::heartbeat",
    "larp_gpu::memwatch",
    "larp_core::live",
    "larp_hle::modules::gameinput::script",
    "larp_gpu::dlss",
    "larp_gpu::dlssfg",
    "larp_gpu::host::present",
    "larp_gpu::cardstamp",
    "larp_gpu::descriptor::words",
    "weather",
    "larp_gpu::denoise",
];

/// The header for a bare `warn`.
const WARN_HEADER: &str =
    "log: warnings only (performance summaries kept); choose Full in the launcher for bug reports";

/// The header for the minimal log.
const MINIMAL_HEADER: &str = "log: minimal (everything until the world runs, then fps/present lines, heartbeat, \
                              memory and warnings; LARP_LOG=full for all)";

/// The header for the full log.
const FULL_HEADER: &str = "log: full (info and above)";

/// The log `LARP_LOG` asks for ([`choose`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// The minimal log: `directives` until the world runs, then only
    /// [`KEPT_IN_WORLD`] and warnings.
    pub minimal: bool,
    /// The filter's directives.
    pub directives: String,
    /// The log's first line.
    pub header: String,
}

/// Set once at [`init`]: the log is the minimal one.
static MINIMAL: AtomicBool = AtomicBool::new(false);
/// Set at [`world_entered`]: the game world has run.
static WORLD: AtomicBool = AtomicBool::new(false);

/// The log for `LARP_LOG`'s value, else `RUST_LOG`'s (`None` when neither is
/// set): unset, minimal (in a plain release build); `full`, every info line
/// (the full log of earlier versions); `minimal`, the minimal log; a bare
/// `warn`, warnings and [`KEPT_AT_WARN`]; any other filter (`info` too) as
/// written.
pub fn choose(value: Option<&str>) -> Choice {
    let minimal = |header: &str| Choice { minimal: true, directives: DEFAULT.to_owned(), header: header.to_owned() };
    let full = || Choice { minimal: false, directives: DEFAULT.to_owned(), header: FULL_HEADER.to_owned() };
    match value.map(str::trim) {
        None if MINIMAL_BY_DEFAULT => minimal(MINIMAL_HEADER),
        None => full(),
        Some(v) if v.eq_ignore_ascii_case("full") => full(),
        Some(v) if v.eq_ignore_ascii_case("minimal") => minimal(MINIMAL_HEADER),
        Some(v) if v.eq_ignore_ascii_case("warn") => {
            let mut filter = "warn".to_owned();
            for target in KEPT_AT_WARN {
                filter.push(',');
                filter.push_str(target);
                filter.push_str("=info");
            }
            Choice { minimal: false, directives: filter, header: WARN_HEADER.to_owned() }
        }
        Some(_) => {
            let v = value.unwrap_or_default();
            Choice { minimal: false, directives: v.to_owned(), header: format!("log: filter \"{v}\"") }
        }
    }
}

/// The game world runs (the first frame of a world's draws): from here the
/// minimal log keeps only [`KEPT_IN_WORLD`] and warnings, and
/// [`summaries`] turns false. Once.
pub fn world_entered() {
    if WORLD.swap(true, Relaxed) || !MINIMAL.load(Relaxed) {
        return;
    }
    tracing::info!(
        "log: the world runs; minimal from here (fps/present lines, heartbeat, memory and warnings; LARP_LOG=full for all)"
    );
}

/// Whether the log keeps its summary lines, so their counters are to count:
/// always with a full log or a filter, and with the minimal log until the
/// world runs. Two relaxed loads.
#[inline]
pub fn summaries() -> bool {
    !MINIMAL.load(Relaxed) || !WORLD.load(Relaxed)
}

/// Whether `target` is in [`KEPT_IN_WORLD`] or under one of its targets.
fn kept(target: &str) -> bool {
    KEPT_IN_WORLD
        .iter()
        .any(|k| target.strip_prefix(k).is_some_and(|rest| rest.is_empty() || rest.starts_with("::")))
}

/// Whether the minimal log keeps a line of `level` from `target` at every
/// time: warnings, errors, and [`KEPT_IN_WORLD`].
fn kept_always(level: &Level, target: &str) -> bool {
    *level <= Level::WARN || kept(target)
}

/// The minimal log's own filter, beside the directives': what
/// [`kept_always`] keeps passes always (its callsites cached as such); the
/// rest only while [`summaries`] holds, asked again at every line. (A macro:
/// the subscriber type is inferred where the layer is added.)
macro_rules! minimal_filter {
    () => {
        tracing_subscriber::filter::dynamic_filter_fn(|m, _| summaries() || kept_always(m.level(), m.target()))
            .with_callsite_filter(|m| {
                if kept_always(m.level(), m.target()) {
                    Interest::always()
                } else {
                    Interest::sometimes()
                }
            })
    };
}

pub fn init() {
    let value = dilih_core::env::var("LARP_LOG").or_else(|_| std::env::var("RUST_LOG")).ok();
    let Choice { minimal, directives, mut header } = choose(value.as_deref());
    let filter = EnvFilter::try_new(&directives).unwrap_or_else(|_| {
        header = format!("log: full (info and above; filter \"{directives}\" not understood)");
        EnvFilter::new(DEFAULT)
    });
    MINIMAL.store(minimal, Relaxed);
    let _ = tracing_subscriber::registry()
        .with(CAP)
        .with(filter)
        .with(minimal.then(|| minimal_filter!()))
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(true)
                // A file or the launcher's pipe, not a console: no colour codes.
                .with_ansi(false)
                .with_writer(std::io::stderr),
        )
        .try_init();
    tracing::info!("{header}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;
    use tracing_subscriber::layer::{Context, Layer};

    /// Counts the events that pass the filter.
    struct Count(Arc<AtomicUsize>);

    impl<S: tracing::Subscriber> Layer<S> for Count {
        fn on_event(&self, _: &tracing::Event<'_>, _: Context<'_, S>) {
            self.0.fetch_add(1, Relaxed);
        }
    }

    /// Which of a heartbeat, memory watch, header, frame meter info line and a
    /// warning pass `directives`.
    fn passes(directives: &str) -> [bool; 5] {
        let mut out = [false; 5];
        for (i, slot) in out.iter_mut().enumerate() {
            let n = Arc::new(AtomicUsize::new(0));
            let sub = tracing_subscriber::registry()
                .with(EnvFilter::try_new(directives).unwrap())
                .with(Count(n.clone()));
            tracing::subscriber::with_default(sub, || match i {
                0 => tracing::info!(target: "larp_gpu::heartbeat", "heartbeat"),
                1 => tracing::info!(target: "larp_gpu::memwatch", "memory watch"),
                2 => tracing::info!(target: "larp_core::logging", "header"),
                3 => tracing::info!(target: "larp_gpu::host::meter", "frame line"),
                _ => tracing::warn!(target: "larp_gpu::host::meter", "a warning"),
            });
            *slot = n.load(Relaxed) == 1;
        }
        out
    }

    /// Which of these lines the minimal log passes: the frame meter's line, a
    /// hitch warning, the heartbeat, the memory watch, a live switch line, the
    /// input script's line, the fed heap's summary, the copy slabs' summary,
    /// an error of the copy slabs.
    fn passes_minimal() -> [bool; 9] {
        let mut out = [false; 9];
        for (i, slot) in out.iter_mut().enumerate() {
            let n = Arc::new(AtomicUsize::new(0));
            let sub = tracing_subscriber::registry()
                .with(EnvFilter::try_new(DEFAULT).unwrap())
                .with(Some(minimal_filter!()))
                .with(Count(n.clone()));
            tracing::subscriber::with_default(sub, || match i {
                0 => tracing::info!(target: "larp_gpu::host::meter", "frame line"),
                1 => tracing::warn!(target: "larp_gpu::hitch", "hitch"),
                2 => tracing::info!(target: "larp_gpu::heartbeat", "heartbeat"),
                3 => tracing::info!(target: "larp_gpu::memwatch", "memory watch"),
                4 => tracing::info!(target: "larp_core::live", "live switch"),
                5 => tracing::info!(target: "larp_hle::modules::gameinput::script", "input script"),
                6 => tracing::info!(target: "larp_gpu::heapfeed::direct", "fed heap"),
                7 => tracing::info!(target: "larp_gpu::copyslab", "copy slabs"),
                _ => tracing::error!(target: "larp_gpu::copyslab", "an error"),
            });
            *slot = n.load(Relaxed) == 1;
        }
        out
    }

    #[test]
    fn warn_keeps_the_performance_summaries() {
        let c = choose(Some("warn"));
        assert_eq!(c.directives, "warn,larp_gpu::heartbeat=info,larp_gpu::memwatch=info,larp_core::logging=info");
        assert_eq!(c.header, WARN_HEADER);
        assert!(!c.minimal);
        assert_eq!(choose(Some(" WARN ")), c);
        assert_eq!(passes(&c.directives), [true, true, true, false, true]);
    }

    #[test]
    fn unset_is_minimal_and_full_is_the_full_log() {
        let unset = choose(None);
        assert_eq!(unset.minimal, MINIMAL_BY_DEFAULT);
        assert_eq!(unset.directives, DEFAULT);
        let full = choose(Some("full"));
        assert_eq!(full, Choice { minimal: false, directives: DEFAULT.to_owned(), header: FULL_HEADER.to_owned() });
        assert_eq!(choose(Some(" Full ")), full);
        let minimal = choose(Some("minimal"));
        assert!(minimal.minimal);
        assert_eq!(minimal.directives, DEFAULT);
        assert_eq!(minimal.header, MINIMAL_HEADER);
    }

    #[test]
    fn other_levels_are_as_before() {
        assert_eq!(choose(Some("info")).directives, "info");
        assert!(!choose(Some("info")).minimal);
        assert_eq!(choose(Some("error")).directives, "error");
        assert_eq!(choose(Some("off")).directives, "off");
        assert_eq!(passes("info"), [true; 5]);
        assert_eq!(passes("error"), [false; 5]);
        assert_eq!(passes("off"), [false; 5]);
    }

    #[test]
    fn a_filter_with_directives_is_taken_as_written() {
        let own = "warn,larp_gpu::host::meter=info";
        assert_eq!(
            choose(Some(own)),
            Choice { minimal: false, directives: own.to_owned(), header: format!("log: filter \"{own}\"") }
        );
        assert_eq!(passes(own), [false, false, false, true, true]);
        assert_eq!(choose(Some("warn,larp_gpu::heartbeat=off")).directives, "warn,larp_gpu::heartbeat=off");
    }

    #[test]
    fn kept_matches_whole_targets() {
        assert!(kept("larp_gpu::dlss"));
        assert!(kept("larp_gpu::dlssfg"));
        assert!(kept("larp_gpu::host::meter"));
        assert!(kept("larp_gpu::host::present"));
        // The own denoiser's passes are made a moment after the world runs: its lines stay.
        assert!(kept("larp_gpu::denoise"));
        assert!(!kept("larp_gpu::host"));
        assert!(!kept("larp_gpu::host::presentfast"));
        assert!(!kept("larp_gpu::heartbeats"));
        assert!(kept("weather"), "the World page's option lines");
        assert!(!kept("larp::weather"), "the weather fix's own lines stay out");
    }

    /// The only test that moves [`MINIMAL`] and [`WORLD`] (the others never
    /// read them: their filters have no minimal layer).
    #[test]
    fn minimal_logs_everything_until_the_world_runs_then_the_kept_lines() {
        MINIMAL.store(true, Relaxed);
        WORLD.store(false, Relaxed);
        assert!(summaries());
        assert_eq!(passes_minimal(), [true; 9]);
        world_entered();
        assert!(!summaries());
        assert_eq!(passes_minimal(), [true, true, true, true, true, true, false, false, true]);
        MINIMAL.store(false, Relaxed);
        assert!(summaries());
        WORLD.store(false, Relaxed);
    }
}

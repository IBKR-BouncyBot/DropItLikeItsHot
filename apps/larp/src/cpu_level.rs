//! `larp cpu-level`: whether this processor runs the build for x86-64-v3 (`larp-avx2.exe`, built with
//! `-C target-cpu=x86-64-v3`: AVX2, FMA, BMI1/2, F16C, LZCNT, MOVBE) or only the standard one (`larp.exe`, baseline
//! x86-64). It prints `v3` or `base` on one line and exits with 0. The launcher asks the standard `larp.exe` once a
//! session (`launcher\CpuLevel.cs`) and starts `larp-avx2.exe` for Play and Prepare shaders where it says `v3`, the
//! file is there and `LARP_CPU_BUILD` is not `standard` (Settings > Advanced > CPU build).
//!
//! Ask the standard build: in `larp-avx2.exe` the features it was built with are known at compile time, so
//! `is_x86_feature_detected!` answers yes there without asking the processor (and that build may not get this far on
//! a processor without them).

/// The switch that keeps the standard build (`standard`); the launcher reads it, a run names it in its log.
pub const SWITCH: &str = "LARP_CPU_BUILD";

/// What a processor runs: the x86-64-v3 build or only the standard one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// x86-64-v3: `larp-avx2.exe` runs here.
    V3,
    /// Anything less: `larp.exe` only.
    Base,
}

impl Level {
    /// The word `larp cpu-level` prints.
    pub fn word(self) -> &'static str {
        match self {
            Level::V3 => "v3",
            Level::Base => "base",
        }
    }

    /// A word [`Level::word`] printed (spaces around it allowed); `None` for anything else. The launcher reads it
    /// the same way (`launcher\CpuLevel.cs` `Parse`).
    #[cfg(test)]
    pub fn parse(text: &str) -> Option<Level> {
        match text.trim() {
            "v3" => Some(Level::V3),
            "base" => Some(Level::Base),
            _ => None,
        }
    }
}

/// The features x86-64-v3 needs, as `is_x86_feature_detected!` names them: its own (AVX and AVX2 with the operating
/// system's support for their registers, which the macro checks too, BMI1, BMI2, FMA, F16C, LZCNT, MOVBE) and
/// x86-64-v2's beneath them.
pub const V3_FEATURES: [&str; 14] = [
    "avx", "avx2", "bmi1", "bmi2", "fma", "f16c", "lzcnt", "movbe", "sse3", "ssse3", "sse4.1", "sse4.2", "popcnt",
    "cmpxchg16b",
];

/// The level of a processor that has the features `has` says it has.
pub fn level_of(has: impl Fn(&str) -> bool) -> Level {
    if V3_FEATURES.iter().all(|f| has(f)) { Level::V3 } else { Level::Base }
}

/// Whether this processor has the feature `name` (one of [`V3_FEATURES`]; any other: no).
fn detected(name: &str) -> bool {
    match name {
        "avx" => std::is_x86_feature_detected!("avx"),
        "avx2" => std::is_x86_feature_detected!("avx2"),
        "bmi1" => std::is_x86_feature_detected!("bmi1"),
        "bmi2" => std::is_x86_feature_detected!("bmi2"),
        "fma" => std::is_x86_feature_detected!("fma"),
        "f16c" => std::is_x86_feature_detected!("f16c"),
        "lzcnt" => std::is_x86_feature_detected!("lzcnt"),
        "movbe" => std::is_x86_feature_detected!("movbe"),
        "sse3" => std::is_x86_feature_detected!("sse3"),
        "ssse3" => std::is_x86_feature_detected!("ssse3"),
        "sse4.1" => std::is_x86_feature_detected!("sse4.1"),
        "sse4.2" => std::is_x86_feature_detected!("sse4.2"),
        "popcnt" => std::is_x86_feature_detected!("popcnt"),
        "cmpxchg16b" => std::is_x86_feature_detected!("cmpxchg16b"),
        _ => false,
    }
}

/// This processor's level.
pub fn this_cpu() -> Level {
    level_of(detected)
}

/// The level this program was built for (`-C target-cpu=x86-64-v3` turns these on at compile time).
pub fn built_for() -> Level {
    if cfg!(all(target_feature = "avx2", target_feature = "fma", target_feature = "bmi2", target_feature = "movbe")) {
        Level::V3
    } else {
        Level::Base
    }
}

/// `larp cpu-level`'s line.
pub fn line(level: Level) -> String {
    level.word().to_owned()
}

/// `larp cpu-level`: this processor's level on one line.
pub fn command() {
    println!("{}", line(this_cpu()));
}

/// The run's line naming the program and the build: `name` (the program's file name), what it was built for, and
/// `switch` (`LARP_CPU_BUILD`'s value, if any).
pub fn run_line(name: &str, built: Level, switch: Option<&str>) -> String {
    let built = match built {
        Level::V3 => "the build for x86-64-v3 (AVX2)",
        Level::Base => "the standard build (any x86-64 processor)",
    };
    match switch.map(str::trim).filter(|s| !s.is_empty()) {
        Some(v) => format!("{name}: {built}; {SWITCH}={v}"),
        None => format!("{name}: {built}"),
    }
}

/// At a run's start: which program runs, as a line on standard output (the launcher's log) and in the log.
pub fn say_run() {
    let name = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "larp".to_owned());
    let line = run_line(&name, built_for(), dilih_core::env::var(SWITCH).ok().as_deref());
    println!("cpu build      {line}");
    tracing::info!("cpu build: {line}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_parse_back() {
        for level in [Level::V3, Level::Base] {
            assert_eq!(Level::parse(level.word()), Some(level));
            assert_eq!(Level::parse(&format!(" {}\r\n", line(level))), Some(level));
        }
        assert_eq!(Level::parse(""), None);
        assert_eq!(Level::parse("V3"), None);
        assert_eq!(Level::parse("v3 base"), None);
    }

    #[test]
    fn the_line_is_one_word() {
        assert_eq!(line(Level::V3), "v3");
        assert_eq!(line(Level::Base), "base");
    }

    #[test]
    fn every_feature_is_needed() {
        assert_eq!(level_of(|_| true), Level::V3);
        assert_eq!(level_of(|_| false), Level::Base);
        for missing in V3_FEATURES {
            assert_eq!(level_of(|f| f != missing), Level::Base, "{missing}");
        }
        // Every name is one the detection knows (an unknown name would always be "no").
        for f in V3_FEATURES {
            let _ = detected(f);
        }
    }

    #[test]
    fn this_cpu_answers_a_word() {
        assert!(Level::parse(this_cpu().word()).is_some());
        // A build for v3 runs only where the processor is v3.
        if built_for() == Level::V3 {
            assert_eq!(this_cpu(), Level::V3);
        }
    }

    #[test]
    fn the_run_line_names_the_program_and_switch() {
        assert_eq!(run_line("larp-avx2.exe", Level::V3, None), "larp-avx2.exe: the build for x86-64-v3 (AVX2)");
        assert_eq!(
            run_line("larp.exe", Level::Base, Some("standard")),
            "larp.exe: the standard build (any x86-64 processor); LARP_CPU_BUILD=standard"
        );
        assert_eq!(run_line("larp.exe", Level::Base, Some(" ")), "larp.exe: the standard build (any x86-64 processor)");
    }

    #[test]
    fn the_subcommand_parses() {
        use clap::Parser;
        assert!(matches!(crate::Cli::try_parse_from(["larp", "cpu-level"]).unwrap().command, crate::Command::CpuLevel));
    }
}

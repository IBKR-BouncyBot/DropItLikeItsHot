//! The sources held to the registry: no switch is read from the environment
//! outside `dilih-core`, every `"LARP_..."` name in the sources is a
//! registry entry and the other way round, the launcher's list is the
//! registry's, and the registry still says what larp 1.4.1's read sites did.

use dilih_core::switch::{Kind, REGISTRY, find};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Files that may read `LARP_*`/`DILIH_*` with `std::env`, and why.
const ALLOWED: &[(&str, &str)] = &[
    ("crates/larp-gpu/build.rs", "a build script: cargo's environment at build time (LARP_ATLAS_DIR), not a run's switch"),
    ("apps/larp/build.rs", "a build script: cargo's environment at build time (LARP_SHADERS_DIR), not a run's switch"),
    ("xtask/src/perf/run.rs", "DILIH_RUNS_DIR is the bench tool's own folder, not an engine switch; xtask does not link the engine"),
];

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every `.rs` file under `dirs` of the repository, with its path from the root (`/` between).
fn sources(dirs: &[&str]) -> Vec<(String, String)> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("a source folder").flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().is_some_and(|n| n != "target") {
                    walk(&path, out);
                }
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let repo = repo();
    let mut files = Vec::new();
    for dir in dirs {
        walk(&repo.join(dir), &mut files);
    }
    files
        .into_iter()
        .map(|f| {
            let name = f.strip_prefix(&repo).unwrap().to_string_lossy().replace('\\', "/");
            (name, std::fs::read_to_string(&f).expect("a source file"))
        })
        .collect()
}

/// The `"LARP_..."` names of `text`, as the launcher's test finds them: `"(LARP_[A-Z0-9_]*[A-Z0-9])"`.
fn names(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    for (at, _) in text.match_indices("\"LARP_") {
        let rest = &text[at + 1..];
        let len = rest.find(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')).unwrap_or(rest.len());
        if rest[len..].starts_with('"') && !rest[..len].ends_with('_') {
            found.push(&rest[..len]);
        }
    }
    found
}

#[test]
fn no_switch_is_read_from_the_environment_outside_dilih_core() {
    let mut bad = Vec::new();
    for (file, text) in sources(&["crates", "apps", "xtask"]) {
        if file.starts_with("crates/dilih-core/") || ALLOWED.iter().any(|(f, _)| *f == file) {
            continue;
        }
        for call in ["env::var(", "env::var_os("] {
            for (at, _) in text.match_indices(call) {
                if text[..at].ends_with("dilih_core::") {
                    continue;
                }
                let argument = text[at + call.len()..].trim_start();
                // A name that is not written out may be a switch's: it goes through dilih-core too.
                if argument.starts_with("\"LARP_") || argument.starts_with("\"DILIH_") || !argument.starts_with('"') {
                    let line = text[..at].lines().count();
                    bad.push(format!("{file}:{line}: {}", text[at..].lines().next().unwrap()));
                }
            }
        }
    }
    assert!(bad.is_empty(), "read these through dilih_core::env or dilih_core::switch (or allow the file, with the reason):\n{}", bad.join("\n"));
    for (file, _) in ALLOWED {
        assert!(repo().join(file).is_file(), "{file} is allowed but gone");
    }
}

#[test]
fn the_names_in_the_sources_are_the_registry() {
    let texts = sources(&["crates", "apps"]);
    let named: BTreeSet<&str> = texts.iter().flat_map(|(_, t)| names(t)).collect();
    let registered: BTreeSet<&str> = REGISTRY.iter().map(|s| s.name).collect();
    let missing: Vec<_> = named.difference(&registered).collect();
    assert!(missing.is_empty(), "add these to dilih-core's registry (src/registry.rs): {missing:?}");
    // The registry's own table does not count as a use.
    let used: BTreeSet<&str> = texts.iter().filter(|(f, _)| f != "crates/dilih-core/src/registry.rs").flat_map(|(_, t)| names(t)).collect();
    let unused: Vec<_> = registered.difference(&used).collect();
    assert!(unused.is_empty(), "no source names these any more; take them out of the registry: {unused:?}");
    // `dilih_core::switch::on` reads by the entry's words: the entry must have some.
    for (file, text) in &texts {
        for call in ["dilih_core::switch::on(", "dilih_core::switch::on_once("] {
            for (at, _) in text.match_indices(call) {
                let Some(&name) = names(&text[at + call.len()..]).first().filter(|_| text[at + call.len()..].trim_start().starts_with('"')) else {
                    continue;
                };
                assert!(matches!(find(name).map(|s| s.kind), Some(Kind::Bool(_))), "{file}: {name} is read as on/off but is not on/off in the registry");
            }
        }
    }
}

/// `launcher/known-switches.txt` is the registry's names, one a line. To write it again
/// (scripts\known-switches.ps1 does): run this test with `DILIH_WRITE_KNOWN_SWITCHES=1`.
#[test]
fn the_launchers_list_is_the_registry() {
    let path = repo().join("launcher/known-switches.txt");
    let list: String = REGISTRY.iter().map(|s| format!("{}\n", s.name)).collect();
    if std::env::var_os("DILIH_WRITE_KNOWN_SWITCHES").is_some() {
        std::fs::write(&path, &list).expect("launcher/known-switches.txt");
    }
    let file = std::fs::read_to_string(&path).expect("launcher/known-switches.txt").replace('\r', "");
    assert_eq!(file.trim(), list.trim(), "run scripts\\known-switches.ps1");
}

/// The registry against the record of larp 1.4.1's read sites (`larp-1.4.1-switches.txt`):
/// a switch of that release keeps its reading, default, scope and place in the cache key.
/// A line is dropped from the record only with its switch; a new switch has no line.
///
/// The record was taken when a switch its owner parsed was still `Text` with no default.
/// `typed-since-1.4.1.txt` has one line for each of those typed since: the name, the kind
/// and default the registry gives it now, and the read site's expression that says so
/// (tabs between). Only a `Text` line may be typed; scope and key stay the record's.
///
/// `reread-since-1.4.1.txt` has one line for each switch whose reading was changed on
/// purpose since (1.4.2: every on/off switch takes the standard words, trimmed): the name,
/// the kind and default it had (held to the record and `typed-since-1.4.1.txt`, so the
/// history stays checked), the kind and default it has now, and what changed for a user.
/// A switch with no line there still reads as the record says. What a switch is now may end
/// ` scope=Live` for one made live since (the record's scope otherwise).
#[test]
fn the_switches_of_1_4_1_read_as_they_did() {
    let record = include_str!("larp-1.4.1-switches.txt");
    let typed: std::collections::BTreeMap<&str, (&str, &str)> = include_str!("typed-since-1.4.1.txt")
        .lines()
        .map(|line| {
            let mut parts = line.splitn(3, '\t');
            let (name, now, why) = (parts.next().unwrap(), parts.next().expect("kind and default"), parts.next().unwrap_or(""));
            assert!(why.trim().len() >= 8, "{name}: say what the read site does");
            (name, (now, why))
        })
        .collect();
    let reread: std::collections::BTreeMap<&str, (&str, &str)> = include_str!("reread-since-1.4.1.txt")
        .lines()
        .map(|line| {
            let mut parts = line.splitn(4, '\t');
            let (name, was, now, why) = (parts.next().unwrap(), parts.next().expect("what it was"), parts.next().expect("what it is"), parts.next().unwrap_or(""));
            assert!(why.trim().len() >= 8 && was != now, "{name}: say what changed for a user");
            (name, (was, now))
        })
        .collect();
    let mut differing = Vec::new();
    let (mut seen, mut seen_reread) = (0, 0);
    for line in record.lines() {
        let name = line.split(' ').next().unwrap();
        let expected = match typed.get(name) {
            Some((now, _)) => {
                seen += 1;
                let rest = line.strip_prefix(&format!("{name} Text default=- ")).unwrap_or_else(|| panic!("{name}: only a Text line may be typed"));
                format!("{name} {now} {rest}")
            }
            None => line.to_string(),
        };
        let expected = match reread.get(name) {
            Some((was, now)) => {
                seen_reread += 1;
                let rest = expected.strip_prefix(&format!("{name} {was} ")).unwrap_or_else(|| panic!("{name}: reread-since-1.4.1.txt says it was {was}, the record says {expected}"));
                match now.split_once(" scope=") {
                    Some((now, scope)) => format!("{name} {now} scope={scope} {}", rest.split_once(' ').expect("scope and key").1),
                    None => format!("{name} {now} {rest}"),
                }
            }
            None => expected,
        };
        let now = find(name).map(|s| {
            let default = if s.default.is_empty() { "-" } else { s.default };
            format!("{} {:?} default={default} scope={:?} key={}", s.name, s.kind, s.scope, s.key)
        });
        if now.as_deref() != Some(&expected) {
            differing.push(format!("was: {expected}\nnow: {}", now.unwrap_or_else(|| "(gone)".into())));
        }
    }
    assert!(differing.is_empty(), "{}", differing.join("\n"));
    assert_eq!(seen, typed.len(), "typed-since-1.4.1.txt names a switch the record does not have");
    assert_eq!(seen_reread, reread.len(), "reread-since-1.4.1.txt names a switch the record does not have");
}

/// `switch::num` is for numbers, and a default written out at the read site
/// (`.unwrap_or(5)`) is the entry's.
#[test]
fn numbers_are_read_as_the_registry_says() {
    let number = |text: &str| text.trim().trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '_').replace('_', "").parse::<f64>().ok();
    let mut bad = Vec::new();
    for (file, text) in sources(&["crates", "apps"]) {
        for (at, _) in text.match_indices("switch::num::<") {
            let rest = &text[at..];
            // A name that is not written out (a loop over names) is its caller's to keep right.
            let Some(argument) = rest.split_once(">(").map(|(_, a)| a).filter(|a| a.starts_with("\"LARP_")) else { continue };
            let Some(&name) = names(argument).first() else { continue };
            let Some(entry) = find(name) else { continue };
            if !matches!(entry.kind, Kind::Int | Kind::Float) {
                bad.push(format!("{file}: {name} is read as a number but is {:?} in the registry", entry.kind));
            }
            let after = &rest[rest.find(name).unwrap() + name.len()..];
            if let Some(literal) = after.strip_prefix("\").unwrap_or(").and_then(|l| l.split(')').next())
                && let Some(literal) = number(literal)
                && number(entry.default) != Some(literal)
            {
                bad.push(format!("{file}: {name} defaults to {literal} here, to {:?} in the registry", entry.default));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

const TABLE_BEGIN: &str = "<!-- switch table: written from dilih-core's registry by scripts\\switch-docs.ps1, not by hand -->";
const TABLE_END: &str = "<!-- end of the switch table -->";

fn cell(text: &str) -> String {
    if text.is_empty() { "-".into() } else { text.replace('|', "\\|") }
}

/// The table of every switch in docs/SWITCHES.md is the registry's. To write it again
/// (scripts\switch-docs.ps1 does): run this test with `DILIH_WRITE_SWITCH_DOCS=1`.
#[test]
fn the_switch_table_of_the_docs_is_the_registry() {
    let mut table = format!("{TABLE_BEGIN}\n| Switch | Type | Default | Values | Read | By | What it does |\n|---|---|---|---|---|---|---|\n");
    for s in &REGISTRY {
        let kind = match s.kind {
            Kind::Bool(_) => "on/off".to_string(),
            kind => format!("{kind:?}"),
        };
        let scope = match s.scope {
            dilih_core::switch::Scope::Startup => "at start",
            dilih_core::switch::Scope::Live => "live",
            dilih_core::switch::Scope::Translate => "by the translation (in the shader cache's key)",
        };
        table.push_str(&format!("| `{}` | {kind} | {} | {} | {scope} | {} | {} |\n", s.name, cell(s.default), cell(s.allowed), s.owner, cell(s.doc)));
    }
    table.push_str(TABLE_END);
    let path = repo().join("docs/SWITCHES.md");
    let doc = std::fs::read_to_string(&path).expect("docs/SWITCHES.md").replace("\r\n", "\n");
    let (before, rest) = doc.split_once(TABLE_BEGIN).expect("docs/SWITCHES.md has the table's first line");
    let (old, after) = rest.split_once(TABLE_END).expect("docs/SWITCHES.md has the table's last line");
    if std::env::var_os("DILIH_WRITE_SWITCH_DOCS").is_some() {
        std::fs::write(&path, format!("{before}{table}{after}")).expect("docs/SWITCHES.md");
        return;
    }
    assert!(format!("{TABLE_BEGIN}{old}{TABLE_END}") == table, "docs/SWITCHES.md's switch table is not the registry's: run scripts\\switch-docs.ps1");
}

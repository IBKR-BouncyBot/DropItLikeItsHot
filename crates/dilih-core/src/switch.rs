//! The switch registry: every switch declared once ([`REGISTRY`]), and the
//! only place that reads one from the environment.
//!
//! **Names.** A switch is registered under its `LARP_<ID>` name. The
//! environment may give it as `DILIH_<ID>` too; when both are set,
//! `DILIH_<ID>` wins (it is the new name, `LARP_<ID>` the alias kept until
//! the product rename) and the line at start says so ([`set_line`]).
//!
//! Eleven switches older than larp are still read under `DARNER_<ID>` when
//! neither of those is set ([`DARNER`]).
//!
//! **Reading.** [`var`] and [`var_os`] are `std::env`'s with the alias, for
//! a value its owner parses. [`on`] reads an on/off switch: every one takes
//! the same words ([`Words`]), and its entry says only what unset reads as.
//! [`parsed`] and [`num`] read a number. A value is trimmed before it is
//! read (cmd's `set LARP_X=1 && ...` stores `"1 "`). All of these read the
//! environment at every call; a caller that wants a fixed answer keeps it
//! in a once-cell. [`on_once`] keeps the answer
//! in the entry (one atomic load afterwards), for new code. Live switches
//! are `larp_core::live`'s, which reads its environment through here.
//!
//! [`warn_odd_values`] says at start which switches are set to a value the
//! registry does not name for them.
//!
//! Nothing here panics: a value that does not parse is said once and read
//! as unset.

use std::env::VarError;
use std::ffi::{OsStr, OsString};
use std::str::FromStr;
use std::sync::atomic::{AtomicU8, Ordering};

pub use crate::registry::REGISTRY;

/// What an on/off switch reads unset as. The words are the same for every
/// switch: `1`, `on`, `true`, `yes` on; `0`, `off`, `false`, `no` and the
/// empty value off; case and surrounding whitespace ignored; any other value
/// on, with one warning for the run ([`value_on`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Words {
    /// Off when unset.
    Core,
    /// On when unset ([`value_on_by_default`]).
    CoreOn,
}

/// What a switch's value is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bool(Words),
    Int,
    Float,
    /// One of the words of `allowed` (`a|b|c`); its owner maps the word.
    Enum,
    List,
    /// A file or a folder.
    Path,
    /// Text its owner reads: a name, a pattern, or a value of several forms
    /// (`allowed` says which).
    Text,
}

/// When a switch is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Read at start (or at first use) and fixed for the run.
    Startup,
    /// May be flipped at a frame boundary (`larp_core::live`).
    Live,
    /// Read by the shader translation: part of the shader cache's key.
    Translate,
}

/// One switch.
#[derive(Debug)]
pub struct Switch {
    /// `LARP_<ID>`; `DILIH_<ID>` is accepted for it.
    pub name: &'static str,
    pub kind: Kind,
    /// The default as text (`"0"`/`"1"` for an on/off switch); empty: the
    /// read site's own (not recorded here yet).
    pub default: &'static str,
    /// The range or the values it takes, as text; empty: not recorded.
    pub allowed: &'static str,
    pub scope: Scope,
    /// Its place in the shader cache's key, from 1 ([`key_switches`]); 0:
    /// not part of the key.
    pub key: u8,
    /// The crate that reads it.
    pub owner: &'static str,
    pub doc: &'static str,
    /// [`on_once`]'s answer: 0 not read, 1 off, 2 on.
    pub(crate) once: AtomicU8,
}

impl Switch {
    /// Whether `value` (`None`: unset) turns this switch on; `false` for a
    /// switch that is not on/off.
    pub fn on_for(&self, value: Option<&OsStr>) -> bool {
        match self.kind {
            Kind::Bool(words) => words.on(self.name, value),
            _ => false,
        }
    }
}

impl Words {
    /// Whether `value` (`None`: unset) is on; `name` is only for the warning
    /// about a word that is not a switch word.
    pub fn on(self, name: &str, value: Option<&OsStr>) -> bool {
        match self {
            Words::Core => value_on(name, value),
            Words::CoreOn => value_on_by_default(name, value),
        }
    }
}

/// The entry of `name` (`LARP_<ID>`).
pub fn find(name: &str) -> Option<&'static Switch> {
    REGISTRY.binary_search_by(|s| s.name.cmp(name)).ok().map(|i| &REGISTRY[i])
}

/// The switches of the shader cache's key, in the key's order.
pub fn key_switches() -> Vec<&'static str> {
    let mut keyed: Vec<&Switch> = REGISTRY.iter().filter(|s| s.key != 0).collect();
    keyed.sort_by_key(|s| s.key);
    keyed.iter().map(|s| s.name).collect()
}

/// `DILIH_<ID>` for `LARP_<ID>`.
fn alias(name: &OsStr) -> Option<String> {
    Some(format!("DILIH_{}", name.to_str()?.strip_prefix("LARP_")?))
}

/// The switches that had a `DARNER_<ID>` name before larp: it is still read
/// when neither `DILIH_<ID>` nor `LARP_<ID>` is set, by the same words.
pub const DARNER: [&str; 11] = [
    "LARP_CONTROLS",
    "LARP_DARK_TITLE",
    "LARP_DSTORAGE_STAGING_MB",
    "LARP_DSTORAGE_WORKERS",
    "LARP_HDR",
    "LARP_HDR_MAX_NITS",
    "LARP_HDR_PAPER_WHITE",
    "LARP_MOUSE_INVERT_Y",
    "LARP_MOUSE_SENS",
    "LARP_TRAINER",
    "LARP_WHEEL_SCROLL_INVERT",
];

/// `DARNER_<ID>` for a `LARP_<ID>` of [`DARNER`].
fn old_name(name: &OsStr) -> Option<String> {
    let name = name.to_str().filter(|n| DARNER.contains(n))?;
    Some(format!("DARNER_{}", name.strip_prefix("LARP_")?))
}

/// `std::env::var_os`, with `DILIH_<ID>` read before `LARP_<ID>`, and
/// `DARNER_<ID>` after it for the switches of [`DARNER`]. Any other name is
/// read as it is.
pub fn var_os(name: impl AsRef<OsStr>) -> Option<OsString> {
    let name = name.as_ref();
    alias(name).and_then(std::env::var_os).or_else(|| std::env::var_os(name)).or_else(|| old_name(name).and_then(std::env::var_os))
}

/// `std::env::var`, with `DILIH_<ID>` read before `LARP_<ID>`.
pub fn var(name: impl AsRef<OsStr>) -> Result<String, VarError> {
    match var_os(name) {
        Some(value) => value.into_string().map_err(VarError::NotUnicode),
        None => Err(VarError::NotPresent),
    }
}

/// Whether the on/off switch `name` is on ([`Words`]). Reads
/// the environment at every call. A name that is not an on/off switch of
/// the registry is said once and off.
pub fn on(name: &str) -> bool {
    match find(name) {
        Some(s @ Switch { kind: Kind::Bool(_), .. }) => s.on_for(var_os(name).as_deref()),
        _ => {
            said_once(format!("{name} is not an on/off switch of the registry, read as off"));
            false
        }
    }
}

/// [`on`], read once for the run and kept in the entry.
pub fn on_once(name: &str) -> bool {
    let Some(s) = find(name) else { return on(name) };
    match s.once.load(Ordering::Relaxed) {
        0 => {
            let value = on(name);
            s.once.store(1 + u8::from(value), Ordering::Relaxed);
            value
        }
        v => v == 2,
    }
}

/// The switch `name` as a number (or anything else that parses): its value
/// trimmed. `None` when unset; a value that does not parse is said once and
/// `None`.
pub fn parsed<T: FromStr>(name: &str) -> Option<T> {
    let value = var(name).ok()?;
    let parsed = value.trim().parse().ok();
    if parsed.is_none() {
        said_once(format!("{name} has a value that does not parse, read as unset"));
    }
    parsed
}

/// The number of the switch `name`, its value trimmed: `None` when unset or
/// when the value does not parse (silently; [`warn_odd_values`] says it at
/// start). The default and the range stay with the caller
/// (`.unwrap_or(5).clamp(1, 64)`); the entry records them, and
/// `tests/sources.rs` holds a literal default to it.
pub fn num<T: FromStr>(name: &str) -> Option<T> {
    var(name).ok()?.trim().parse().ok()
}

/// One warning a message for the run.
fn said_once(message: String) {
    static SAID: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let Ok(mut said) = SAID.lock() else { return };
    if !said.contains(&message) {
        tracing::warn!("{message}");
        said.push(message);
    }
}

/// What to say of `value` when it is not one switch `s` takes, by its entry:
/// an on/off switch takes the switch words, a number a number (or a word its
/// `allowed` names, like `off`), and a switch whose `allowed` is a plain list
/// of words (`a|b|c`) one of them or its default. Any other switch takes what
/// its owner makes of it. An empty value is never odd.
fn odd_value(s: &Switch, value: &OsStr) -> Option<String> {
    let text = value.to_string_lossy();
    let v = text.trim();
    let named = |words: &mut dyn Iterator<Item = &str>| {
        for word in words {
            if word.eq_ignore_ascii_case(v) {
                return true;
            }
        }
        false
    };
    let odd = !v.is_empty()
        && match s.kind {
            Kind::Bool(_) => return matches!(said(Some(value)), Said::Unknown(_)).then(|| not_a_word(s.name, value)),
            Kind::Int | Kind::Float => v.parse::<f64>().is_err() && !named(&mut s.allowed.split(|c: char| !c.is_ascii_alphanumeric())),
            Kind::Enum => {
                let plain = !s.allowed.is_empty() && !s.allowed.contains([':', ';', '(', ',']) && !s.allowed.contains(" or ");
                plain && !named(&mut s.allowed.split('|').chain([s.default]))
            }
            Kind::List | Kind::Path | Kind::Text => false,
        };
    odd.then(|| match s.kind {
        Kind::Enum => format!("{}={v:?} is not one of its values ({}); read as its reader takes other words", s.name, s.allowed),
        _ => format!("{}={v:?} is not a number; read as unset or as its reader takes other words", s.name),
    })
}

/// The warning for a value of an on/off switch that is not a switch word.
fn not_a_word(name: &str, value: &OsStr) -> String {
    format!("{name}: {value:?} is not a switch word, read as on; use 1 or 0")
}

/// Switches that were removed: the name and what is said, once at the start
/// of a run, when it is still set ([`warn_odd_values`]). It is not read and
/// is no error, so an older command line or script keeps working.
// The name is written in two parts so that the checks that hold every quoted
// switch name in the sources to the registry (tests/sources.rs, the launcher's
// tests) do not take it for a switch.
pub const REMOVED: [(&str, &str); 2] = [
    (concat!("LARP_", "RT_CLARITY"), "RT clarity was removed; the game's own denoisers are used"),
    (concat!("LARP_", "FOG_TILE_BOUNDS"), "the fog tile fix is left out of this build while it is rewritten; the switch does nothing"),
];

/// At the start of a run: one warning for each switch set to a value that is
/// not one it takes ([`odd_value`]). The reading does not change. And one
/// info line for each removed switch that is set ([`REMOVED`]).
pub fn warn_odd_values() {
    for (name, message) in REMOVED {
        if var_os(name).is_some() {
            tracing::info!("{name} is set: {message}");
        }
    }
    for s in &REGISTRY {
        if let Some(message) = var_os(s.name).and_then(|value| odd_value(s, &value)) {
            said_once(message);
        }
    }
}

/// The line for the start of a run: every `LARP_*` and `DILIH_*` variable
/// set, by name (in capitals: Windows reads a name in any case), then the
/// names the registry does not know and the switches given under both names.
pub fn set_line() -> String {
    set_line_of(std::env::vars_os())
}

fn set_line_of(vars: impl Iterator<Item = (OsString, OsString)>) -> String {
    let mut set: Vec<(String, String)> = vars
        .map(|(k, v)| (k.to_string_lossy().to_ascii_uppercase(), v.to_string_lossy().into_owned()))
        .filter(|(k, _)| k.starts_with("LARP_") || k.starts_with("DILIH_"))
        .collect();
    set.sort();
    let larp_name = |k: &str| k.strip_prefix("DILIH_").map_or_else(|| k.to_string(), |id| format!("LARP_{id}"));
    let unknown: Vec<&str> = set.iter().map(|(k, _)| k.as_str()).filter(|k| find(&larp_name(k)).is_none() && !REMOVED.iter().any(|(r, _)| *r == larp_name(k))).collect();
    let both: Vec<&str> = set
        .iter()
        .filter_map(|(k, _)| k.strip_prefix("DILIH_").map(|id| (k.as_str(), format!("LARP_{id}"))))
        .filter(|(_, larp)| set.iter().any(|(k, _)| k == larp))
        .map(|(k, _)| k)
        .collect();
    let mut line = format!("switches set ({}):", set.len());
    for (k, v) in &set {
        line.push_str(&format!(" {k}={v}"));
    }
    if !unknown.is_empty() {
        line.push_str(&format!("; not known (a typo?): {}", unknown.join(" ")));
    }
    if !both.is_empty() {
        line.push_str(&format!("; given under both names, the DILIH_ one is read: {}", both.join(" ")));
    }
    line
}

/// Read a switch from a value already read (`None`: unset): off when unset
/// or an off word, on for an on word, and on with a warning for any other
/// value ([`Words::Core`]); `name` is only for the warning, which is made
/// once a name and value for the run.
pub fn value_on(name: &str, value: Option<&OsStr>) -> bool {
    match said(value) {
        Said::Unset | Said::Off => false,
        Said::On => true,
        Said::Unknown(value) => {
            said_once(not_a_word(name, value));
            true
        }
    }
}

/// [`value_on`] for a switch that is on by default: on when unset.
pub fn value_on_by_default(name: &str, value: Option<&OsStr>) -> bool {
    value.is_none() || value_on(name, value)
}

/// What a switch's raw value says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Said<'a> {
    Unset,
    Off,
    On,
    Unknown(&'a OsStr),
}

/// Classify a switch's raw value ([`Words`]). cmd keeps the space of
/// `set LARP_X=0 && ...`, hence the trim.
fn said(value: Option<&OsStr>) -> Said<'_> {
    let Some(value) = value else {
        return Said::Unset;
    };
    match value.to_string_lossy().trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Said::On,
        "" | "0" | "off" | "false" | "no" => Said::Off,
        _ => Said::Unknown(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said_str(value: &str) -> Said<'_> {
        said(Some(OsStr::new(value)))
    }

    #[test]
    fn unset_is_unset() {
        assert_eq!(said(None), Said::Unset);
    }

    #[test]
    fn off_words() {
        for value in ["0", "", "off", "OFF", "false", "No", " 0", "0 ", "0\r", " off "] {
            assert_eq!(said_str(value), Said::Off, "{value:?} should be an off word");
        }
    }

    #[test]
    fn on_words() {
        for value in ["1", "on", "yes", "TRUE", " 1 "] {
            assert_eq!(said_str(value), Said::On, "{value:?} should be an on word");
        }
    }

    #[test]
    fn other_values_are_unknown() {
        for value in ["2", "00", "offline", "disabled", "\"0\""] {
            assert_eq!(said_str(value), Said::Unknown(OsStr::new(value)), "{value:?} should not be a switch word");
        }
    }

    #[test]
    fn on_reads_unset_and_off_words_as_off_and_anything_else_as_on() {
        let on = |value: Option<&str>| value_on("LARP_TEST", value.map(OsStr::new));
        assert!(!on(None), "unset");
        assert!(!on(Some("0")), "\"0\", the documented off");
        assert!(!on(Some("")), "empty");
        assert!(on(Some("1")), "\"1\"");
        assert!(on(Some("garbage")), "an unknown word reads as on");
        assert!(on(Some("garbage")), "and again, though it is said once");
    }

    #[test]
    fn on_by_default_reads_unset_as_on_and_off_words_as_off() {
        let on = |value: Option<&str>| value_on_by_default("LARP_TEST", value.map(OsStr::new));
        assert!(on(None), "unset");
        assert!(on(Some("1")), "\"1\"");
        assert!(!on(Some("0")), "\"0\", the documented off");
        assert!(!on(Some(" off ")), "\"off\"");
        assert!(!on(Some("")), "empty");
    }

    /// Every on/off switch of the registry takes the standard words, with
    /// anything around them trimmed and in any case; only unset differs.
    #[test]
    fn every_on_off_switch_takes_the_standard_words_trimmed() {
        let mut seen = 0;
        for s in &REGISTRY {
            let Kind::Bool(words) = s.kind else { continue };
            seen += 1;
            for on in ["1", "on", "true", "yes", "1 ", " 1", "1\r", "1\r\n", "ON", " Yes ", "True\t"] {
                assert!(s.on_for(Some(OsStr::new(on))), "{}={on:?}", s.name);
            }
            for off in ["0", "off", "false", "no", "", " ", "0 ", " 0", "0\r", "OFF ", " No", "False\r\n"] {
                assert!(!s.on_for(Some(OsStr::new(off))), "{}={off:?}", s.name);
            }
            assert_eq!(s.on_for(None), words == Words::CoreOn, "{} unset", s.name);
        }
        assert!(seen > 300, "the registry's on/off switches");
    }

    /// cmd's `set LARP_X=5 && ...` stores `"5 "`: a number is read trimmed.
    #[test]
    fn a_number_is_read_trimmed() {
        // Not a switch: put together so the sources test does not look for it in the registry.
        const NAME: &str = concat!("LARP_", "TEST_NUM");
        // SAFETY: no other test reads or writes this name.
        unsafe { std::env::set_var(NAME, " 5 \r") };
        assert_eq!(num::<u32>(NAME), Some(5));
        assert_eq!(parsed::<u32>(NAME), Some(5));
        // SAFETY: as above.
        unsafe { std::env::set_var(NAME, "five") };
        assert_eq!(num::<u32>(NAME), None);
        // SAFETY: as above.
        unsafe { std::env::remove_var(NAME) };
        assert_eq!(num::<u32>(NAME), None);
    }

    #[test]
    fn a_value_a_switch_does_not_take_is_said() {
        let odd = |name: &str, value: &str| odd_value(find(name).unwrap_or_else(|| panic!("{name}")), OsStr::new(value));
        // On/off: the switch words, trimmed, in any case.
        assert_eq!(odd("LARP_WARP", "1 "), None);
        assert_eq!(odd("LARP_WARP", "OFF"), None);
        assert_eq!(odd("LARP_WARP", ""), None);
        assert_eq!(odd("LARP_WARP", "maybe").as_deref(), Some("LARP_WARP: \"maybe\" is not a switch word, read as on; use 1 or 0"));
        // A number, or a word its entry names.
        assert_eq!(odd("LARP_STALL_S", " 20 "), None);
        assert_eq!(odd("LARP_AUDIO_GAIN", "1.5"), None);
        assert_eq!(odd("LARP_CARD_RESERVE_MB", "off"), None);
        assert!(odd("LARP_STALL_S", "soon").is_some_and(|m| m.starts_with("LARP_STALL_S=\"soon\" is not a number")));
        // A plain list of words: one of them, or the default.
        assert_eq!(odd("LARP_REFLEX", " Boost "), None);
        assert_eq!(odd("LARP_MAP_MOUSE", "full"), None);
        assert!(odd("LARP_REFLEX", "fast").is_some_and(|m| m.starts_with("LARP_REFLEX=\"fast\" is not one of its values (off|on|boost)")));
        // Words with notes, paths and text: their owner's to read.
        assert_eq!(odd("LARP_AGILITY", "anything"), None);
        assert_eq!(odd("LARP_CAPTURE", "C:\\frames"), None);
    }

    #[test]
    fn the_registry_is_sorted_and_its_entries_agree_with_themselves() {
        assert!(REGISTRY.windows(2).all(|w| w[0].name < w[1].name), "sorted by name, no name twice");
        for s in &REGISTRY {
            assert!(s.name.starts_with("LARP_"), "{}", s.name);
            assert_eq!(s.key != 0, s.scope == Scope::Translate, "{}: the key's switches are the translation's", s.name);
            if let Kind::Bool(words) = s.kind {
                // The default is what unset reads as.
                assert_eq!(s.default, if words.on(s.name, None) { "1" } else { "0" }, "{}", s.name);
            }
        }
        let keys: Vec<u8> = { let mut k: Vec<u8> = REGISTRY.iter().map(|s| s.key).filter(|&k| k != 0).collect(); k.sort(); k };
        assert_eq!(keys, (1..=keys.len() as u8).collect::<Vec<_>>(), "key places run from 1 with no gap");
        assert!(find("LARP_SHADER_OPT").is_some() && find("LARP_no_such_switch").is_none());
    }

    #[test]
    fn the_start_line_names_what_is_set_unknown_names_and_doubles() {
        let vars = [("PATH", "x"), ("LARP_SHADER_OPT", "0"), ("DILIH_SHADER_OPT", "1"), ("LARP_Reflx", "boost"), ("DILIH_FAST_FP", "1")];
        let line = set_line_of(vars.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))));
        assert_eq!(
            line,
            "switches set (4): DILIH_FAST_FP=1 DILIH_SHADER_OPT=1 LARP_REFLX=boost LARP_SHADER_OPT=0; not known (a typo?): LARP_REFLX; \
             given under both names, the DILIH_ one is read: DILIH_SHADER_OPT"
        );
        assert_eq!(set_line_of(std::iter::empty()), "switches set (0):");
        // A removed switch is no typo and no switch: named as set, nothing more.
        let (removed, message) = REMOVED[0];
        assert!(find(removed).is_none() && message.starts_with("RT clarity was removed"));
        assert_eq!(set_line_of([(OsString::from(removed), OsString::from("crisp"))].into_iter()), format!("switches set (1): {removed}=crisp"));
    }

    /// The environment of the test process is shared: these names are this
    /// test's own.
    #[test]
    fn the_dilih_name_is_read_and_wins() {
        // SAFETY: no other test reads or writes these names.
        unsafe {
            std::env::set_var("LARP_TEST", "0");
            assert_eq!(var("LARP_TEST").as_deref(), Ok("0"));
            assert!(!on("LARP_TEST"));
            std::env::set_var("DILIH_TEST", "1");
            assert_eq!(var_os("LARP_TEST").as_deref(), Some(OsStr::new("1")));
            assert!(on("LARP_TEST"));
            assert_eq!(parsed::<u32>("LARP_TEST"), Some(1));
            std::env::set_var("DILIH_TEST", "many");
            assert_eq!(parsed::<u32>("LARP_TEST"), None, "said, not a panic");
            std::env::remove_var("DILIH_TEST");
            std::env::remove_var("LARP_TEST");
        }
        assert!(var("LARP_TEST").is_err());
        assert!(!on("LARP_not_a_switch"), "an unknown name is off");
        // The name before larp, for the switches that had one: read last.
        assert!(DARNER.iter().all(|n| find(n).is_some()), "every DARNER name is a switch");
        // SAFETY: no other test reads or writes these names.
        unsafe {
            std::env::set_var("DARNER_TRAINER", "1 ");
            assert!(on("LARP_TRAINER"));
            std::env::set_var("LARP_TRAINER", "0");
            assert!(!on("LARP_TRAINER"), "the LARP_ name wins");
            std::env::remove_var("LARP_TRAINER");
            std::env::remove_var("DARNER_TRAINER");
            std::env::set_var("DARNER_WARP", "1");
            assert!(!on("LARP_WARP"), "not a switch with a DARNER_ name");
            std::env::remove_var("DARNER_WARP");
        }
    }
}

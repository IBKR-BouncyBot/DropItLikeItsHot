//! Native programs for draws (`LARP_NATIVE_DRAWS`, off by default): hand-written code for a
//! title program in place of its translation, taken only when it reads and writes what the
//! translation does (engine milestone M4; the registry `dilih-pipeline` takes over).
//!
//! The folder's `<hash>.<stage>.native.dxil` is the program, and `<hash>.<stage>.native.reads`
//! beside it says what its code reads of the user data, one statement a line (`#` begins a
//! comment):
//!
//! ```text
//! dwords 20            # the size of its `b0 space0` buffer
//! user 8 0/Table/0     # it reads dword 8 as root parameter 0, a table, dword 0
//! user 14 4/Constants/1
//! zero 16              # it adds dword 16, the host's zero, to the row of every other read
//! ```
//!
//! The parts are those of the `shader replaced` line's interface. At the program's first use
//! ([`check`]) the file is refused, counted by its reason ([`Reason`]), and the translation
//! (or the folder's plain replacement) runs, unless:
//! - it is not on the refusal list ([`LISTED`]);
//! - every `user` line is a dword of the translation with the same root parameter, type and
//!   dword (a dword the translation does not read is not filled by the host);
//! - where the host's translations add the host's zero to their user-data rows
//!   (`larp_shader::emit::USER_ZERO`: NVIDIA, the stages of a graphics pipeline), it has a
//!   `zero` line: a row its code names is the read NVIDIA's drivers answer with stale values.
//!   The dword is the translation's own zero or one the translation leaves free, which is then
//!   added to the interface, so the host fills it with 0 on every card;
//! - its buffer is no larger than the interface's;
//! - its container binds only what the host declares for the program (the folder's check);
//! - its input elements are the translation's with their registers and types, and its outputs
//!   (and a mesh program's per-primitive outputs) are exactly the translation's.
//!
//! What a `.reads` file says of the code is its author's statement, as a `.views` file's is:
//! the layer has no reader for a container's code. The local shader build checks it against
//! the compiled code (no load of `b0 space0` at a constant row but the zero's).

use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use larp_shader::emit::{HostShader, USER_ZERO, UserData};
use larp_shader::{Container, FourCC, RootType};

use super::File;

const SUFFIX: &str = ".native.dxil";

/// Why a native program is not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reason {
    /// On the refusal list.
    Listed,
    /// No `.reads` file beside it, or one that does not parse.
    Declaration,
    /// A user-data dword it reads is not the translation's, or its buffer is larger.
    UserData,
    /// It reads user data at the rows its code names where the translation adds the host's
    /// zero, or its zero is a dword the translation uses for something else.
    ZeroRow,
    /// It binds a register the host does not declare for the program.
    Bindings,
    /// An input element is not the translation's.
    Inputs,
    /// Its outputs are not the translation's.
    Outputs,
}

const REASONS: [(Reason, &str); 7] = [
    (Reason::Listed, "listed"),
    (Reason::Declaration, "declaration"),
    (Reason::UserData, "user_data"),
    (Reason::ZeroRow, "zero_row"),
    (Reason::Bindings, "bindings"),
    (Reason::Inputs, "inputs"),
    (Reason::Outputs, "outputs"),
];

static ADOPTED: AtomicU64 = AtomicU64::new(0);
static REFUSED: [AtomicU64; REASONS.len()] = [const { AtomicU64::new(0) }; REASONS.len()];
/// Pipelines made with a twin, and without one ([`pair`]).
static PAIRS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// Pipeline sets of a pair's twin, and of its native one ([`bound`]).
static BOUND: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Programs never taken, as `<hash>.<stage>`: on every card, or (`true`) only where the
/// translations add the host's zero (NVIDIA).
const LISTED: [(&str, bool, &str); 4] = [
    ("89a622617919c92a.mesh", false, "vertices thrown far from palms, plants and ground cover (skuza-oss/vodka #16)"),
    ("adc5c689b0552cc2.mesh", false, "vertices thrown far from palms, plants and ground cover (skuza-oss/vodka #16)"),
    ("f841ad74ec6e7367.mesh", false, "a mesh program: its group size and output maxima are not checked here"),
    ("5bd95fdec765c0d6.mesh", false, "a mesh program: its group size and output maxima are not checked here"),
];

/// What a `.reads` file says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Reads {
    dwords: u32,
    user: Vec<UserData>,
    zero: Option<u32>,
}

/// A native program of the folder: its container and its `.reads` file, or why that is unusable.
pub(super) struct Native {
    pub(super) file: File,
    reads: Result<Reads, String>,
}

static FOLDER: OnceLock<HashMap<(String, &'static str), Native>> = OnceLock::new();

/// Whether `path` is a native program's file or its `.reads` (the folder's own reading leaves both out).
pub(super) fn is_file(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(SUFFIX) || n.ends_with(".native.reads"))
}

/// The key of `<hash>.<stage>.native.dxil`.
pub(super) fn key(name: &str) -> Option<(String, &'static str, larp_shader::ShaderKind)> {
    super::key(name, SUFFIX)
}

/// Whether `LARP_NATIVE_DRAWS` asks for any native program: not unset, empty, `0` or `off`.
fn asked_by(value: Option<&str>) -> bool {
    !matches!(value.map(str::trim), None | Some("" | "0" | "off"))
}

/// Whether `LARP_NATIVE_DRAWS`' value names the program `hash`: `1` or `all` every native
/// program of the folder, else those whose hash begins with one of the comma-separated values.
fn wanted(value: Option<&str>, hash: &str) -> bool {
    asked_by(value)
        && match value.map(str::trim) {
            Some("1" | "all") => true,
            list => list.unwrap_or_default().split(',').map(str::trim).any(|h| !h.is_empty() && hash.starts_with(h)),
        }
}

/// Whether the run asks for native programs (`LARP_NATIVE_DRAWS`).
pub(super) fn asked() -> bool {
    asked_by(dilih_core::env::var("LARP_NATIVE_DRAWS").ok().as_deref())
}

/// Reads the folder's native programs, once (`super::open`, with the switch set).
pub(super) fn open(dir: &Path) {
    FOLDER.get_or_init(|| {
        let switch = dilih_core::env::var("LARP_NATIVE_DRAWS").ok();
        let mut found = HashMap::new();
        let mut paths: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if !name.ends_with(SUFFIX) || !key(name).is_some_and(|k| wanted(switch.as_deref(), &k.0)) {
                continue;
            }
            match super::load(&path) {
                Ok((key, file)) => {
                    let reads = std::fs::read_to_string(path.with_extension("reads"))
                        .map_err(|e| format!("no .reads file beside it ({e})"))
                        .and_then(|t| parse(&t));
                    found.insert(key, Native { file, reads });
                }
                Err(why) => {
                    refuse(Reason::Declaration);
                    tracing::warn!(file = %path.display(), "native program refused: {why}");
                }
            }
        }
        tracing::info!(folder = %dir.display(), read = found.len(), "native programs for draws (LARP_NATIVE_DRAWS): folder read");
        found
    });
}

/// The native program for `hash` of `stage`, if the folder has one and the switch names it.
pub(super) fn file(hash: &str, stage: &str) -> Option<&'static Native> {
    let stage = super::STAGES.iter().find(|s| s.0 == stage)?.0;
    FOLDER.get()?.get(&(hash.to_owned(), stage))
}

/// The native programs read (each has no form for the wide view heap, and is part of the
/// replacements' identity).
pub(super) fn all() -> Vec<(&'static (String, &'static str), &'static Native)> {
    let mut all: Vec<_> = FOLDER.get().into_iter().flatten().collect();
    all.sort_unstable_by_key(|(k, _)| *k);
    all
}

fn parse(text: &str) -> Result<Reads, String> {
    let mut reads = Reads::default();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        let words: Vec<&str> = line.split_whitespace().collect();
        let bad = || format!("line {}: `{line}` is not `dwords <n>`, `user <dword> <root parameter>/<type>/<dword>` or `zero <dword>`", n + 1);
        let number = |w: &str| w.parse::<u32>().map_err(|_| bad());
        match words[..] {
            [] => {}
            ["dwords", d] => reads.dwords = number(d)?,
            ["zero", d] if reads.zero.is_none() => reads.zero = Some(number(d)?),
            ["user", index, place] => {
                let parts: Vec<&str> = place.split('/').collect();
                let [slot, root, dword] = parts[..] else { return Err(bad()) };
                let root = match root {
                    "Constants" => RootType::Constants,
                    "Table" => RootType::Table,
                    other => {
                        let code = other.strip_prefix("Other(").and_then(|o| o.strip_suffix(')')).ok_or_else(bad)?;
                        RootType::Other(number(code)?)
                    }
                };
                let slot = slot.parse::<u8>().map_err(|_| bad())?;
                reads.user.push(UserData { index: number(index)?, slot, root, dword: number(dword)? });
            }
            _ => return Err(bad()),
        }
    }
    let past = reads.user.iter().map(|u| u.index).chain(reads.zero).find(|&i| i >= reads.dwords);
    match past {
        Some(i) => Err(format!("it reads dword {i} of a buffer of {} dwords", reads.dwords)),
        None => Ok(reads),
    }
}

/// An element of a container's signature part: semantic name, index, register, component
/// type and mask.
type Element = (String, u32, u32, u32, u8);

/// The elements of signature part `part` (`ISG1`, `OSG1`, `PSG1`), sorted; none without the part.
fn signature(bytes: &[u8], part: FourCC) -> Vec<Element> {
    let read = || {
        let c = Container::parse(bytes).ok()?;
        let part = c.part(part)?.data;
        let word = |at: usize| part.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")));
        let (count, first) = (word(0)? as usize, word(4)? as usize);
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            // (stream +0, name +4, index +8, system value +12, component type +16, register +20, mask +24)
            let at = first + i * 32;
            let name_at = word(at + 4)? as usize;
            let name: String = part.get(name_at..)?.iter().take_while(|&&b| b != 0).map(|&b| char::from(b)).collect();
            out.push((name.to_ascii_uppercase(), word(at + 8)?, word(at + 20)?, word(at + 16)?, *part.get(at + 24)?));
        }
        out.sort();
        Some(out)
    };
    read().unwrap_or_default()
}

fn elements(e: &[Element]) -> String {
    let text: Vec<String> = e.iter().map(|e| format!("{}{} v{} type {} mask {:#x}", e.0, e.1, e.2, e.3, e.4)).collect();
    if text.is_empty() { "none".to_owned() } else { text.join(", ") }
}

/// The interface native program `name` (`<hash>.<stage>`) runs with, the translation's
/// (`host`) with the program's zero added where the translation has none, or why the program
/// is refused. `zero_rows`: the host's translations of this stage add the host's zero to
/// their user-data rows. `undeclared`: the first register the container binds that an
/// interface does not declare (the folder's check).
pub(super) fn check(
    name: &str,
    host: &HostShader,
    reads: &Result<Reads, String>,
    native: &[u8],
    zero_rows: bool,
    undeclared: impl Fn(&HostShader) -> Option<String>,
) -> Result<HostShader, (Reason, String)> {
    if let Some((_, _, why)) = LISTED.iter().find(|(n, zero_only, _)| *n == name && (!zero_only || zero_rows)) {
        return Err((Reason::Listed, format!("it is on the refusal list: {why}")));
    }
    let reads = reads.as_ref().map_err(|why| (Reason::Declaration, why.clone()))?;
    if let Some(u) = reads.user.iter().find(|u| !host.user_data.contains(u)) {
        let why = format!("it reads user-data dword {} as {}/{:?}/{}, which the translation does not", u.index, u.slot, u.root, u.dword);
        return Err((Reason::UserData, why));
    }
    let mut with = host.clone();
    let zero = RootType::Other(USER_ZERO);
    match reads.zero {
        None if zero_rows && !reads.user.is_empty() => {
            let why = "it reads its user data at the rows its code names; this host's translations add the host's zero to each row (NVIDIA answers such reads with stale values)";
            return Err((Reason::ZeroRow, why.to_owned()));
        }
        None => {}
        Some(index) => match host.user_data.iter().find(|u| u.index == index) {
            Some(u) if u.root == zero => {}
            Some(u) => {
                let why = format!("its zero is user-data dword {index}, the translation's {}/{:?}/{}", u.slot, u.root, u.dword);
                return Err((Reason::ZeroRow, why));
            }
            None => with.user_data.push(UserData { index, slot: 0, root: zero, dword: 0 }),
        },
    }
    if reads.dwords > with.user_data_dwords() {
        let why = format!("its user-data buffer has {} dwords, the interface {}", reads.dwords, with.user_data_dwords());
        return Err((Reason::UserData, why));
    }
    if let Some(binding) = undeclared(&with) {
        return Err((Reason::Bindings, format!("it binds {binding}, which the host does not declare for this program")));
    }
    let (ours, theirs) = (signature(native, FourCC::ISG1), signature(&host.dxil, FourCC::ISG1));
    // (it may read fewer inputs and fewer of their components)
    let known = |e: &Element| theirs.iter().any(|t| (&t.0, t.1, t.2, t.3) == (&e.0, e.1, e.2, e.3) && e.4 & !t.4 == 0);
    if let Some(e) = ours.iter().find(|e| !known(e)) {
        let why = format!("its input {} is not one of the translation's ({})", elements(std::slice::from_ref(e)), elements(&theirs));
        return Err((Reason::Inputs, why));
    }
    for part in [FourCC::OSG1, FourCC::PSG1] {
        let (ours, theirs) = (signature(native, part), signature(&host.dxil, part));
        if ours != theirs {
            return Err((Reason::Outputs, format!("its outputs are {}, the translation's {}", elements(&ours), elements(&theirs))));
        }
    }
    Ok(with)
}

fn refuse(reason: Reason) {
    let at = REASONS.iter().position(|r| r.0 == reason).expect("every reason is listed");
    REFUSED[at].fetch_add(1, Relaxed);
}

/// [`check`] for the folder's native program of `hash` and `stage`, counted and said: the
/// program and the interface it runs with, or nothing (the caller goes on without it).
pub(super) fn adopt(
    hash: &str,
    stage: &str,
    host: &HostShader,
    undeclared: impl Fn(&File, &HostShader) -> Option<String>,
) -> Option<(&'static File, HostShader)> {
    let native = file(hash, stage)?;
    // The wide heap's slots are not the ones this container was compiled with.
    let wide = larp_shader::emit::view_heap_limit() == (1 << 21) - 1;
    let zero_rows = larp_shader::emit::nv_user_zero() && stage != "compute";
    let checked = if wide {
        Err((Reason::Bindings, "it is compiled for the 1,000,000-view heap, the run has the wider one".to_owned()))
    } else {
        check(&format!("{hash}.{stage}"), host, &native.reads, &native.file.bytes, zero_rows, |with| undeclared(&native.file, with))
    };
    match checked {
        Ok(with) => {
            ADOPTED.fetch_add(1, Relaxed);
            tracing::info!(hash, stage, file = %native.file.path.display(), zero_rows, "native program adopted: its interface is the translation's");
            Some((&native.file, with))
        }
        Err((reason, why)) => {
            refuse(reason);
            let reason = REASONS.iter().find(|r| r.0 == reason).map_or("", |r| r.1);
            tracing::warn!(hash, stage, file = %native.file.path.display(), reason, "native program refused: {why}; the program runs as without it");
            None
        }
    }
}

/// `LARP_NATIVE_DRAWS_LIVE` (live, `larp_core::live`; on by default): whether a bind of a
/// pipeline made with a native program runs it, or (`0`) its twin made as without the native
/// programs. For in-run A/B arms of `LARP_NATIVE_DRAWS`, which says at start what is made.
#[inline]
pub(crate) fn live_on() -> bool {
    static ENV: OnceLock<bool> = OnceLock::new();
    let env = || dilih_core::switch::on("LARP_NATIVE_DRAWS_LIVE");
    larp_core::live::NATIVE_DRAWS_LIVE.on_or(|| *ENV.get_or_init(env))
}

/// Whether twins without the native programs are made at all (`larp_core::live::twins`; read
/// once): else a pipeline with a native program is made once, and every bind takes it.
pub(crate) fn twins() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::live::twins(&larp_core::live::NATIVE_DRAWS_LIVE))
}

/// The host pipelines of one pipeline state, from `make(native)`: the one the run makes, and
/// where it has a native program (`native`) also its twin made as without the native programs.
/// The twin first: what the last one made leaves for its caller (its blob's name) is the
/// first's, as without a twin. No twin without the pipeline.
pub(crate) fn pair<P>(native: bool, mut make: impl FnMut(bool) -> Option<P>) -> (Option<P>, Option<P>) {
    if !native {
        return (make(true), None);
    }
    let twin = make(false);
    let made = make(true);
    if made.is_some() {
        let pairs = &PAIRS[usize::from(twin.is_none())];
        if pairs.fetch_add(1, Relaxed) == 0 && twin.is_none() {
            tracing::warn!("native programs: a pipeline's twin without them could not be made; LARP_NATIVE_DRAWS_LIVE=0 leaves such pipelines native");
        }
    }
    let twin = if made.is_some() { twin } else { None };
    (made, twin)
}

/// A host pipeline of a pair was set on a list: the native one, or its twin.
#[inline]
pub(crate) fn bound(native: bool) {
    BOUND[usize::from(native)].fetch_add(1, Relaxed);
}

/// Pipelines made with a twin, and without one (the twin was refused); pipeline sets of the
/// twins and of the native ones, since the start.
fn live_counts() -> [u64; 4] {
    [PAIRS[0].load(Relaxed), PAIRS[1].load(Relaxed), BOUND[0].load(Relaxed), BOUND[1].load(Relaxed)]
}

/// At a frame boundary, after the live switches' (`larp_core::live::frame`): says
/// [`live_counts`] at the first frame with a pair and whenever the arm has changed since the
/// last frame, so the log shows each arm's pipeline sets (the other arm's count stands still).
#[inline]
pub(crate) fn frame() {
    // (0, 1: the arm last said; 2: none yet)
    static SAID: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(2);
    if PAIRS[0].load(Relaxed) != 0 {
        let on = u8::from(live_on());
        if SAID.swap(on, Relaxed) != on {
            report();
        }
    }
}

/// Says [`live_counts`], where a pipeline has a native program (under the live switches'
/// target, which the minimal log keeps once the world runs).
pub(super) fn report() {
    let [pairs, twinless, translated, native] = live_counts();
    if pairs + twinless > 0 {
        tracing::info!(
            target: "larp_core::live",
            pairs,
            twinless,
            sets_translated = translated,
            sets_native = native,
            now = if live_on() { "native" } else { "translated" },
            "native programs for draws (LARP_NATIVE_DRAWS_LIVE): pipelines made with a twin, without one; pipeline sets by arm since the start; the arm binds take now"
        );
    }
}

/// Native programs adopted, and refused by reason, since the start.
pub fn counts() -> (u64, Vec<(&'static str, u64)>) {
    (ADOPTED.load(Relaxed), REASONS.iter().zip(&REFUSED).map(|(r, n)| (r.1, n.load(Relaxed))).collect())
}

#[cfg(test)]
mod tests;

//! XGameSave: the user's game saves, kept on the host under the title's
//! data directory, next to persistent local storage (`runtime::Title::
//! saves`), never in the cache. A provider is a folder per user and
//! service configuration, a container a folder in it.
//!
//! An update is all or nothing, as documented: each one writes a complete
//! new version of the container (`v<N>.new/`, unchanged blobs hard-linked
//! from the previous version), flushed to disk, and one directory rename
//! commits it (`v<N>`); the highest committed version is the container.
//! A crash leaves the old version or the new one, never a mix; leftovers
//! are removed on sight. Deleting a container renames it away first.
//!
//! Names are exact: a version's `manifest` holds the container's name, its
//! display name and the blob names (blob `i` is the file `i`), so case,
//! characters the host forbids, reserved device names and length never
//! reach a file name. A container's folder is its name made safe (and
//! shortened) plus a hash of the exact name, so names differing only in
//! case get different folders. Offline there is no cloud copy, so nothing
//! ever needs a sync.
//!
//! Nothing under a provider's root is removed but the layer's own leftovers: a folder
//! of no layout the saves had is left as it is, and an old-layout folder is kept,
//! renamed, once its converted copy was checked ([`scan`], issue #350).
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::{CString, c_char, c_void};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::xasync::{self, AsyncBlock, E_INVALIDARG};
use super::xgameruntime::{
    Guid, HRESULT, Interface, Methods, Object, S_OK, add_ref, missing, put, text,
};
use super::{storage, xuser};
use crate::runtime;

pub const PROVIDER: Guid = Guid::new(
    0x704c_3f58,
    0xe629,
    0x4cc2,
    [0xb1, 0x97, 0x30, 0x51, 0x1b, 0x99, 0x6f, 0xe2],
);
/// As the title (2026) asks for it; every slot it calls takes
/// the public API's arguments in the same order as under the provider's
/// own id (older titles).
pub const IID_2026: Guid = Guid::new(
    0x1bff_f3af,
    0xf14a,
    0x40a3,
    [0x8e, 0x35, 0x9a, 0xda, 0x90, 0x65, 0x93, 0xf9],
);

pub static OBJECT: Object = Object::new("game save", &VTABLE);
pub const INTERFACES: &[Interface] =
    &[(PROVIDER, PROVIDER, &OBJECT), (PROVIDER, IID_2026, &OBJECT)];

// The public API's error codes.
pub const INVALID_CONTAINER_NAME: HRESULT = 0x8083_0001_u32 as i32;
pub const NO_ACCESS: HRESULT = 0x8083_0002_u32 as i32;
pub const OUT_OF_LOCAL_STORAGE: HRESULT = 0x8083_0003_u32 as i32;
pub const UPDATE_TOO_BIG: HRESULT = 0x8083_0005_u32 as i32;
pub const QUOTA_EXCEEDED: HRESULT = 0x8083_0006_u32 as i32;
pub const BUFFER_TOO_SMALL: HRESULT = 0x8083_0007_u32 as i32;
pub const BLOB_NOT_FOUND: HRESULT = 0x8083_0008_u32 as i32;

/// Per user and title, as documented.
const QUOTA: u64 = 256 << 20;
/// What one update may write in all, as documented.
const MAX_UPDATE: usize = 16 << 20;
const MANIFEST: &str = "manifest";
/// Readable part of a container's folder name, at most.
const READABLE: usize = 100;

/// Every save operation, so none sees another's half-made version.
static SAVES: Mutex<()> = Mutex::new(());

fn saves_lock() -> std::sync::MutexGuard<'static, ()> {
    SAVES.lock().unwrap_or_else(|e| e.into_inner())
}

/// `name` as a file name: letters, digits, `-` and `_` stay, every other
/// byte becomes `%XX`. The result never contains a dot.
fn file_name(name: &str) -> String {
    name.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The name behind a file name from [`file_name`]; `None` for other files.
fn decode(file: &str) -> Option<String> {
    if file.contains('.') {
        return None;
    }
    let mut out = Vec::new();
    let mut bytes = file.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let hex = [bytes.next()?, bytes.next()?];
            out.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).ok()
}

/// The container's folder: its name made safe, cut short, then `~` and a
/// hash of the exact name (64-bit FNV-1a, stable across builds).
fn container_dir(root: &Path, name: &str) -> PathBuf {
    let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    let mut readable = file_name(name);
    readable.truncate(READABLE); // ASCII only
    root.join(format!("{readable}~{hash:016x}"))
}

/// Documented: the path part (up to the last `/`) letters, digits, `_` and
/// `/`; the file part letters, digits, `_`, `.` and `-`, not empty, not
/// ending in `.`, no `..`; 256 characters at most.
fn valid_container(name: &str) -> bool {
    let (path, file) = name.rsplit_once('/').unwrap_or(("", name));
    name.len() <= 256
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'/')
        && !file.is_empty()
        && !file.ends_with('.')
        && !file.contains("..")
        && file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// A committed version of a container.
struct Version {
    dir: PathBuf,
    /// Includes occupied newer numbers whose version could not be read.
    highest: u64,
    name: String,
    display: String,
    /// Blob names; blob `i` is the file `i`.
    blobs: Vec<String>,
}

impl Version {
    fn blob(&self, i: usize) -> PathBuf {
        self.dir.join(i.to_string())
    }

    fn sizes(&self) -> Vec<(String, u64)> {
        let size = |i| std::fs::metadata(self.blob(i)).map_or(0, |m| m.len());
        let blobs = self.blobs.iter().enumerate();
        blobs.map(|(i, n)| (n.clone(), size(i))).collect()
    }
}

/// The manifest: length-prefixed strings (u32 LE): container name, display
/// name, then each blob name.
fn manifest(name: &str, display: &str, blobs: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    for s in [name, display].into_iter().chain(blobs.iter().copied()) {
        out.extend_from_slice(&(s.len() as u32).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
    }
    out
}

fn parse_manifest(bytes: &[u8]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let (len, tail) = rest.split_first_chunk::<4>()?;
        let len = u32::from_le_bytes(*len) as usize;
        out.push(String::from_utf8(tail.get(..len)?.to_vec()).ok()?);
        rest = &tail[len..];
    }
    (out.len() >= 2).then_some(out)
}

fn version_number(name: &str) -> Option<u64> {
    let digits = name.strip_prefix('v')?;
    if digits.is_empty() || digits.starts_with('0') || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The recovery rule: establish a readable version before pruning
/// any older one. A broken newer directory keeps its number, not its priority.
fn current(dir: &Path) -> std::io::Result<Option<Version>> {
    let mut committed = Vec::new();
    let mut highest = 0;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let file = entry.file_name();
        let file = file.to_string_lossy();
        if let Some(n) = version_number(&file) {
            highest = highest.max(n);
            if entry.file_type()?.is_dir() { committed.push(n); }
        } else if file.strip_suffix(".new").and_then(version_number).is_some() {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    committed.sort_unstable_by(|a, b| b.cmp(a));
    for (i, number) in committed.iter().enumerate() {
        let path = dir.join(format!("v{number}"));
        let manifest = match std::fs::read(path.join(MANIFEST)) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        let Some(mut names) = parse_manifest(&manifest) else { continue };
        let blobs = names.split_off(2);
        let Ok([name, display]) = <[String; 2]>::try_from(names) else { continue };
        let expected = container_dir(Path::new(""), &name);
        if !dir.file_name().zip(expected.file_name()).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b)) {
            continue;
        }
        let complete = (0..blobs.len()).try_fold(true, |ok, b| -> std::io::Result<bool> {
            match std::fs::metadata(path.join(b.to_string())) {
                Ok(m) => Ok(ok && m.is_file()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
                Err(e) => Err(e),
            }
        })?;
        if !complete { continue; }
        for old in &committed[i + 1..] {
            let _ = std::fs::remove_dir_all(dir.join(format!("v{old}")));
        }
        return Ok(Some(Version { dir: path, highest, name, display, blobs }));
    }
    if highest == 0 { Ok(None) } else {
        Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "no complete committed save version"))
    }
}

/// The version of container `name` in `dir`; none for a missing container
/// or another name that hashes alike.
fn current_named(dir: &Path, name: &str) -> std::io::Result<Option<Version>> {
    match current(dir) {
        Ok(v) => Ok(v.filter(|v| v.name == name)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// A blob of a new version: new data, or the previous version's file.
enum Source<'a> {
    Data(&'a [u8]),
    Kept(PathBuf),
}

/// Writes version `number` of the container in `dir` and commits it.
fn commit(
    dir: &Path,
    number: u64,
    name: &str,
    display: &str,
    blobs: &[(&str, Source<'_>)],
) -> std::io::Result<()> {
    let staged = dir.join(format!("v{number}.new"));
    if staged.exists() {
        std::fs::remove_dir_all(&staged)?;
    }
    std::fs::create_dir_all(&staged)?;
    let write = |path: PathBuf, data: &[u8]| -> std::io::Result<()> {
        let mut file = std::fs::File::create(path)?;
        file.write_all(data)?;
        file.sync_all()
    };
    for (i, (_, source)) in blobs.iter().enumerate() {
        let path = staged.join(i.to_string());
        match source {
            Source::Data(data) => write(path, data)?,
            // Files are never changed in place, so sharing one is safe.
            Source::Kept(from) => std::fs::hard_link(from, &path)
                .or_else(|_| std::fs::copy(from, &path).map(drop))?,
        }
    }
    let names: Vec<&str> = blobs.iter().map(|(n, _)| *n).collect();
    write(staged.join(MANIFEST), &manifest(name, display, &names))?;
    std::fs::rename(&staged, dir.join(format!("v{number}")))?;
    Ok(())
}

/// Why a folder under a provider's root is not read as a container (for the open's line, names only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Skip {
    /// A container's folder (`<name>~<hash>`) with no save version in it.
    NoVersion,
    /// A container's folder with versions, none of them whole and of the name its folder says.
    NoWholeVersion,
    /// The old layout, left as it is (`LARP_SAVE_MIGRATE=0`).
    OldLayoutKept,
    /// The old layout, not converted (a copy or its check failed, or a save of that name differs).
    NotConverted,
    /// No layout the saves ever had: left alone, never changed.
    NotASave(&'static str),
}

impl Skip {
    fn why(self) -> &'static str {
        match self {
            Skip::NoVersion => "no save version in it",
            Skip::NoWholeVersion => "no whole save version of its name",
            Skip::OldLayoutKept => "old layout, not converted (LARP_SAVE_MIGRATE=0)",
            Skip::NotConverted => "old layout, not converted",
            Skip::NotASave(why) => why,
        }
    }
}

/// What a provider's root holds: the containers by exact name, and the folders read as none, by
/// folder name.
struct Scan {
    found: Vec<(String, PathBuf)>,
    skipped: Vec<(String, Skip)>,
}

/// `LARP_SAVE_MIGRATE=0` (on by default): folders of the old one-file-per-blob layout are left as
/// they are instead of converted (issue #350).
fn migrate_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_SAVE_MIGRATE").is_ok_and(|v| v.trim() == "0"))
}

/// Says `line` once a run for folder `folder` (a warning or not): the scan runs at every quota
/// look, its notes are said once.
fn say_once(folder: &str, line: impl FnOnce() -> String, warn: bool) {
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.iter().any(|f| f == folder) || said.len() >= 256 {
        return;
    }
    said.push(folder.to_owned());
    if warn {
        tracing::warn!("{}", line());
    } else {
        tracing::info!("{}", line());
    }
}

/// The line of a provider's open: the containers found and the folders read as none, by name
/// alone (issue #350: a log showed nothing of the saves a run found). Said when it differs from the
/// last open's.
fn opened_line(config: &str, scan: &Scan) -> String {
    const MOST: usize = 40;
    let list = |names: Vec<String>| {
        let more = names.len().saturating_sub(MOST);
        let mut text = names.into_iter().take(MOST).collect::<Vec<_>>().join(", ");
        if more > 0 {
            text.push_str(&format!(" and {more} more"));
        }
        text
    };
    let found = list(scan.found.iter().map(|(name, _)| name.clone()).collect());
    let mut line = format!("saves: configuration {config}: {} save slot(s) found ({found})", scan.found.len());
    if !scan.skipped.is_empty() {
        let skipped = list(scan.skipped.iter().map(|(folder, why)| format!("{folder} ({})", why.why())).collect());
        line.push_str(&format!("; {} folder(s) not read as a save: {skipped}", scan.skipped.len()));
    }
    line
}

fn say_opened(config: &str, scan: &Scan) {
    static LAST: Mutex<String> = Mutex::new(String::new());
    let line = opened_line(config, scan);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last != line {
        tracing::info!("{line}");
        *last = line;
    }
}

/// Whether `folder` is named as [`container_dir`] names one: anything, `~`, 16 hex digits.
fn is_container_dir(folder: &str) -> bool {
    folder.rsplit_once('~').is_some_and(|(_, hash)| hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The containers under a provider's root, by exact name; containers in
/// the old one-file-per-blob layout are converted first.
fn containers(root: &Path) -> Vec<(String, PathBuf)> {
    scan(root, migrate_on()).found
}

/// Reads a provider's root (`migrate`: [`migrate_on`]). Nothing in it is ever removed but our own
/// leftovers (`<name>~<hash>.gone`, a deletion's): a folder of no layout the saves had is left as it
/// is, and a converted old-layout folder is kept, renamed `<name>.migrated-<date>-<time>` (issue
/// #350: up to 1.4 any folder without `~` and `.` was taken for the old layout, copied without its
/// subfolders and removed whole).
fn scan(root: &Path, migrate: bool) -> Scan {
    let mut scan = Scan { found: Vec::new(), skipped: Vec::new() };
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let path = entry.path();
        let file = entry.file_name().to_string_lossy().into_owned();
        // Plain files (and links) at the root are no container: left alone.
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        if file.strip_suffix(".gone").is_some_and(is_container_dir) {
            let _ = std::fs::remove_dir_all(&path);
        } else if file.contains(".migrated-") {
            // A converted old-layout folder, kept as it was.
        } else if file.contains('~') {
            match current(&path) {
                Ok(Some(v)) => scan.found.push((v.name, path)),
                Ok(None) => scan.skipped.push((file, Skip::NoVersion)),
                Err(_) => scan.skipped.push((file, Skip::NoWholeVersion)),
            }
        } else {
            let layout = match decode(&file) {
                Some(name) => old_layout(&path, &name).map(|blobs| (blobs, name)),
                None => Err("not a save layout"),
            };
            match layout {
                Err(why) => {
                    say_once(&file, || format!("saves: left alone (not a save layout): {file} ({why})"), true);
                    scan.skipped.push((file, Skip::NotASave(why)));
                }
                Ok(_) if !migrate => {
                    say_once(&file, || format!("saves: an old-layout save folder left as it is (LARP_SAVE_MIGRATE=0): {file}"), false);
                    scan.skipped.push((file, Skip::OldLayoutKept));
                }
                Ok((blobs, name)) => match self::migrate(root, &name, &path, &blobs) {
                    Some(dir) => scan.found.push((name, dir)),
                    None => scan.skipped.push((file, Skip::NotConverted)),
                },
            }
        }
    }
    // A converted folder whose rename failed meets its container twice.
    scan.found.sort();
    scan.found.dedup();
    scan.skipped.sort_by(|a, b| a.0.cmp(&b.0));
    scan
}

/// The blob files of `dir` if it has exactly the old layout's shape, else why not: a folder named
/// by a container's encoded name (not a version's `v<N>`), holding only files, each a blob named by
/// its encoded name or the `.display` file, at least one blob and no version's `manifest`.
fn old_layout(dir: &Path, name: &str) -> Result<Vec<(String, PathBuf)>, &'static str> {
    if !valid_container(name) {
        return Err("not a container's name");
    }
    if version_number(name).is_some() {
        return Err("a save version's folder");
    }
    let mut blobs = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|_| "not readable")? {
        let entry = entry.map_err(|_| "not readable")?;
        if !entry.file_type().map_err(|_| "not readable")?.is_file() {
            return Err("holds folders");
        }
        let file = entry.file_name();
        let file = file.to_str().ok_or("holds files of another kind")?;
        if file == ".display" {
            continue;
        }
        if file == MANIFEST {
            return Err("holds a save version's manifest");
        }
        let blob = decode(file).ok_or("holds files of another kind")?;
        blobs.push((blob, entry.path()));
    }
    if blobs.is_empty() {
        return Err("holds no save files");
    }
    blobs.sort();
    Ok(blobs)
}

/// The local time as `<yyyymmdd>-<hhmmss>`.
fn stamp() -> String {
    let mut t = windows_sys::Win32::Foundation::SYSTEMTIME::default();
    // SAFETY: a plain query into a structure of ours.
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// Copies a container of the old layout (`old`, its `blobs` from [`old_layout`], a `.display`
/// file) into a committed version, checks the version holds exactly those blobs with the same
/// bytes, then renames `old` to `<name>.migrated-<date>-<time>`; it is never removed. `None`
/// (and `old` left as it is) when any step fails, or when a save of that name is there already
/// and holds something else.
fn migrate(root: &Path, name: &str, old: &Path, blobs: &[(String, PathBuf)]) -> Option<PathBuf> {
    let folder = old.file_name()?.to_string_lossy().into_owned();
    let failed = |why: String| {
        say_once(&folder, || format!("saves: an old-layout save folder not converted, left as it is: {folder} ({why})"), true);
        None
    };
    let display = match std::fs::read_to_string(old.join(".display")) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return failed(format!("its .display: {e}")),
    };
    let mut data = Vec::with_capacity(blobs.len());
    for (blob, path) in blobs {
        match std::fs::read(path) {
            Ok(bytes) => data.push((blob.as_str(), bytes)),
            Err(e) => return failed(format!("a save file: {e}")),
        }
    }
    let dir = container_dir(root, name);
    let had = match current_named(&dir, name) {
        Ok(v) => v.is_some(),
        Err(e) => return failed(format!("its converted folder: {e}")),
    };
    // A crash after the commit and before the rename: the version is there already.
    if !had {
        let sources: Vec<_> = data.iter().map(|(n, d)| (*n, Source::Data(d))).collect();
        if let Err(e) = commit(&dir, 1, name, &display, &sources) {
            return failed(format!("the copy: {e}"));
        }
    }
    // The copy read back: the same blob names, display name and bytes.
    let Ok(Some(v)) = current_named(&dir, name) else { return failed("the copy is not readable".to_owned()) };
    let same = v.display == display
        && v.blobs.len() == data.len()
        && data.iter().all(|(n, d)| {
            v.blobs.iter().position(|b| b == n).is_some_and(|i| std::fs::read(v.blob(i)).is_ok_and(|got| got == *d))
        });
    if !same {
        return failed(if had { "a save of that name is there already and differs; both kept".to_owned() } else { "the copy differs".to_owned() });
    }
    let base = format!("{folder}.migrated-{}", stamp());
    let mut kept = old.with_file_name(&base);
    let mut n = 2;
    while kept.exists() {
        kept = old.with_file_name(format!("{base}-{n}"));
        n += 1;
    }
    match std::fs::rename(old, &kept) {
        Ok(()) => tracing::info!(
            "saves: an old-layout save folder converted to the versioned layout, the folder kept as {}: {folder}",
            kept.file_name().map_or(String::new(), |f| f.to_string_lossy().into_owned())
        ),
        // Read again at the next look: the same save, renamed then.
        Err(e) => say_once(&folder, || format!("saves: an old-layout save folder converted, but not renamed ({e}); kept as it is: {folder}"), true),
    }
    Some(dir)
}

fn used_bytes(root: &Path) -> u64 {
    containers(root)
        .iter()
        .filter_map(|(name, dir)| current_named(dir, name).ok().flatten())
        .map(|v| v.sizes().iter().map(|(_, size)| size).sum::<u64>())
        .sum()
}

struct Provider {
    root: PathBuf,
}
struct Container {
    name: String,
    dir: PathBuf,
}
struct Update {
    name: String,
    dir: PathBuf,
    display: Option<String>,
    /// Blob writes (`Some`) and deletions (`None`), in order.
    changes: Vec<(String, Option<Vec<u8>>)>,
}

/// A handle we gave out.
fn get<'a, T>(handle: *const T) -> Option<&'a T> {
    // SAFETY: handles are boxes we created and the title has not closed.
    unsafe { handle.as_ref() }
}
fn give<T>(value: T) -> *mut T {
    Box::into_raw(Box::new(value))
}
fn take<T>(handle: *mut T) {
    if !handle.is_null() {
        // SAFETY: as in `get`; closing ends the handle.
        drop(unsafe { Box::from_raw(handle) });
    }
}

impl Provider {
    /// The provider for the only user and `config` (the service
    /// configuration id), under `saves`. An empty id names no
    /// configuration, like none: as a folder name it would be the user's
    /// folder itself, where the other configurations' folders are.
    fn open(saves: &Path, config: Option<&str>) -> Result<Provider, HRESULT> {
        let config = config.filter(|c| !c.is_empty()).unwrap_or("default");
        let root = saves
            .join(format!("{:016X}", xuser::XUID))
            .join(file_name(config));
        std::fs::create_dir_all(&root).map_err(|_| NO_ACCESS)?;
        let _saves = saves_lock();
        // Converts old containers now, and says what the saves hold (names only, never a path).
        say_opened(&file_name(config), &scan(&root, migrate_on()));
        Ok(Provider { root })
    }

    fn remaining(&self) -> u64 {
        let _saves = saves_lock();
        remaining(&self.root)
    }

    fn container(&self, name: &str) -> Container {
        Container {
            name: name.to_owned(),
            dir: container_dir(&self.root, name),
        }
    }
}

/// Quota left under a provider's root, or less if the host disk is fuller.
fn remaining(root: &Path) -> u64 {
    QUOTA
        .saturating_sub(used_bytes(root))
        .min(storage::disk_free(root))
}

/// Why an update writing `written` bytes, `replaced` of them over blobs it
/// replaces, does not fit: past the per-user quota (`used` bytes kept), or
/// past the host disk's `free` bytes, which is not the user's quota (the
/// new version is written before the old one goes, so nothing it replaces
/// counts there).
fn no_room(written: u64, replaced: u64, used: u64, free: u64) -> Option<HRESULT> {
    if written > QUOTA.saturating_sub(used) + replaced {
        Some(QUOTA_EXCEEDED)
    } else if written > free {
        Some(OUT_OF_LOCAL_STORAGE)
    } else {
        None
    }
}

fn io_error(dir: &Path, e: &std::io::Error) -> HRESULT {
    tracing::warn!(dir = %dir.display(), %e, "game save: failed");
    if e.kind() == std::io::ErrorKind::StorageFull {
        OUT_OF_LOCAL_STORAGE
    } else {
        NO_ACCESS
    }
}

impl Update {
    /// Applies the update as one new version of the container.
    fn submit(&self) -> HRESULT {
        let _saves = saves_lock();
        let current = match current(&self.dir) {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return io_error(&self.dir, &e),
        };
        if current.as_ref().is_some_and(|v| v.name != self.name) {
            // Another container's name hashes alike: never mix the two.
            return NO_ACCESS;
        }
        // The blobs after the update: name → new data or the kept file.
        let mut blobs: Vec<(&str, Source<'_>)> = current
            .iter()
            .flat_map(|v| {
                let kept = v.blobs.iter().enumerate();
                kept.map(|(i, n)| (n.as_str(), Source::Kept(v.blob(i))))
            })
            .collect();
        for (name, data) in &self.changes {
            blobs.retain(|(n, _)| n != name);
            if let Some(data) = data {
                blobs.push((name, Source::Data(data)));
            }
        }
        blobs.sort_by(|a, b| a.0.cmp(b.0));
        let written: usize = blobs
            .iter()
            .map(|(_, s)| match s {
                Source::Data(d) => d.len(),
                Source::Kept(_) => 0,
            })
            .sum();
        if written > MAX_UPDATE {
            return UPDATE_TOO_BIG;
        }
        let replaced: u64 = current.as_ref().map_or(0, |v| {
            let sizes = v.sizes();
            let changed = sizes.iter().filter(|(n, _)| self.changes.iter().any(|(c, _)| c == n));
            changed.map(|(_, size)| size).sum()
        });
        let root = self.dir.parent().unwrap_or(&self.dir);
        let free = storage::disk_free(root);
        if let Some(hr) = no_room(written as u64, replaced, used_bytes(root), free) {
            return hr;
        }
        let display = self.display.as_deref();
        let display = display.or(current.as_ref().map(|v| v.display.as_str()));
        let Some(number) = current.as_ref().map_or(Some(1), |v| v.highest.checked_add(1)) else { return NO_ACCESS };
        if let Err(e) = commit(&self.dir, number, &self.name, display.unwrap_or(""), &blobs) {
            return io_error(&self.dir, &e);
        }
        // The old version is garbage now; a crash here leaves it for later.
        if let Some(old) = &current {
            let _ = std::fs::remove_dir_all(&old.dir);
        }
        S_OK
    }
}

#[cfg(test)]
#[test]
fn a_bad_newer_version_does_not_displace_the_last_complete_save() {
    let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("larp-recover-{}-{unique}", std::process::id()));
    let dir = container_dir(&root, "test");
    commit(&dir, 1, "test", "", &[("checkpoint", Source::Data(b"last good"))]).unwrap();
    std::fs::create_dir(dir.join("v2")).unwrap();
    std::fs::write(dir.join("v2/manifest"), b"torn").unwrap();
    std::fs::create_dir(dir.join("v3")).unwrap();
    std::fs::write(dir.join("v3/manifest"), manifest("test", "", &["missing"])).unwrap();
    commit(&dir, 4, "another slot", "", &[("checkpoint", Source::Data(b"wrong slot"))]).unwrap();
    std::fs::create_dir(dir.join("v09")).unwrap();
    let c = Container { dir: dir.clone(), name: "test".into() };
    assert_eq!(read(&c, None).unwrap()[0].1, b"last good");
    let update = Update { dir: dir.clone(), name: "test".into(), display: None,
        changes: vec![("checkpoint".into(), Some(b"next".to_vec()))] };
    assert_eq!(update.submit(), S_OK);
    assert!(dir.join("v5/manifest").is_file());
    assert_eq!(read(&c, None).unwrap()[0].1, b"next");
    assert!(dir.join("v09").is_dir());
    std::fs::remove_dir_all(root).unwrap();
}

/// Deletes a container: renamed away (one step), then removed.
fn delete(root: &Path, name: &str) -> HRESULT {
    let _saves = saves_lock();
    let dir = container_dir(root, name);
    match current_named(&dir, name) {
        Ok(Some(_)) => {}
        Ok(None) => return S_OK,
        Err(e) => return io_error(&dir, &e),
    }
    let gone = dir.with_extension("gone");
    let _ = std::fs::remove_dir_all(&gone);
    if let Err(e) = std::fs::rename(&dir, &gone) {
        return io_error(&dir, &e);
    }
    let _ = std::fs::remove_dir_all(&gone);
    S_OK
}

/// Reads the named blobs (all of them for `None`) of a container.
fn read(c: &Container, names: Option<Vec<String>>) -> Result<Vec<(String, Vec<u8>)>, HRESULT> {
    let _saves = saves_lock();
    let version = current_named(&c.dir, &c.name)
        .map_err(|e| io_error(&c.dir, &e))?
        .ok_or(BLOB_NOT_FOUND)?;
    let names = names.unwrap_or_else(|| version.blobs.clone());
    names
        .into_iter()
        .map(|name| {
            let i = version.blobs.iter().position(|b| *b == name).ok_or(BLOB_NOT_FOUND)?;
            let data = std::fs::read(version.blob(i)).map_err(|e| io_error(&c.dir, &e))?;
            Ok((name, data))
        })
        .collect()
}

/// One blob as the public API lays it out: name, size, data.
const BLOB: usize = 24;

/// Blobs laid out as the title reads them: the blob array, then each name
/// (NUL-terminated) and its data, with pointers `base` plus offset.
fn layout(blobs: &[(String, Vec<u8>)], base: usize) -> Vec<u8> {
    let mut out = vec![0u8; blobs.len() * BLOB];
    for (i, (name, data)) in blobs.iter().enumerate() {
        let name_at = base + out.len();
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        let data_at = base + out.len();
        out.extend_from_slice(data);
        let entry = &mut out[i * BLOB..(i + 1) * BLOB];
        entry[..8].copy_from_slice(&name_at.to_le_bytes());
        entry[8..12].copy_from_slice(&(data.len() as u32).to_le_bytes());
        entry[16..].copy_from_slice(&data_at.to_le_bytes());
    }
    out
}

/// The names a title passes (`count` strings, or all blobs if null).
fn names(names: *const *const c_char, count: u32) -> Option<Vec<String>> {
    if names.is_null() {
        return None;
    }
    // SAFETY: the title passes `count` strings.
    let names = unsafe { std::slice::from_raw_parts(names, count as usize) };
    Some(names.iter().map(|&n| text(n).unwrap_or_default()).collect())
}

type This = *const Object;
type ContainerCallback = extern "system" fn(*const ContainerInfo, *mut c_void) -> bool;
type BlobCallback = extern "system" fn(*const BlobInfo, *mut c_void) -> bool;

#[repr(C)]
pub struct ContainerInfo {
    pub name: *const c_char,
    pub display_name: *const c_char,
    pub blob_count: u32,
    pub total_size: u64,
    pub last_modified: i64,
    pub needs_sync: bool,
}

#[repr(C)]
pub struct BlobInfo {
    pub name: *const c_char,
    pub size: u32,
}

/// Calls `callback` with the information of each container that passes
/// `keep` until it returns false; never under our lock (it may call us).
fn report(root: &Path, keep: impl Fn(&str) -> bool, context: *mut c_void, callback: ContainerCallback) {
    let infos: Vec<(CString, CString, u32, u64, i64)> = {
        let _saves = saves_lock();
        containers(root)
            .into_iter()
            .filter(|(name, _)| keep(name))
            .filter_map(|(name, dir)| current_named(&dir, &name).ok().flatten())
            .map(|v| {
                let modified = std::fs::metadata(v.dir.join(MANIFEST))
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs() as i64);
                let size = v.sizes().iter().map(|(_, s)| s).sum();
                let count = v.blobs.len() as u32;
                (cstring(&v.name), cstring(&v.display), count, size, modified)
            })
            .collect()
    };
    for (name, display, blob_count, total_size, last_modified) in &infos {
        let info = ContainerInfo {
            name: name.as_ptr(),
            display_name: display.as_ptr(),
            blob_count: *blob_count,
            total_size: *total_size,
            last_modified: *last_modified,
            needs_sync: false,
        };
        if !callback(&info, context) {
            break;
        }
    }
}

fn cstring(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

static INIT: u8 = 0;
static QUOTA_CALL: u8 = 0;
static DELETE: u8 = 0;
static READ: u8 = 0;
static SUBMIT: u8 = 0;

extern "system" fn initialize_async(
    _: This,
    _user: *const c_void,
    config: *const c_char,
    _sync_on_demand: bool,
    block: *mut AsyncBlock,
) -> HRESULT {
    let saves = runtime::title().saves();
    let result = if saves.parent().is_none_or(|p| p.as_os_str().is_empty()) {
        Err(NO_ACCESS)
    } else {
        Provider::open(&saves, text(config).as_deref()).map(|p| xasync::bytes(give(p)))
    };
    xasync::finished_with(block, (&raw const INIT).cast(), result)
}
extern "system" fn initialize_result(
    _: This,
    block: *mut AsyncBlock,
    out: *mut *mut Provider,
) -> HRESULT {
    xasync::result(block, (&raw const INIT).cast(), out)
}
extern "system" fn close_provider(_: This, provider: *mut Provider) {
    take(provider);
}

extern "system" fn quota_async(
    _: This,
    provider: *const Provider,
    block: *mut AsyncBlock,
) -> HRESULT {
    let result = get(provider)
        .ok_or(E_INVALIDARG)
        .map(|p| xasync::bytes(p.remaining() as i64));
    xasync::finished_with(block, (&raw const QUOTA_CALL).cast(), result)
}
extern "system" fn quota_result(_: This, block: *mut AsyncBlock, out: *mut i64) -> HRESULT {
    xasync::result(block, (&raw const QUOTA_CALL).cast(), out)
}

extern "system" fn delete_async(
    _: This,
    provider: *const Provider,
    name: *const c_char,
    block: *mut AsyncBlock,
) -> HRESULT {
    let hr = match (get(provider), text(name)) {
        (Some(p), Some(name)) if valid_container(&name) => delete(&p.root, &name),
        (Some(_), Some(_)) => INVALID_CONTAINER_NAME,
        _ => E_INVALIDARG,
    };
    xasync::finished(block, (&raw const DELETE).cast(), hr)
}
extern "system" fn delete_result(_: This, block: *mut AsyncBlock) -> HRESULT {
    let none = std::ptr::null_mut();
    xasync::XAsyncGetResult(block, (&raw const DELETE).cast(), 0, none, none.cast())
}

/// Reports the container if it exists; a missing one is no error, the
/// callback just does not run.
extern "system" fn container_info(
    _: This,
    provider: *const Provider,
    name: *const c_char,
    context: *mut c_void,
    callback: Option<ContainerCallback>,
) -> HRESULT {
    let (Some(p), Some(name), Some(callback)) = (get(provider), text(name), callback) else {
        return E_INVALIDARG;
    };
    if !valid_container(&name) {
        return INVALID_CONTAINER_NAME;
    }
    report(&p.root, |n| n == name, context, callback);
    S_OK
}

extern "system" fn enumerate_containers(
    _: This,
    provider: *const Provider,
    context: *mut c_void,
    callback: Option<ContainerCallback>,
) -> HRESULT {
    let (Some(p), Some(callback)) = (get(provider), callback) else {
        return E_INVALIDARG;
    };
    report(&p.root, |_| true, context, callback);
    S_OK
}

/// The container exists once an update to it is submitted.
extern "system" fn create_container(
    _: This,
    provider: *const Provider,
    name: *const c_char,
    out: *mut *mut Container,
) -> HRESULT {
    let (Some(p), Some(name)) = (get(provider), text(name)) else {
        return E_INVALIDARG;
    };
    if !valid_container(&name) {
        return INVALID_CONTAINER_NAME;
    }
    put(out, give(p.container(&name)))
}
extern "system" fn close_container(_: This, container: *mut Container) {
    take(container);
}

extern "system" fn enumerate_blobs(
    _: This,
    container: *const Container,
    prefix: *const c_char,
    context: *mut c_void,
    callback: Option<BlobCallback>,
) -> HRESULT {
    let (Some(c), Some(callback)) = (get(container), callback) else {
        return E_INVALIDARG;
    };
    let prefix = text(prefix).unwrap_or_default();
    let blobs = {
        let _saves = saves_lock();
        let version = current_named(&c.dir, &c.name).ok().flatten();
        version.map(|v| v.sizes()).unwrap_or_default()
    };
    for (name, size) in blobs.into_iter().filter(|(n, _)| n.starts_with(&prefix)) {
        let name = cstring(&name);
        let info = BlobInfo {
            name: name.as_ptr(),
            size: size as u32,
        };
        if !callback(&info, context) {
            break;
        }
    }
    S_OK
}

extern "system" fn read_blobs(
    _: This,
    container: *const Container,
    blob_names: *const *const c_char,
    count: *mut u32,
    size: usize,
    out: *mut u8,
) -> HRESULT {
    let Some(c) = get(container) else {
        return E_INVALIDARG;
    };
    // SAFETY: the title passes its count.
    let wanted = unsafe { count.as_ref() }.copied().unwrap_or(0);
    let blobs = match read(c, names(blob_names, wanted)) {
        Ok(blobs) => blobs,
        Err(hr) => return hr,
    };
    let bytes = layout(&blobs, out as usize);
    if out.is_null() || size < bytes.len() {
        return BUFFER_TOO_SMALL;
    }
    // SAFETY: the buffer holds `size` bytes, checked above.
    unsafe { out.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
    put(count, blobs.len() as u32)
}

/// Read at once; the result holds the layout with pointers relative to the
/// title's buffer, fixed up when the title takes it.
extern "system" fn read_async(
    _: This,
    container: *const Container,
    blob_names: *const *const c_char,
    count: u32,
    block: *mut AsyncBlock,
) -> HRESULT {
    let result = match get(container) {
        Some(c) => read(c, names(blob_names, count)).map(|blobs| layout(&blobs, 0)),
        None => Err(E_INVALIDARG),
    };
    xasync::finished_with(block, (&raw const READ).cast(), result)
}
extern "system" fn read_result(
    _: This,
    block: *mut AsyncBlock,
    size: usize,
    out: *mut u8,
    count: *mut u32,
) -> HRESULT {
    let mut used = 0;
    let hr = xasync::XAsyncGetResult(block, (&raw const READ).cast(), size, out.cast(), &mut used);
    // The documented error for a small buffer; the result stays for a
    // retry with a larger one.
    if hr == xasync::E_NOT_SUFFICIENT_BUFFER {
        return BUFFER_TOO_SMALL;
    }
    if hr < 0 {
        return hr;
    }
    // The first name follows the blob array, so its offset gives the count.
    let blobs = if used == 0 {
        0
    } else {
        // SAFETY: the result holds at least one blob entry.
        unsafe { out.cast::<usize>().read_unaligned() / BLOB }
    };
    for i in 0..blobs {
        for field in [0, 16] {
            // SAFETY: within the blob array just written.
            unsafe {
                let p = out.add(i * BLOB + field).cast::<usize>();
                p.write_unaligned(p.read_unaligned() + out as usize);
            }
        }
    }
    put(count, blobs as u32)
}

extern "system" fn create_update(
    _: This,
    container: *const Container,
    display: *const c_char,
    out: *mut *mut Update,
) -> HRESULT {
    let Some(c) = get(container) else {
        return E_INVALIDARG;
    };
    put(
        out,
        give(Update {
            name: c.name.clone(),
            dir: c.dir.clone(),
            display: text(display),
            changes: Vec::new(),
        }),
    )
}
extern "system" fn close_update(_: This, update: *mut Update) {
    take(update);
}

extern "system" fn write_blob(
    _: This,
    update: *mut Update,
    name: *const c_char,
    data: *const u8,
    size: usize,
) -> HRESULT {
    // SAFETY: a handle we gave out; the title does not use it concurrently.
    let (Some(update), Some(name)) = (unsafe { update.as_mut() }, text(name)) else {
        return E_INVALIDARG;
    };
    if name.is_empty() || (data.is_null() && size > 0) {
        return E_INVALIDARG;
    }
    if size > MAX_UPDATE {
        return UPDATE_TOO_BIG;
    }
    let data = if size == 0 {
        Vec::new()
    } else {
        // SAFETY: the title passes `size` bytes.
        unsafe { std::slice::from_raw_parts(data, size) }.to_vec()
    };
    update.changes.push((name, Some(data)));
    S_OK
}

extern "system" fn delete_blob(_: This, update: *mut Update, name: *const c_char) -> HRESULT {
    // SAFETY: as in `write_blob`.
    match (unsafe { update.as_mut() }, text(name)) {
        (Some(update), Some(name)) if !name.is_empty() => {
            update.changes.push((name, None));
            S_OK
        }
        _ => E_INVALIDARG,
    }
}

extern "system" fn submit_async(_: This, update: *const Update, block: *mut AsyncBlock) -> HRESULT {
    let hr = get(update).map_or(E_INVALIDARG, Update::submit);
    xasync::finished(block, (&raw const SUBMIT).cast(), hr)
}
extern "system" fn submit_result(_: This, block: *mut AsyncBlock) -> HRESULT {
    let none = std::ptr::null_mut();
    xasync::XAsyncGetResult(block, (&raw const SUBMIT).cast(), 0, none, none.cast())
}

static VTABLE: Methods<30> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    missing::<3> as *const (),         // 0x18 initialize (blocking)
    initialize_async as *const (),     // 0x20
    initialize_result as *const (),    // 0x28
    close_provider as *const (),       // 0x30
    missing::<7> as *const (),         // 0x38 remaining quota (blocking)
    quota_async as *const (),          // 0x40
    quota_result as *const (),         // 0x48
    missing::<10> as *const (),        // 0x50 delete (blocking)
    delete_async as *const (),         // 0x58
    delete_result as *const (),        // 0x60
    container_info as *const (),       // 0x68
    enumerate_containers as *const (), // 0x70
    missing::<15> as *const (),        // 0x78 by name prefix
    create_container as *const (),     // 0x80
    close_container as *const (),      // 0x88
    missing::<18> as *const (),        // 0x90 all blob info
    enumerate_blobs as *const (),      // 0x98 by name prefix
    read_blobs as *const (),           // 0xa0
    read_async as *const (),           // 0xa8
    read_result as *const (),          // 0xb0
    create_update as *const (),        // 0xb8
    close_update as *const (),         // 0xc0
    write_blob as *const (),           // 0xc8
    delete_blob as *const (),          // 0xd0
    missing::<27> as *const (),        // 0xd8 submit (blocking)
    submit_async as *const (),         // 0xe0
    submit_result as *const (),        // 0xe8
]);

#[cfg(test)]
mod migrate_tests {
    use super::*;

    /// A provider's root of its own in the temporary folder.
    fn temp_root(what: &str) -> PathBuf {
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("larp-saves-{what}-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    /// Every file under `dir` with its bytes, by path below it.
    fn tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
        let mut out = Vec::new();
        let mut todo = vec![dir.to_path_buf()];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let rel = e.path().strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/");
                if e.file_type().unwrap().is_dir() {
                    out.push((rel + "/", Vec::new()));
                    todo.push(e.path());
                } else {
                    out.push((rel, std::fs::read(e.path()).unwrap()));
                }
            }
        }
        out.sort();
        out
    }

    fn names(root: &Path) -> Vec<String> {
        let mut n: Vec<String> = std::fs::read_dir(root).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        n.sort();
        n
    }

    #[test]
    fn an_old_layout_folder_is_converted_and_kept_renamed_never_removed() {
        let root = temp_root("old");
        let old = root.join("SARC0003");
        std::fs::create_dir(&old).unwrap();
        std::fs::write(old.join("data"), b"the save").unwrap();
        std::fs::write(old.join("thumb%2Epng"), b"picture").unwrap();
        std::fs::write(old.join(".display"), "Autosave").unwrap();
        let before = tree(&old);

        let s = scan(&root, true);
        assert_eq!(s.found.len(), 1, "{:?}", s.skipped);
        assert_eq!(s.found[0].0, "SARC0003");
        let c = Container { name: "SARC0003".into(), dir: s.found[0].1.clone() };
        let blobs = read(&c, None).unwrap();
        assert_eq!(blobs, vec![("data".to_owned(), b"the save".to_vec()), ("thumb.png".to_owned(), b"picture".to_vec())]);
        assert_eq!(current_named(&c.dir, "SARC0003").unwrap().unwrap().display, "Autosave");
        // The old folder: renamed, every file as it was.
        assert!(!old.exists());
        let kept: Vec<String> = names(&root).into_iter().filter(|n| n.starts_with("SARC0003.migrated-")).collect();
        assert_eq!(kept.len(), 1, "{:?}", names(&root));
        let stamp = kept[0].strip_prefix("SARC0003.migrated-").unwrap();
        assert!(stamp.len() == 15 && stamp.as_bytes()[8] == b'-' && stamp.bytes().filter(u8::is_ascii_digit).count() == 14, "{stamp}");
        assert_eq!(tree(&root.join(&kept[0])), before);

        // Again: nothing changes.
        let all = tree(&root);
        let again = scan(&root, true);
        assert_eq!(again.found, s.found);
        assert!(again.skipped.is_empty(), "{:?}", again.skipped);
        assert_eq!(tree(&root), all);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn folders_of_no_save_layout_are_left_alone() {
        let root = temp_root("unknown");
        // A container dropped in without its `~hash`, a version folder, a copy of a user's folder and
        // of the configuration's, an empty folder, one with other files: each with what it holds.
        let make = |rel: &str, data: &[u8]| {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, data).unwrap();
        };
        make("SARC0015/v12/manifest", &manifest("SARC0015", "", &["data"]));
        make("SARC0015/v12/0", b"the real save");
        make("v12/manifest", &manifest("SARC0015", "", &["data"]));
        make("v12/0", b"another save");
        make("0009000000000001/00000000-0000-0000-0000-00007952987a/Player~0123456789abcdef/v1/0", b"x");
        make("00000000-0000-0000-0000-00007952987a/Player~0123456789abcdef/v1/0", b"y");
        make("notes/readme.txt", b"hello");
        make("blobs/data", b"z");
        make("blobs/manifest", b"looks like a version");
        std::fs::create_dir(root.join("empty")).unwrap();
        make("a.folder/data", b"w");
        make("mine.gone/data", b"not ours");
        let before = tree(&root);

        for migrate in [true, false] {
            let s = scan(&root, migrate);
            assert!(s.found.is_empty(), "{:?}", s.found);
            let skipped: Vec<(&str, &str)> = s.skipped.iter().map(|(f, w)| (f.as_str(), w.why())).collect();
            assert_eq!(
                skipped,
                vec![
                    ("00000000-0000-0000-0000-00007952987a", "holds folders"),
                    ("0009000000000001", "holds folders"),
                    ("SARC0015", "holds folders"),
                    ("a.folder", "not a save layout"),
                    ("blobs", "holds a save version's manifest"),
                    ("empty", "holds no save files"),
                    ("mine.gone", "not a save layout"),
                    ("notes", "holds files of another kind"),
                    ("v12", "a save version's folder"),
                ]
            );
            assert_eq!(tree(&root), before, "nothing changed");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn migration_off_leaves_an_old_layout_folder_as_it_is() {
        let root = temp_root("off");
        std::fs::create_dir(root.join("Player")).unwrap();
        std::fs::write(root.join("Player/data"), b"keep me").unwrap();
        let before = tree(&root);
        let s = scan(&root, false);
        assert!(s.found.is_empty());
        assert_eq!(s.skipped, vec![("Player".to_owned(), Skip::OldLayoutKept)]);
        assert_eq!(tree(&root), before);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_save_of_the_same_name_that_differs_keeps_both() {
        let root = temp_root("both");
        commit(&container_dir(&root, "Player"), 3, "Player", "", &[("data", Source::Data(b"newer"))]).unwrap();
        std::fs::create_dir(root.join("Player")).unwrap();
        std::fs::write(root.join("Player/data"), b"older").unwrap();
        let before = tree(&root);
        let s = scan(&root, true);
        assert_eq!(s.found, vec![("Player".to_owned(), container_dir(&root, "Player"))]);
        assert_eq!(s.skipped, vec![("Player".to_owned(), Skip::NotConverted)]);
        assert_eq!(tree(&root), before);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_opens_line_names_the_slots_and_the_folders_skipped() {
        let root = temp_root("line");
        commit(&container_dir(&root, "Player"), 1, "Player", "", &[("data", Source::Data(b"x"))]).unwrap();
        commit(&container_dir(&root, "SARC0000"), 2, "SARC0000", "", &[("data", Source::Data(b"y"))]).unwrap();
        std::fs::create_dir_all(root.join("SARC0015/v1")).unwrap();
        let line = opened_line("00000000-0000-0000-0000-00007952987a", &scan(&root, true));
        assert_eq!(
            line,
            "saves: configuration 00000000-0000-0000-0000-00007952987a: 2 save slot(s) found (Player, SARC0000); \
             1 folder(s) not read as a save: SARC0015 (holds folders)"
        );
        assert!(!line.contains(&*root.to_string_lossy()), "no path");
        std::fs::remove_dir_all(root).unwrap();
    }
}

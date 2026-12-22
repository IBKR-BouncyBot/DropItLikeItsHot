//! `LARP_FG_UNLOCKER` (off by default): a DLSS frame generation unlocker for RTX 20/30 cards that the
//! player installed themselves: "DLSS Unlocked" (github.com/ShyVortex/dlss-unlocked) or "dlssg_for_sm86"
//! (github.com/sdli1995/dlssg_for_sm86). Both are a proxy library beside the game's program (`version.dll`,
//! `winmm.dll`, `dbghelp.dll`, `dinput8.dll`, or `dxgi.dll` through OptiScaler) with a `dlssg_sm86\` folder
//! (its backend, `sm86_backend.dll`); they make NVIDIA's DLSS frame generation, through Streamline, run on
//! cards NVIDIA does not offer it on. They are a third party's: nothing of them ships with larp and none of
//! their code is here. Unsupported, single-player only.
//!
//! - unset, `0`, `off`: nothing here runs (the default).
//! - `1`, `on`: says once whether the unlocker is loaded ([`start`]), and lets Skodar (DLSS frame generation
//!   through Streamline) be tried on RTX 20/30 cards ([`skodar_on_rtx_20_30`]): Automatic chooses it there as on
//!   RTX 40/50 (`crate::skodar`). Where Streamline still says the card is not supported, Skodar's start fails
//!   as it always did and FSR frame generation runs in its place, with a line that says so.
//! - `auto`: as `1`, and where the unlocker is not loaded, its proxy beside larp.exe is loaded by its full
//!   path: the first of `version.dll`, `dbghelp.dll`, `dinput8.dll` there, and only with its folder or ini
//!   (`dlssg_sm86\`, `dlssg_sm86.ini`, `OptiScaler.ini`, `OptiScaler\`) beside it. `winmm.dll` and `dxgi.dll`
//!   need no loading: larp.exe imports both, so Windows loads one beside it at the start.
//! - a file name or path: as `1`, and where the unlocker is not loaded, that file is loaded; only a file in
//!   larp.exe's folder (or one below it) is, nothing is searched for elsewhere.
//!
//! While it is there, the layer's own RTX 40 3x/4x unlock (`crate::mfg_unlock`) is not done: the unlocker
//! changes the model itself, as with the MFG Unlocker mod.

use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// What `LARP_FG_UNLOCKER` asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Off,
    /// `1`/`on`: look for it, and let Skodar be tried on RTX 20/30.
    Detect,
    /// `auto`: as [`Mode::Detect`], and load its proxy from beside larp.exe where it is not loaded.
    Auto,
    /// A file to load where it is not loaded (as written; [`file_in`] holds it to larp.exe's folder).
    File(PathBuf),
}

/// The proxy names the unlockers are installed under.
const PROXIES: [&str; 6] = ["version.dll", "winmm.dll", "dbghelp.dll", "dinput8.dll", "dxgi.dll", "d3d12.dll"];
/// The proxies `auto` loads, in this order: the ones larp.exe does not import (`winmm.dll` and `dxgi.dll`
/// it does, so Windows loads one beside it at the start; `d3d12.dll` beside it is the Agility runtime's place).
const AUTO_LOAD: [&str; 3] = ["version.dll", "dbghelp.dll", "dinput8.dll"];
/// What is installed beside the proxy, relative to larp.exe's folder.
const COMPANIONS: [&str; 5] = ["dlssg_sm86", "dlssg_sm86.ini", "OptiScaler\\dlssg_sm86", "OptiScaler.ini", "OptiScaler"];

/// `LARP_FG_UNLOCKER`'s value, read as [`Mode`].
pub fn mode_of(value: Option<&OsStr>) -> Mode {
    let Some(text) = value.map(|v| v.to_string_lossy().trim().to_owned()) else { return Mode::Off };
    match text.to_ascii_lowercase().as_str() {
        "" | "0" | "off" | "false" | "no" => Mode::Off,
        "1" | "on" | "true" | "yes" => Mode::Detect,
        "auto" => Mode::Auto,
        _ => Mode::File(PathBuf::from(text.trim_matches('"'))),
    }
}

fn mode() -> &'static Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    MODE.get_or_init(|| mode_of(dilih_core::env::var_os("LARP_FG_UNLOCKER").as_deref()))
}

/// The file name of `path` (after its last `\` or `/`), in lower case.
fn file_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_ascii_lowercase()
}

/// The folder of `path` (before its last separator), in lower case, without a trailing separator.
fn folder_of(path: &str) -> String {
    let cut = path.rfind(['\\', '/']).unwrap_or(0);
    folder_key(&path[..cut])
}

/// A folder as compared here: lower case, `\` only, no trailing separator, no `\\?\` prefix.
fn folder_key(dir: &str) -> String {
    let dir = dir.strip_prefix(r"\\?\").unwrap_or(dir);
    dir.replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase()
}

/// A module of the unlocker's own, by its file name (its backend, `sm86_backend.dll`; `dlssg_sm86.dll`
/// as DLSS Unlocked installs it).
pub fn own_module(path: &str) -> bool {
    let name = file_name(path);
    name.contains("dlssg_sm86") || name.contains("sm86_backend")
}

/// The text of a proxy's version resource names an unlocker.
pub fn names_unlocker(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    ["dlssg_sm86", "dlssg for sm86", "dlssg_for_sm86", "dlss unlocked", "dlss-unlocked", "optiscaler"]
        .iter()
        .any(|n| text.contains(n))
}

/// Which of the loaded `modules` (full paths) is the unlocker, and how that is known: one of its own modules,
/// or a proxy beside larp.exe (`exe_dir`) with its folder or ini beside it (`companion`) or whose version
/// resource (`text_of`, by the module's index) names it.
pub fn classify(modules: &[String], exe_dir: &str, companion: bool, text_of: impl Fn(usize) -> Option<String>) -> Option<(usize, &'static str)> {
    if let Some(i) = modules.iter().position(|m| own_module(m)) {
        return Some((i, "its backend is loaded"));
    }
    let exe_dir = folder_key(exe_dir);
    modules.iter().enumerate().find_map(|(i, m)| {
        if !PROXIES.contains(&file_name(m).as_str()) || folder_of(m) != exe_dir {
            return None;
        }
        if companion {
            Some((i, "a proxy beside larp.exe, its dlssg_sm86 or OptiScaler files beside it"))
        } else if text_of(i).is_some_and(|t| names_unlocker(&t)) {
            Some((i, "a proxy beside larp.exe whose version information names it"))
        } else {
            None
        }
    })
}

/// The file `value` names, held to larp.exe's folder `exe_dir` (it, or a folder below it): a name or a
/// relative path is taken from there; `..` anywhere, or an absolute path elsewhere, is refused, as is
/// anything but a `.dll` or `.asi`.
pub fn file_in(exe_dir: &Path, value: &Path) -> Result<PathBuf, String> {
    if value.as_os_str().is_empty() {
        return Err("no file named".into());
    }
    if value.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(format!("{} has `..` in it; only a file in larp.exe's folder is loaded", value.display()));
    }
    let path = if value.is_absolute() { value.to_path_buf() } else { exe_dir.join(value) };
    let dir = folder_key(&exe_dir.to_string_lossy());
    let full = folder_key(&path.to_string_lossy());
    if !full.starts_with(&format!("{dir}\\")) {
        return Err(format!("{} is not in larp.exe's folder ({}); only a file there is loaded", path.display(), exe_dir.display()));
    }
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll") || e.eq_ignore_ascii_case("asi")) {
        return Err(format!("{} is not a .dll or .asi", path.display()));
    }
    Ok(path)
}

/// The proxy `auto` loads from larp.exe's folder `exe_dir`: the first of [`AUTO_LOAD`] there (`is_file`),
/// where the unlocker's folder or ini is beside it (`companion`).
pub fn auto_pick(exe_dir: &Path, companion: bool, is_file: impl Fn(&Path) -> bool) -> Result<PathBuf, String> {
    if !companion {
        return Err(format!(
            "no dlssg_sm86 folder, dlssg_sm86.ini or OptiScaler files beside larp.exe ({}): nothing is loaded",
            exe_dir.display()
        ));
    }
    AUTO_LOAD.iter().map(|n| exe_dir.join(n)).find(|p| is_file(p)).ok_or_else(|| {
        format!(
            "none of {} beside larp.exe ({}); winmm.dll and dxgi.dll there are loaded by Windows at the start",
            AUTO_LOAD.join(", "),
            exe_dir.display()
        )
    })
}

/// Skodar is chosen automatically at the start: on an RTX 40/50 card, or on an RTX 20/30 card with
/// `LARP_FG_UNLOCKER` on (`unlocker_asked`), where the unlocker may make Streamline take the card.
pub fn skodar_automatic(rtx_40_or_50: bool, rtx_20_or_30: bool, unlocker_asked: bool) -> bool {
    rtx_40_or_50 || (rtx_20_or_30 && unlocker_asked)
}

/// The unlocker's companion files are beside larp.exe.
fn companion_in(exe_dir: &Path) -> bool {
    COMPANIONS.iter().any(|c| exe_dir.join(c).exists())
}

/// `LARP_FG_UNLOCKER` is on (any value but off): Skodar may be tried on RTX 20/30 cards.
pub fn skodar_on_rtx_20_30() -> bool {
    *mode() != Mode::Off
}

/// What was found: the module's path and how it is known.
static FOUND: OnceLock<String> = OnceLock::new();

/// The unlocker was found loaded (with `LARP_FG_UNLOCKER` on): its module's path.
pub fn detected() -> Option<&'static str> {
    FOUND.get().map(String::as_str)
}

fn found(path: &str, how: &str, version: Option<&str>) {
    if FOUND.set(path.to_owned()).is_ok() {
        let version = version.unwrap_or("not given");
        tracing::info!(path, how, version, "FG unlocker: a third party's DLSS frame generation unlocker is loaded (LARP_FG_UNLOCKER; unsupported, not part of larp)");
        println!("mods           FG unlocker loaded: {path} ({how}; file version {version}); third party, unsupported");
    }
}

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf))
}

/// Looks for the unlocker in the process' modules; says it once where found.
fn look(exe_dir: &Path) -> bool {
    let loaded = imp::modules();
    let paths: Vec<String> = loaded.iter().map(|(_, p)| p.clone()).collect();
    let companion = companion_in(exe_dir);
    match classify(&paths, &exe_dir.to_string_lossy(), companion, |i| imp::version_text(loaded[i].0)) {
        Some((i, how)) => {
            found(&paths[i], how, imp::file_version(loaded[i].0).as_deref());
            true
        }
        None => false,
    }
}

/// With `LARP_FG_UNLOCKER` on: says whether the unlocker is loaded and, for `auto` or a file, loads its
/// proxy where it is not. Before the D3D12 device, NGX and Streamline are set up (`apps/larp`'s mod loader).
pub fn start() {
    let mode = mode();
    if *mode == Mode::Off {
        return;
    }
    let Some(dir) = exe_dir() else { return };
    if look(&dir) {
        return;
    }
    let file = match mode {
        Mode::Off => return,
        Mode::Detect => {
            tracing::info!(
                "FG unlocker: LARP_FG_UNLOCKER=1, no unlocker loaded yet (no dlssg_sm86 module, no proxy with its files beside larp.exe); \
                 Skodar is still tried on RTX 20/30, FSR frame generation if Streamline refuses the card. LARP_FG_UNLOCKER=auto loads its proxy from beside larp.exe"
            );
            return;
        }
        Mode::Auto => auto_pick(&dir, companion_in(&dir), Path::is_file),
        Mode::File(value) => file_in(&dir, value).and_then(|p| if p.is_file() { Ok(p) } else { Err(format!("{} is not there", p.display())) }),
    };
    let file = match file {
        Ok(file) => file,
        Err(why) => {
            tracing::warn!("FG unlocker: {why}; running without it (FSR frame generation on RTX 20/30 as before)");
            eprintln!("FG unlocker: {why}; running without it.");
            return;
        }
    };
    match imp::load(&file) {
        Ok(module) => {
            let version = imp::file_version(module);
            tracing::info!(path = %file.display(), version = version.as_deref().unwrap_or("not given"), "FG unlocker: the proxy beside larp.exe was loaded (LARP_FG_UNLOCKER)");
            if !look(&dir) {
                // Loaded on purpose: it is the unlocker, whatever its backend does later.
                found(&file.to_string_lossy(), "loaded by LARP_FG_UNLOCKER", version.as_deref());
            }
        }
        Err(code) => {
            tracing::warn!(path = %file.display(), error = code, "FG unlocker: the proxy did not load; running without it");
            eprintln!("FG unlocker: {} did not load (Windows error {code}); running without it.", file.display());
        }
    }
}

/// Looks again, once, just before Streamline starts (its backend may load late).
pub(crate) fn look_again() {
    static LOOKED: AtomicBool = AtomicBool::new(false);
    if *mode() == Mode::Off || detected().is_some() || LOOKED.swap(true, Relaxed) {
        return;
    }
    if let Some(dir) = exe_dir() {
        look(&dir);
    }
}

/// The file version (`a.b.c.d`) in a `VS_VERSIONINFO` resource's bytes: its `VS_FIXEDFILEINFO`, found by
/// its signature `0xFEEF04BD` on a four-byte boundary.
pub fn version_number(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 16 {
        return None;
    }
    let at = (0..=bytes.len() - 16).step_by(4).find(|&i| bytes[i..i + 4] == 0xFEEF_04BDu32.to_le_bytes())?;
    let word = |o: usize| u32::from_le_bytes(bytes[at + o..at + o + 4].try_into().unwrap());
    let (ms, ls) = (word(8), word(12));
    Some(format!("{}.{}.{}.{}", ms >> 16, ms & 0xffff, ls >> 16, ls & 0xffff))
}

/// A version resource's bytes as text: its UTF-16 strings, joined with spaces (for [`names_unlocker`]).
pub fn resource_text(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units)
        .split(|c: char| c == '\0' || c.is_control())
        .filter(|s| s.chars().filter(|c| c.is_alphanumeric()).count() >= 3)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(windows)]
mod imp {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::Foundation::{GetLastError, HMODULE};
    use windows_sys::Win32::System::LibraryLoader::{FindResourceW, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW, LoadResource, LockResource, SizeofResource};
    use windows_sys::Win32::System::ProcessStatus::{K32EnumProcessModules, K32GetModuleFileNameExW};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    /// (handle, full path) of every loaded module.
    pub fn modules() -> Vec<(usize, String)> {
        let mut handles: Vec<HMODULE> = vec![std::ptr::null_mut(); 1024];
        let mut bytes = 0u32;
        // SAFETY: a buffer of the length given; the list is read as from another process (no loader lock).
        if unsafe { K32EnumProcessModules(GetCurrentProcess(), handles.as_mut_ptr(), size_of_val(&handles[..]) as u32, &mut bytes) } == 0 {
            return Vec::new();
        }
        handles.truncate((bytes as usize / size_of::<HMODULE>()).min(handles.len()));
        handles
            .into_iter()
            .filter_map(|h| {
                let mut name = [0u16; 1024];
                // SAFETY: a buffer of its length.
                let n = unsafe { K32GetModuleFileNameExW(GetCurrentProcess(), h, name.as_mut_ptr(), name.len() as u32) };
                (n > 0).then(|| (h as usize, String::from_utf16_lossy(&name[..n as usize])))
            })
            .collect()
    }

    /// The bytes of a loaded module's version resource (it stays mapped while the module is loaded).
    fn version_bytes(module: usize) -> Option<&'static [u8]> {
        // MAKEINTRESOURCE(1) and RT_VERSION (16).
        let (name, kind) = (std::ptr::without_provenance::<u16>(1), std::ptr::without_provenance::<u16>(16));
        let module = module as HMODULE;
        // SAFETY: a loaded module; integer resource name and type.
        unsafe {
            let info = FindResourceW(module, name, kind);
            if info.is_null() {
                return None;
            }
            let size = SizeofResource(module, info) as usize;
            let data = LockResource(LoadResource(module, info)) as *const u8;
            (!data.is_null() && size > 0).then(|| std::slice::from_raw_parts(data, size))
        }
    }

    pub fn version_text(module: usize) -> Option<String> {
        version_bytes(module).map(super::resource_text)
    }

    pub fn file_version(module: usize) -> Option<String> {
        version_bytes(module).and_then(super::version_number)
    }

    /// Loads `path` by its full path (its own folder searched for what it imports).
    pub fn load(path: &Path) -> Result<usize, u32> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: a NUL-terminated full path.
        let module = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
        if module.is_null() {
            // SAFETY: no arguments; the error of the call above.
            Err(unsafe { GetLastError() })
        } else {
            Ok(module as usize)
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;
    pub fn modules() -> Vec<(usize, String)> {
        Vec::new()
    }
    pub fn version_text(_: usize) -> Option<String> {
        None
    }
    pub fn file_version(_: usize) -> Option<String> {
        None
    }
    pub fn load(_: &Path) -> Result<usize, u32> {
        Err(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_reads_as_off_detect_auto_or_a_file() {
        assert_eq!(mode_of(None), Mode::Off, "off by default");
        for off in ["", " ", "0", "off", "OFF", "false", "no"] {
            assert_eq!(mode_of(Some(OsStr::new(off))), Mode::Off, "{off:?}");
        }
        for on in ["1", "on", " On ", "true", "yes"] {
            assert_eq!(mode_of(Some(OsStr::new(on))), Mode::Detect, "{on:?}");
        }
        assert_eq!(mode_of(Some(OsStr::new("auto"))), Mode::Auto);
        assert_eq!(mode_of(Some(OsStr::new(" AUTO"))), Mode::Auto);
        assert_eq!(mode_of(Some(OsStr::new("version.dll"))), Mode::File("version.dll".into()));
        assert_eq!(mode_of(Some(OsStr::new("\"C:\\g\\bin\\version.dll\""))), Mode::File("C:\\g\\bin\\version.dll".into()));
    }

    const BIN: &str = r"C:\Games\dilih\bin";

    fn paths(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn its_backend_is_found_by_name_anywhere() {
        let mods = paths(&[r"C:\Games\dilih\bin\larp.exe", r"C:\WINDOWS\SYSTEM32\ntdll.dll", r"C:\Games\dilih\bin\dlssg_sm86\backend\sm86_backend.dll"]);
        assert_eq!(classify(&mods, BIN, false, |_| None), Some((2, "its backend is loaded")));
        let opti = paths(&[r"C:\Games\dilih\bin\OptiScaler\dlssg_sm86\dlssg_sm86.dll"]);
        assert!(classify(&opti, BIN, false, |_| None).is_some());
        assert!(own_module("SM86_BACKEND.DLL") && own_module("x/dlssg_sm86.dll") && !own_module(r"C:\sm86\nvngx.dll"));
    }

    #[test]
    fn a_proxy_counts_beside_larp_only_with_its_files_or_its_name() {
        let mods = paths(&[r"C:\WINDOWS\SYSTEM32\version.dll", r"c:\games\DILIH\bin\VERSION.dll"]);
        // Windows' own never; the one beside larp.exe with the dlssg_sm86 folder beside it.
        assert_eq!(classify(&mods, BIN, true, |_| None).map(|f| f.0), Some(1));
        assert_eq!(classify(&mods[..1], BIN, true, |_| None), None);
        // Without the folder: only where its version resource names it.
        assert_eq!(classify(&mods, BIN, false, |_| None), None);
        assert_eq!(classify(&mods, BIN, false, |_| Some("ReShade".into())), None);
        assert_eq!(classify(&mods, &format!("{BIN}\\"), false, |i| (i == 1).then(|| "OptiScaler 0.9".into())).map(|f| f.0), Some(1));
        // Another library beside larp.exe is no proxy of theirs.
        let other = paths(&[r"C:\Games\dilih\bin\sl.interposer.dll", r"C:\Games\dilih\bin\vise\winmm.dll"]);
        assert_eq!(classify(&other, BIN, true, |_| None), None);
        // winmm.dll and dxgi.dll, which larp.exe imports, count too.
        for name in ["winmm.dll", "dxgi.dll", "dbghelp.dll", "dinput8.dll"] {
            let one = vec![format!("{BIN}\\{name}")];
            assert!(classify(&one, BIN, true, |_| None).is_some(), "{name}");
        }
        assert!(names_unlocker("DLSSG for SM86 proxy") && names_unlocker("DLSS Unlocked") && !names_unlocker("Microsoft Windows"));
    }

    #[test]
    fn a_file_is_loaded_only_from_larps_folder() {
        let bin = Path::new(BIN);
        assert_eq!(file_in(bin, Path::new("version.dll")), Ok(bin.join("version.dll")));
        assert_eq!(file_in(bin, Path::new(r"proxy\dinput8.dll")), Ok(bin.join(r"proxy\dinput8.dll")));
        assert_eq!(file_in(bin, Path::new(r"c:\games\dilih\BIN\winmm.dll")), Ok(PathBuf::from(r"c:\games\dilih\BIN\winmm.dll")));
        assert!(file_in(bin, Path::new(r"C:\Games\other\version.dll")).is_err());
        assert!(file_in(bin, Path::new(r"C:\Games\dilih\binx\version.dll")).is_err(), "a folder whose name starts the same");
        assert!(file_in(bin, Path::new(r"..\version.dll")).is_err());
        assert!(file_in(bin, Path::new(r"C:\Games\dilih\bin\..\version.dll")).is_err());
        assert!(file_in(bin, Path::new("version.txt")).is_err());
        assert!(file_in(bin, Path::new("")).is_err());
    }

    #[test]
    fn auto_loads_a_proxy_only_with_its_files_beside_it() {
        let bin = Path::new(BIN);
        let all = |_: &Path| true;
        let only = |name: &'static str| move |p: &Path| p.file_name().is_some_and(|n| n == name);
        assert_eq!(auto_pick(bin, true, all), Ok(bin.join("version.dll")));
        assert_eq!(auto_pick(bin, true, only("dinput8.dll")), Ok(bin.join("dinput8.dll")));
        assert!(auto_pick(bin, false, all).is_err(), "no dlssg_sm86 files: nothing is loaded");
        // winmm.dll and dxgi.dll are not loaded by it: Windows loads them at the start.
        assert!(auto_pick(bin, true, only("winmm.dll")).is_err());
        assert!(auto_pick(bin, true, only("dxgi.dll")).is_err());
    }

    #[test]
    fn skodar_is_automatic_on_rtx_20_30_only_with_the_switch() {
        assert!(skodar_automatic(true, false, false), "RTX 40/50 as before");
        assert!(skodar_automatic(true, false, true));
        assert!(!skodar_automatic(false, true, false), "RTX 20/30 without the switch: FSR as before");
        assert!(skodar_automatic(false, true, true));
        assert!(!skodar_automatic(false, false, true), "GTX, AMD, Intel: never");
    }

    #[test]
    fn the_version_resource_is_read() {
        // VS_FIXEDFILEINFO: signature, struct version, file version MS, LS, after a header with a UTF-16 key.
        let mut bytes: Vec<u8> = Vec::new();
        bytes.extend([0u8; 6]);
        bytes.extend("VS_VERSION_INFO".encode_utf16().flat_map(u16::to_le_bytes));
        bytes.extend([0u8; 2]);
        while !bytes.len().is_multiple_of(4) {
            bytes.push(0);
        }
        for w in [0xFEEF_04BDu32, 0x0001_0000, 0x0000_0004, 0x0003_0002] {
            bytes.extend(w.to_le_bytes());
        }
        bytes.extend([0u8; 36]);
        bytes.extend("ProductName\0dlssg_sm86 proxy\0".encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(version_number(&bytes).as_deref(), Some("0.4.3.2"));
        assert!(names_unlocker(&resource_text(&bytes)));
        assert_eq!(version_number(&[0u8; 40]), None);
    }
}

//! Overlays hooked into the game (1.4 launcher test: the System tab warned for Discord merely running, with its
//! overlay off). Some apps run without hooking games (their in-game overlay off, or not capturing this game), so the
//! launcher no longer goes by their process; larp looks once, 30 s after its first swap chain, for the DLLs these
//! overlays load into a game they hook, and logs one WARN each (the launcher's System tab shows the newest log's).
//! Read only: GetModuleHandleW of each name, nothing loaded, nothing unhooked.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The overlays, by the DLL each loads into a game it draws over.
const HOOKS: &[(&str, &str)] = &[
    ("Discord", "DiscordHook64.dll"),
    ("Steam", "GameOverlayRenderer64.dll"),
    ("RivaTuner Statistics Server", "RTSSHooks64.dll"),
    ("OBS (game capture)", "graphics-hook64.dll"),
    ("NVIDIA overlay", "nvspcap64.dll"),
];

/// The line the launcher reads (SystemChecks.Hooked): `overlay hooked into the game: <name> (<dll>)`.
pub const MARK: &str = "overlay hooked into the game: ";

static STARTED: AtomicBool = AtomicBool::new(false);

/// Once per run: a thread that looks 30 s later.
pub(crate) fn watch() {
    if STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let _ = std::thread::Builder::new().name("larp-hooks".into()).spawn(|| {
        std::thread::sleep(Duration::from_secs(30));
        for (name, dll) in found(loaded) {
            tracing::warn!("{MARK}{name} ({dll}): its in-game overlay is on; turn it off for this game if larp stutters or crashes");
        }
    });
}

/// The overlays whose DLL `is_loaded` says is in the process.
fn found(is_loaded: impl Fn(&str) -> bool) -> Vec<(&'static str, &'static str)> {
    HOOKS.iter().copied().filter(|(_, dll)| is_loaded(dll)).collect()
}

fn loaded(dll: &str) -> bool {
    let wide: Vec<u16> = dll.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: a NUL-terminated name; GetModuleHandleW takes no reference on the module.
    !unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(wide.as_ptr()) }.is_null()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_overlays_whose_dll_is_loaded_are_named() {
        let got = found(|dll| dll.eq_ignore_ascii_case("discordhook64.dll") || dll == "graphics-hook64.dll");
        assert_eq!(got, vec![("Discord", "DiscordHook64.dll"), ("OBS (game capture)", "graphics-hook64.dll")]);
        assert!(found(|_| false).is_empty());
        assert!(!loaded("larp-no-such-module-1234.dll"));
    }
}

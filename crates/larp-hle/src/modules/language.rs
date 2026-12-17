//! The game's language: `LARP_GAME_LANGUAGE` (or settings.ini's `game_language`, F10's Display
//! page and the launcher's Game page) puts a locale such as `fr-FR` in place of Windows' own where
//! the title asks for the user's locale: `GetUserDefaultLocaleName` (which it follows with
//! `LocaleNameToLCID` to pick its text and subtitles) and XPackage's user locale. Unset, `auto`,
//! `default` or `system`: Windows' language, as before.
//!
//! From skuza-oss/vodka 0.5.5 (GPL-3.0-or-later; its #231, after megumiss's language work in
//! PR #137 there), the override read once and said once.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// The locales the title has text for (the launcher's and F10's list, `auto` first; larp-game
/// settings.rs `game_language` has them, the test below checks).
#[cfg(test)]
const LOCALES: [&str; 14] = [
    "auto", "en-US", "fr-FR", "de-DE", "it-IT", "es-ES", "es-MX", "pt-BR", "pt-PT", "ru-RU",
    "pl-PL", "ko-KR", "zh-CN", "zh-TW",
];

/// `raw` as a locale to give the title: `None` for none, empty, `auto`, `default` or `system`
/// (Windows' own), and for a value that is not a locale tag (warned). `_` becomes `-`.
fn parse(raw: Option<&str>) -> Option<String> {
    let tag = raw?.trim();
    if tag.is_empty()
        || ["auto", "default", "system"]
            .iter()
            .any(|w| tag.eq_ignore_ascii_case(w))
    {
        return None;
    }
    if tag.len() <= 32
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        Some(tag.replace('_', "-"))
    } else {
        tracing::warn!(
            value = tag,
            "game language: not a locale tag (e.g. fr-FR), Windows' language is used"
        );
        None
    }
}

/// The locale given to the title in place of Windows' (`LARP_GAME_LANGUAGE`, else settings.ini's
/// `game_language`), read at the first ask.
pub(crate) fn chosen() -> Option<&'static str> {
    static CHOSEN: OnceLock<Option<String>> = OnceLock::new();
    CHOSEN
        .get_or_init(|| {
            let text = dilih_core::env::var("LARP_GAME_LANGUAGE").ok().or_else(|| crate::settings::chosen("game_language").map(str::to_owned));
            let locale = parse(text.as_deref());
            if let Some(locale) = &locale {
                tracing::info!(locale = %locale, "game language: the title is given this locale in place of Windows' (game_language)");
            }
            locale
        })
        .as_deref()
}

/// Writes `locale` with a NUL into `out` (room for `cap` UTF-16 units): the units written with the
/// NUL, or 0 when it does not fit or there is no buffer.
fn write_wide(locale: &str, out: *mut u16, cap: i32) -> i32 {
    let wide: Vec<u16> = locale.encode_utf16().chain(Some(0)).collect();
    if out.is_null() || cap <= 0 || (cap as usize) < wide.len() {
        return 0;
    }
    // SAFETY: the caller's buffer, writable for `cap` units, which hold `wide`.
    unsafe { std::ptr::copy_nonoverlapping(wide.as_ptr(), out, wide.len()) };
    wide.len() as i32
}

/// `int GetUserDefaultLocaleName(LPWSTR name, int room)`: the chosen locale ([`chosen`]), else
/// Windows' own.
#[allow(non_snake_case)]
pub extern "system" fn GetUserDefaultLocaleName(out: *mut u16, cap: i32) -> i32 {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::Relaxed) {
        tracing::debug!(
            given = chosen().unwrap_or("Windows' own"),
            "game language: the title asked for the user's locale"
        );
    }
    if let Some(locale) = chosen() {
        let written = write_wide(locale, out, cap);
        if written == 0 {
            // SAFETY: a plain call.
            unsafe {
                windows_sys::Win32::Foundation::SetLastError(
                    windows_sys::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER,
                )
            };
        }
        return written;
    }
    // SAFETY: the title's own arguments, to the host's function of the same name.
    unsafe { windows_sys::Win32::Globalization::GetUserDefaultLocaleName(out, cap) }
}

/// The locale XPackage's user locale gives: the chosen one, else Windows' (`en-US` where it
/// cannot be read).
pub(crate) fn user_locale() -> String {
    if let Some(locale) = chosen() {
        return locale.to_owned();
    }
    let mut buf = [0u16; 85];
    // SAFETY: a buffer of the length given.
    let len = unsafe {
        windows_sys::Win32::Globalization::GetUserDefaultLocaleName(
            buf.as_mut_ptr(),
            buf.len() as i32,
        )
    };
    if len > 1 {
        String::from_utf16_lossy(&buf[..len as usize - 1])
    } else {
        "en-US".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_locale_tag_is_taken_and_auto_or_junk_is_windows_own() {
        for none in [
            None,
            Some(""),
            Some(" "),
            Some("auto"),
            Some("Default"),
            Some("SYSTEM"),
        ] {
            assert_eq!(parse(none), None, "{none:?}");
        }
        assert_eq!(parse(Some("es-MX")).as_deref(), Some("es-MX"));
        assert_eq!(parse(Some(" zh_CN ")).as_deref(), Some("zh-CN"));
        assert_eq!(parse(Some("bad locale!")), None);
        assert_eq!(parse(Some(&"a".repeat(33))), None);
        for l in &LOCALES[1..] {
            assert_eq!(parse(Some(l)).as_deref(), Some(*l));
        }
    }

    #[test]
    fn the_locale_is_written_with_its_nul_when_it_fits() {
        let mut buf = [0u16; 16];
        assert_eq!(write_wide("fr-FR", buf.as_mut_ptr(), buf.len() as i32), 6);
        assert_eq!(String::from_utf16_lossy(&buf[..5]), "fr-FR");
        assert_eq!(buf[5], 0);
        assert_eq!(write_wide("fr-FR", buf.as_mut_ptr(), 5), 0);
        assert_eq!(write_wide("fr-FR", std::ptr::null_mut(), 16), 0);
    }

    #[test]
    fn the_settings_list_is_this_list() {
        let def = larp_game::settings::SETTINGS
            .iter()
            .find(|s| s.key == "game_language")
            .expect("game_language");
        let texts: Vec<&str> = def.choices.iter().map(|c| c.text).collect();
        assert_eq!(texts, LOCALES);
        assert_eq!(def.env, Some("LARP_GAME_LANGUAGE"));
    }
}

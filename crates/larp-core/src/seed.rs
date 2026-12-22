//! The user's data folder made from the install where it lacks something
//! (1.4, the owner: "have save games on the user PC alongside the cache, that
//! way users don't need to copy everything over, and if they don't exist make
//! them from the install"). The same rule as the launcher's (`launcher\Seed.cs`),
//! for larp.exe started without it (no `LARP_DATA_DIR`), so both agree:
//!
//! - saves: when the user folder has no save file (`<title>\saves\...`) and
//!   the install's `data\` has some, its files are copied in (not a title's
//!   `temp\`, logs, or unfinished copies), each read back and compared. The
//!   install's copy is left as it is.
//! - `settings.ini`: a title's file the user folder lacks is copied from the
//!   install's, else from the package's default one beside larp.exe
//!   (`bin\defaults\<title>\settings.ini`, [`seed_defaults`]: the package has
//!   no `data\` folder, so that unpacking one over an install, by hand or by
//!   another tool, cannot replace the saves). With none anywhere, larp writes
//!   its own defaults when it loads the file (`larp_hle::settings::load`).
//!
//! Nothing that is in the user folder is ever overwritten.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The install's folder of the larp.exe at `exe`: the folder above its `bin`
/// folder, else its own folder.
pub fn install_root(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    if dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("bin")) {
        return dir.parent().map(Path::to_path_buf);
    }
    Some(dir.to_path_buf())
}

/// `user` made from `install` where it lacks something (the module's doc);
/// a line for each thing done or left (empty: nothing).
pub fn seed_data(install: &Path, user: &Path) -> Vec<String> {
    let mut said = Vec::new();
    if !install.is_dir() || same(install, user) {
        return said;
    }
    let (user_saves, install_saves) = (has_saves(user), has_saves(install));
    if install_saves && !user_saves {
        let (mut saves, mut failed) = (0usize, None);
        for file in files(install) {
            let Ok(rel) = file.strip_prefix(install) else { continue };
            let dest = user.join(rel);
            if skip(rel) || dest.exists() {
                continue;
            }
            match copy_checked(&file, &dest) {
                Ok(()) if is_save(rel) => saves += 1,
                Ok(()) => {}
                Err(e) => failed = Some(format!("{}: {e}", file.display())),
            }
        }
        if saves > 0 {
            said.push(format!(
                "your saves were copied to {} ({saves} save files from {}, each checked); the install's copy is left as it is",
                user.display(),
                install.display()
            ));
        }
        if let Some(e) = failed {
            said.push(format!("not everything could be copied into {}: {e}", user.display()));
        }
    } else if install_saves {
        let differ = save_files(install)
            .iter()
            .any(|f| match f.strip_prefix(install) {
                Ok(rel) => !same_bytes(f, &user.join(rel)),
                Err(_) => true,
            });
        if differ {
            said.push(format!(
                "{} has other saves than {}: yours were kept and nothing was copied (the install's copy is left as it is)",
                install.display(),
                user.display()
            ));
        }
    }
    for title in dirs(install) {
        let (from, Some(name)) = (title.join("settings.ini"), title.file_name()) else { continue };
        let dest = user.join(name).join("settings.ini");
        if !from.is_file() || dest.exists() {
            continue;
        }
        match copy_checked(&from, &dest) {
            Ok(()) => said.push(format!("{} made from {}", dest.display(), from.display())),
            Err(e) => said.push(format!("{} not made from {}: {e}", dest.display(), from.display())),
        }
    }
    said
}

/// The package's defaults (`defaults`: `bin\defaults`, a `settings.ini` for
/// each title) copied into `user` where a title has no `settings.ini`, and
/// each such title's `saves` folder made when missing. Nothing that is there
/// is overwritten. A line for each thing done or failed.
pub fn seed_defaults(defaults: &Path, user: &Path) -> Vec<String> {
    let said = seed_data(defaults, user);
    for name in dirs(defaults).iter().filter_map(|t| t.file_name()) {
        let _ = fs::create_dir_all(user.join(name).join("saves"));
    }
    said
}

fn same(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn dirs(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir).map_or_else(|_| Vec::new(), |rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect())
}

/// Every file under `dir`.
fn files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for p in rd.flatten().map(|e| e.path()) {
            if p.is_dir() {
                todo.push(p);
            } else if p.is_file() {
                out.push(p);
            }
        }
    }
    out
}

fn save_files(data: &Path) -> Vec<PathBuf> {
    dirs(data).iter().flat_map(|t| files(&t.join("saves"))).collect()
}

pub(crate) fn has_saves(data: &Path) -> bool {
    !save_files(data).is_empty()
}

fn parts(rel: &Path) -> Vec<String> {
    rel.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect()
}

/// A title's `temp\`, logs and unfinished copies are never copied.
fn skip(rel: &Path) -> bool {
    let p = parts(rel);
    if p.len() > 2 && p[1] == "temp" {
        return true;
    }
    p.last().is_some_and(|n| n.ends_with(".log") || n.ends_with(".copying") || n.ends_with(".ini.new"))
}

fn is_save(rel: &Path) -> bool {
    let p = parts(rel);
    p.len() > 2 && p[1] == "saves"
}

fn same_bytes(a: &Path, b: &Path) -> bool {
    match (fs::read(a), fs::read(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// `from` copied beside `to`, read back and compared, then put in place;
/// never over a file that is there.
fn copy_checked(from: &Path, to: &Path) -> io::Result<()> {
    if to.exists() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "there already: not overwritten"));
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut temp = to.as_os_str().to_owned();
    temp.push(".copying");
    let temp = PathBuf::from(temp);
    let done = fs::copy(from, &temp).and_then(|_| {
        if same_bytes(from, &temp) {
            fs::rename(&temp, to)
        } else {
            Err(io::Error::other("the copy differs from the original"))
        }
    });
    if done.is_err() {
        let _ = fs::remove_file(&temp);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn temp(what: &str) -> Temp {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("larp-seed-{what}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }

    fn put(file: &Path, text: &str) {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn read(file: &Path) -> String {
        fs::read_to_string(file).unwrap_or_default()
    }

    #[test]
    fn the_first_run_makes_settings_from_the_defaults_and_never_replaces_them() {
        let t = temp("defaults");
        let (defaults, user) = (t.0.join(r"bin\defaults"), t.0.join("data"));
        put(&defaults.join(r"7952987A\settings.ini"), "upscaler = dlss");
        let said = seed_defaults(&defaults, &user);
        assert_eq!(said.len(), 1, "{said:?}");
        assert_eq!(read(&user.join(r"7952987A\settings.ini")), "upscaler = dlss");
        assert!(user.join(r"7952987A\saves").is_dir());
        // The player's own settings and saves stay as they are.
        put(&user.join(r"7952987A\settings.ini"), "upscaler = fsr");
        put(&user.join(r"7952987A\saves\1\slot"), "my progress");
        assert!(seed_defaults(&defaults, &user).is_empty());
        assert_eq!(read(&user.join(r"7952987A\settings.ini")), "upscaler = fsr");
        assert_eq!(read(&user.join(r"7952987A\saves\1\slot")), "my progress");
        // No defaults folder (a developer's build): nothing made.
        assert!(seed_defaults(&t.0.join("none"), &t.0.join("other")).is_empty());
        assert!(!t.0.join("other").exists());
    }

    #[test]
    fn the_install_folder_of_larp_exe() {
        assert_eq!(install_root(Path::new(r"D:\g\dilih-stable\bin\larp.exe")).unwrap(), Path::new(r"D:\g\dilih-stable"));
        assert_eq!(install_root(Path::new(r"D:\g\BIN\larp.exe")).unwrap(), Path::new(r"D:\g"));
        assert_eq!(install_root(Path::new(r"D:\g\release\larp.exe")).unwrap(), Path::new(r"D:\g\release"));
    }

    #[test]
    fn saves_go_into_an_empty_user_folder_and_the_install_keeps_its_own() {
        let t = temp("empty");
        let (install, user) = (t.0.join("install"), t.0.join("user"));
        put(&install.join(r"7952987A\saves\1\slot"), "install save");
        put(&install.join(r"7952987A\settings.ini"), "upscaler = fsr");
        put(&install.join(r"7952987A\temp\scratch"), "temp");
        put(&install.join(r"7952987A\crashes.log"), "log");
        let said = seed_data(&install, &user);
        assert!(said[0].starts_with("your saves were copied to"), "{said:?}");
        assert_eq!(read(&user.join(r"7952987A\saves\1\slot")), "install save");
        assert_eq!(read(&user.join(r"7952987A\settings.ini")), "upscaler = fsr");
        assert!(!user.join(r"7952987A\temp").exists() && !user.join(r"7952987A\crashes.log").exists());
        assert_eq!(read(&install.join(r"7952987A\saves\1\slot")), "install save", "the install's copy stays");
        assert!(seed_data(&install, &user).is_empty(), "nothing the second time");
    }

    #[test]
    fn the_users_saves_win_and_other_install_saves_are_noted() {
        let t = temp("mine");
        let (install, user) = (t.0.join("install"), t.0.join("user"));
        put(&install.join(r"7952987A\saves\1\slot"), "install save");
        put(&install.join(r"7952987A\saves\1\other"), "install other");
        put(&user.join(r"7952987A\saves\1\slot"), "my progress");
        put(&user.join(r"7952987A\settings.ini"), "upscaler = dlss");
        put(&install.join(r"7952987A\settings.ini"), "upscaler = fsr");
        let said = seed_data(&install, &user);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("has other saves") && said[0].contains("were kept"));
        assert_eq!(read(&user.join(r"7952987A\saves\1\slot")), "my progress");
        assert!(!user.join(r"7952987A\saves\1\other").exists());
        assert_eq!(read(&user.join(r"7952987A\settings.ini")), "upscaler = dlss");
    }

    #[test]
    fn a_missing_settings_file_comes_from_the_installs_default() {
        let t = temp("ini");
        let (install, user) = (t.0.join("install"), t.0.join("user"));
        put(&install.join(r"7952987A\settings.ini"), "frame_rate = 60");
        put(&user.join(r"7952987A\saves\1\slot"), "my progress");
        let said = seed_data(&install, &user);
        assert_eq!(said.len(), 1, "{said:?}");
        assert_eq!(read(&user.join(r"7952987A\settings.ini")), "frame_rate = 60");
        assert_eq!(read(&user.join(r"7952987A\saves\1\slot")), "my progress");
    }

    #[test]
    fn nothing_anywhere_is_nothing_copied() {
        let t = temp("none");
        let user = t.0.join("user");
        assert!(seed_data(&t.0.join("install"), &user).is_empty());
        assert!(seed_data(&user, &user).is_empty());
        // larp's own defaults are written when the title's settings are loaded (`larp_hle::settings::load`).
        assert!(!user.exists());
    }
}

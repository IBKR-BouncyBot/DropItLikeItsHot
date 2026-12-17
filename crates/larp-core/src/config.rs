//! Where the user's files live: each from its environment variable, else
//! the default.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::policy::ensure_outside_repo;

#[derive(Debug, Default, Clone)]
pub struct Config {
    /// The user's dump of the title (`LARP_GAME_DIR`).
    pub game_dir: Option<PathBuf>,
    /// Root for all derived data (`LARP_CACHE_DIR`). Always outside the
    /// repository.
    pub cache_dir: PathBuf,
    /// What titles write and must keep, persistent local storage
    /// (`LARP_DATA_DIR`). Never inside the cache, which may be deleted at
    /// any time.
    pub data_dir: PathBuf,
}

impl Config {
    /// Loads configuration from the environment.
    pub fn load() -> Result<Self> {
        let env_path = |k: &str| dilih_core::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let cache_dir = env_path("LARP_CACHE_DIR").map_or_else(|| default_dir("cache"), Ok)?;
        let data_dir = env_path("LARP_DATA_DIR").map_or_else(|| default_dir("data"), Ok)?;
        Ok(Config { game_dir: env_path("LARP_GAME_DIR"), cache_dir, data_dir })
    }

    /// Returns `<cache>/<sub>`, creating it, after checking that it is outside the source tree.
    pub fn cache_subdir(&self, sub: &str) -> Result<PathBuf> {
        subdir(&self.cache_dir, sub)
    }

    /// Returns `<data>/<sub>`, creating it, after checking that it is outside the source tree.
    pub fn data_subdir(&self, sub: &str) -> Result<PathBuf> {
        subdir(&self.data_dir, sub)
    }
}

fn subdir(root: &Path, sub: &str) -> Result<PathBuf> {
    let dir = root.join(sub);
    ensure_outside_repo(&dir)?;
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    Ok(dir)
}

/// The folder in the user's local application data that held `cache` and
/// `data` by default in 1.4 (dilih-stable's own name, so another larp fork on
/// the same PC keeps its own; larp's is `larp`). Since then the install's own
/// (`default_dir`); this one is still used where an install has none yet, and
/// for a larp.exe outside an install. The launcher uses the same.
pub const USER_DIR: &str = "dilih-stable";

/// Where `data` and `cache` are by default (owner 12-12: "data folder back in
/// the install folder", as before 1.4): the install's (the folder above the
/// `bin` folder holding larp.exe), unless the install has none yet and the
/// user folder of 1.4 has one, which is used until the launcher moves it (or
/// keeps it, `LARP_DATA_DIR`/`LARP_CACHE_DIR`). A larp.exe that is not in a
/// `bin` folder (a developer's build) uses the user folder.
fn default_dir(name: &str) -> Result<PathBuf> {
    let user = user_dir(name);
    let install = std::env::current_exe().ok().as_deref().and_then(install_of);
    match (install, user) {
        (Some(install), Ok(user)) => Ok(pick(&install, &user, name)),
        (Some(install), Err(_)) => Ok(install.join(name)),
        (None, user) => user,
    }
}

/// `%LOCALAPPDATA%/dilih-stable/<name>` (elsewhere the XDG or home cache).
fn user_dir(name: &str) -> Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_CACHE_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .context("cannot determine a user directory; set LARP_CACHE_DIR and LARP_DATA_DIR")?;
    Ok(under(&base, name))
}

/// The install of the larp.exe at `exe`: the folder above its `bin` folder
/// (the package's layout); `None` for a larp.exe elsewhere.
fn install_of(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    if dir.file_name()?.eq_ignore_ascii_case("bin") { dir.parent().map(Path::to_path_buf) } else { None }
}

/// `<install>/<name>`, or `user` while the install has none and `user` has
/// one: for `data` its saves count (the package's `settings.ini` is in every
/// install), for `cache` any file.
fn pick(install: &Path, user: &Path, name: &str) -> PathBuf {
    let here = install.join(name);
    let has = |d: &Path| if name == "data" { crate::seed::has_saves(d) } else { any_file(d) };
    if !has(&here) && has(user) { user.to_path_buf() } else { here }
}

fn any_file(dir: &Path) -> bool {
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for p in rd.flatten().map(|e| e.path()) {
            if p.is_file() {
                return true;
            }
            if p.is_dir() {
                todo.push(p);
            }
        }
    }
    false
}

/// `<base>/dilih-stable/<name>`.
fn under(base: &Path, name: &str) -> PathBuf {
    base.join(USER_DIR).join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_user_folders_are_dilih_stables_own() {
        let base = Path::new(r"C:\Users\someone\AppData\Local");
        assert_eq!(under(base, "cache"), base.join("dilih-stable").join("cache"));
        assert_eq!(under(base, "data"), base.join("dilih-stable").join("data"));
        // Never larp's generic folder, which other forks on the same PC use.
        assert!(!under(base, "data").starts_with(base.join("larp")));
        // A test binary is not in a bin folder: the user folder.
        if std::env::var_os("LOCALAPPDATA").is_some() {
            assert!(default_dir("cache").unwrap().ends_with(Path::new("dilih-stable").join("cache")));
        }
    }

    #[test]
    fn an_install_keeps_data_and_cache_in_its_own_folder() {
        assert_eq!(install_of(Path::new(r"D:\g\dilih-stable\bin\larp.exe")), Some(PathBuf::from(r"D:\g\dilih-stable")));
        assert_eq!(install_of(Path::new(r"D:\g\dilih-stable\BIN\larp.exe")), Some(PathBuf::from(r"D:\g\dilih-stable")));
        assert_eq!(install_of(Path::new(r"D:\src\target\release\larp.exe")), None);

        let root = std::env::temp_dir().join(format!("larp-config-pick-{}", std::process::id()));
        let (install, user) = (root.join("install"), root.join("user"));
        let file = |p: PathBuf| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        };
        // Neither has any: the install's.
        assert_eq!(pick(&install, &user.join("data"), "data"), install.join("data"));
        assert_eq!(pick(&install, &user.join("cache"), "cache"), install.join("cache"));
        // The 1.4 user folder has saves and a cache, the install only the package's settings.ini: the user folder's.
        file(install.join("data/7952987A/settings.ini"));
        file(user.join("data/7952987A/saves/u/c/s/v1/0"));
        file(user.join("cache/shaders/a"));
        assert_eq!(pick(&install, &user.join("data"), "data"), user.join("data"));
        assert_eq!(pick(&install, &user.join("cache"), "cache"), user.join("cache"));
        // Once the install has its own (moved, or played there): the install's.
        file(install.join("data/7952987A/saves/u/c/s/v1/0"));
        file(install.join("cache/pipelines/b"));
        assert_eq!(pick(&install, &user.join("data"), "data"), install.join("data"));
        assert_eq!(pick(&install, &user.join("cache"), "cache"), install.join("cache"));
        let _ = std::fs::remove_dir_all(&root);
    }
}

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
        let env_path = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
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

/// The folder in the user's local application data that holds `cache` and
/// `data` by default: dilih-stable's own name (1.4), so another larp fork on
/// the same PC keeps its own (larp's is `larp`). The launcher uses the same.
pub const USER_DIR: &str = "dilih-stable";

/// `%LOCALAPPDATA%/dilih-stable/<name>` (elsewhere the XDG or home cache).
fn default_dir(name: &str) -> Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_CACHE_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .context("cannot determine a user directory; set LARP_CACHE_DIR and LARP_DATA_DIR")?;
    Ok(under(&base, name))
}

/// `<base>/dilih-stable/<name>`.
fn under(base: &Path, name: &str) -> PathBuf {
    base.join(USER_DIR).join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_folders_are_dilih_stables_own() {
        let base = Path::new(r"C:\Users\someone\AppData\Local");
        assert_eq!(under(base, "cache"), base.join("dilih-stable").join("cache"));
        assert_eq!(under(base, "data"), base.join("dilih-stable").join("data"));
        // Never larp's generic folder, which other forks on the same PC use.
        assert!(!under(base, "data").starts_with(base.join("larp")));
        if std::env::var_os("LOCALAPPDATA").is_some() {
            assert!(default_dir("cache").unwrap().ends_with(Path::new("dilih-stable").join("cache")));
        }
    }
}

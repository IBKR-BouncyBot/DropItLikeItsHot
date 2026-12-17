//! `larp precompile`: translates the game's shaders and makes the pipelines
//! earlier runs listed, outside the game and before play, into the caches
//! the game reads (`larp_gpu::pipeline::precompile`). Run it with the same
//! `LARP_*` switches as the game (the launcher does): the translation key
//! it prints must be the run's. With `--progress` it says how far it is in
//! lines the launcher reads (`progress <done>/<total> <phase> <seconds left>`).

use std::collections::HashSet;
use std::path::PathBuf;

use anyhow::Result;
use larp_hle::modules::d3d12x::{precompile, shader_replace};

use crate::shader::{MAX_FILE, sources};

pub fn run(paths: Vec<PathBuf>, used_only: bool, if_needed: bool, jobs: Option<usize>, progress: bool) -> Result<()> {
    precompile::PROGRESS_LINES.store(progress, std::sync::atomic::Ordering::Relaxed);
    let cfg = larp_core::Config::load()?;
    larp_hle::modules::d3d12x::use_shader_cache(cfg.cache_subdir("shaders")?);
    // settings.ini's `vignette`, as the run reads it (`run.rs`): Vignette Off is a rule of the
    // translation, so what is prepared here is what the game will ask for.
    if let Some(settings) = settings_file(&cfg.data_dir, &paths) {
        larp_hle::settings::early_vignette(&settings);
    }
    // As the game does: with a replacement folder named, the replaced programs' blobs are of its code.
    shader_replace::open().map_err(anyhow::Error::msg)?;
    let jobs = precompile::jobs(jobs);
    let done = precompile::pipelines(used_only, if_needed, jobs, &files_stamp(&paths), || containers(&paths))
        .map_err(anyhow::Error::msg)?;
    if done.up_to_date {
        println!("precompile: up to date (nothing changed since the last precompile)");
    } else {
        println!(
            "precompile: {} pipelines in {:.0} s ({:.0}/s): {} compiled, {} already cached",
            done.pipelines,
            done.seconds,
            done.pipelines as f64 / done.seconds.max(0.001),
            done.compiled,
            done.cached
        );
    }
    if let Some(validated) = precompile::validate::summary() {
        println!("{validated}");
    }
    Ok(())
}

/// The title's settings file in the data folder `data` (`larp_hle::runtime::Title::settings_file`,
/// as the run finds it): the title's id from the `MicrosoftGame.config` of the first of `paths`
/// (a folder, or a file's folder) that has one. `None` without a manifest that names an id.
fn settings_file(data: &std::path::Path, paths: &[PathBuf]) -> Option<PathBuf> {
    paths.iter().find_map(|path| {
        let dir = if path.is_dir() { path.as_path() } else { path.parent()? };
        let manifest = std::fs::read_to_string(dir.join("MicrosoftGame.config")).ok()?;
        let id = larp_hle::runtime::Title::from_manifest(&manifest).id;
        (id != 0).then(|| data.join(format!("{id:08X}")).join("settings.ini"))
    })
}

/// The files under `paths` the containers are read from, by name, size and
/// time: a game update changes it. Hashing their bytes (gigabytes) at every
/// Play would take longer than a precompile that finds them translated.
fn files_stamp(paths: &[PathBuf]) -> String {
    let mut hash = blake3::Hasher::new();
    for root in paths {
        for entry in walkdir::WalkDir::new(root).sort_by_file_name().into_iter().filter_map(Result::ok) {
            let Ok(m) = entry.metadata() else { continue };
            if !m.is_file() || m.len() > MAX_FILE {
                continue;
            }
            let time = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
            hash.update(entry.path().as_os_str().as_encoded_bytes());
            hash.update(&m.len().to_le_bytes());
            hash.update(&time.to_le_bytes());
        }
    }
    hash.finalize().to_hex()[..16].to_owned()
}

/// Every shader container in the files under `paths` (as `larp translate`
/// finds them), each once.
fn containers(paths: &[PathBuf]) -> Vec<Vec<u8>> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for root in paths {
        for entry in walkdir::WalkDir::new(root).into_iter().filter_map(Result::ok) {
            if !entry.file_type().is_file() || entry.metadata().map_or(0, |m| m.len()) > MAX_FILE {
                continue;
            }
            let Ok(data) = std::fs::read(entry.path()) else { continue };
            for source in sources(&data) {
                if let Some(bytes) = source.bytes()
                    && seen.insert(*blake3::hash(&bytes).as_bytes())
                {
                    out.push(bytes.into_owned());
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::files_stamp;

    #[test]
    fn a_changed_file_changes_the_stamp() {
        let dir = std::env::temp_dir().join(format!("larp-files-stamp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("shaders.bin");
        std::fs::write(&f, b"one").unwrap();
        let paths = vec![dir.clone()];
        let first = files_stamp(&paths);
        assert_eq!(files_stamp(&paths), first);
        std::fs::write(&f, b"three").unwrap();
        assert_ne!(files_stamp(&paths), first);
        assert_ne!(files_stamp(&[]), first);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod settings_file_tests {
    use super::settings_file;

    /// The settings file is the run's: `<data>\<title id>\settings.ini`, the id from the manifest
    /// beside the game's files, whichever of them the launcher names.
    #[test]
    fn the_settings_file_is_found_from_the_games_files() {
        let dir = std::env::temp_dir().join(format!("larp-precompile-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let data = std::path::Path::new("data");
        let file = dir.join("shaders.rpf");
        assert_eq!(settings_file(data, std::slice::from_ref(&file)), None, "no manifest");
        std::fs::write(dir.join("MicrosoftGame.config"), "<Game><TitleId>7952987A</TitleId></Game>").unwrap();
        let expected = Some(data.join("7952987A").join("settings.ini"));
        assert_eq!(settings_file(data, std::slice::from_ref(&file)), expected, "a file's folder");
        assert_eq!(settings_file(data, std::slice::from_ref(&dir)), expected, "the folder itself");
        assert_eq!(settings_file(data, &[]), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

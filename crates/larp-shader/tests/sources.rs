//! Every source file of the translator is among `larp_shader::sources`, the text the shader cache
//! keys its translations on (`larp-gpu` `shader_cache`): a file left out there could change what
//! is emitted while players keep translations made before. The files left out on purpose are
//! listed below. Here, not in `src/`: a test there would change the key of every kept translation.

use std::path::{Path, PathBuf};

/// Files of `src/` (relative, `/`-separated) that are not among the sources: the data files of the
/// rules by hash, which each translation is keyed on by what of them applies to its program
/// (`emit::rules_for`), and modules built only for tests.
fn left_out(rel: &str) -> bool {
    rel.starts_with("emit/by_hash/")
        || rel.starts_with("emit/sites/table/")
        || matches!(
            rel,
            "emit/sites/table.rs"
                | "emit/approx_survey.rs"
                | "emit/f16host_tests.rs"
                | "emit/user_zero_tests.rs"
                | "emit/fastfp_tests.rs"
                | "emit/binding_tests.rs"
                | "emit/passes_golden_tests.rs"
                | "emit/lds_fence_tests.rs"
                | "emit/firecount_tests.rs"
                | "emit/lane_pairs_lds_tests.rs"
                | "emit/amd_live_quads_tests.rs"
        )
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn every_source_file_is_keyed() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    assert!(!files.is_empty());
    let sources = larp_shader::sources();
    let mut missing = Vec::new();
    for path in files {
        let rel = path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        if left_out(&rel) {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        if !sources.contains(&text.as_str()) {
            missing.push(rel);
        }
    }
    assert!(
        missing.is_empty(),
        "not in larp_shader::sources() (src/lib.rs), nor left out in tests/sources.rs: {missing:?}"
    );
}

#[test]
fn files_left_out_exist() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for rel in [
        "emit/by_hash",
        "emit/sites/table",
        "emit/sites/table.rs",
        "emit/approx_survey.rs",
        "emit/f16host_tests.rs",
        "emit/user_zero_tests.rs",
        "emit/fastfp_tests.rs",
        "emit/binding_tests.rs",
        "emit/passes_golden_tests.rs",
        "emit/lds_fence_tests.rs",
        "emit/firecount_tests.rs",
        "emit/lane_pairs_lds_tests.rs",
        "emit/amd_live_quads_tests.rs",
    ] {
        assert!(src.join(rel).exists(), "{rel} is left out in tests/sources.rs but no longer exists");
    }
}

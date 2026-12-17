//! The same container translates to the same bytes in two separate processes: nothing of the
//! emitted program may go by a per-process hasher seed, an address or timing. A second process,
//! not a second call: `std`'s `HashMap` keeps its seed for the process. The corpus is the
//! synthetic compute programs of the page-boundary tests; over the game's own files the same is
//! checked by `scripts\translate-twice.ps1`.
//!
//! Here, not in `src/`: a test there would change the key of every kept translation.

use std::process::Command;

#[path = "page_boundaries/page_boundary_input.rs"]
mod input;
use input::{Operation, boundary_shader};

/// Set in the processes [`two_processes_translate_alike`] starts. The test's own mark, not a
/// switch of the engine: no `LARP_` name, and read by its written-out name (dilih-core's source scan).
const CHILD: &str = "TRANSLATE_DETERMINISM_CHILD";

fn corpus() -> Vec<Vec<u8>> {
    let mut all = Vec::new();
    for op in [Operation::GlobalLoad, Operation::GlobalStore] {
        for width in [2, 3, 4] {
            all.extend([true, false].map(|active| boundary_shader(op, width, active)));
        }
    }
    all.extend([2, 4, 8, 16].map(|width| boundary_shader(Operation::ScalarLoad, width, true)));
    all
}

/// One line per program: what the other process must print too.
#[test]
fn child_prints_digests() {
    if std::env::var_os("TRANSLATE_DETERMINISM_CHILD").is_none() {
        return;
    }
    for (i, container) in corpus().iter().enumerate() {
        let shader = larp_shader::emit::translate(container).expect("the corpus translates");
        println!("digest {i} {} {}", blake3::hash(&shader.dxil).to_hex(), shader.dxil.len());
    }
}

#[test]
fn two_processes_translate_alike() {
    let run = || {
        let out = Command::new(std::env::current_exe().unwrap())
            .args(["child_prints_digests", "--exact", "--nocapture", "--test-threads=1"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let text = String::from_utf8(out.stdout).unwrap();
        // The first line follows the harness's "test ... " on its own line.
        text.lines().filter_map(|l| l.find("digest ").map(|at| l[at..].to_owned())).collect::<Vec<_>>()
    };
    let (a, b) = (run(), run());
    assert_eq!(a.len(), corpus().len(), "the child translated the whole corpus");
    assert_eq!(a, b, "two processes translated a program differently");
}

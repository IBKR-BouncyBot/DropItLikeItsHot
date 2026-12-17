//! The comparison a native rule is accepted on (`docs/dev/NATIVE-RULES.md`): one program run
//! three ways on the same inputs, and the buffers it wrote compared.
//!
//! - **plain**: the translation with `LARP_NATIVE_RULES=none`;
//! - **rules**: the translation with its rules by hash;
//! - **replacement**: the local file `<hash>.<stage>.dxil` of a research folder, where there
//!   is one, run with the rules arm's interface (as the layer runs a replacement with the
//!   translation's).
//!
//! [`arms`] makes them, [`compare`] runs each through an input set (a closure from a host
//! shader to the buffers it left) and gives the words that differ, bit for bit or within a
//! number of float steps as each buffer says ([`Tolerance`]).
//!
//! Without game files: [`a_rule_shows_in_the_outputs_and_a_file_of_it_does_not`] is the whole
//! route on a synthetic compute program with a rule of the test's own, on the host card or on
//! WARP (`LARP_WARP=1`):
//!
//! ```text
//! cargo test -p larp-shader --features host --test page_boundaries native_compare -- --ignored --test-threads=1
//! ```
//!
//! With local files: [`the_arms_of_a_local_program`] takes a saved console container
//! (`NATIVE_COMPARE_CONTAINER=<file>`) and the research folder (`LARP_SHADER_REPLACE`), and
//! says for each arm whether it translates and the host makes its pipeline. Nothing of either
//! is in the repository.
// shortcut: no captured input set yet, so a game program's arms are made and built but not
// dispatched; a later phase adds the capture (buffers and views of one dispatch saved by the
// layer) as one more input-set closure for `compare`.

use std::path::Path;

use larp_shader::emit::host::Host;
use larp_shader::emit::{HostShader, NativeRules, translate, with_native_rules, with_test_code};

use super::dispatch::{self, Operation, boundary_shader};

/// One way of running the program.
pub(crate) struct Arm {
    pub name: &'static str,
    pub shader: HostShader,
}

/// How close two words of a buffer must be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tolerance {
    /// The same bits (integers, packed words, hit records).
    Bits,
    /// Floats at most this many representable values apart; two NaNs are alike.
    Ulps(u32),
}

/// What a dispatch left in one buffer or target, as 32-bit words.
pub(crate) struct Buffer {
    pub name: &'static str,
    pub tolerance: Tolerance,
    pub words: Vec<u32>,
}

/// A word two arms disagree on.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Difference {
    pub buffer: &'static str,
    pub word: usize,
    pub first: u32,
    pub second: u32,
}

/// The hash a program is known by: the 16 hex digits the layer prints and a file is named with.
pub(crate) fn hash(container: &[u8]) -> String {
    blake3::hash(container).to_hex()[..16].to_owned()
}

/// The arms of the compute program in `container`: plain, rules, and the replacement where
/// `folder` has `<hash>.compute.dxil`.
pub(crate) fn arms(container: &[u8], folder: Option<&Path>) -> Result<Vec<Arm>, String> {
    let plain = with_native_rules(NativeRules::None, || translate(container)).map_err(|e| format!("plain: {e:?}"))?;
    let rules = with_native_rules(NativeRules::All, || translate(container)).map_err(|e| format!("rules: {e:?}"))?;
    let file = folder.map(|dir| dir.join(format!("{}.compute.dxil", hash(container)))).filter(|f| f.is_file());
    let replacement = match file {
        Some(file) => Some(Arm {
            name: "replacement",
            shader: HostShader {
                dxil: std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?,
                ..rules.clone()
            },
        }),
        None => None,
    };
    Ok([Arm { name: "plain", shader: plain }, Arm { name: "rules", shader: rules }].into_iter().chain(replacement).collect())
}

fn alike(tolerance: Tolerance, a: u32, b: u32) -> bool {
    match tolerance {
        Tolerance::Bits => a == b,
        Tolerance::Ulps(most) => {
            let (x, y) = (f32::from_bits(a), f32::from_bits(b));
            // The floats in order as integers: negative ones below zero, -0 at +0.
            let place = |bits: u32| if bits >> 31 == 1 { -i64::from(bits & 0x7fff_ffff) } else { i64::from(bits) };
            (x.is_nan() && y.is_nan()) || (!x.is_nan() && !y.is_nan() && (place(a) - place(b)).unsigned_abs() <= u64::from(most))
        }
    }
}

/// The words `first` and `second` (two arms' buffers, in the same order) disagree on.
pub(crate) fn differences(first: &[Buffer], second: &[Buffer]) -> Vec<Difference> {
    assert_eq!(first.len(), second.len(), "the arms left different buffers");
    let mut found = Vec::new();
    for (f, s) in first.iter().zip(second) {
        assert_eq!((f.name, f.words.len()), (s.name, s.words.len()), "the arms left different buffers");
        for (word, (&a, &b)) in f.words.iter().zip(&s.words).enumerate() {
            if !alike(f.tolerance, a, b) {
                found.push(Difference { buffer: f.name, word, first: a, second: b });
            }
        }
    }
    found
}

/// Every arm after the first against the arm before it (rules against plain, replacement
/// against rules), each run by `run` on the same inputs: the two names and what differs.
pub(crate) fn compare(arms: &[Arm], run: impl Fn(&HostShader) -> Vec<Buffer>) -> Vec<(&'static str, &'static str, Vec<Difference>)> {
    let outputs: Vec<Vec<Buffer>> = arms.iter().map(|arm| run(&arm.shader)).collect();
    (1..arms.len()).map(|i| (arms[i - 1].name, arms[i].name, differences(&outputs[i - 1], &outputs[i]))).collect()
}

#[test]
fn words_are_compared_by_their_buffers_tolerance() {
    let buffer = |tolerance, words: &[u32]| vec![Buffer { name: "b", tolerance, words: words.to_vec() }];
    let f = |x: f32| x.to_bits();
    let next = f(1.0) + 1;
    assert!(differences(&buffer(Tolerance::Bits, &[1, 2, 3]), &buffer(Tolerance::Bits, &[1, 2, 3])).is_empty());
    assert_eq!(
        differences(&buffer(Tolerance::Bits, &[1, f(1.0)]), &buffer(Tolerance::Bits, &[1, next])),
        [Difference { buffer: "b", word: 1, first: f(1.0), second: next }]
    );
    let floats = [f(1.0), f(0.0), f(f32::NAN), f(-1.0), f(f32::from_bits(1))];
    let near = [next, f(-0.0), f(f32::NAN) | 1, f(-1.0) + 1, f(-f32::from_bits(1))];
    assert!(differences(&buffer(Tolerance::Ulps(2), &floats), &buffer(Tolerance::Ulps(2), &near)).is_empty());
    assert_eq!(differences(&buffer(Tolerance::Ulps(1), &floats), &buffer(Tolerance::Ulps(1), &near)).len(), 1, "the two denormals around 0 are two apart");
    assert_eq!(differences(&buffer(Tolerance::Ulps(8), &[f(1.0)]), &buffer(Tolerance::Ulps(8), &[f(f32::NAN)])).len(), 1);
    assert_eq!(differences(&buffer(Tolerance::Ulps(8), &[f(1.0)]), &buffer(Tolerance::Ulps(8), &[f(1.5)])).len(), 1);
}

/// The synthetic example: a two-word store across a page boundary, with a rule of the test's
/// own that swaps the first stored constant for [`PATCHED`] (a data-only rule: an offset and
/// our own word). Plain against rules differ in exactly that word; a replacement file (here
/// the rules arm's own code, written to a folder and read back as a research file is) leaves
/// what the rules arm leaves.
#[test]
#[ignore = "requires a D3D12 device with Shader Model 6.6 (or LARP_WARP=1)"]
fn a_rule_shows_in_the_outputs_and_a_file_of_it_does_not() {
    /// The literal of the first `v_mov_b32 v4, <literal>`: the second word of the instruction
    /// at 8, after the two address moves.
    const AT: usize = 12;
    const PATCHED: u32 = 0x0BAD_F00D;
    let host = Host::new().unwrap();
    eprintln!("D3D12 adapter: {}", dispatch::adapter_name(&host));
    let container = boundary_shader(Operation::GlobalStore, 2, true);
    let folder = std::env::temp_dir().join(format!("larp-native-compare-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let made = with_test_code(AT, AT + 4, &[PATCHED], || {
        // (the file: what the rules arm is, as a research folder would hold a program's)
        let rules = arms(&container, None).unwrap().remove(1);
        std::fs::write(folder.join(format!("{}.compute.dxil", hash(&container))), &rules.shader.dxil).unwrap();
        arms(&container, Some(&folder))
    });
    std::fs::remove_dir_all(&folder).unwrap();
    let made = made.unwrap();
    assert_eq!(made.iter().map(|a| a.name).collect::<Vec<_>>(), ["plain", "rules", "replacement"]);
    assert_ne!(made[0].shader.dxil, made[1].shader.dxil, "the rule changes the translation");
    let report = compare(&made, |shader| {
        let names = ["page A", "page B", "load output", "fault records"];
        let left = dispatch::resident_store(&host, shader);
        names.into_iter().zip(left).map(|(name, words)| Buffer { name, tolerance: Tolerance::Bits, words }).collect()
    });
    for (first, second, differing) in &report {
        eprintln!("{first} against {second}: {} words differ {differing:x?}", differing.len());
    }
    let (_, _, by_rule) = &report[0];
    assert_eq!(by_rule.len(), 1, "the rule changes one stored word");
    let d = &by_rule[0];
    assert_eq!((d.buffer, d.first, d.second), ("page A", dispatch::STORE_BASE, PATCHED));
    assert!(report[1].2.is_empty(), "the file is the rules arm's code");
}

/// A local program three ways, as far as it goes without a captured input set: each arm
/// translated (or read) and its pipeline made by the host. Nothing is checked without
/// `NATIVE_COMPARE_CONTAINER`.
#[test]
#[ignore = "requires a D3D12 device with Shader Model 6.6 and local files"]
fn the_arms_of_a_local_program() {
    let Some(file) = std::env::var_os("NATIVE_COMPARE_CONTAINER") else {
        return;
    };
    let container = std::fs::read(&file).unwrap();
    let folder = dilih_core::env::var_os("LARP_SHADER_REPLACE").map(std::path::PathBuf::from);
    let host = Host::new().unwrap();
    eprintln!("program {} on {}", hash(&container), dispatch::adapter_name(&host));
    let made = arms(&container, folder.as_deref()).unwrap();
    for arm in &made {
        // (each with the root signature of its own interface; the replacement's is the rules arm's)
        let pipeline = host.compute_pipeline(&arm.shader).map(|_| "made".to_owned()).unwrap_or_else(|why| format!("refused: {why}"));
        eprintln!("{}: {} bytes, {}; pipeline {pipeline}", arm.name, arm.shader.dxil.len(), blake3::hash(&arm.shader.dxil).to_hex());
    }
    assert!(made.len() == 3 || folder.is_none(), "no {}.compute.dxil in the folder LARP_SHADER_REPLACE names", hash(&container));
}

//! Xbox Series shaders to host shaders.
//!
//! An Xbox Series shader is a standard DXBC container ([`dxbc`]). Its `DXIL`
//! part ([`dxil`]) may carry Xbox additions around the LLVM bitcode: an
//! `XDAT` table before it indexing blobs after it, among them `xbop`
//! (compiler options) and the zlib-compressed GFX10 code. The bitcode may use
//! console-only intrinsics, so the GFX10 code is translated in general.

pub mod bvh;
pub mod dxbc;
pub mod dxil;
pub mod emit;
pub mod gfx10;
pub mod io;
pub mod ir;
pub mod native;
pub mod resource;
pub mod spill;
pub mod structure;
mod tile_alloc;

/// Keep both producers and all consumers on the same screen-probe format.
/// A custom shader directory or subset of native rules cannot ensure that.
pub fn gi_ultra_fix() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        if !dilih_core::switch::on("LARP_GI_ULTRA_FIX") {
            return false;
        }
        let replacements = dilih_core::env::var_os("LARP_SHADER_REPLACE");
        let enabled = emit::native_rules().0 == emit::NativeRules::All
            && replacements.as_deref().is_none_or(|v| v.to_str().is_some_and(|s| matches!(s.trim(), "" | "0" | "none" | "off")));
        if enabled {
            eprintln!("NATIVE-OPS LARP_GI_ULTRA_FIX: 18-bit screen-probe lists, probe map corrections and additional Q3 dispatch splits enabled");
        } else {
            eprintln!("NATIVE-OPS LARP_GI_ULTRA_FIX: skipped with restricted native rules or replacement shaders");
        }
        enabled
    })
}

pub use dxbc::{Container, FourCC, Part};
pub use dxil::{DxilProgram, ShaderKind, XboxExtras};
pub use native::{
    HwStage, NativeProgram, ResourceType, RootParam, RootType, UsedResource, native_programs,
};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ShaderError {
    #[error("not a DXBC container")]
    NotDxbc,
    #[error("malformed shader: {0}")]
    Malformed(&'static str),
    #[error("GFX10 code at {offset:#x}: {reason}")]
    Isa { offset: usize, reason: &'static str },
    /// Valid code the translator cannot handle yet: an opcode name or a construct.
    #[error("GFX10 code at {offset:#x}: {what} is not supported")]
    Unsupported { offset: usize, what: &'static str },
}

/// The translator's own sources, by which translations kept on disk tell
/// whether this translator made them (`larp-gpu` `shader_cache`): a
/// rebuild that changed no file here keeps them (the fork larp-amd,
/// 4436f8f1). Every source file of the crate but the data files of the
/// rules by hash (`emit/by_hash/*.rs` and `emit/sites/table.rs`, the
/// tables read by the code of `emit::by_hash` and `emit::sites`): each
/// translation is kept by what of them applies to its program instead
/// ([`emit::rules_for`]). The test-only modules `emit/approx_survey.rs`,
/// `emit/f16host_tests.rs`, `emit/binding_tests.rs` and `emit/user_zero_tests.rs` are left out too;
/// `tests/sources.rs` fails when any other file of `src/` is missing here.
pub fn sources() -> &'static [&'static str] {
    &[
        include_str!("bvh.rs"),
        include_str!("dxbc.rs"),
        include_str!("dxil.rs"),
        include_str!("emit/alike.rs"),
        include_str!("emit/binding.rs"),
        include_str!("emit/bitcode.rs"),
        include_str!("emit/bitcode/class_test.rs"),
        include_str!("emit/bitcode/class_test_tests.rs"),
        include_str!("emit/bitcode/d2.rs"),
        include_str!("emit/bitcode/fastfp.rs"),
        include_str!("emit/bitcode/opt.rs"),
        include_str!("emit/bitcode/opt/mesh_fold.rs"),
        include_str!("emit/bitcode/opt/mesh_fold/hoist.rs"),
        include_str!("emit/bitcode/opt/mesh_fold/tests.rs"),
        include_str!("emit/bitcode/opt/lmb.rs"),
        include_str!("emit/bitcode/opt/lmb/bounded_loops.rs"),
        include_str!("emit/bitcode/opt/lmb/flm3.rs"),
        include_str!("emit/bitcode/opt/lmb/guards.rs"),
        include_str!("emit/bitcode/opt/lmb/loops.rs"),
        include_str!("emit/bitcode/opt/lmb/sink.rs"),
        include_str!("emit/bitcode/opt/lmb/tests.rs"),
        include_str!("emit/bitcode/opt/table_loads.rs"),
        include_str!("emit/bitcode/opt/table_loads_tests.rs"),
        include_str!("emit/bitcode/opt/vodka.rs"),
        include_str!("emit/bitcode/opt/vodka/lanes.rs"),
        include_str!("emit/bitcode/opt/vodka/scan.rs"),
        include_str!("emit/bitcode/opt/vodka/tests.rs"),
        include_str!("emit/bitcode/pairs.rs"),
        include_str!("emit/bitcode/passes.rs"),
        include_str!("emit/bitcode/passes/stats.rs"),
        include_str!("emit/buffer_tests.rs"),
        include_str!("emit/by_hash.rs"),
        include_str!("emit/container.rs"),
        include_str!("emit/counted.rs"),
        include_str!("emit/f16native.rs"),
        include_str!("emit/halves.rs"),
        include_str!("emit/host.rs"),
        include_str!("emit/interphigh.rs"),
        include_str!("emit/intersect.rs"),
        include_str!("emit/lanes.rs"),
        include_str!("emit/leaf.rs"),
        include_str!("emit/levers.rs"),
        include_str!("emit/lower.rs"),
        include_str!("emit/lower/perm.rs"),
        include_str!("emit/lower/rcp.rs"),
        include_str!("emit/lower/firecount.rs"),
        include_str!("emit/lower/guards.rs"),
        include_str!("emit/lower/nancount.rs"),
        include_str!("emit/lower/nanexact.rs"),
        include_str!("emit/lower/tminbias.rs"),
        include_str!("emit/lower/valu.rs"),
        include_str!("emit/lower/probe.rs"),
        include_str!("emit/lower/probe_resolvers.rs"),
        include_str!("emit/lower/words.rs"),
        include_str!("emit/lower/roots.rs"),
        include_str!("emit/lower/tableroots.rs"),
        include_str!("emit/lower/coherent.rs"),
        include_str!("emit/made.rs"),
        include_str!("emit/meshprune.rs"),
        include_str!("emit/meshexact.rs"),
        include_str!("emit/mod.rs"),
        include_str!("emit/ops.rs"),
        include_str!("emit/ordered_entry.rs"),
        include_str!("emit/own_bits.rs"),
        include_str!("emit/patterns.rs"),
        include_str!("emit/postfx.rs"),
        include_str!("emit/rect.rs"),
        include_str!("emit/rayquery.rs"),
        include_str!("emit/sampler.rs"),
        include_str!("emit/shader.rs"),
        include_str!("emit/sites.rs"),
        include_str!("emit/threading.rs"),
        include_str!("emit/validator.rs"),
        include_str!("emit/wave.rs"),
        include_str!("gfx10/fields.rs"),
        include_str!("gfx10/mod.rs"),
        include_str!("gfx10/opcodes.rs"),
        include_str!("gfx10/sp3.rs"),
        include_str!("io.rs"),
        include_str!("ir.rs"),
        include_str!("ir/tests.rs"),
        include_str!("lib.rs"),
        include_str!("native.rs"),
        include_str!("resource.rs"),
        include_str!("spill.rs"),
        include_str!("structure.rs"),
        include_str!("tile_alloc.rs"),
    ]
}

/// The switches the translation of a shader reads (`LARP_...`): part of
/// what a kept translation was made with. They are the registry's
/// (`dilih_core::switch`: the switches of scope `Translate`), in the order
/// the shader cache's key takes them.
pub static SWITCHES: std::sync::LazyLock<Vec<&'static str>> = std::sync::LazyLock::new(dilih_core::switch::key_switches);

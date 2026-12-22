//! Rules for single programs, keyed by hash: what the general forms cannot give a program, and
//! what in its console code justifies the exception. The title is never updated, so a program's
//! code never changes and a rule here is for good. A rule belongs here when only that program
//! needs it; what many programs need is a rule of the translation itself.
//!
//! Three kinds of rule, each with the key available where it is consulted (a fourth, the
//! operations on single places of a program, is `super::ops`, keyed as the first):
//!
//! - Replaced code ([`OWN_CODE`] and the switched sets): a stretch of
//!   the program's GFX10 code is swapped for words of ours before the program is decoded (a
//!   program may have several such stretches),
//!   on a host of 32-lane waves or on every host as the rule says ([`replace_code`],
//!   consulted from [`crate::native::NativeProgram::patched_code`], which every translation
//!   path builds its IR from). What follows – IR, structurisation, lowering – then treats the
//!   program like any other. The key is the length and FNV-1a of the code, the only bytes
//!   that path holds.
//! - Lowering rules ([`Rules`], [`TABLE`]): what the lowering does differently for the
//!   program ([`rules`], entered in `emit` for every form tried). The key is the first 8
//!   bytes of the BLAKE3 hash of the container's `DXIL` part (the console code and its stage
//!   data): the 16 hex digits whose first 8 the `translate` tool prints as `~code` beside a
//!   container's `#hash`.
//!
//! - Rules by the program's own hash ([`Rule`], [`WHOLE`], [`IDLE_LDS_READS`], and the
//!   lowering lists [`ALIKE`], [`HALF_WAVE_LDS`], [`BATCHED_LANE_READS`], [`COUNTED_VIEWS`],
//!   [`CHOSEN_SAMPLERS`], [`OWN_BARRIERS`], [`ORDERED_VIEWS`], [`EXCHANGED_ADDS`],
//!   [`STRIPPED_GONE`]): a
//!   form chosen for the program in `emit`, or a lowering detail ([`rule`], [`idle_lds_reads`],
//!   [`lowering`], [`stripped_gone`]: the lists' analyses are general, the lists say for which
//!   programs they are on). The key is the hash a program is known by ([`hash`]): the first 16 hex digits of the BLAKE3 of
//!   its container, which the saved shaders, the logs and the crash reports name it with.
//!
//! Containers that differ only around the code share either of the first two keys, so such a
//! rule holds for each of them; a rule of the third kind is for the one container.

use crate::dxbc::{Container, FourCC};
use crate::ir::Reg;

/// A stretch of one program's code replaced by other code.
pub(crate) struct Code {
    /// The key: the length in bytes and the FNV-1a (64-bit) of the program's GFX10 code as
    /// stored, which is what is replaced. (Containers that differ only around the code share a
    /// rule.)
    pub len: usize,
    pub fnv: u64,
    /// The bytes replaced, `from..to`: `words`, then `s_nop` up to `to`.
    pub from: usize,
    pub to: usize,
    pub words: &'static [u32],
    /// Whether the rule holds on every host, or only on one of 32-lane waves (code that has
    /// no form there; a host with the console's waves runs the title's code as it is).
    pub every_host: bool,
}

/// The code swaps of every run whose words are all ours (moves of constants, or none: the
/// stretch becomes `s_nop`); what each does: with the entries. Fixes that need more than the
/// stretch's room, or a check of the place, are operations (`super::ops`).
pub(crate) const OWN_CODE: &[Code] = include!("by_hash/own_code.rs");

/// `LARP_NATIVE_RULES`: which programs take their rules by hash (this module's tables and
/// [`super::sites`]' table; `docs/dev/NATIVE-RULES.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeRules {
    /// Every rule (unset, empty, `all`, `1`, `on`).
    All,
    /// No rule: every program is the plain translation (`none`, `0`, `off`).
    None,
    /// Only the programs whose hash (the 16 hex digits the layer prints) begins with one of
    /// these, lower case.
    Only(Vec<String>),
}

impl NativeRules {
    /// The value as read, and its parts that are no hash prefix (1 to 16 hex digits), which
    /// are left out.
    pub fn parse(value: Option<&str>) -> (Self, Vec<String>) {
        let text = value.unwrap_or("").trim().to_ascii_lowercase();
        match text.as_str() {
            "" | "all" | "1" | "on" => return (Self::All, Vec::new()),
            "none" | "0" | "off" => return (Self::None, Vec::new()),
            _ => {}
        }
        let hex = |p: &&str| p.len() <= 16 && p.bytes().all(|b| b.is_ascii_hexdigit());
        let (taken, refused): (Vec<&str>, Vec<&str>) = text.split(',').map(str::trim).filter(|p| !p.is_empty()).partition(hex);
        (Self::Only(taken.into_iter().map(str::to_owned).collect()), refused.into_iter().map(str::to_owned).collect())
    }

    /// Whether the program with hash `h` takes its rules. `h` 0 is a program whose hash is
    /// not known where a rule keyed by code is looked up (IR built outside a translation).
    // shortcut: with a list, such a program takes its code rules; pass the hash down
    // `NativeProgram::patched_code` when a tool outside `translate` needs the list exact.
    pub fn takes(&self, h: u64) -> bool {
        match self {
            Self::All => true,
            Self::None => false,
            Self::Only(prefixes) => h == 0 || prefixes.iter().any(|p| format!("{h:016x}").starts_with(p.as_str())),
        }
    }
}

thread_local! {
    /// [`with_native_rules`]' choice on this thread.
    static NATIVE_RULES: std::cell::RefCell<Option<NativeRules>> = const { std::cell::RefCell::new(None) };
    /// [`with_test_code`]'s rule on this thread.
    static TEST_CODE: std::cell::Cell<Option<&'static Code>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` (translations on this thread) as a run with `LARP_NATIVE_RULES` at `rules`
/// translates, whatever the environment says: the arms of the comparison of a program with
/// and without its rules (`tests/page_boundaries/native_compare.rs`). Not for cached
/// translations: the shader cache's key holds the environment's value.
pub fn with_native_rules<R>(rules: NativeRules, f: impl FnOnce() -> R) -> R {
    let before = NATIVE_RULES.replace(Some(rules));
    let result = f();
    NATIVE_RULES.set(before);
    result
}

/// Runs `f` with one more [`Code`] rule for every program translated on this thread: bytes
/// `from..to` of its code become `words` (then `s_nop`). For tests on synthetic programs,
/// which no table names; the rule goes by `LARP_NATIVE_RULES` like the tables'.
#[doc(hidden)]
pub fn with_test_code<R>(from: usize, to: usize, words: &'static [u32], f: impl FnOnce() -> R) -> R {
    // (a few bytes kept for the life of a test process)
    let rule: &'static Code = Box::leak(Box::new(Code { len: 0, fnv: 0, from, to, words, every_host: true }));
    let before = TEST_CODE.replace(Some(rule));
    let result = f();
    TEST_CODE.set(before);
    result
}

/// `LARP_NATIVE_RULES` as the environment has it, read once: the choice, and the parts of a
/// list that are no hash prefix and were left out (for the line a program says at its start;
/// this crate has no log).
pub fn native_rules() -> &'static (NativeRules, Vec<String>) {
    static ENV: std::sync::OnceLock<(NativeRules, Vec<String>)> = std::sync::OnceLock::new();
    ENV.get_or_init(|| NativeRules::parse(dilih_core::env::var("LARP_NATIVE_RULES").ok().as_deref()))
}

/// Whether the program with hash `h` (0: not known here) takes its rules by hash:
/// [`native_rules`], or [`with_native_rules`]' choice.
pub(super) fn native(h: u64) -> bool {
    NATIVE_RULES.with_borrow(|over| over.as_ref().unwrap_or(&native_rules().0).takes(h))
}

/// The hashes of the two builds of a heap relocation pass (128 threads a group: two console
/// waves that share LDS) that a host of 32-lane waves translates in lane pairs
/// ([`Rule::LanePairs`] with its group memory, by `LARP_DEFRAG_SCAN`, [`defrag_scan`]): each
/// console wave's 64 lanes then stay one host wave's pairs of lanes, so the group barriers the
/// two console waves meet at stay as the console has them.
const DEFRAG_PROGRAMS: [u64; 2] = [0x0238_4a60_fda6_f2d0, 0x2233_8086_ea4c_5364];

/// `LARP_DEFRAG_SCAN`: how a host of 32-lane waves translates [`DEFRAG_PROGRAMS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DefragScan {
    /// In lane pairs with their group memory ([`Rule::LanePairs`], `LARP_LANE_PAIRS_LDS`;
    /// unset, `1`, anything but the words below).
    Pairs,
    /// No rule (`0`, `off`, `false`, `no`; test runs only): the host refuses both programs,
    /// so their work is not done.
    Off,
}

fn defrag_scan() -> DefragScan {
    static MODE: std::sync::OnceLock<DefragScan> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = defrag_scan_of(dilih_core::env::var("LARP_DEFRAG_SCAN").ok().as_deref());
        if mode == DefragScan::Off {
            eprintln!(
                "LARP_DEFRAG_SCAN=off (test only): on a 32-lane host the heap relocation pass's two programs ({:016x}, {:016x}) are refused and their work is dropped",
                DEFRAG_PROGRAMS[0], DEFRAG_PROGRAMS[1]
            );
        }
        mode
    })
}

/// [`defrag_scan`] from the switch's value.
fn defrag_scan_of(value: Option<&str>) -> DefragScan {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "false" | "no") => DefragScan::Off,
        _ => DefragScan::Pairs,
    }
}

const S_NOP: u32 = 0xBF80_0000;

/// `LARP_NO_VIGNETTE=1`: entries of [`Code`]'s kind that leave out the title's vignette (the
/// darkening toward the screen's edges); see the file, and `super::postfx` for the rest of
/// what the switch takes out. Off, they apply to no program, so no
/// translation and no cache key changes ([`rules_for`] digests what [`code_rules`] gives).
const NO_VIGNETTE: &[Code] = include!("by_hash/no_vignette.rs");

/// `LARP_NO_SCREEN_GRADIENT=1`: entries of [`Code`]'s kind that leave out the screen gradient
/// of the six composites `super::postfx` does not find it in; see the file. Off, as
/// [`NO_VIGNETTE`].
const NO_SCREEN_GRADIENT_DM: &[Code] = include!("by_hash/no_screen_gradient_dm.rs");

/// `LARP_NO_LENS_FLARE=1`: entries of [`Code`]'s kind that leave out the title's lens flares
/// (the ghosts and halos, and the star streaks of bright points); see the file. Off, as
/// [`NO_VIGNETTE`].
const NO_LENS_FLARE: &[Code] = include!("by_hash/no_lens_flare.rs");

fn no_lens_flare() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| dilih_core::switch::on("LARP_NO_LENS_FLARE"))
}

/// `LARP_SHADOW_ATLAS_LAYOUT=1`: entries of [`Code`]'s kind that make the seven trace and
/// denoiser programs of the ray-traced local shadows' atlas store and read its byte as
/// `round(63 sqrt(v)) << 2 | class` (see the file; the denoisers' 6-bit hold and the two
/// screen-space writers are `super::ops`', `by_hash/fixes.rs`). A research folder's `.atlas` files go
/// by the same switch (`larp_gpu::shader_replace`). Off, as [`NO_VIGNETTE`].
static SHADOW_ATLAS: &[Code] = include!("by_hash/shadow_atlas.rs");

/// The two screen-space writers of the atlas (code length and FNV-1a), whose layout is
/// `super::ops`' entries (`by_hash/fixes.rs`, `When::AtlasLayout`), not [`SHADOW_ATLAS`]'.
#[cfg(test)]
const ATLAS_BY_OPS: [(usize, u64); 2] = [(29632, 0x40c3_10aa_bce1_82f4), (32896, 0x342a_9848_c7dc_1377)];

/// Whether the shadow atlas layout is on (by default; `LARP_SHADOW_ATLAS_LAYOUT=0` turns it off):
/// [`SHADOW_ATLAS`], and a research folder's `.atlas` files.
pub fn shadow_atlas_layout() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| dilih_core::switch::on("LARP_SHADOW_ATLAS_LAYOUT"))
}

/// `LARP_LAMP_SHADOW_FIX` (on unless `=0`; only with [`shadow_atlas_layout`]): entries of [`Code`]'s
/// kind that make the same nine programs keep the visibility itself in the atlas byte, where the
/// title keeps its square root (see the file; the denoisers' mean of nine and the packed
/// denoiser's columns are `super::ops`'). Off, as [`NO_VIGNETTE`].
const LAMP_SHADOW: &[Code] = include!("by_hash/lamp_shadow.rs");

/// Whether the lamp shadow fix is on: `LARP_LAMP_SHADOW_FIX` (on unless `=0`) with the shadow atlas
/// layout, whose byte it changes the meaning of. [`LAMP_SHADOW`], `super::ops`' entries for it, and
/// a research folder's `.lamp` files.
pub fn lamp_shadow_fix() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| shadow_atlas_layout() && dilih_core::switch::on("LARP_LAMP_SHADOW_FIX"))
}

/// Whether GI Ultra's reflection fixes apply (`LARP_GI_ULTRA_REFLECT_FIX`, on since 1.4; `=0` turns
/// them off): `super::ops`' entries of `When::GiUltraReflect` (`by_hash/reflections.rs`: the two
/// temporal resolves' cache of reflection texels made to hold what a group reads at the screen's
/// resolution, with [`LDS_BYTES`], and the two spatial filters' stores at that resolution). The
/// filters' tile passes also require `LARP_GI_ULTRA_FIX=1`.
pub fn gi_ultra_reflect_fix() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = dilih_core::switch::on("LARP_GI_ULTRA_REFLECT_FIX");
        if on && crate::gi_ultra_fix() {
            eprintln!("NATIVE-OPS LARP_GI_ULTRA_FIX: full-resolution reflection tile passes enabled with LARP_GI_ULTRA_REFLECT_FIX");
        } else if on {
            // (this crate has no log; the layer's stderr goes to it)
            eprintln!(
                "NATIVE-OPS LARP_GI_ULTRA_REFLECT_FIX: the reflection resolves' texel cache and the spatial filters' \
                 stores at the screen's resolution are fixed; the spatial filters' tile passes at Ultra are not \
                 covered (three quarters of their tiles stay unfiltered there)"
            );
        }
        on
    })
}

/// Compute programs that get more LDS than their header allocates
/// (`native::ComputeIo::lds_bytes`), with [`gi_ultra_reflect_fix`]: (the length and the FNV-1a of the
/// program's code as stored, the bytes of thread-group shared memory the program has on the host). For
/// code that `super::ops`' entries change, on every host, to keep more in LDS than the title's build of
/// the program does, and keyed as those entries are so that the two cannot part: the lowering takes an
/// LDS address to be inside the program's LDS (the shortcut at `lower`'s `ds_*` instructions). What
/// each program keeps there: with the entries.
const LDS_BYTES: &[(usize, u64, u32)] = include!("by_hash/lds_bytes.rs");

/// [`LDS_BYTES`]' entry for a program's code as stored, where the switch is on.
fn lds_rule(code: &[u8]) -> Option<u32> {
    lds_rule_in(code, gi_ultra_reflect_fix() && native(current_hash()))
}

fn lds_rule_in(code: &[u8], on: bool) -> Option<u32> {
    let len = code.len();
    if !on || !LDS_BYTES.iter().any(|e| e.0 == len) {
        return None;
    }
    let fnv = code_key(code);
    LDS_BYTES.iter().find(|e| e.0 == len && e.1 == fnv).map(|e| e.2)
}

/// The LDS of a compute program, in bytes: [`LDS_BYTES`]' for its code (as stored), or what
/// its header allocates.
pub(super) fn lds_bytes(code: &[u8], cs: &crate::native::ComputeIo) -> u32 {
    lds_rule(code).unwrap_or_else(|| cs.lds_bytes())
}

/// The rules of [`OWN_CODE`] (and, switched on, [`NO_VIGNETTE`],
/// [`NO_SCREEN_GRADIENT_DM`], [`NO_LENS_FLARE`], [`SHADOW_ATLAS`] and [`LAMP_SHADOW`]) for a program's GFX10 code as stored, on this host, in the table's order:
/// a program may have several, each a stretch of its own.
fn code_rules(code: &[u8]) -> impl Iterator<Item = &'static Code> {
    let (len, fnv) = (code.len(), code_key(code));
    let asked = super::postfx::asked();
    let opt_in: [(bool, &'static [Code]); 5] = [
        (super::postfx::vignette() != super::postfx::Vignette::Game, NO_VIGNETTE),
        (asked.gradient, NO_SCREEN_GRADIENT_DM),
        (no_lens_flare(), NO_LENS_FLARE),
        (shadow_atlas_layout(), SHADOW_ATLAS),
        (lamp_shadow_fix(), LAMP_SHADOW),
    ];
    // (`LARP_NATIVE_RULES`, by the hash of the program being translated on this thread)
    let native = native(current_hash());
    OWN_CODE
        .iter()
        .chain(opt_in.into_iter().filter(|&(on, _)| on).flat_map(|(_, entries)| entries))
        .filter(|r| r.every_host || super::host_uses_wave32())
        .filter(move |r| r.len == len && r.fnv == fnv)
        .chain(TEST_CODE.get())
        .filter(move |_| native)
}

/// Ultra's maps are indexed by a different grid from the pixels they serve. These
/// four rules keep original instructions in the input, moving them at translation
/// time where a longer calculation needs room. All offsets are bytes.
struct GiCoverage {
    len: usize,
    fnv: u64,
    /// Original ranges (start, end, destination), copied before overwriting any.
    moves: &'static [(usize, usize, usize)],
    /// New stretches, padded with s_nop like [`Code`].
    writes: &'static [(usize, usize, &'static [u32])],
}

const GI_ULTRA_REFLECT: &[GiCoverage] = include!("by_hash/gi_ultra_reflect.rs");
const GI_ULTRA_PROBES: &[GiCoverage] = include!("by_hash/gi_ultra_probes.rs");

fn gi_coverage(code: &[u8]) -> Option<&'static GiCoverage> {
    if !crate::gi_ultra_fix() || super::ops::off() || !native(current_hash()) {
        return None;
    }
    let len = code.len();
    if !GI_ULTRA_PROBES.iter().chain(GI_ULTRA_REFLECT).any(|p| p.len == len) {
        return None;
    }
    gi_coverage_for(len, code_key(code), gi_ultra_reflect_fix())
}

fn gi_coverage_for(len: usize, fnv: u64, reflect: bool) -> Option<&'static GiCoverage> {
    GI_ULTRA_PROBES.iter()
        .chain(GI_ULTRA_REFLECT.iter().filter(|_| reflect))
        .find(|p| p.len == len && p.fnv == fnv)
}

impl GiCoverage {
    fn apply(&self, code: &mut Vec<u8>) {
        for &(from, to, dest) in self.moves {
            code.resize(code.len().max(dest + (to - from)), 0);
            code.copy_within(from..to, dest);
        }
        for &(from, to, words) in self.writes {
            code.resize(code.len().max(to), 0);
            put_words(code, from, to, words);
        }
    }

    fn feed(&self, f: &mut Feed) {
        f.u64(0x4749_4d41_5053); // GIMAPS
        f.usize(self.len);
        f.u64(self.fnv);
        f.list(self.moves, |f, &(from, to, dest)| {
            f.usize(from);
            f.usize(to);
            f.usize(dest);
        });
        f.list(self.writes, |f, &(from, to, words)| {
            f.usize(from);
            f.usize(to);
            f.list(words, |f, &w| f.u32(w));
        });
    }
}

/// `code` (a program's GFX10 code as stored) with what [`code_rules`] replace in that program on
/// this host.
pub(crate) fn replace_code(code: &mut Vec<u8>) {
    let coverage = gi_coverage(code);
    let rules: Vec<&Code> = code_rules(code).collect();
    for rule in rules {
        apply(code, rule);
    }
    if let Some(plan) = coverage {
        plan.apply(code);
    }
}

/// `code` with `rule`'s stretch replaced: its words, then `s_nop` up to its end.
fn apply(code: &mut [u8], rule: &Code) {
    put_words(code, rule.from, rule.to, rule.words);
}

fn put_words(code: &mut [u8], from: usize, to: usize, words: &[u32]) {
    let words = words.iter().copied().chain(std::iter::repeat(S_NOP));
    for (at, word) in (from..to).step_by(4).zip(words) {
        code[at..at + 4].copy_from_slice(&word.to_le_bytes());
    }
}

/// The FNV-1a (64-bit) of a program's code as stored: with the code's length, the key of a
/// [`Code`] rule.
pub fn code_key(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// What is overridden for one program. The default overrides nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Rules {
    /// `ds_swizzle_b32` gives 0 for a source lane outside EXEC, as the ISA has it (the
    /// instruction reads `thread_valid[j] ? data[j] : 0`), where every lane of the wave walks
    /// the code and EXEC is each lane's guard. Without the rule a swizzle reads whatever the
    /// source lane's register holds.
    pub swizzle_exec: bool,
    /// Registers whose values coming into a join over one of its edges the console never
    /// reads ([`Unread`]): the lowering takes those edges for dead (`Lower::live_edges`), so a
    /// value without a host form there stops nothing. The entry's comment says why no lane
    /// that comes that way reads them.
    pub unread: &'static [Unread],
}

/// Registers no lane carries to a read over one edge into a join: the join's and the
/// predecessor's block, each by the offset of its first instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Unread {
    pub join: usize,
    pub from: usize,
    pub regs: &'static [Reg],
}

/// (code hash, the saved container and the program's name, what is overridden).
const TABLE: &[(u64, &str, Rules)] = include!("by_hash/rules.rs");

/// The key of the program in `c`: see the module notes. None without a `DXIL` part.
fn key(c: &Container) -> Option<u64> {
    let code = c.part(FourCC::DXIL)?.data;
    let hash = blake3::hash(code);
    let mut first = [0u8; 8];
    first.copy_from_slice(&hash.as_bytes()[..8]);
    Some(u64::from_be_bytes(first))
}

/// The rules of the program in `c`.
pub(super) fn rules(c: &Container) -> Rules {
    if !native(hash(c)) {
        return Rules::default();
    }
    let Some(key) = key(c) else {
        return Rules::default();
    };
    let Some(row) = TABLE.iter().find(|row| row.0 == key) else {
        return Rules::default();
    };
    row.2
}

thread_local! {
    /// The rules of the program being emitted on this thread ([`enter`]).
    static CURRENT: std::cell::Cell<Rules> =
        const { std::cell::Cell::new(Rules { swizzle_exec: false, unread: &[] }) };
}

/// Restores the rules that held before [`enter`] when dropped.
pub(super) struct Entered(Rules);

impl Drop for Entered {
    fn drop(&mut self) {
        CURRENT.set(self.0);
    }
}

/// Makes `rules` the current ones on this thread until the result is dropped: the lowering
/// reads them ([`current`]) for every form of the program it tries.
pub(super) fn enter(rules: Rules) -> Entered {
    Entered(CURRENT.replace(rules))
}

/// The rules of the program being emitted on this thread; none outside [`enter`].
pub(super) fn current() -> Rules {
    CURRENT.get()
}

thread_local! {
    /// The hash of the program being emitted on this thread ([`enter_hash`]).
    static HASH: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Restores the hash that held before [`enter_hash`] when dropped.
pub(super) struct EnteredHash(u64);

impl Drop for EnteredHash {
    fn drop(&mut self) {
        HASH.set(self.0);
    }
}

/// Makes `hash` ([`hash`]) the current program's on this thread until the result is dropped.
pub(super) fn enter_hash(hash: u64) -> EnteredHash {
    EnteredHash(HASH.replace(hash))
}

/// The hash of the program being emitted on this thread; 0 outside [`enter_hash`].
pub(super) fn current_hash() -> u64 {
    HASH.get()
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread: [`denoiser_exact_mul`] as if `LARP_DENOISER_EXACT_MUL` were on
    /// (`Some(true)`) or off (`Some(false)`), whatever the environment says.
    pub(super) static TEST_DENOISER_EXACT_MUL: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// `LARP_DENOISER_EXACT_MUL` (on by default; `0` or `off` turns it off).
fn denoiser_exact_mul() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_DENOISER_EXACT_MUL.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| dilih_core::switch::on("LARP_DENOISER_EXACT_MUL"))
}

/// Whether the program `h` keeps the console's legacy multiply (`0 x anything = 0`, the guarded
/// product) where `LARP_FAST_FP` would make it the plain one: with `LARP_DENOISER_EXACT_MUL` on
/// (the default) and `LARP_FAST_FP` on, for the 53 programs larp-more-better itself keeps on its
/// exact multiply ([`super::bitcode::opt::lmb::sound`]: the ray-traced reflection, diffuse and
/// shadow denoisers, their history passes, the shadow masks, bloom and corona), which "read
/// zero factors and potentially infinite HDR operands". There the plain product of a zero weight
/// and an infinite or NaN value read from a history or trace texture is a NaN where the console
/// gives 0, and a denoiser spreads it through its filters and keeps it in its history: black or
/// white specks and blotches that live on in the ray-traced light. The `LARP_LMB_FLM3` pass already
/// leaves these programs alone. Part of each such program's translation: [`rules_for_program`]
/// keys it, so only those 53 translate again when the switch changes.
pub(super) fn denoiser_exact_mul_of(h: u64) -> bool {
    super::fast_fp() && denoiser_exact_mul() && super::bitcode::opt::lmb::sound(h)
}

/// What is done differently for a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rule {
    /// A console wave64 compute program whose thread group is one console wave, on a host of
    /// 32-lane waves: the program as it is, with the per-lane branches around its cross-lane
    /// code taken by the whole console wave (`widen` in the parent module) and the two host
    /// waves exchanging through group memory – before the forms that leave skips out and
    /// before any approximate form. For a program whose wave is its unit of work (a tile, a probe):
    /// each half-wave on its own would compute half-tile results.
    WaveWide,
    /// A console wave64 compute program on a host of 32-lane waves: before any other form
    /// for such a host, the program as the console runs it with every thread carrying two
    /// console lanes (`lane_pairs` in the parent module). A host wave then is a whole console
    /// wave and gives the wave-wide values itself: no group barrier, no group memory but the
    /// dword the host waves count themselves with. The entry's comment names the wave-wide
    /// values and why each half-wave's own would be wrong.
    LanePairs,
    /// A console wave64 compute program whose thread group is one console wave, on a host of
    /// 32-lane waves: before any approximate form, the program as the console runs it. The
    /// per-lane branches around its wave-wide values are taken by the whole console wave
    /// (`widen` in the parent module, on the program with every skip left in), and the two
    /// host waves exchange those values through group memory. The entry's comment names the
    /// wave-wide values and why each half-wave's own would be wrong.
    ///
    /// Unlike [`Rule::WaveWide`] it is tried after the exact forms, with the resources
    /// (waterfall proofs) tracked on the per-lane form of the program and with the lowering's
    /// rules for console branches (`lower::with_console_branches`: lane loops kept whole in
    /// their regions, values made of scalars read without an exchange).
    ConsoleBranches,
    /// A console wave64 compute program whose thread group is one console wave, on a host of
    /// 32-lane waves: the program as it is, with the per-lane branches around its cross-lane
    /// code taken by the whole console wave (`widen` in the parent module) and the two host
    /// waves exchanging through group memory – before the forms that leave skips out and
    /// before any approximate form – and its first-lane reads of values made of scalars alone
    /// given as what each thread's scalars make (`lower::with_made`, `made`), with no
    /// exchange. For a program whose wave is its unit of work: each half-wave on its own would
    /// compute half-wave results.
    ///
    /// Not `emit`'s own wave-wide form, which starts from the program with its skips left
    /// out: there a wave with no lane in EXEC walks into loops the console never enters with
    /// EXEC empty, and a loop left by a VCC test (`s_cbranch_vccz` back while no lane's compare
    /// holds) never ends, since no lane's compare can hold. It runs to the iteration limit
    /// with every group barrier inside it, which is what stood on the card in four runs
    /// (`ptfx_CS_lightAtlas_Sprite`, 0x3898..0x612c, entered with the skip at 0x377c gone).
    WaveWideMade,
    /// A console wave64 compute program on a host of 32-lane waves whose only wave-wide values
    /// are the allocation idiom's (`lower::wave_local` proves it, or the rule does nothing):
    /// before any other form, each host wave as a wave of its own (`lower::with_local_waves`).
    /// Each host wave counts its own lanes and reserves its own slots with its own atomic add:
    /// no group barrier and no group memory but the dword the host waves count themselves with.
    /// For a program whose first form translates, with the two host waves exchanging lane masks
    /// and the reservation's base through group memory, and loses one host wave's slots on a
    /// host: the entry's comment says what was seen.
    LocalWaves,
    /// A console wave64 compute program on a host of 32-lane waves: before any other form, each
    /// host wave as a console wave of its own whatever its wave-wide values are
    /// (`lower::with_local_waves_any`): a ballot, minimum, maximum, OR or sum over the wave is
    /// over the host wave's 32 lanes, and no group barrier or group memory is spent on the
    /// other half. Approximate where the program's wave-wide values are not the allocation
    /// idiom's (`lower::wave_local`): only for speed rules that say so (`by_hash/speed.rs`).
    HalfWaves,
}

const WHOLE: &[(u64, Rule)] = include!("by_hash/whole.rs");

/// Programs whose LDS reads stay inside the group's memory in the lanes outside EXEC
/// (`lower::with_idle_lds_reads`). Each of them runs on a host of 32-lane waves in a form that
/// leaves skips or early-outs out, so that every lane walks to the group barriers its LDS
/// accesses need; the lanes the console keeps out of a region then stand at its `ds_read`s
/// with whatever their address registers last held (the places of each program with its
/// entries).
// The same holds for every program that reads LDS under a guard; the rule is by hash only so
// that the other programs' translations stay as they are.
const IDLE_LDS_READS: &[u64] = include!("by_hash/idle_lds_reads.rs");

/// The opaque ray-traced reflection denoiser (rickestrickster/larp v1.3.0-rr-release, GPL-3.0, as
/// cuddlyblanket/larp-frontier carries it): at Ultra the temporal resolve
/// `CS_TemporalResolve2_Opaque_FrameStatistics` and the neighbour blurs before it, `CS_SpatialFilter_Std`
/// and `CS_SpatialFilter`. Glass (`TemporalResolve1_Alpha`, `CS_Transmission`) is left alone: it is not in
/// the G-buffer Ray Reconstruction's guides come from.
const RT_OPAQUE_TEMPORAL_RESOLVE: u64 = 0x7188_3e40_620a_567a;
const RT_OPAQUE_SPATIAL_FILTER_STD: u64 = 0x6338_1c32_50b2_87fa;
const RT_OPAQUE_SPATIAL_FILTER: u64 = 0xff6f_df23_ce0b_9048;

/// `LARP_RR_RT_BLEND` (off unless set, frontier's default): the history weight's cap of the opaque
/// reflections' temporal resolve, for Ray Reconstruction to get a less smeared signal. `0` is one frame
/// (raw, and the spatial blur before it bypassed), `0.5` about two frames, `0.75` about four; `1` or unset
/// keeps the game's. Part of the translation, so of the shader cache's key ([`rules_for_program`]).
fn rr_rt_blend() -> Option<f32> {
    static CAP: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *CAP.get_or_init(|| rr_rt_blend_of(dilih_core::env::var("LARP_RR_RT_BLEND").ok().as_deref()))
}

/// [`rr_rt_blend`] from the variable's text.
fn rr_rt_blend_of(text: Option<&str>) -> Option<f32> {
    text.and_then(|v| v.trim().parse::<f32>().ok()).filter(|c| c.is_finite() && *c < 0.999).map(|c| c.clamp(0.0, 0.99))
}

/// The history cap asked for the program in `c` ([`rr_rt_blend`]; the opaque temporal resolve alone).
pub(super) fn rt_temporal_blend_cap(c: &Container) -> Option<f32> {
    rt_temporal_blend_cap_of(hash(c))
}

fn rt_temporal_blend_cap_of(h: u64) -> Option<f32> {
    (h == RT_OPAQUE_TEMPORAL_RESOLVE).then(rr_rt_blend).flatten()
}

/// Whether the program in `c` is one of the opaque spatial filters, bypassed at `LARP_RR_RT_BLEND=0`.
pub(super) fn rt_spatial_filter_bypass(c: &Container) -> bool {
    rt_spatial_filter_bypass_of(hash(c))
}

fn rt_spatial_filter_bypass_of(h: u64) -> bool {
    matches!(h, RT_OPAQUE_SPATIAL_FILTER_STD | RT_OPAQUE_SPATIAL_FILTER) && rr_rt_blend().is_some_and(|c| c <= 0.0)
}

/// Whether the program in `c` is one of [`IDLE_LDS_READS`].
pub(super) fn idle_lds_reads(c: &Container) -> bool {
    idle_lds_reads_of(hash(c))
}

fn idle_lds_reads_of(h: u64) -> bool {
    native(h) && (IDLE_LDS_READS.contains(&h) || (WATER_LDS_GUARDS.contains(&h) && water_lds_guards()))
}

/// More of [`IDLE_LDS_READS`]' kind, each for a captured fault, on unless `LARP_WATER_LDS_GUARD=0`:
/// CS_CullWaterPatchesUsingCalmingInfo (three LDS reads that run for lanes outside EXEC; an NVIDIA
/// Xid 109 report) and the plane shot's program (an out-of-range LDS read caught by Nsight
/// Aftermath). larpcity/larp PR #3531 (BeegSchmooze, carrying #2404 and #2410 by vanya890).
const WATER_LDS_GUARDS: &[u64] = &[
    0xcbf9b65f2249ba96, // CS_CullWaterPatchesUsingCalmingInfo
    0xbad01f53f53248e5, // the plane shot (131-dword LDS array)
];

fn water_lds_guards() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // Off by default since the 1.3 playtest (water reports); `=1` guards the reads again.
    *ON.get_or_init(|| dilih_core::switch::on("LARP_WATER_LDS_GUARD"))
}

/// Programs that are one console wave per group and keep wave-uniform data in VGPRs: the
/// lowering asks [`super::alike`] what every lane of the console wave holds alike and which
/// blocks the wave reaches together, instead of the plainer `lower::lane_uniform` and
/// `lower::all_lane_blocks`. A first-lane read of a value alike in every lane is then the
/// lane's own value (no exchange), and a branch on such values is one the wave takes
/// together (the two host waves can meet behind it).
const ALIKE: &[u64] = include!("by_hash/alike.rs");

/// Programs whose LDS is read and written in one lane-branch region that only lanes of one
/// half of the console wave enter (`lower::lds_meetings` with the lane's number): one host wave
/// holds all of them, and the halves meet before and after the region.
const HALF_WAVE_LDS: &[u64] = include!("by_hash/half_wave_lds.rs");

/// Programs whose lane reads (`v_readlane_b32` at a lane of the other host wave, in a block
/// every lane runs) that stand together in one block share their two group barriers, one LDS
/// dword each (`Lower::lane_reads`).
const BATCHED_LANE_READS: &[u64] = include!("by_hash/batched_lane_reads.rs");

/// Programs that load a 4-dword buffer view from their table only to read its record count
/// (dword 2) as a number, and use the view for nothing else (`Lower::descriptor_data`): the
/// count is the host view's size over the stride of the program's used-resource entry, as for
/// a view an instruction uses.
const COUNTED_VIEWS: &[u64] = include!("by_hash/counted_views.rs");

/// Programs whose immediate sampler is one of two constants by the branch the wave took
/// (`Lower::chosen_samplers`): each constant gets a static sampler of its own, the sample is made
/// with each at the same place and coordinates, and each channel is taken from the sample of the
/// edge the wave came into the join by. The host has no sampler handle that control flow picks
/// (neither a phi nor a select of handles), so the program does not translate otherwise. What
/// the console code does, and the places of each program: with the entries.
const CHOSEN_SAMPLERS: &[u64] = include!("by_hash/chosen_samplers.rs");

/// Programs of several console waves per group, on a host of 32-lane waves, whose LDS needs no
/// barrier beyond the console's own when each host wave runs as a wave of its own (local waves,
/// `lower::with_local_waves`): between two of the console's `s_barrier`s, every LDS dword that
/// one lane writes and another lane reads is touched only by atomics, or by one lane alone. The
/// two host waves of a console wave then keep every order the program relies on without the
/// group barriers a console wave split in two otherwise gets before its LDS accesses
/// (`lower::lds_meetings`), and the wave-wide values are the allocation idiom's, whose
/// reservation may be an atomic add on a counter in LDS (`lower::wave_local`), shared by the
/// whole group as a buffer counter is by every group. These programs' local waves reserve no
/// exchange dwords. (The host waves' own count, `wave_base`, keeps its barrier in the prologue.)
///
/// The number is the LDS the program's own arrays take, in dwords (the console allocates in
/// 512-byte steps): the dword the host waves count themselves with (`wave_base`) goes after it,
/// inside the 32 KiB a host group may have. Every form of the program gets its LDS cut to that
/// number, so the program must not reach past it: say in the entry what bounds its addresses.
const OWN_BARRIERS: &[(u64, u32)] = include!("by_hash/own_barriers.rs");

/// Pixel programs whose unordered views are all rasterizer ordered on the console (its
/// primitive-ordered section, which waits for the earlier overlapping waves before it reads
/// and writes them): every UAV handle of the program is declared rasterizer ordered
/// (`Shader::heap_handle`). What in the console code shows which views the section orders:
/// with the entries.
const ORDERED_VIEWS: &[u64] = include!("by_hash/ordered_views.rs");

/// Compute programs whose LDS atomic adds (`ds_add_u32`, `ds_add_rtn_u32`) are emitted as a
/// compare-exchange loop on the dword (`lower::Lower::lds_exchanged_add`) instead of an
/// `atomicrmw add`: the same value stored, the same old value returned, for a host driver that
/// refuses the pipeline of the program with the atomic add. What the program adds and what
/// the driver refuses: with the entries.
const EXCHANGED_ADDS: &[u64] = include!("by_hash/exchanged_adds.rs");

/// The lowering details switched on for one program. The default switches nothing on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Lowering {
    /// [`ALIKE`].
    pub alike: bool,
    /// [`HALF_WAVE_LDS`].
    pub halves: bool,
    /// [`BATCHED_LANE_READS`].
    pub batch: bool,
    /// [`COUNTED_VIEWS`].
    pub counted: bool,
    /// [`CHOSEN_SAMPLERS`].
    pub chosen_samplers: bool,
    /// [`OWN_BARRIERS`]: the dwords of LDS the program's own arrays take.
    pub own_barriers: Option<u32>,
    /// [`ORDERED_VIEWS`].
    pub ordered_views: bool,
    /// [`EXCHANGED_ADDS`].
    pub exchanged_adds: bool,
    /// Table view containing a scalar unsigned UAV: user-data index and table dword.
    pub uint_buffer: Option<(u8, u32)>,
}

/// Whether the program with hash `h` takes its rules and is one of [`ORDERED_VIEWS`]
/// (`super::ordered_entry`).
pub(super) fn ordered_views_of(h: u64) -> bool {
    native(h) && ORDERED_VIEWS.contains(&h)
}

/// The lowering details of the program in `c`.
pub(super) fn lowering(c: &Container) -> Lowering {
    lowering_of(hash(c))
}

fn lowering_of(h: u64) -> Lowering {
    if !native(h) {
        return Lowering::default();
    }
    Lowering {
        alike: ALIKE.contains(&h),
        halves: HALF_WAVE_LDS.contains(&h),
        batch: BATCHED_LANE_READS.contains(&h),
        counted: COUNTED_VIEWS.contains(&h),
        chosen_samplers: CHOSEN_SAMPLERS.contains(&h),
        own_barriers: OWN_BARRIERS.iter().find(|e| e.0 == h).map(|e| e.1),
        ordered_views: ORDERED_VIEWS.contains(&h),
        exchanged_adds: EXCHANGED_ADDS.contains(&h),
        // The shadow and raster classifiers access packed tile flags through R32_UINT.
        uint_buffer: matches!(h, 0x9991e29feaa26e3e | 0x67353810417f6c19 | 0x4e9b58cc637d9272)
            .then_some((4, 480)),
    }
}

thread_local! {
    /// The lowering details of the program being emitted on this thread ([`enter_lowering`]).
    static LOWERING: std::cell::Cell<Lowering> =
        const { std::cell::Cell::new(Lowering {
            alike: false,
            halves: false,
            batch: false,
            counted: false,
            chosen_samplers: false,
            own_barriers: None,
            ordered_views: false,
            exchanged_adds: false,
            uint_buffer: None,
        }) };
}

/// Restores the details that held before [`enter_lowering`] when dropped.
pub(super) struct EnteredLowering(Lowering);

impl Drop for EnteredLowering {
    fn drop(&mut self) {
        LOWERING.set(self.0);
    }
}

/// Makes `l` the current details on this thread until the result is dropped: the lowering
/// reads them ([`current_lowering`]) for every form of the program it tries.
pub(super) fn enter_lowering(l: Lowering) -> EnteredLowering {
    EnteredLowering(LOWERING.replace(l))
}

/// The lowering details of the program being emitted on this thread; none outside
/// [`enter_lowering`].
pub(super) fn current_lowering() -> Lowering {
    LOWERING.get()
}

/// Programs whose stripped forms (`ir::without_early_outs`, `ir::without_skips`, alone or under
/// the wave-wide branches) keep each `s_cbranch_execz` they leave out as a mark, and keep a wave
/// that has no lane left there from what the console does not run behind it (`ir::gone_on`,
/// `lower::Lower::gone`): at an early-out it ends; behind a skip it loads and stores nothing and
/// leaves every loop at its next test. What in the console code asks for it: with the entries.
///
/// Keyed by hash so that no other program reaches the code: CS_ClusterLightsWorldSpace
/// (d3e5b737ea7cc150), whose APPROXIMATE local-waves form also leaves early-outs out, chose
/// another form with it and stays as it was.
pub(super) const STRIPPED_GONE: &[u64] = include!("by_hash/stripped_gone.rs");

/// Programs of [`STRIPPED_GONE`] whose stripped forms also leave out the cautious half of the
/// stall guard (`ir::loops_open`): the tiled shadow programs, which keep skips to it and fall
/// to the approximate local-waves form with them (5 each in the first three). Their marks already end every loop
/// of a region for a wave with no lane left. Keyed by hash so that the water program the guard
/// was written for (CS_TransmissionVolumetrics_Tiled, dark 8 x 8 slabs without it) keeps it.
///
/// `LARP_TILED_GUARD=whole` (`ir::tiled_guard_whole`, off by default) empties it in effect, as
/// larpcity/larp PR #432's final form (brunofgmag) has it: every one of the nine keeps the whole
/// guard, for leaving its cautious half out (this list, #432's early form) hung an RTX 4080 there
/// (Xid 109). Each choice changes the cache key of these nine (tag 10 in [`rules_for`]); its
/// other half (`ir::unspill_fallback`) reaches every program, so the switch is also in
/// `crate::SWITCHES`.
pub(super) const LOOPS_OPEN: &[u64] = &[
    0xd7db57731ada919b, // CS_ShadowRenderTiledCascadesAlphaPPPC
    0xb4b0427232707598, // CS_ShadowRenderTiledMiscHairPPPC
    0xabd7a22106898c66, // CS_ShadowRenderTiledMiscHairAlphaPPPC
    0xf133e35efed2a48a, // CS_ShadowRenderTiledCascadesAlphaCBPPPC
    0x20b78ee12ecdb57d, // CS_ShadowRenderTiledCascadesCBPPPC
    0xce79e9eba7ae0348, // CS_ShadowRenderTiledCascadesPPPC
    0xfa0bd10a35bfef3c, // CS_ShadowRenderTiledMiscAlphaPPPC
    0x922e1d0ee1e19a85, // CS_ShadowRenderTiledCascadesAlphaCB
    0xbe6ce5d849d51127, // CS_ShadowRenderTiledCascadesCB
];

/// Whether the program in `c` is one of [`LOOPS_OPEN`].
pub(super) fn loops_open(c: &Container) -> bool {
    loops_open_of(hash(c))
}

fn loops_open_of(h: u64) -> bool {
    LOOPS_OPEN.contains(&h)
        && native(h)
        && !(HAIR_SHADOWS.contains(&h) && hair_shadows() != HairShadows::Stripped)
        && !pairs_of(h)
        && !crate::ir::tiled_guard_whole()
        && !(TILED_CB.contains(&h) && tiled_cb_local())
}

/// The two of [`LOOPS_OPEN`] that `LARP_TILED_CB_LOCAL` takes out of it: with their loops open
/// the exact two-halves form wins the ladder (a group barrier at every wave-wide vote); with
/// the whole guard they fall through to local 32-lane waves, as under `LARP_TILED_GUARD=whole`,
/// which closes all nine and turns the unspill fallback on for every program besides. Not
/// opening these loops follows larp-more-better v0.4.1 (GPL-3.0-or-later).
const TILED_CB: [u64; 2] = [
    0x922e1d0ee1e19a85, // CS_ShadowRenderTiledCascadesAlphaCB
    0xbe6ce5d849d51127, // CS_ShadowRenderTiledCascadesCB
];

thread_local! {
    /// Inside [`without_tiled_cb_local`] on this thread.
    static TILED_CB_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread: [`tiled_cb_local`] whatever the environment says.
    pub(crate) static TEST_TILED_CB_LOCAL: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// `LARP_TILED_CB_LOCAL` (on by default, `=0` turns it off; read once; in `crate::SWITCHES`): the two programs
/// of [`TILED_CB`] keep the whole stall guard, and so their cache keys take tag 10
/// ([`rules_for`]); no other program changes.
pub fn tiled_cb_local() -> bool {
    if TILED_CB_OFF.get() {
        return false;
    }
    #[cfg(test)]
    if let Some(on) = TEST_TILED_CB_LOCAL.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| dilih_core::switch::on("LARP_TILED_CB_LOCAL"))
}

/// `f` with `LARP_TILED_CB_LOCAL` read as off on this thread: a translation made inside, and
/// its rules ([`rules_for`]), are those of a run with the switch off (the plain twin,
/// `LARP_TILED_CB_LOCAL_LIVE`).
pub fn without_tiled_cb_local<R>(f: impl FnOnce() -> R) -> R {
    let was = TILED_CB_OFF.replace(true);
    let r = f();
    TILED_CB_OFF.set(was);
    r
}

/// Whether `LARP_TILED_CB_LOCAL` changes the program of console hash `h` (its first 8 BLAKE3
/// bytes, as logged) in this run.
pub fn tiled_cb_local_changes(h: u64) -> bool {
    TILED_CB.contains(&h) && tiled_cb_local()
}

/// The hair's tiled self-shadow programs, for over-bright hair in the sun (backlit). Leaving
/// them out makes the hair brighter still (larp-frontier, RTX 5090), so they shadow, but maybe
/// not enough in their stripped form. Both are also in [`TILED_PAIRS`], lane pairs by default, so
/// this matters only with `LARP_TILED_SHADOWS=0`. `LARP_HAIR_SHADOWS` picks their form for an A/B; each
/// choice changes the cache key of these two only ([`rules_for`]). From larp-frontier
/// v2026.12.08-exp1 (GPL-3.0-or-later).
const HAIR_SHADOWS: &[u64] = &[
    0xb4b0427232707598, // CS_ShadowRenderTiledMiscHairPPPC
    0xabd7a22106898c66, // CS_ShadowRenderTiledMiscHairAlphaPPPC
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum HairShadows {
    /// The default (`stripped`, or `0`): stripped, the stall guard's cautious half left out ([`LOOPS_OPEN`]).
    Stripped,
    /// `guarded`: stripped, the cautious half of the stall guard kept.
    Guarded,
    /// `pairs`: two console lanes to a host thread (the whole console wave), not stripped.
    Pairs,
}

fn hair_shadows_of(value: Option<&str>) -> HairShadows {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("guarded") => HairShadows::Guarded,
        Some("pairs") => HairShadows::Pairs,
        _ => HairShadows::Stripped,
    }
}

/// The tiled shadow programs larpcity/larp PR #2586 (aptenstudio) gives lane pairs on 32-lane
/// hosts (two console lanes to a host thread, so a wave's votes count both halves), as #3121
/// (shapeaep) and clancy-larp b5ee4888a (ka1qux) also do for most of them: there their stripped
/// form drew 16 x 16 stair steps or flickering tile blocks. Here the stripped form ended the
/// blocks once (RTX 4080, 2026-12-05), but with lamp shadows Medium it lit the hair's edges, which
/// lane pairs did not (owner, live, 2026-12-09): lane pairs are the default since 1.3-rc4, and
/// `LARP_TILED_SHADOWS=0` (or `off`) gives these programs the stripped form back. Each choice
/// changes the cache key of these eleven only (the rule, tag 3 of [`rules_for`]). #2586's ten and
/// MiscCB, a data file that `tests/tiled_shadows.rs` also reads.
const TILED_PAIRS: &[u64] = include!("by_hash/tiled_pairs.rs");

/// `LARP_TILED_SHADOWS` (read once): lane pairs for [`TILED_PAIRS`] unless `0` or `off`.
fn tiled_pairs() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_TILED_PAIRS.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| tiled_pairs_of(dilih_core::env::var("LARP_TILED_SHADOWS").ok().as_deref()))
}

/// Whether `value` of `LARP_TILED_SHADOWS` leaves lane pairs on: unset, `pairs` or any other
/// value but `0`, `off`, `false`, `no` and `stripped` (any case).
fn tiled_pairs_of(value: Option<&str>) -> bool {
    let off = ["0", "off", "false", "no", "stripped"];
    !value.is_some_and(|v| off.iter().any(|o| v.trim().eq_ignore_ascii_case(o)))
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread: [`tiled_pairs`] whatever the environment says.
    static TEST_TILED_PAIRS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Whether the program with hash `h` takes lane pairs by a switch (`LARP_HAIR_SHADOWS=pairs`,
/// `LARP_TILED_SHADOWS`, on unless `0`; `LARP_DEFRAG_SCAN`, on unless `0`) instead of its
/// stripped form.
fn pairs_of(h: u64) -> bool {
    (hair_shadows() == HairShadows::Pairs && HAIR_SHADOWS.contains(&h))
        || (tiled_pairs() && TILED_PAIRS.contains(&h))
        || (defrag_scan() == DefragScan::Pairs && DEFRAG_PROGRAMS.contains(&h) && native(h))
}

/// The water tile-list program of [`WHOLE`] whose [`Rule::LocalWaves`] is switched by
/// `LARP_WATER_TILES_LOCAL` ([`water_tiles_local`]). One lane a water tile; it reserves each
/// tile's slot in one of two lists with the allocation idiom (the first lane adds the count of
/// the lanes to the list's counter, each lane takes the returned base plus its place among
/// them). Each host wave as a wave of its own reserves its own lanes' slots.
const WATER_TILE_LISTS: u64 = 0x1aa2_47ed_3653_b616;

/// `LARP_WATER_TILES_LOCAL` (on unless `0`): [`WATER_TILE_LISTS`] takes its [`WHOLE`] rule.
/// Off, the program is translated in the form it had before the rule, whose two host waves
/// exchange the lane masks and the base through group memory (dark tile blocks on water under
/// lamps on a 32-lane card): the control arm of a test run of the rule alone.
fn water_tiles_local() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| dilih_core::switch::on("LARP_WATER_TILES_LOCAL"))
}

/// `LARP_HAIR_SHADOWS` (read once): `stripped` (default), `guarded` or `pairs`.
fn hair_shadows() -> HairShadows {
    static MODE: std::sync::OnceLock<HairShadows> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| hair_shadows_of(dilih_core::env::var("LARP_HAIR_SHADOWS").ok().as_deref()))
}

/// Clean-up passes held to these bits for these programs (`by_hash/opt_passes.rs`).
const OPT_PASSES: &[(u64, u32)] = include!("by_hash/opt_passes.rs");

/// The clean-up passes [`OPT_PASSES`] holds the program with hash `h` to, if any.
pub(super) fn opt_passes_of(h: u64) -> Option<u32> {
    OPT_PASSES.iter().find(|e| e.0 == h && native(h)).map(|e| e.1)
}

/// Compute programs with a loop limit of their own, above the stage's (see the file).
const LOOP_LIMITS: &[(u64, u32)] = include!("by_hash/loop_limits.rs");

/// The loop limit [`LOOP_LIMITS`] gives the program with hash `h`, if any.
pub(super) fn loop_limit_of(h: u64) -> Option<u32> {
    LOOP_LIMITS.iter().find(|e| e.0 == h && native(h)).map(|e| e.1)
}

/// A place among a program's descriptors: the root parameter slot of a table and the byte
/// in the table at which the descriptor begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Place {
    pub slot: u8,
    pub offset: u32,
}

/// One program of [`LEAF_ALPHA`]: where its candidate bodies have the two things the sun
/// shadows' alpha test (`super::leaf`) takes from them. Read from our own translation of the
/// programs (the descriptors its bodies' reads and sample take), not from their code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LeafAlpha {
    pub hash: u64,
    /// The view of the pass's material records (116 bytes each) the bodies index: the place
    /// of the table their reads of a record's words load it from.
    pub records: Place,
    /// The sampler of the bodies' own texture read: an immediate sampler, its four words.
    pub sampler: [u32; 4],
}

/// The programs whose candidate commits take the sun shadows' alpha test (see the file).
const LEAF_ALPHA: &[LeafAlpha] = include!("by_hash/leaf_alpha.rs");

thread_local! {
    /// For tests on this thread: [`sun_leaf_alpha`] whatever the environment says.
    static TEST_SUN_LEAF_ALPHA: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// `LARP_SUN_LEAF_ALPHA` (on unless `=0`; read once): leaves, fences and other cut-outs shadow
/// the sun by their texture's alpha. Since the native rules the translator's own
/// ([`LEAF_ALPHA`], `super::leaf`; before, twenty replacement files, which a research folder
/// may still hold and which still go by it). Part of the listed programs' cache key
/// ([`rules_for`]) and of no other's.
pub fn sun_leaf_alpha() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    TEST_SUN_LEAF_ALPHA.get().unwrap_or_else(|| *ON.get_or_init(|| dilih_core::switch::on("LARP_SUN_LEAF_ALPHA")))
}

/// Runs `f` (translations on this thread) as a run with `LARP_SUN_LEAF_ALPHA` at `on` (tests).
#[cfg(test)]
pub(crate) fn with_sun_leaf_alpha<T>(on: bool, f: impl FnOnce() -> T) -> T {
    let before = TEST_SUN_LEAF_ALPHA.replace(Some(on));
    let out = f();
    TEST_SUN_LEAF_ALPHA.set(before);
    out
}

/// The entry of [`LEAF_ALPHA`] for the program with hash `h`, where the test is made: the
/// switch on, the program's rules taken (`LARP_NATIVE_RULES`), and its walks host ray queries
/// (the test is made at a query's candidate).
pub(super) fn leaf_alpha_of(h: u64) -> Option<&'static LeafAlpha> {
    LEAF_ALPHA.iter().find(|e| e.hash == h && native(h) && sun_leaf_alpha() && super::sites::host_ray_queries() && super::sites::has_bodies(h))
}

/// Of [`rules_for`]: the entry [`leaf_alpha_of`] gives the program with hash `h`, every field
/// (tag 12). Whether there is one: with `LARP_SUN_LEAF_ALPHA=0` nothing is fed, and the program
/// has the key it had before the test was the translator's.
fn feed_leaf_alpha(h: u64, f: &mut Feed) -> bool {
    let Some(LeafAlpha { hash: _, records, sampler }) = leaf_alpha_of(h) else { return false };
    f.u64(12);
    f.u8(records.slot);
    f.u32(records.offset);
    for &word in sampler {
        f.u32(word);
    }
    true
}

/// The programs whose fused multiply-adds `LARP_NATIVE_FAST` leaves fused (see the file).
const NATIVE_FAST: &[u64] = include!("by_hash/native_fast.rs");

thread_local! {
    /// For tests on this thread: [`native_fast`] whatever the environment says.
    static TEST_NATIVE_FAST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// `LARP_NATIVE_FAST` (off unless `1`; read once): the programs of [`NATIVE_FAST`] are
/// translated as their replacement files' twins without `precise` were compiled: the console's
/// fused f32 multiply-adds stay fused (DXIL `FMad`, which the host may fuse) where
/// `LARP_FMA_SPLIT` makes every other program's a multiply and an add the host keeps apart. Part
/// of the listed programs' cache key ([`rules_for`], tag 13) and of no other's.
pub fn native_fast() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    TEST_NATIVE_FAST.get().unwrap_or_else(|| *ON.get_or_init(|| dilih_core::switch::on("LARP_NATIVE_FAST")))
}

/// Runs `f` (translations on this thread) as a run with `LARP_NATIVE_FAST` at `on` (tests).
#[cfg(test)]
pub(crate) fn with_native_fast<T>(on: bool, f: impl FnOnce() -> T) -> T {
    let before = TEST_NATIVE_FAST.replace(Some(on));
    let out = f();
    TEST_NATIVE_FAST.set(before);
    out
}

/// Whether the program with hash `h` keeps its fused multiply-adds fused: listed in
/// [`NATIVE_FAST`], the switch on and the program's rules taken (`LARP_NATIVE_RULES`), and
/// `LARP_FMA_SPLIT` on for it (off, or the program not among `LARP_FMA_SPLIT_ONLY`'s, its
/// multiply-adds are fused already and nothing differs).
pub(super) fn native_fast_of(h: u64) -> bool {
    native_fast() && super::lower::fma_split_for(h) && NATIVE_FAST.binary_search(&h).is_ok() && native(h)
}

/// Of [`rules_for`]: tag 13 where [`native_fast_of`] holds for the program with hash `h`.
fn feed_native_fast(h: u64, f: &mut Feed) -> bool {
    if !native_fast_of(h) {
        return false;
    }
    f.u64(13);
    true
}

/// What a speed rule (`by_hash/speed.rs`) changes in its program's translation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Speed {
    /// The program takes the clean-up passes every program takes (`super::shader_opt`) where
    /// an [`OPT_PASSES`] entry held it to fewer, and these passes (bits of `bitcode::opt`) on
    /// top; 0 for none more.
    Passes(u32),
    /// The program's form on a host of 32-lane waves ([`Rule`]): [`Rule::HalfWaves`] or
    /// [`Rule::LanePairs`], tried before any other form (`super::emit_forms`). Where it does not
    /// take, the program goes on through its forms as without the rule (what [`WHOLE`] names
    /// for it first).
    Form(Rule),
}

/// The speed rules: per entry the program's hash, what the rule changes, and whether the
/// rule is exact (the program then computes what it computes without the rule, for every
/// input). See the file.
const SPEED: &[(u64, Speed, bool)] = include!("by_hash/speed.rs");

/// `LARP_NATIVE_SPEED`: which speed rules ([`SPEED`]) are taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeSpeed {
    /// None (`0`, `off`, `none`, `false`, `no`): every program is translated as before the
    /// speed rules.
    Off,
    /// The exact ones (`1`, `on`, `exact`; also unset, empty or another word: the default since
    /// 1.5 RC5).
    Exact,
    /// Every one, the approximate ones too (`all`).
    All,
}

impl NativeSpeed {
    /// The value as read; unset, empty or anything else is the default ([`Self::Exact`]).
    pub fn parse(value: Option<&str>) -> Self {
        match value.unwrap_or("").trim().to_ascii_lowercase().as_str() {
            "0" | "off" | "none" | "false" | "no" => Self::Off,
            "all" => Self::All,
            _ => Self::Exact,
        }
    }
}

thread_local! {
    /// For tests on this thread: [`native_speed`] whatever the environment says.
    static TEST_NATIVE_SPEED: std::cell::Cell<Option<NativeSpeed>> = const { std::cell::Cell::new(None) };
}

/// `LARP_NATIVE_SPEED` (read once): which speed rules are taken. Keyed per program
/// ([`rules_for`], tag 14), so changing it prepares only the programs whose rules it changes.
pub fn native_speed() -> NativeSpeed {
    static MODE: std::sync::OnceLock<NativeSpeed> = std::sync::OnceLock::new();
    TEST_NATIVE_SPEED
        .get()
        .unwrap_or_else(|| *MODE.get_or_init(|| NativeSpeed::parse(dilih_core::env::var("LARP_NATIVE_SPEED").ok().as_deref())))
}

/// Runs `f` (translations on this thread) as a run with `LARP_NATIVE_SPEED` at `mode` (tests).
#[cfg(test)]
pub(crate) fn with_native_speed<T>(mode: NativeSpeed, f: impl FnOnce() -> T) -> T {
    let before = TEST_NATIVE_SPEED.replace(Some(mode));
    let out = f();
    TEST_NATIVE_SPEED.set(before);
    out
}

/// The speed rules the program with hash `h` takes: its entries of [`SPEED`] that
/// `LARP_NATIVE_SPEED` takes (an approximate one only with `all`), when its rules are taken
/// (`LARP_NATIVE_RULES`).
fn speeds_of(h: u64) -> impl Iterator<Item = Speed> {
    let mode = native_speed();
    let taken = mode != NativeSpeed::Off && native(h);
    SPEED
        .iter()
        .filter(move |e| taken && e.0 == h && (e.2 || mode == NativeSpeed::All))
        .map(|e| e.1)
}

/// The passes a speed rule adds for the program with hash `h` (its [`OPT_PASSES`] hold, if
/// any, lifted): `None` where it takes no such rule.
pub(super) fn speed_passes_of(h: u64) -> Option<u32> {
    speeds_of(h).fold(None, |acc, s| match s {
        Speed::Passes(more) => Some(acc.unwrap_or(0) | more),
        Speed::Form(_) => acc,
    })
}

/// The form a speed rule gives the program in `c`, if any.
pub(super) fn speed_form(c: &Container) -> Option<Rule> {
    speed_form_of(hash(c))
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread: the form [`speed_form`] gives every program.
    pub(super) static TEST_SPEED_FORM: std::cell::Cell<Option<Rule>> = const { std::cell::Cell::new(None) };
}

/// The form a speed rule gives the program with hash `h`, if any.
fn speed_form_of(h: u64) -> Option<Rule> {
    #[cfg(test)]
    if let Some(rule) = TEST_SPEED_FORM.get() {
        return Some(rule);
    }
    speeds_of(h).find_map(|s| match s {
        Speed::Form(rule) => Some(rule),
        Speed::Passes(_) => None,
    })
}

/// Of [`rules_for`]: the speed rules the program with hash `h` takes (tag 14), each by its
/// kind and value. Whether there is one: with none taken nothing is fed, and the program has
/// the key it had before the speed rules.
fn feed_speed(h: u64, f: &mut Feed) -> bool {
    let mut any = false;
    for s in speeds_of(h) {
        if !any {
            f.u64(14);
            any = true;
        }
        match s {
            Speed::Passes(more) => {
                f.u64(0);
                f.u32(more);
            }
            Speed::Form(rule) => {
                f.u64(1);
                f.u64(rule_code(rule));
            }
        }
    }
    any
}

/// Whether the program in `c` is one of [`STRIPPED_GONE`].
pub(super) fn stripped_gone(c: &Container) -> bool {
    stripped_gone_of(hash(c))
}

fn stripped_gone_of(h: u64) -> bool {
    if pairs_of(h) {
        return false;
    }
    STRIPPED_GONE.contains(&h) && native(h)
}

/// The hash `c` is known by, as a number (its 16 hex digits).
pub(super) fn hash(c: &Container) -> u64 {
    let h = blake3::hash(c.raw);
    u64::from_be_bytes(h.as_bytes()[..8].try_into().expect("8 bytes"))
}

/// The rule for the program in `c`, if it has one.
pub(super) fn rule(c: &Container) -> Option<Rule> {
    rule_of(hash(c))
}

/// One line where the form a rule names is the one the program in `c` is translated in (the
/// rule is tried only where the program's own form still needs the console's waves, and is
/// left where it does not take): `NATIVE-FORM <hash>: <rule>`, as the ray-query sites and the
/// operations say theirs.
pub(super) fn form_note(c: &Container, rule: Rule) {
    eprintln!("NATIVE-FORM {:016x}: translated as {rule:?}", hash(c));
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_RULE: std::cell::Cell<Option<Rule>> = const { std::cell::Cell::new(None) };
}

fn rule_of(h: u64) -> Option<Rule> {
    #[cfg(test)]
    if let Some(rule) = TEST_RULE.get() {
        return Some(rule);
    }
    if pairs_of(h) {
        return Some(Rule::LanePairs);
    }
    if h == LOCAL_SHADOW_CLASSIFIER && local_shadow_classifier() {
        return Some(Rule::WaveWide);
    }
    if h == RESOLVE_VOLUMETRICS && resolve_volumetrics_whole() {
        return Some(Rule::WaveWide);
    }
    if h == WATER_TILE_LISTS && !water_tiles_local() {
        return None;
    }
    WHOLE.iter().find(|e| e.0 == h && native(h)).map(|e| e.1)
}

/// shadowmask:CS_RTConstantCostShadowsTileClassificationNormalCones (15 x 9 groups over the
/// 120 x 68 grid of 16 x 16-pixel tiles, one console wave an 8 x 8 block of tiles). It decides
/// per tile whether the local shadow is traced or taken flat, builds the trace passes' tile
/// lists and writes the per-light grid (11520 x 136, R32) they and the light passes read.
/// Without a rule it was taken last of all, as two host waves each with its own results, so
/// each 8 x 4 half of the block decided for itself: flat 16 px blocks in horizontal bands in
/// local-light shadows (frame capture on an RTX 4070 Ti, on a tree with larpcity/larp #432, which
/// larp-dilih has). [`Rule::WaveWide`] unless `LARP_LOCAL_SHADOW_CLASSIFIER=0`; tried first, the
/// translation goes on as before if it does not take. larpcity/larp PR #2941 (BenjaminEmag).
const LOCAL_SHADOW_CLASSIFIER: u64 = 0x2620_6188_6907_2a85;

fn local_shadow_classifier() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| dilih_core::switch::on("LARP_LOCAL_SHADOW_CLASSIFIER"))
}

/// The programs that get a shared-memory fence before each LDS access where their console wave
/// runs as one host wave (`Lower`'s `lds_wave_fence`), with `LARP_LDS_WAVE_FENCE` unset or on:
/// the lamp shadows' checkerboard mask generators (`shadowmask` `_5e982407`).
/// CS_GenerateShadowMasks_Checkerboard_NoHair is the one the title runs with lamp shadows at Low,
/// every player's default: a console program of 32 lanes in groups of 4 x 8 (one wave), in which
/// the lane that reserves a 4 x 8 block's atlas slot hands it to the others through LDS with no
/// `s_barrier`, as lanes of a console wave in lockstep may. On a host that is a race (D3D12 orders
/// LDS between threads only at a barrier, and NVIDIA's lanes of one wave need not run in
/// lockstep): a lane that reads before the write takes another block's slot or an older frame's,
/// and the block's lamp shadow comes out as a hard square, lit or dark, that changes from frame to
/// frame, the blocks of issue #309 (and #367, #401, #426: interiors, night lamps, under cars). The
/// other two are its permutations of the same source; the fence goes only where a program's wave
/// is one host wave and it uses LDS. The fence is gamingwithhomie/larp `388f3b245` (after
/// MaxiMaster3557's cnf-larp-arc-b580 `0fbca5ac`), which removed the same 8 x 8 squares on Intel
/// cards; there it is for every such program on an Intel card, here for these on every card.
const LDS_WAVE_FENCE: [u64; 3] = [
    0x5cf0_0dc3_9042_edaf, // CS_GenerateShadowMasks_Checkerboard_NoHair (lamp shadows Low)
    0x208e_39fa_fbdf_639d, // CS_GenerateShadowMasks_Checkerboard
    0x4760_8b6c_1315_2cd1, // CS_GenerateShadowMasksCheckerboard_SampleHairScreenSpace
];

#[cfg(test)]
thread_local! {
    /// For tests on this thread: the programs [`lds_wave_fence_of`] names, in place of the
    /// switch's.
    pub(super) static TEST_LDS_WAVE_FENCE: std::cell::RefCell<Option<Vec<u64>>> = const { std::cell::RefCell::new(None) };
}

/// Programs whose loop latches stay as they are on AMD's compiler (`LARP_AMD_KEEP_LATCHES`,
/// [`super::amd_keep_latches`]): no latch of theirs is folded into its loop's exit
/// (`Lower::folded_latch`, `LARP_LOOP_EXIT`), so a lane at a loop's iteration limit returns from
/// the program at the latch as before 1.4.1. What AMD's compiler refuses and the evidence: with
/// the entries.
const LATCHES_KEPT: &[u64] = include!("by_hash/latches_kept.rs");

/// Whether program `h` keeps its loop latches ([`LATCHES_KEPT`]): listed, its rules on
/// (`LARP_NATIVE_RULES`), on a host where `LARP_AMD_KEEP_LATCHES` holds.
pub(super) fn latches_kept_of(h: u64) -> bool {
    super::amd_keep_latches() && LATCHES_KEPT.contains(&h) && native(h)
}

/// Whether the program being emitted on this thread keeps its loop latches ([`latches_kept_of`]).
pub(super) fn current_latches_kept() -> bool {
    latches_kept_of(current_hash())
}

/// Whether program `h` gets the fences of [`LDS_WAVE_FENCE`]: `LARP_LDS_WAVE_FENCE` unset or
/// an on word gives that list, `0` (or another off word, or empty) none; else the hashes
/// between commas or spaces (16 hex digits, `0x` or not), `default` among them adding the list.
pub(super) fn lds_wave_fence_of(h: u64) -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_LDS_WAVE_FENCE.with_borrow(|l| l.as_ref().map(|l| l.contains(&h))) {
        return on;
    }
    static LIST: std::sync::OnceLock<Vec<u64>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| lds_wave_fence_list(dilih_core::env::var("LARP_LDS_WAVE_FENCE").ok().as_deref()))
        .contains(&h)
}

/// Whether the program being emitted on this thread gets the fences ([`lds_wave_fence_of`]).
pub(super) fn current_lds_wave_fence() -> bool {
    lds_wave_fence_of(current_hash())
}

/// `LARP_LDS_WAVE_FENCE`'s value (`None`: unset) as the programs it names.
fn lds_wave_fence_list(value: Option<&str>) -> Vec<u64> {
    let Some(value) = value.map(str::trim) else {
        return LDS_WAVE_FENCE.to_vec();
    };
    match value.to_ascii_lowercase().as_str() {
        "" | "0" | "off" | "false" | "no" => return Vec::new(),
        "1" | "on" | "true" | "yes" | "default" => return LDS_WAVE_FENCE.to_vec(),
        _ => {}
    }
    let mut named = Vec::new();
    for word in value.split([',', ' ']).map(str::trim).filter(|w| !w.is_empty()) {
        let hex = word.strip_prefix("0x").unwrap_or(word);
        match u64::from_str_radix(hex, 16) {
            _ if word.eq_ignore_ascii_case("default") => named.extend(LDS_WAVE_FENCE),
            Ok(h) if hex.len() == 16 => named.push(h),
            _ => {}
        }
    }
    named
}

/// CS_ResolveVolumetrics (8 x 8 x 1, one console wave a tile): the volumetrics (fog, sky haze)
/// resolved to the screen. 0x2280-0x22d0 OR the lanes' 3D fog-volume mask words over the wave
/// (a whole-wave reduction across rows, half-waves and lanes 32 and 0) and 0x22f8-0x25b4 walk
/// the OR's bits, lowest first, with every lane in
/// EXEC blending each volume, two words (0x2260-0x25c0). The only program of the sky's and
/// atmosphere's that a host of 32-lane waves takes in an approximate form (each 8 x 4 half of a
/// tile with its own OR; the lanes weigh each volume by their own position, so it should show
/// little). [`Rule::WaveWide`] with `LARP_RESOLVE_VOLUMETRICS_WHOLE=1`; off by default until a
/// run compares the sky with it.
const RESOLVE_VOLUMETRICS: u64 = 0x89ed_0b98_1f99_573c;

fn resolve_volumetrics_whole() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| dilih_core::switch::on("LARP_RESOLVE_VOLUMETRICS_WHOLE"))
}

/// CS_ProjDecalResolve_Vectorized and CS_ProjDecalResolve_Scalarized (64 x 1 x 1, one console
/// wave an 8 x 8 pixel tile): the projected decals (blood, dirt and stains on characters and
/// the ground) resolved into the picture, tile by tile. [`WHOLE`] names both
/// [`Rule::ConsoleBranches`], which `emit` tries only after the forms it takes as exact, so
/// where one of those takes, the rule's form never runs. 1.4.2 ran both from replacement
/// files; 1.5 translates them. With 1.5, #438 on RicerBoy/DropItLikeItsHot shows 8 x 4-pixel
/// blocks (12 x 6 at DLSS Quality's 1.5 x) on a screen grid, along the edges of stains and blood
/// on clothes: half a tile, one host wave of 32 lanes, with the decal and half without, as the
/// entries' comments say a half-wave's own wave-wide values would do. With `LARP_DECAL_WHOLE=1`
/// both are tried in the rule's form first, before the forms `emit` takes as exact; where it
/// does not take, the program goes on through its forms as without the switch. Off by default
/// until a run compares the stains with it (`seq-mat438.sh`).
const DECAL_RESOLVE: [u64; 2] = [0xc418_3d3c_bee2_8e8e, 0xe4a9_f58e_3acf_cf7b];

#[cfg(test)]
thread_local! {
    /// For tests on this thread: [`decal_whole`] whatever the environment says.
    static TEST_DECAL_WHOLE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// `LARP_DECAL_WHOLE` (read once; off unless `1`): see [`DECAL_RESOLVE`].
fn decal_whole() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_DECAL_WHOLE.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| dilih_core::switch::on("LARP_DECAL_WHOLE"))
}

/// Whether the program with hash `h` takes its [`Rule::ConsoleBranches`] form before the forms
/// `emit` takes as exact ([`DECAL_RESOLVE`], `LARP_DECAL_WHOLE`).
fn console_branches_first_of(h: u64) -> bool {
    DECAL_RESOLVE.contains(&h) && decal_whole() && rule_of(h) == Some(Rule::ConsoleBranches)
}

/// [`console_branches_first_of`] for the program in `c`.
pub(super) fn console_branches_first(c: &Container) -> bool {
    console_branches_first_of(hash(c))
}

/// One line for a program [`WHOLE`] (or a switch) names a form for, where the program's own
/// first form took, not the rule's: `NATIVE-FORM <hash>: translated in its own form (not the
/// rule's <rule>)`. With [`form_note`] the precompile log says the form of every such program.
pub(super) fn own_form_note(c: &Container) {
    if let Some(rule) = rule(c) {
        eprintln!("NATIVE-FORM {:016x}: translated in its own form (not the rule's {rule:?})", hash(c));
    }
}

/// [`rules_for`] of a program no table names.
pub const NO_RULES: [u8; 32] = [0; 32];

/// The rules by hash that apply to the program in `container`, as one digest of their values
/// (not of their source text, so that a comment or the order of a table's entries changes
/// nothing): what each lookup above gives for it, the same lookups [`super::translate`]
/// consults, the [`super::sites`] entry ([`super::sites::feed`]) and the PostFX words of the
/// picture switches that are on (`NativeProgram::postfx`), each in a canonical
/// encoding behind a tag of its own; [`NO_RULES`] when none applies. The shader cache keys
/// each translation on it (`larp-gpu` `shader_cache`), and the tables' data files
/// (`by_hash/`, `sites/`) are not among the translator's sources ([`crate::sources`]): an
/// entry edited, added or removed changes the key of the programs it applies to and of no
/// other. What an entry's fields mean is this file's and the lowering's code, which are.
pub fn rules_for(container: &[u8]) -> [u8; 32] {
    let Ok(c) = Container::parse(container) else {
        return NO_RULES;
    };
    let program = super::translated_program(&c).ok();
    let rules = rules_for_program(&c, program.as_ref());
    // `LARP_FIRE_FIX` (see [`FIRE_LISTS`]): a translation of its own for each number of rounds.
    // Here and not in [`rules_for_program`], whose answer also says which forms `emit` tries
    // for a program: those stay as they were.
    // `LARP_FIRE_WALK_COUNT` (see [`fire_walk_count`]): the same seven with their counters.
    let h = hash(&c);
    // `LARP_EMIT_FIX` (see [`EMIT_LOOPS`]) and `LARP_LOOP_CAP` (see [`loop_cap_of`]): a
    // translation of its own for each number of rounds.
    let rules = emit_rounds_of(h).map_or(rules, |rounds| loop_cap_rules(&rules, EMIT_TAG, rounds));
    let rules = loop_cap_of(h).map_or(rules, |rounds| loop_cap_rules(&rules, CAP_TAG, rounds));
    match (fire_loop_limit(h), fire_index(h).is_some() && fire_walk_count()) {
        (Some(rounds), false) => fire_rules(&rules, rounds),
        (rounds, true) => fire_count_rules(&fire_rules(&rules, rounds.unwrap_or(0))),
        (None, false) => rules,
    }
}

/// [`rules_for`]'s digest of a program of [`FIRE_LISTS`] that counts its walks
/// ([`fire_walk_count`]): the digest it has without the counters, then a tag.
fn fire_count_rules(rules: &[u8; 32]) -> [u8; 32] {
    let mut f = Feed(blake3::Hasher::new());
    f.0.update(rules);
    f.u64(0x4649_5245_434f_554e); // "FIRECOUN"
    *f.0.finalize().as_bytes()
}

/// [`rules_for`]'s digest of a program of [`FIRE_LISTS`] whose list walks stop after `rounds`:
/// its other rules' digest (`rules`), then the rounds.
fn fire_rules(rules: &[u8; 32], rounds: u32) -> [u8; 32] {
    let mut f = Feed(blake3::Hasher::new());
    f.0.update(rules);
    f.u64(0x4649_5245_4c49_5354); // "FIRELIST"
    f.u32(rounds);
    *f.0.finalize().as_bytes()
}

/// The entity fire programs of the fire visibility buffer (`firevbuffer`, `firevbuffer_emissive`:
/// what draws the fire on a burning car, object or person) whose one uncounted loop walks a
/// linked list of fire volumes for every pixel of a fire tile: a node is a 16-bit record number
/// and the next node's number, the walk ends at record 0xFFFF or once the pixel's intensity
/// reaches 1, and each round loads the node and a 48-byte record (about eight buffer loads).
/// Nothing in the code bounds the walk: on the console the list ends. Here a list that does not
/// end (a node buffer the card has not got yet or holds zeros in: node 0 names record 0 and
/// itself as the next) is walked to the compute stage's limit of 4,096 rounds by every pixel of
/// every fire tile, each round giving what the first one gave (the intensity is a running
/// maximum): tens of milliseconds of card time a frame while something burns (issue #409: the
/// card at 45 to 89 ms a frame for as long as a car burned, draws and the CPU's share
/// unchanged). With `LARP_FIRE_FIX` (on unless `0`) these programs' loops stop after
/// [`FIRE_ROUNDS`] rounds, or after the number the switch gives.
// shortcut: a bound, not the reason the list does not end; a list of more than the bound's
// records at one place loses the ones behind it. Find what leaves the list open and take the
// bound away then. What is known (2026-12-17, from these programs' translations): no program of
// the fire passes writes the list (their stores go to the tile lists, the classification and the
// targets; the nodes, the grid cells and the records are read through views the title made, with
// offsets from the entity's record), so the title writes it on the CPU, and the walk itself is
// translated lane by lane as the console's test says (record 0xFFFF, the intensity, the limit).
// What remains is what the card is given to read: a node read past the view's end or its host
// copy's (zero here: node 0, a cycle) or a copy not yet refreshed. `LARP_FIRE_WALK_COUNT=1`
// tells from a playtest log whether the walks end by themselves.
const FIRE_LISTS: &[u64] = include!("by_hash/fire_lists.rs");

/// The rounds `LARP_FIRE_FIX` gives the walks of [`FIRE_LISTS`] unless it names a number: far
/// above the fire volumes one place holds, a sixty-fourth of the stage's limit.
const FIRE_ROUNDS: u32 = 64;

/// The loop limit of the program `h` of its own, if it has one (`LARP_FIRE_FIX`,
/// [`FIRE_LISTS`]).
pub(super) fn own_loop_limit(h: u64) -> Option<u32> {
    fire_loop_limit(h).or_else(|| loop_cap_of(h)).or_else(|| emit_rounds_of(h))
}

/// `LARP_FIRE_FIX`'s rounds for the program `h`, if it is one of [`FIRE_LISTS`].
fn fire_loop_limit(h: u64) -> Option<u32> {
    static ROUNDS: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    let rounds = *ROUNDS.get_or_init(|| fire_rounds_of(dilih_core::env::var("LARP_FIRE_FIX").ok().as_deref()));
    rounds.filter(|_| FIRE_LISTS.contains(&h))
}

/// The GPU particle emitters that place particles on a model's surface
/// (`GpuParticleEmit:CS_Emit_Dynamic_Model*`, `by_hash/emit_loops.rs`): one console wave of 64
/// lanes a group, here two host waves of 32 that meet in group memory. Their outer work loop
/// takes work from counters in group memory with atomic adds, and the wave leaves it when a
/// wave-wide vote, which the two halves exchange, says no lane has any left. In play some walks
/// of that loop never see the vote end: counted in a fire scene (`LARP_LOOP_COUNT`, RTX 5080),
/// most walks took a few rounds, and 1 to 7 % ran to the compute stage's limit of 4,096 rounds,
/// each round of which holds the whole group at a dozen barriers. These programs run while
/// things burn (the flames along burning models and people), hundreds of dispatches a frame, and
/// a few lanes spinning held the card for most of a frame. With `LARP_EMIT_FIX` (on unless `0`)
/// their loops stop after [`EMIT_ROUNDS`] rounds.
// shortcut: a bound, not the reason the vote does not end. A group memory fence in the split
// halves' accesses that get no meeting did not change it (a test build, 2026-12-19), nor
// `LARP_LDS_ONE_HALF=0`. What remains is the work loop's own order between the halves (each
// half's atomic adds, and its first lane's picks, against the other's).
const EMIT_LOOPS: &[u64] = include!("by_hash/emit_loops.rs");

/// The rounds `LARP_EMIT_FIX` gives the loops of [`EMIT_LOOPS`] unless it names a number: far
/// above the rounds their walks take when they end by themselves.
const EMIT_ROUNDS: u32 = 256;

/// `LARP_EMIT_FIX`'s rounds for the program `h`, if it is one of [`EMIT_LOOPS`].
fn emit_rounds_of(h: u64) -> Option<u32> {
    static ROUNDS: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    let rounds = *ROUNDS.get_or_init(|| rounds_of(dilih_core::env::var("LARP_EMIT_FIX").ok().as_deref(), EMIT_ROUNDS));
    rounds.filter(|_| EMIT_LOOPS.contains(&h))
}

/// [`loop_cap_rules`]'s tags: `LARP_EMIT_FIX` and `LARP_LOOP_CAP`.
const EMIT_TAG: u64 = 0x454d_4954_4c4f_4f50; // "EMITLOOP"
const CAP_TAG: u64 = 0x4c4f_4f50_4341_5021; // "LOOPCAP!"

/// `LARP_LOOP_CAP=<hash>:<rounds>,...` (diagnostics, unset by default): the compute loops of
/// each named program stop after that many rounds (2 to 4,096) instead of the stage's 4,096, to
/// tell from a run whether a program's card time is spent in loops that run long. Each named
/// program's cache key takes its cap ([`rules_for`]); no other program changes.
fn loop_cap_of(h: u64) -> Option<u32> {
    static CAPS: std::sync::OnceLock<Vec<(u64, u32)>> = std::sync::OnceLock::new();
    CAPS.get_or_init(|| loop_caps_of(dilih_core::env::var("LARP_LOOP_CAP").ok().as_deref()))
        .iter()
        .find(|e| e.0 == h)
        .map(|e| e.1)
}

/// [`loop_cap_of`]'s entries from the switch's value: `<16 hex digits>:<rounds>`, comma
/// separated; an entry that does not read is left out.
fn loop_caps_of(value: Option<&str>) -> Vec<(u64, u32)> {
    value
        .unwrap_or("")
        .split(',')
        .filter_map(|e| {
            let (h, n) = e.trim().split_once(':')?;
            let h = u64::from_str_radix(h.trim().trim_start_matches("0x"), 16).ok()?;
            let n = n.trim().parse::<u32>().ok().filter(|&n| n >= 2)?;
            Some((h, n.min(1 << 12)))
        })
        .collect()
}

/// [`rules_for`]'s digest of a program with loops capped by [`emit_rounds_of`] or
/// [`loop_cap_of`]: its other rules' digest, the switch's tag, then the cap.
fn loop_cap_rules(rules: &[u8; 32], tag: u64, rounds: u32) -> [u8; 32] {
    let mut f = Feed(blake3::Hasher::new());
    f.0.update(rules);
    f.u64(tag);
    f.u32(rounds);
    *f.0.finalize().as_bytes()
}

/// The programs whose loops count their rounds: [`FIRE_LISTS`], then those `LARP_LOOP_COUNT`
/// names (16 hex digits each, comma separated; diagnostics), in that order.
fn counted_programs() -> &'static [u64] {
    static ALL: std::sync::OnceLock<Vec<u64>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| counted_of(dilih_core::env::var("LARP_LOOP_COUNT").ok().as_deref()))
}

/// [`counted_programs`] from `LARP_LOOP_COUNT`'s value.
fn counted_of(value: Option<&str>) -> Vec<u64> {
    let mut all = FIRE_LISTS.to_vec();
    for h in value.unwrap_or("").split(',').filter_map(|h| u64::from_str_radix(h.trim().trim_start_matches("0x"), 16).ok()) {
        if !all.contains(&h) {
            all.push(h);
        }
    }
    all
}

/// The place of program `h` among the counted programs (its counters' place in the buffer of
/// `LARP_FIRE_WALK_COUNT` and `LARP_LOOP_COUNT`), if it is one of them.
pub fn fire_index(h: u64) -> Option<usize> {
    counted_programs().iter().position(|&f| f == h)
}

/// The counted programs: [`FIRE_LISTS`], then `LARP_LOOP_COUNT`'s, in their order (the host
/// names the counters by them).
pub fn fire_programs() -> &'static [u64] {
    counted_programs()
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread: [`fire_walk_count`] whatever the environment says.
    pub(super) static TEST_FIRE_WALK_COUNT: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// `LARP_FIRE_WALK_COUNT=1` (off by default; read once): the programs of [`FIRE_LISTS`] count,
/// in each of their list walks' loops, the walks begun, the rounds walked and the walks on their
/// last round before the limit, into a buffer of ours (`lower/firecount.rs`); the host says the
/// counts every 10 s. For a playtest log: whether the lists end by themselves or at the limit.
/// Each of the seven programs' cache keys takes it ([`rules_for`]); no other program changes.
pub fn fire_walk_count() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_FIRE_WALK_COUNT.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| dilih_core::switch::on("LARP_FIRE_WALK_COUNT") || counted_programs().len() > FIRE_LISTS.len())
}

/// `LARP_FIRE_FIX`'s rounds: `0` or `off` none (the compute stage's 4,096); a number from 2 that
/// many, at most the stage's; unset, `1` or anything else [`FIRE_ROUNDS`].
fn fire_rounds_of(value: Option<&str>) -> Option<u32> {
    rounds_of(value, FIRE_ROUNDS)
}

/// A loop bound switch's rounds (`LARP_FIRE_FIX`, `LARP_EMIT_FIX`): `0` or `off` none (the
/// compute stage's 4,096); a number from 2 that many, at most the stage's; unset, `1` or
/// anything else `default`.
fn rounds_of(value: Option<&str>, default: u32) -> Option<u32> {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off") => None,
        Some(v) => Some(v.parse::<u32>().ok().filter(|&n| n >= 2).map_or(default, |n| n.min(1 << 12))),
        None => Some(default),
    }
}

pub(super) fn rules_for_program(c: &Container, program: Option<&crate::native::NativeProgram>) -> [u8; 32] {
    let h = hash(c);
    // (the code rules below go by this thread's program, `LARP_NATIVE_RULES`)
    let _hash = enter_hash(h);
    let mut f = Feed(blake3::Hasher::new());
    let mut any = false;
    // [`code_rules`], by the code of the program `translate` builds from
    // (`NativeProgram::patched_code`), on this host
    for rule in program.into_iter().flat_map(|p| code_rules(&p.code)) {
        let Code { len, fnv, from, to, words, every_host } = rule;
        f.u64(1);
        f.usize(*len);
        f.u64(*fnv);
        f.usize(*from);
        f.usize(*to);
        f.list(words, |f, &w| f.u32(w));
        f.bool(*every_host);
        any = true;
    }
    // the operations on places of the program (`super::ops`), by the same code
    if let Some(p) = program {
        if let Some(plan) = gi_coverage(&p.code) {
            plan.feed(&mut f);
            any = true;
        }
        any |= super::ops::feed(&p.code, &mut f);
    }
    // the entry into a primitive-ordered section (`super::ordered_entry`), by the program's stage
    // data and [`ORDERED_VIEWS`]
    if let Some(s) = program.and_then(super::ordered_entry::sgpr) {
        f.u64(0x4f52_4445_5245_4e54); // "ORDERENT"
        f.u8(s);
        any = true;
    }
    // the pattern rules of the program (`super::patterns`), by its hash
    any |= super::patterns::feed(h, &mut f);
    // [`LDS_BYTES`], by the same code (`LARP_GI_ULTRA_REFLECT_FIX`, on unless `=0`)
    if let Some(bytes) = program.and_then(|p| lds_rule(&p.code)) {
        f.u64(0x4c44_535f_4259_5445); // "LDS_BYTE"
        f.u32(bytes);
        any = true;
    }
    // [`TABLE`], by the code's key
    let r = rules(c);
    if r != Rules::default() {
        let Rules { swizzle_exec, unread } = r;
        f.u64(2);
        f.bool(swizzle_exec);
        f.list(unread, |f, u| {
            let Unread { join, from, regs } = u;
            f.usize(*join);
            f.usize(*from);
            f.list(regs, |f, &r| f.reg(r));
        });
        any = true;
    }
    // [`WHOLE`]
    if let Some(rule) = rule_of(h) {
        f.u64(3);
        f.u64(rule_code(rule));
        any = true;
    }
    // `LARP_DECAL_WHOLE`: the rule's form first ([`DECAL_RESOLVE`])
    if console_branches_first_of(h) {
        f.u64(0x4445_4341_4c5f_5748); // "DECAL_WH"
        any = true;
    }
    // the lowering lists
    let l = lowering_of(h);
    if l != Lowering::default() {
        let Lowering {
            alike, halves, batch, counted, chosen_samplers, own_barriers, ordered_views, exchanged_adds, uint_buffer,
        } = l;
        f.u64(4);
        for on in [alike, halves, batch, counted, chosen_samplers] {
            f.bool(on);
        }
        match own_barriers {
            None => f.u64(0),
            Some(dwords) => {
                f.u64(1);
                f.u32(dwords);
            }
        }
        f.bool(ordered_views);
        f.bool(exchanged_adds);
        if let Some((user_data, dword)) = uint_buffer {
            f.u64(8);
            f.u64(u64::from(user_data));
            f.u32(dword);
        }
        any = true;
    }
    if idle_lds_reads_of(h) {
        f.u64(5);
        any = true;
    }
    if stripped_gone_of(h) {
        f.u64(6);
        any = true;
    }
    // [`LATCHES_KEPT`] (`LARP_AMD_KEEP_LATCHES`, tag 16)
    if latches_kept_of(h) {
        f.u64(16);
        any = true;
    }
    // [`LDS_WAVE_FENCE`] (`LARP_LDS_WAVE_FENCE`, tag 15; 11 to 14 are the native rules)
    if lds_wave_fence_of(h) {
        f.u64(15);
        any = true;
    }
    // (tag 7)
    any |= super::sites::feed(h, &mut f);
    // [`OPT_PASSES`] (tag 9)
    if let Some(passes) = opt_passes_of(h) {
        f.u64(9);
        f.u32(passes);
        any = true;
    }
    // [`LOOP_LIMITS`] (tag 11)
    if let Some(limit) = loop_limit_of(h) {
        f.u64(11);
        f.u32(limit);
        any = true;
    }
    // [`LEAF_ALPHA`] (tag 12; `LARP_SUN_LEAF_ALPHA`)
    any |= feed_leaf_alpha(h, &mut f);
    // [`NATIVE_FAST`] (tag 13; `LARP_NATIVE_FAST`)
    any |= feed_native_fast(h, &mut f);
    // [`SPEED`] (tag 14; `LARP_NATIVE_SPEED`)
    any |= feed_speed(h, &mut f);
    // the stall guard's cautious half kept (`LARP_HAIR_SHADOWS`, `LARP_TILED_GUARD=whole`,
    // `LARP_TILED_CB_LOCAL`, tag 10)
    if LOOPS_OPEN.contains(&h) && !loops_open_of(h) {
        f.u64(10);
        any = true;
    }
    // the opaque reflections' history cap and blur bypass (`LARP_RR_RT_BLEND`): a translation of its own
    if let Some(cap) = rt_temporal_blend_cap_of(h) {
        f.u64(0x5252_5f42_4c45_4e44);
        f.u32(cap.to_bits());
        any = true;
    }
    if rt_spatial_filter_bypass_of(h) {
        f.u64(0x5252_5f53_5041_5449);
        any = true;
    }
    // the denoisers' exact legacy multiply (`LARP_DENOISER_EXACT_MUL`): a translation of its own
    if denoiser_exact_mul_of(h) {
        f.u64(0x4558_4143_545f_4d55); // "EXACT_MU"
        any = true;
    }
    // the PostFX words of the picture switches that are on (`super::postfx`)
    if let Some(p) = program.as_ref().filter(|p| !p.postfx.is_empty()) {
        f.u64(8);
        f.list(&p.postfx, |f, &(at, word)| {
            f.usize(at);
            f.u32(word);
        });
        any = true;
    }
    if any { *f.0.finalize().as_bytes() } else { NO_RULES }
}

/// A form's number in [`rules_for`]' digest.
fn rule_code(rule: Rule) -> u64 {
    match rule {
        Rule::WaveWide => 0,
        Rule::LanePairs => 1,
        Rule::ConsoleBranches => 2,
        Rule::WaveWideMade => 3,
        Rule::LocalWaves => 4,
        Rule::HalfWaves => 5,
    }
}

/// The encoding [`rules_for`] digests: every number as 8 bytes little-endian, a list with its
/// length first, a choice by a number of its own.
pub(super) struct Feed(blake3::Hasher);

impl Feed {
    pub(super) fn u64(&mut self, v: u64) {
        self.0.update(&v.to_le_bytes());
    }

    pub(super) fn usize(&mut self, v: usize) {
        self.u64(v as u64);
    }

    pub(super) fn u32(&mut self, v: u32) {
        self.u64(u64::from(v));
    }

    pub(super) fn u8(&mut self, v: u8) {
        self.u64(u64::from(v));
    }

    pub(super) fn bool(&mut self, v: bool) {
        self.u64(u64::from(v));
    }

    pub(super) fn reg(&mut self, r: Reg) {
        match r {
            Reg::S(n) => {
                self.u64(0);
                self.u8(n);
            }
            Reg::Scc => self.u64(1),
            Reg::V(n) => {
                self.u64(2);
                self.u8(n);
            }
        }
    }

    pub(super) fn list<T>(&mut self, items: &[T], mut each: impl FnMut(&mut Self, &T)) {
        self.usize(items.len());
        for item in items {
            each(self, item);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The code swaps of the fixes of every run: [`OWN_CODE`].
    fn own_code() -> impl Iterator<Item = &'static Code> {
        OWN_CODE.iter()
    }

    /// The decoded text of `words` (then `s_endpgm`), one instruction a line.
    fn texts_of(words: &[u32]) -> Vec<String> {
        let code: Vec<u8> = words.iter().chain(&[0xBF81_0000]).flat_map(|w| w.to_le_bytes()).collect();
        let list = crate::gfx10::decode(&code).expect("decodes");
        list[..list.len() - 1].iter().map(|i| i.text(false)).collect()
    }

    /// [`OWN_CODE`]: each stretch inside its program's code and apart from every other stretch
    /// of it; no more words than room; the words ours as the entries say (the mesh record's two
    /// moves of 1, or nothing for the LDS identities' compares); no other code table or
    /// operation of `super::ops` at the same program's places.
    #[test]
    fn own_code_is_our_words_alone() {
        for (i, a) in OWN_CODE.iter().enumerate() {
            assert!(a.from < a.to && a.to <= a.len && a.from % 4 == 0 && a.to % 4 == 0 && a.every_host, "{:#018x} at {:#x}", a.fnv, a.from);
            assert!(a.words.len() * 4 <= a.to - a.from, "{:#018x} at {:#x}: too many words", a.fnv, a.from);
            for b in &OWN_CODE[i + 1..] {
                assert!(a.fnv != b.fnv || a.to <= b.from || b.to <= a.from, "{:#018x}: {:#x} and {:#x} overlap", a.fnv, a.from, b.from);
            }
            for at in crate::emit::ops::places(a.len, a.fnv) {
                assert!(at < a.from || a.to <= at, "{:#018x}: an operation at {at:#x} inside the stretch at {:#x}", a.fnv, a.from);
            }
            let mut others = NO_VIGNETTE.iter().chain(NO_SCREEN_GRADIENT_DM).chain(NO_LENS_FLARE).chain(SHADOW_ATLAS).chain(LAMP_SHADOW);
            assert!(!others.any(|c| (c.len, c.fnv) == (a.len, a.fnv)));
        }
        let mesh: Vec<&Code> = OWN_CODE.iter().filter(|c| !c.words.is_empty()).collect();
        assert_eq!(mesh.len(), 1);
        assert_eq!(texts_of(mesh[0].words), ["v_mov_b32 v5, 1", "v_mov_b32 v6, 1"]);
        assert_eq!(mesh[0].to - mesh[0].from, 8);
        let nops: Vec<&Code> = OWN_CODE.iter().filter(|c| c.words.is_empty()).collect();
        assert_eq!(nops.len(), 6);
        assert!(nops.iter().all(|c| c.to - c.from == 4));
        // a stretch of ours over a program of our own words: the moves, or `s_nop`
        let mut code: Vec<u8> = [0x7E0A_0280u32, 0x7E0C_0280, 0xBF81_0000].iter().flat_map(|w| w.to_le_bytes()).collect();
        apply(&mut code, &Code { len: 12, fnv: 0, from: 0, to: 8, ..*mesh[0] });
        let list = crate::gfx10::decode(&code).unwrap();
        assert_eq!(list.iter().map(|i| i.text(false)).collect::<Vec<_>>(), ["v_mov_b32 v5, 1", "v_mov_b32 v6, 1", "s_endpgm"]);
        apply(&mut code, &Code { len: 12, fnv: 0, from: 4, to: 8, ..*nops[0] });
        assert_eq!(code[4..8], S_NOP.to_le_bytes());
    }

    /// `LARP_DEFRAG_SCAN`: lane pairs unless `0`, `off`, `false` or `no` (trimmed, any case).
    #[test]
    fn defrag_scan_reads_its_switch() {
        for on in [None, Some("1"), Some("x"), Some(" Pairs")] {
            assert_eq!(defrag_scan_of(on), DefragScan::Pairs, "{on:?}");
        }
        for off in ["0", "off", " OFF ", "false", "no"] {
            assert_eq!(defrag_scan_of(Some(off)), DefragScan::Off, "{off}");
        }
        assert_ne!(DEFRAG_PROGRAMS[0], DEFRAG_PROGRAMS[1]);
        // Unset in the tests' environment: both programs in lane pairs where rules by hash take.
        assert_eq!(defrag_scan(), DefragScan::Pairs);
        assert!(DEFRAG_PROGRAMS.iter().all(|&h| pairs_of(h) == native(h)));
    }

    /// `LARP_WATER_TILES_LOCAL` unset: the water tile lists' program keeps its [`WHOLE`] rule.
    #[test]
    fn the_water_tile_lists_keep_local_waves() {
        assert!(water_tiles_local());
        assert_eq!(WHOLE.iter().find(|e| e.0 == WATER_TILE_LISTS).map(|e| e.1), Some(Rule::LocalWaves));
        assert_eq!(rule_of(WATER_TILE_LISTS), Some(Rule::LocalWaves));
    }

    /// `LARP_LDS_WAVE_FENCE` reads as its entry says: the three programs unset, for an on word
    /// and for `default`; none for an off word or empty; else the hashes named.
    #[test]
    fn lds_wave_fence_reads_its_programs() {
        let three = LDS_WAVE_FENCE.to_vec();
        for v in [None, Some("1"), Some(" on "), Some("default"), Some("YES")] {
            assert_eq!(lds_wave_fence_list(v), three, "{v:?}");
        }
        for v in ["0", "off", "", "  ", "No"] {
            assert!(lds_wave_fence_list(Some(v)).is_empty(), "{v:?}");
        }
        assert_eq!(lds_wave_fence_list(Some("0ea6fac38d096770")), vec![0x0ea6_fac3_8d09_6770]);
        let mut both = vec![0x307e_048e_4cdd_99d4];
        both.extend(LDS_WAVE_FENCE);
        assert_eq!(lds_wave_fence_list(Some("0x307e048e4cdd99d4, default, nonsense, 12")), both);
    }

    /// The test override names programs as the switch would; the default list holds the
    /// program of lamp shadows at Low.
    #[test]
    fn lds_wave_fence_names_its_programs() {
        TEST_LDS_WAVE_FENCE.set(Some(vec![0x1234]));
        assert!(lds_wave_fence_of(0x1234));
        assert!(!lds_wave_fence_of(0x1235));
        TEST_LDS_WAVE_FENCE.set(None);
        assert_eq!(LDS_WAVE_FENCE.len(), 3);
        assert!(LDS_WAVE_FENCE.contains(&0x5cf0_0dc3_9042_edaf));
    }

    /// `LARP_FIRE_FIX` reads as its entry says: off at `0` and `off`, a number of rounds from 2
    /// held to the compute stage's limit, the default's rounds unset, at `1` and on anything else.
    #[test]
    fn fire_fix_reads_its_rounds() {
        assert_eq!(fire_rounds_of(None), Some(FIRE_ROUNDS));
        assert_eq!(fire_rounds_of(Some("1")), Some(FIRE_ROUNDS));
        assert_eq!(fire_rounds_of(Some("")), Some(FIRE_ROUNDS));
        assert_eq!(fire_rounds_of(Some("x")), Some(FIRE_ROUNDS));
        assert_eq!(fire_rounds_of(Some("0")), None);
        assert_eq!(fire_rounds_of(Some(" OFF ")), None);
        assert_eq!(fire_rounds_of(Some(" 128 ")), Some(128));
        assert_eq!(fire_rounds_of(Some("2")), Some(2));
        assert_eq!(fire_rounds_of(Some("65536")), Some(1 << 12));
    }

    /// The fire list programs, and no other, have a loop limit of their own with the switch unset
    /// (the tests' environment), and a rules digest that is neither a program's without rules
    /// nor the same for two numbers of rounds.
    #[test]
    fn fire_lists_have_their_own_limit_and_key() {
        assert_eq!(FIRE_LISTS.len(), 7);
        for &h in FIRE_LISTS {
            assert_eq!(own_loop_limit(h), Some(FIRE_ROUNDS), "{h:016x}");
            // none of them has another rule by its hash: only the bound changes their key
            assert_eq!(rule_of(h), None, "{h:016x}");
            assert!(!stripped_gone_of(h), "{h:016x}");
        }
        // their decal twins and a program of the tile balance cap keep the stage's limit
        for h in [0xe4a9_f58e_3acf_cf7b, 0xc418_3d3c_bee2_8e8e, 0x7b2c_3c1d_b229_8f44, 0] {
            assert_eq!(own_loop_limit(h), None, "{h:016x}");
        }
        let (a, b) = (fire_rules(&NO_RULES, FIRE_ROUNDS), fire_rules(&NO_RULES, 128));
        assert_ne!(a, NO_RULES);
        assert_ne!(a, b);
        assert_ne!(a, fire_rules(&[1; 32], FIRE_ROUNDS));
    }

    /// `LARP_EMIT_FIX`: the particle emitters' model programs, and no other, stop their loops
    /// after [`EMIT_ROUNDS`] with the switch unset; each number of rounds is a key of its own,
    /// and the switch reads as `LARP_FIRE_FIX` does.
    #[test]
    fn emit_loops_have_their_own_limit_and_key() {
        assert_eq!(EMIT_LOOPS.len(), 6);
        for &h in EMIT_LOOPS {
            assert_eq!(own_loop_limit(h), Some(EMIT_ROUNDS), "{h:016x}");
            assert!(!FIRE_LISTS.contains(&h), "{h:016x}");
            assert_eq!(rule_of(h), None, "{h:016x}");
        }
        // the same family's programs without the work loop keep the stage's limit
        for h in [0xc907_4ed5_3445_fd20, 0x9662_5151_12a3_f961, 0] {
            assert_eq!(own_loop_limit(h), None, "{h:016x}");
        }
        let a = loop_cap_rules(&NO_RULES, EMIT_TAG, EMIT_ROUNDS);
        assert_ne!(a, NO_RULES);
        assert_ne!(a, loop_cap_rules(&NO_RULES, EMIT_TAG, 64));
        assert_ne!(a, loop_cap_rules(&NO_RULES, CAP_TAG, EMIT_ROUNDS));
        assert_eq!(rounds_of(None, EMIT_ROUNDS), Some(EMIT_ROUNDS));
        assert_eq!(rounds_of(Some("off"), EMIT_ROUNDS), None);
        assert_eq!(rounds_of(Some(" 0 "), EMIT_ROUNDS), None);
        assert_eq!(rounds_of(Some("1"), EMIT_ROUNDS), Some(EMIT_ROUNDS));
        assert_eq!(rounds_of(Some("64"), EMIT_ROUNDS), Some(64));
        assert_eq!(rounds_of(Some("99999"), EMIT_ROUNDS), Some(1 << 12));
    }

    /// `LARP_LOOP_CAP` and `LARP_LOOP_COUNT` read their lists; a word that does not read is left
    /// out, and the counted programs are the fire lists' first.
    #[test]
    fn loop_cap_and_loop_count_read_their_lists() {
        assert_eq!(loop_caps_of(None), vec![]);
        assert_eq!(
            loop_caps_of(Some("57f1b81de55c2842:256, 0xae0deeafe219c15c:1,zz:4,0000000000000001:99999")),
            vec![(0x57f1_b81d_e55c_2842, 256), (1, 1 << 12)]
        );
        assert_eq!(counted_of(None), FIRE_LISTS.to_vec());
        let counted = counted_of(Some("57f1b81de55c2842, 2e92491c2ae5472b,nope"));
        assert_eq!(&counted[..FIRE_LISTS.len()], FIRE_LISTS);
        assert_eq!(&counted[FIRE_LISTS.len()..], &[0x57f1_b81d_e55c_2842]);
    }

    /// `LARP_FIRE_WALK_COUNT`: off unless set, each fire list program has its place (its
    /// counters'), no other program has one, and the counting digest is a key of its own.
    #[test]
    fn fire_walk_count_places_and_key() {
        assert!(!fire_walk_count(), "off in the tests' environment");
        TEST_FIRE_WALK_COUNT.set(Some(true));
        assert!(fire_walk_count());
        TEST_FIRE_WALK_COUNT.set(None);
        for (k, &h) in FIRE_LISTS.iter().enumerate() {
            assert_eq!(fire_index(h), Some(k), "{h:016x}");
        }
        assert_eq!(fire_programs(), FIRE_LISTS);
        for h in [0xe4a9_f58e_3acf_cf7b, 0xc418_3d3c_bee2_8e8e, 0] {
            assert_eq!(fire_index(h), None, "{h:016x}");
        }
        let plain = fire_rules(&NO_RULES, FIRE_ROUNDS);
        let counted = fire_count_rules(&plain);
        assert_ne!(counted, plain);
        assert_ne!(counted, fire_count_rules(&fire_rules(&NO_RULES, 0)));
    }

    /// `LARP_NATIVE_RULES`: unset and `all` are every rule, `none` no rule, anything else a
    /// list of hash prefixes; a part that is no hash prefix is left out and named.
    #[test]
    fn native_rules_reads_all_none_or_hash_prefixes() {
        for all in [None, Some(""), Some(" ALL "), Some("1"), Some("on")] {
            assert_eq!(NativeRules::parse(all), (NativeRules::All, vec![]), "{all:?}");
        }
        for none in ["none", " None", "0", "off"] {
            assert_eq!(NativeRules::parse(Some(none)), (NativeRules::None, vec![]), "{none}");
        }
        let (only, refused) = NativeRules::parse(Some(" 2620,89ED0B981F99573C ,, 0xff, 12345678901234567"));
        assert_eq!(only, NativeRules::Only(vec!["2620".into(), "89ed0b981f99573c".into()]));
        assert_eq!(refused, ["0xff", "12345678901234567"]);
        assert!(only.takes(LOCAL_SHADOW_CLASSIFIER) && only.takes(RESOLVE_VOLUMETRICS));
        assert!(!only.takes(0x2621_0000_0000_0000));
        assert!(only.takes(0), "a program whose hash is not known keeps its code rules");
        assert!(NativeRules::All.takes(1) && !NativeRules::None.takes(1) && !NativeRules::None.takes(0));
        // Nothing but refused parts: a list that names no program, not every rule.
        assert_eq!(NativeRules::parse(Some("sun")).0, NativeRules::Only(vec![]));
    }

    /// [`LEAF_ALPHA`] is the twenty sun shadow programs, each once and each a ray-query program
    /// with candidate bodies (the test is made at a candidate's commit); an entry is taken with
    /// `LARP_SUN_LEAF_ALPHA` on and the program's rules taken, and only then is it in the key.
    #[test]
    fn leaf_alpha_lists_the_sun_shadow_programs_and_follows_its_switches() {
        use crate::emit::sites;
        assert_eq!(LEAF_ALPHA.len(), 20);
        let digest = |h: u64| {
            let mut f = Feed(blake3::Hasher::new());
            feed_leaf_alpha(h, &mut f).then(|| *f.0.finalize().as_bytes())
        };
        for (k, e) in LEAF_ALPHA.iter().enumerate() {
            assert!(sites::has_bodies(e.hash), "{:016x}: no ray-query program with a candidate body", e.hash);
            assert!(LEAF_ALPHA[..k].iter().all(|o| o.hash < e.hash), "{:016x}: listed in order, once", e.hash);
            // (a view descriptor is 32 bytes; a sampler's words are not all 0)
            assert_eq!(e.records.offset % 32, 0, "{:016x}", e.hash);
            assert_ne!(e.sampler, [0; 4], "{:016x}", e.hash);
            with_sun_leaf_alpha(true, || {
                assert_eq!(leaf_alpha_of(e.hash), Some(e));
                assert!(digest(e.hash).is_some());
                with_native_rules(NativeRules::None, || assert_eq!((leaf_alpha_of(e.hash), digest(e.hash)), (None, None)));
                with_native_rules(NativeRules::Only(vec![format!("{:016x}", e.hash)]), || assert!(leaf_alpha_of(e.hash).is_some()));
                with_native_rules(NativeRules::Only(vec!["0000".into()]), || assert!(leaf_alpha_of(e.hash).is_none()));
            });
            with_sun_leaf_alpha(false, || assert_eq!((leaf_alpha_of(e.hash), digest(e.hash)), (None, None)));
        }
        // A ray-query program that is not a sun shadow program has no entry.
        with_sun_leaf_alpha(true, || {
            let other = (0..sites::PROGRAMS).filter_map(sites::program_hash).find(|h| LEAF_ALPHA.iter().all(|e| e.hash != *h)).expect("a program without the test");
            assert_eq!((leaf_alpha_of(other), digest(other)), (None, None));
        });
    }

    /// [`NATIVE_FAST`] is the 64 programs of the ray-query sites table, sorted, each once; an
    /// entry is taken (and keyed, tag 13) with `LARP_NATIVE_FAST` on, the program's rules taken
    /// and `LARP_FMA_SPLIT` on for it, and no other program is. With `LARP_FMA_SPLIT_ONLY` at its
    /// default (one tiled shadow program split) none is: their multiply-adds are fused already.
    #[test]
    fn native_fast_lists_the_sites_programs_and_follows_its_switches() {
        with_native_fast(true, || assert!(NATIVE_FAST.iter().all(|&h| !native_fast_of(h) || crate::emit::lower::fma_split_for(h))));
        crate::emit::lower::with_fma_split(false, || with_native_fast(true, || assert!(NATIVE_FAST.iter().all(|&h| !native_fast_of(h)))));
        crate::emit::lower::with_fma_split(true, native_fast_follows_its_switches);
    }

    fn native_fast_follows_its_switches() {
        use crate::emit::sites;
        let listed: Vec<u64> = (0..sites::PROGRAMS).filter_map(sites::program_hash).collect();
        let mut want = listed.clone();
        want.sort_unstable();
        want.dedup();
        assert_eq!(NATIVE_FAST.len(), 64);
        assert_eq!(NATIVE_FAST, &want[..], "the sites table's programs, sorted, each once");
        let digest = |h: u64| {
            let mut f = Feed(blake3::Hasher::new());
            feed_native_fast(h, &mut f).then(|| *f.0.finalize().as_bytes())
        };
        for &h in NATIVE_FAST {
            with_native_fast(true, || {
                assert!(native_fast_of(h) && digest(h).is_some(), "{h:016x}");
                with_native_rules(NativeRules::None, || assert_eq!((native_fast_of(h), digest(h)), (false, None)));
                with_native_rules(NativeRules::Only(vec![format!("{h:016x}")]), || assert!(native_fast_of(h)));
                with_native_rules(NativeRules::Only(vec!["0000".into()]), || assert!(!native_fast_of(h)));
            });
            with_native_fast(false, || assert_eq!((native_fast_of(h), digest(h)), (false, None), "{h:016x}"));
        }
        // Programs of other tables (the sites programs some of them name aside) are not taken.
        with_native_fast(true, || {
            let others = WHOLE.iter().map(|e| e.0).chain(LOOP_LIMITS.iter().map(|e| e.0)).chain(ALIKE.iter().copied());
            for h in others.filter(|h| !listed.contains(h)) {
                assert_eq!((native_fast_of(h), digest(h)), (false, None), "{h:016x}");
            }
            assert!(!native_fast_of(0));
        });
    }

    /// The rules by hash follow `LARP_NATIVE_RULES` in every lookup, and so does the key:
    /// a program left out has the digest of a program no table names.
    #[test]
    fn native_rules_gate_the_lookups_and_the_key() {
        // (a program no switch gives a form: `pairs_of`)
        let h = WHOLE.iter().map(|e| e.0).find(|&h| !pairs_of(h)).expect("a program of WHOLE alone");
        let named = ALIKE[0];
        assert!(rule_of(h).is_some() && lowering_of(named).alike);
        with_native_rules(NativeRules::None, || {
            assert_eq!(rule_of(h), None);
            assert_eq!(lowering_of(named), Lowering::default());
            assert!(OPT_PASSES.iter().all(|e| opt_passes_of(e.0).is_none()));
            assert!(LOOP_LIMITS.iter().all(|e| loop_limit_of(e.0).is_none()));
            assert!(IDLE_LDS_READS.iter().all(|&h| !idle_lds_reads_of(h)));
            let mut f = Feed(blake3::Hasher::new());
            assert!(!crate::emit::sites::feed(crate::emit::sites::program_hash(0).expect("a listed program"), &mut f));
        });
        let only = NativeRules::Only(vec![format!("{h:016x}")]);
        with_native_rules(only, || {
            assert!(rule_of(h).is_some());
            assert_eq!(lowering_of(named).alike, named == h);
        });
        // (and the choice ends with the call)
        assert!(lowering_of(named).alike);
    }

    /// `LARP_NATIVE_SPEED`: `exact`, `1` or `on` the exact speed rules; `all` the approximate
    /// ones too; unset, `0`, `off`, `none` and anything else none (off by default for 1.5).
    #[test]
    fn native_speed_reads_off_exact_or_all() {
        for exact in [None, Some(""), Some("exact"), Some(" 1 "), Some("on"), Some(" EXACT "), Some("what")] {
            assert_eq!(NativeSpeed::parse(exact), NativeSpeed::Exact, "{exact:?}");
        }
        for off in [Some("0"), Some(" OFF"), Some("none"), Some("false"), Some("no")] {
            assert_eq!(NativeSpeed::parse(off), NativeSpeed::Off, "{off:?}");
        }
        assert_eq!(NativeSpeed::parse(Some(" All ")), NativeSpeed::All);
        // (the tests' environment leaves it unset: the exact rules by default since 1.5 RC5)
        assert_eq!(native_speed(), NativeSpeed::Exact);
    }

    /// [`SPEED`]: an entry is taken (and keyed, tag 14) by `LARP_NATIVE_SPEED` as its exactness
    /// says (an exact one with `exact`, an approximate one only with `all`), never with `off` or
    /// with the program's rules left out (`LARP_NATIVE_RULES`); what it gives is its own; no
    /// program without an entry takes one.
    #[test]
    fn speed_rules_follow_their_switches() {
        let digest = |h: u64| {
            let mut f = Feed(blake3::Hasher::new());
            feed_speed(h, &mut f).then(|| *f.0.finalize().as_bytes())
        };
        assert!(!SPEED.is_empty());
        for &(h, speed, exact) in SPEED {
            for mode in [NativeSpeed::Off, NativeSpeed::Exact, NativeSpeed::All] {
                with_native_speed(mode, || {
                    let taken = mode == NativeSpeed::All || mode == NativeSpeed::Exact && exact;
                    assert_eq!(speeds_of(h).any(|s| s == speed), taken, "{h:016x} {mode:?}");
                    assert_eq!(digest(h).is_some(), speeds_of(h).next().is_some(), "{h:016x} {mode:?}");
                    match speed {
                        Speed::Passes(more) => {
                            assert_eq!(speed_passes_of(h).map(|p| p & more == more), taken.then_some(true), "{h:016x}");
                        }
                        Speed::Form(rule) => {
                            assert!(matches!(rule, Rule::HalfWaves | Rule::LanePairs), "{h:016x}: {rule:?}");
                            // the program's first taken form entry, in the table's order
                            let first = SPEED.iter().find(|e| {
                                e.0 == h && matches!(e.1, Speed::Form(_)) && (mode == NativeSpeed::All || mode == NativeSpeed::Exact && e.2)
                            });
                            assert_eq!(speed_form_of(h), first.map(|e| match e.1 {
                                Speed::Form(r) => r,
                                Speed::Passes(_) => unreachable!(),
                            }), "{h:016x} {mode:?}");
                            if taken {
                                assert!(speed_form_of(h).is_some());
                            }
                        }
                    }
                    with_native_rules(NativeRules::None, || {
                        assert_eq!((speeds_of(h).next(), digest(h)), (None, None), "{h:016x}");
                    });
                    with_native_rules(NativeRules::Only(vec![format!("{h:016x}")]), || {
                        assert_eq!(speeds_of(h).any(|s| s == speed), taken, "{h:016x}");
                    });
                });
            }
        }
        // the keys of two modes differ for a program whose rules they change
        for &(h, _, exact) in SPEED {
            let all = with_native_speed(NativeSpeed::All, || digest(h));
            let off = with_native_speed(NativeSpeed::Off, || digest(h));
            assert!(all.is_some() && off.is_none(), "{h:016x}");
            if !exact {
                assert_ne!(with_native_speed(NativeSpeed::Exact, || digest(h)), all, "{h:016x}");
            }
        }
        // Programs of the other tables without an entry take none.
        with_native_speed(NativeSpeed::All, || {
            let others = WHOLE.iter().map(|e| e.0).chain(LOOP_LIMITS.iter().map(|e| e.0)).chain(OPT_PASSES.iter().map(|e| e.0));
            for h in others.filter(|h| !SPEED.iter().any(|e| e.0 == *h)) {
                assert_eq!((speeds_of(h).next(), digest(h)), (None, None), "{h:016x}");
            }
            assert_eq!(speeds_of(0).next(), None);
        });
    }

    /// A [`Speed::Passes`] entry lifts its program's [`OPT_PASSES`] hold: the program takes the
    /// clean-up passes a program without rules takes (and the entry's own on top); with the
    /// speed rules off it is held as before.
    #[test]
    fn a_speed_rule_lifts_the_clean_up_hold() {
        let passes = |h: u64| {
            let _hash = enter_hash(h);
            crate::emit::shader_opt()
        };
        let plain = passes(0x0123_4567_89ab_cdef);
        assert_ne!(plain, 0);
        for &(h, speed, exact) in SPEED {
            let Speed::Passes(more) = speed else { continue };
            let held = OPT_PASSES.iter().find(|e| e.0 == h).map(|e| e.1);
            with_native_speed(NativeSpeed::Off, || assert_eq!(passes(h), held.map_or(plain, |k| plain & k), "{h:016x}"));
            with_native_speed(NativeSpeed::All, || assert_eq!(passes(h), plain | more, "{h:016x}"));
            if exact {
                with_native_speed(NativeSpeed::Exact, || assert_eq!(passes(h), plain | more, "{h:016x}"));
            }
            // (unset: the exact rules since 1.5 RC5; an approximate entry keeps the hold as before)
            let unset = if exact { plain | more } else { held.map_or(plain, |k| plain & k) };
            assert_eq!(passes(h), unset, "{h:016x}");
        }
    }

    /// [`with_test_code`]'s rule reaches a program's code, and not with the rules off.
    #[test]
    fn a_test_code_rule_goes_by_the_switch() {
        let code = || {
            let mut code = vec![0u8; 16];
            replace_code(&mut code);
            code
        };
        let patched = with_test_code(4, 12, &[7], code);
        assert_eq!(patched[4..8], 7u32.to_le_bytes());
        assert_eq!(patched[8..12], S_NOP.to_le_bytes());
        assert_eq!(with_test_code(4, 12, &[7], || with_native_rules(NativeRules::None, code)), vec![0u8; 16]);
        assert_eq!(code(), vec![0u8; 16]);
    }

    /// `LARP_RR_RT_BLEND` reads as frontier's: off unset, at `1` and on text it cannot read; a cap
    /// below 1 clamped to 0..0.99; the cap for the opaque temporal resolve alone.
    #[test]
    fn rr_rt_blend_reads_as_frontiers() {
        assert_eq!(rr_rt_blend_of(None), None);
        assert_eq!(rr_rt_blend_of(Some("1")), None);
        assert_eq!(rr_rt_blend_of(Some("x")), None);
        assert_eq!(rr_rt_blend_of(Some("inf")), None);
        assert_eq!(rr_rt_blend_of(Some(" 0.75 ")), Some(0.75));
        assert_eq!(rr_rt_blend_of(Some("0")), Some(0.0));
        assert_eq!(rr_rt_blend_of(Some("-1")), Some(0.0));
        assert_eq!(rr_rt_blend_of(Some("0.995")), Some(0.99));
        // Unset in the tests' environment: no program changes, and no rule in the cache key.
        assert_eq!(rt_temporal_blend_cap_of(RT_OPAQUE_TEMPORAL_RESOLVE), None);
        assert!(!rt_spatial_filter_bypass_of(RT_OPAQUE_SPATIAL_FILTER));
    }

    /// Each [`NO_VIGNETTE`] entry turns the vignette's strength test into our `s_cmp_eq_u32 0, 0`,
    /// a compare that always sets SCC, in a program no [`OWN_CODE`] entry touches.
    #[test]
    fn no_vignette_only_makes_the_strength_test_pass() {
        // (An `s_endpgm` after it, as a program ends.)
        let decode = |w: u32| {
            let code: Vec<u8> = [w, 0xBF81_0000].iter().flat_map(|w| w.to_le_bytes()).collect();
            crate::gfx10::decode(&code).expect("decodes").remove(0)
        };
        let title = decode(0xBF06_800B); // a compare of a scalar with 0
        assert_eq!(title.name(), Some("s_cmp_eq_u32"));
        for (i, r) in NO_VIGNETTE.iter().enumerate() {
            assert_eq!((r.to - r.from, r.words.len()), (4, 1));
            assert_eq!(r.from % 4, 0);
            assert!(r.to <= r.len);
            let ours = decode(r.words[0]);
            assert_eq!((ours.encoding, ours.opcode), (title.encoding, title.opcode));
            assert_eq!(r.words[0] & 0xFFFF, 0x8080, "both operands the inline constant 0");
            assert!(!own_code().any(|c| (c.len, c.fnv) == (r.len, r.fnv)));
            assert!(!NO_VIGNETTE[..i].iter().any(|c| (c.len, c.fnv) == (r.len, r.fnv)));
        }
        assert_eq!(NO_VIGNETTE.len(), 12);
    }

    /// [`NO_SCREEN_GRADIENT_DM`]: six multiplies made multiplies by 1.0 in each of the six
    /// displacement-map builds of the vignette's programs, apart from the vignette's own
    /// stretches: each entry's word is our multiply of the other operand by 1.0.
    #[test]
    fn no_screen_gradient_dm_multiplies_by_one() {
        let decode = |w: u32| {
            let code: Vec<u8> = [w, 0xBF81_0000].iter().flat_map(|w| w.to_le_bytes()).collect();
            crate::gfx10::decode(&code).expect("decodes").remove(0)
        };
        let programs: std::collections::BTreeSet<(usize, u64)> =
            NO_SCREEN_GRADIENT_DM.iter().map(|c| (c.len, c.fnv)).collect();
        assert_eq!(programs.len(), 6);
        for &p in &programs {
            assert!(NO_VIGNETTE.iter().any(|v| (v.len, v.fnv) == p));
            assert_eq!(NO_SCREEN_GRADIENT_DM.iter().filter(|c| (c.len, c.fnv) == p).count(), 6);
        }
        for r in NO_SCREEN_GRADIENT_DM {
            assert_eq!((r.to - r.from, r.words.len(), r.from % 4), (4, 1, 0));
            assert!(r.to <= r.len);
            assert!(!own_code().any(|c| (c.len, c.fnv) == (r.len, r.fnv)));
            let same = |v: &&Code| (v.len, v.fnv) == (r.len, r.fnv);
            assert!(NO_VIGNETTE.iter().filter(same).all(|v| v.to <= r.from || r.to <= v.from));
            assert_eq!(decode(r.words[0]).name(), Some("v_mul_legacy_f32"));
            assert_eq!(r.words[0] & 0x1FF, 0xF2, "src0 the inline constant 1.0");
        }
        assert_eq!(decode(0x0E0C_2106).text(false), "v_mul_legacy_f32 v6, v6, v16");
        let first = &NO_SCREEN_GRADIENT_DM[0];
        assert_eq!(decode(first.words[0]).text(false), "v_mul_legacy_f32 v6, 1.0, v16");
    }

    /// Each [`NO_LENS_FLARE`] entry turns one constant load (the ghosts' two counts, or a glare
    /// element's direction mask) into a move of 0, then `s_nop`, in seventeen programs of their
    /// own; on the title's own loads, as `replace_code` writes it.
    #[test]
    fn no_lens_flare_loads_zero() {
        let texts = |words: &[u32], rule: Option<&Code>| -> Vec<String> {
            let mut code: Vec<u8> = words.iter().chain(&[0xBF81_0000]).flat_map(|w| w.to_le_bytes()).collect();
            if let Some(r) = rule {
                let at = Code { len: code.len(), fnv: code_key(&code), from: 0, to: r.to - r.from, ..*r };
                apply(&mut code, &at);
            }
            crate::gfx10::decode(&code).expect("decodes").iter().map(|i| i.text(false)).collect()
        };
        let programs: std::collections::BTreeSet<(usize, u64)> = NO_LENS_FLARE.iter().map(|c| (c.len, c.fnv)).collect();
        assert_eq!((NO_LENS_FLARE.len(), programs.len()), (17, 17));
        for r in NO_LENS_FLARE {
            assert_eq!((r.to - r.from, r.words.len(), r.from % 4), (8, 1, 0));
            assert!(r.to <= r.len);
            assert!(!own_code().chain(NO_VIGNETTE).chain(NO_SCREEN_GRADIENT_DM).any(|c| (c.len, c.fnv) == (r.len, r.fnv)));
            let t = texts(r.words, None);
            assert!(t[0].starts_with("s_mov_b") && t[0].ends_with(", 0"), "{}", t[0]);
        }
        // A glare pass's direction mask and the ghosts' counts, as the title loads them.
        let glare = [0xF420_02CA, 0xFA00_051C];
        assert_eq!(texts(&glare, None)[0], "s_buffer_load_dword s11, s[20:23], 0x00051c");
        let pass = NO_LENS_FLARE.iter().find(|r| r.from == 0x30).expect("a glare pass");
        let t = texts(&glare, Some(pass));
        assert_eq!((t[0].as_str(), t.len()), ("s_mov_b32 s11, 0", 3));
        assert!(t[1].starts_with("s_nop"));
        let ghosts = [0xF424_0C12, 0xFA00_04A8];
        assert_eq!(texts(&ghosts, None)[0], "s_buffer_load_dwordx2 s[48:49], s[36:39], 0x0004a8");
        assert_eq!(texts(&ghosts, Some(&NO_LENS_FLARE[0]))[0], "s_mov_b64 s[48:49], 0");
    }

    /// The programs that keep their loop latches on AMD's compiler ([`LATCHES_KEPT`]) are the
    /// six ray-traced reflection V-buffer programs: each a ray-query site program with candidate
    /// bodies, and no other program is listed.
    #[test]
    fn the_kept_latches_are_the_reflections_six() {
        assert_eq!(LATCHES_KEPT.len(), 6);
        for &h in LATCHES_KEPT {
            assert!(super::super::sites::listed(h) && super::super::sites::has_bodies(h), "{h:016x}");
        }
        // (off on a host that is not AMD's, as in tests: nothing kept, no key tag)
        assert!(!LATCHES_KEPT.iter().any(|&h| latches_kept_of(h)));
    }

    /// Each program once per table: of a hash [`TABLE`], [`WHOLE`] or [`OWN_BARRIERS`] names
    /// twice only the first entry would be read, and a list that names one twice holds a copy
    /// meant for another program. ([`OWN_CODE`] may hold several stretches of one program's code.)
    /// The tables are grouped by program family, not sorted; lookups and [`rules_for`] do not
    /// depend on the order.
    #[test]
    fn tables_name_each_program_once() {
        let tables: [(&str, Vec<u64>); 17] = [
            ("TABLE", TABLE.iter().map(|e| e.0).collect()),
            ("WHOLE", WHOLE.iter().map(|e| e.0).collect()),
            ("OWN_BARRIERS", OWN_BARRIERS.iter().map(|e| e.0).collect()),
            ("IDLE_LDS_READS", IDLE_LDS_READS.to_vec()),
            ("ALIKE", ALIKE.to_vec()),
            ("HALF_WAVE_LDS", HALF_WAVE_LDS.to_vec()),
            ("BATCHED_LANE_READS", BATCHED_LANE_READS.to_vec()),
            ("COUNTED_VIEWS", COUNTED_VIEWS.to_vec()),
            ("CHOSEN_SAMPLERS", CHOSEN_SAMPLERS.to_vec()),
            ("ORDERED_VIEWS", ORDERED_VIEWS.to_vec()),
            ("EXCHANGED_ADDS", EXCHANGED_ADDS.to_vec()),
            ("STRIPPED_GONE", STRIPPED_GONE.to_vec()),
            ("OPT_PASSES", OPT_PASSES.iter().map(|e| e.0).collect()),
            ("LOOP_LIMITS", LOOP_LIMITS.iter().map(|e| e.0).collect()),
            ("LOOPS_OPEN", LOOPS_OPEN.to_vec()),
            ("TILED_PAIRS", TILED_PAIRS.to_vec()),
            ("LATCHES_KEPT", LATCHES_KEPT.to_vec()),
        ];
        for (name, table) in tables {
            let mut seen = std::collections::HashSet::new();
            let twice: Vec<String> = table
                .iter()
                .filter(|&&h| !seen.insert(h))
                .map(|h| format!("{h:016x}"))
                .collect();
            assert!(twice.is_empty(), "{name} names {twice:?} more than once");
        }
    }

    #[test]
    fn gi_coverage_targets_only_its_maps_and_leaves_existing_operations_in_place() {
        use crate::emit::ops::{When, has_entry, places};
        let mut keys = std::collections::HashSet::new();
        for p in GI_ULTRA_REFLECT.iter().chain(GI_ULTRA_PROBES) {
            let spatial = has_entry(p.len, p.fnv, When::GiUltraReflect);
            assert_eq!(spatial, GI_ULTRA_REFLECT.iter().any(|r| r.fnv == p.fnv));
            assert!(gi_coverage_for(p.len, p.fnv, true).is_some());
            assert_eq!(gi_coverage_for(p.len, p.fnv, false).is_some(), !spatial);
            assert!(gi_coverage_for(p.len + 4, p.fnv, true).is_none());
            assert!(gi_coverage_for(p.len, p.fnv ^ 1, true).is_none());
            assert!(!LDS_BYTES.iter().any(|e| (e.0, e.1) == (p.len, p.fnv)));
            let mut f = Feed(blake3::Hasher::new());
            p.feed(&mut f);
            assert!(keys.insert(f.0.finalize()));
            let mut touched = std::collections::HashSet::new();
            for &(src, end, dest) in p.moves {
                assert!(src < end && end <= p.len && (src | end | dest).is_multiple_of(4));
                assert!((dest..dest + end - src).step_by(4).all(|at| touched.insert(at)));
            }
            for &(from, to, words) in p.writes {
                assert!(from < to && (from | to).is_multiple_of(4) && words.len() * 4 <= to - from);
                assert!((from..to).step_by(4).all(|at| touched.insert(at)));
            }
            assert!(places(p.len, p.fnv).iter().all(|at| !touched.contains(at)));
        }
        assert_eq!(keys.len(), 4);
    }

    #[test]
    fn gi_probe_map_jumps_return_to_the_first_untouched_instruction() {
        // Fill the displaced ranges with distinguishable synthetic nops.
        for (p, resume, stop) in [(&GI_ULTRA_PROBES[0], 0x34c, 0x674), (&GI_ULTRA_PROBES[1], 0xc68, 0xc68)] {
            let mut code: Vec<u8> = (0..p.len / 4).flat_map(|i| (S_NOP | (i as u32 & 7)).to_le_bytes()).collect();
            code[stop..stop + 4].copy_from_slice(&0xBF81_0000u32.to_le_bytes());
            let before = code.clone();
            p.apply(&mut code);
            let decoded = crate::gfx10::decode(&code).expect("both far jumps resolve");
            for &(from, to, dest) in p.moves {
                assert_eq!(&code[dest..dest + to - from], &before[from..to]);
                assert!(decoded.iter().any(|i| i.offset == dest));
            }
            assert_eq!(decoded.iter().filter(|i| i.name() == Some("s_setpc_b64")).count(), 2);
            assert!(decoded.iter().any(|i| i.offset == resume));
            assert!(decoded.iter().any(|i| i.offset == stop && i.name() == Some("s_endpgm")));
            assert!(!decoded.iter().any(|i| (p.writes[0].0 + 20..resume).contains(&i.offset)));
        }
    }

    #[test]
    fn gi_spatial_filter_both_exits_continue_the_same_tile() {
        for p in GI_ULTRA_REFLECT {
            let mut code = S_NOP.to_le_bytes().repeat(p.len / 4);
            let empty = p.writes[4].0;
            // A synthetic conditional at 0x128 takes the body past the first exit.
            let skip = 0xBF84_0000u32 | ((empty - 0x128) / 4) as u32;
            code[0x128..0x12c].copy_from_slice(&skip.to_le_bytes());
            p.apply(&mut code);
            let decoded = crate::gfx10::decode(&code).expect("loop and both exits decode");
            for &(at, _, _) in &p.writes[4..] {
                let i = decoded.iter().find(|i| i.offset == at).unwrap();
                assert_eq!(crate::gfx10::control(i, code.len(), |_| None).unwrap(), crate::gfx10::Flow::Jump(0x70));
            }
            assert!(decoded.iter().any(|i| i.offset == 0x94 && i.name() == Some("s_endpgm")));
            assert!(decoded.iter().any(|i| i.offset == 0xcc && i.name() == Some("s_nop")));
        }
    }

    /// An entry of [`LDS_BYTES`] goes with operations of the same switch on the same code
    /// (`super::ops`, `When::GiUltraReflect`; the header's LDS is right for the title's own code),
    /// in a header's 512-byte steps and inside the 32 KiB a host group may have; it applies only
    /// with the switch, and no code table replaces code in those programs.
    #[test]
    fn gi_ultra_lds_bytes_go_with_its_operations() {
        use crate::emit::ops::{When, has_entry};
        for &(len, fnv, bytes) in LDS_BYTES {
            assert!(has_entry(len, fnv, When::GiUltraReflect), "{len} bytes, {fnv:#018x}: LDS for code no operation of the switch changes");
            assert!(bytes.is_multiple_of(512) && bytes <= 32 * 1024, "{fnv:#018x}: {bytes} bytes of LDS");
            assert_eq!(LDS_BYTES.iter().filter(|e| e.0 == len && e.1 == fnv).count(), 1);
        }
        let all = own_code().chain(NO_VIGNETTE).chain(NO_SCREEN_GRADIENT_DM).chain(NO_LENS_FLARE).chain(SHADOW_ATLAS).chain(LAMP_SHADOW);
        for r in all {
            assert!(!has_entry(r.len, r.fnv, When::GiUltraReflect), "{:#018x}: a code table replaces code in a GI Ultra program", r.fnv);
        }
        let code = vec![0u8; 8512];
        assert_eq!(lds_rule_in(&code, true), None, "an unlisted program of a listed length");
        assert_eq!(lds_rule_in(&code, false), None);
    }

    /// The local shadows' atlas: [`SHADOW_ATLAS`] (none of it for [`ATLAS_BY_OPS`]) and the operations of the switch (the two screen-space writers) change the nine
    /// programs [`LAMP_SHADOW`] changes, and no other table's; each stretch applied is inside its
    /// program's code, as long as its words or longer, and apart from every other stretch of the
    /// two tables (they apply together); and `super::ops`' places in those programs are in none of
    /// the stretches.
    #[test]
    fn atlas_and_lamp_rules_keep_apart() {
        use crate::emit::ops::{When, has_entry};
        type Set = std::collections::BTreeSet<(usize, u64)>;
        fn programs<'a>(t: impl Iterator<Item = &'a Code>) -> Set {
            t.map(|r| (r.len, r.fnv)).collect()
        }
        let atlas = || SHADOW_ATLAS.iter();
        let by_ops: Set = ATLAS_BY_OPS.into_iter().collect();
        assert!(by_ops.iter().all(|&(len, fnv)| has_entry(len, fnv, When::AtlasLayout)));
        assert!(programs(atlas()).is_disjoint(&by_ops));
        assert_eq!(programs(atlas()).union(&by_ops).copied().collect::<Set>(), programs(LAMP_SHADOW.iter()));
        assert_eq!(programs(atlas()).len(), 7);
        let others = own_code().chain(NO_VIGNETTE).chain(NO_SCREEN_GRADIENT_DM).chain(NO_LENS_FLARE);
        for r in others {
            assert!(!programs(LAMP_SHADOW.iter()).contains(&(r.len, r.fnv)), "{:#018x}: another table replaces code in an atlas program", r.fnv);
        }
        let all: Vec<&Code> = atlas().chain(LAMP_SHADOW).collect();
        for (i, a) in all.iter().enumerate() {
            assert!(a.from < a.to && a.to <= a.len && a.from % 4 == 0 && a.to % 4 == 0 && a.every_host, "{:#018x} at {:#x}", a.fnv, a.from);
            assert!(a.words.len() * 4 <= a.to - a.from, "{:#018x} at {:#x}: too many words", a.fnv, a.from);
            for b in &all[i + 1..] {
                assert!(a.fnv != b.fnv || a.to <= b.from || b.to <= a.from, "{:#018x}: {:#x} and {:#x} overlap", a.fnv, a.from, b.from);
            }
            for at in crate::emit::ops::places(a.len, a.fnv) {
                assert!(at < a.from || a.to <= at, "{:#018x}: an operation at {at:#x} inside the stretch at {:#x}", a.fnv, a.from);
            }
        }
    }

    /// What the atlas and lamp entries of the seven programs that had replacement files put in
    /// place of the title's instructions: a read's value and class, a store's byte, and plain
    /// copies for the square root and the square. (The two screen-space writers' are operations,
    /// `super::ops`' tests.)
    #[test]
    fn atlas_and_lamp_words_are_the_layouts() {
        let text = |words: &[u32]| -> Vec<String> {
            let mut bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            bytes.extend(0xBF81_0000u32.to_le_bytes()); // s_endpgm, so the decoder ends there
            let insts = crate::gfx10::decode(&bytes).unwrap();
            insts[..insts.len() - 1].iter().map(|i| i.text(false)).collect()
        };
        let reg = |operand: &str| operand.trim().strip_prefix('v').and_then(|n| n.parse::<u8>().ok());
        let screen_space = ATLAS_BY_OPS.map(|(_, fnv)| fnv);
        let (mut reads, mut stores) = (0, 0);
        for r in SHADOW_ATLAS.iter().filter(|r| !screen_space.contains(&r.fnv)) {
            let t = text(r.words);
            match t.as_slice() {
                [value, class] => {
                    // v_lshrrev_b32 value, 2, byte; v_and_b32 class, 3, byte
                    let (v, c) = (value.strip_prefix("v_lshrrev_b32 ").unwrap(), class.strip_prefix("v_and_b32 ").unwrap());
                    let (v, c): (Vec<&str>, Vec<&str>) = (v.split(',').collect(), c.split(',').collect());
                    assert_eq!((v[1].trim(), c[1].trim()), ("2", "3"), "{t:?}");
                    assert_eq!(reg(v[2]), reg(c[2]), "{t:?}: one byte");
                    assert_ne!(reg(v[0]), reg(v[2]), "{t:?}: the value must not take the byte's register before the class is read");
                    assert_eq!(r.to - r.from, 12);
                    reads += 1;
                }
                [store] => {
                    // v_lshl_or_b32 byte, value, 2, class
                    let s: Vec<&str> = store.strip_prefix("v_lshl_or_b32 ").unwrap().split(',').collect();
                    assert_eq!(s[2].trim(), "2", "{t:?}");
                    assert!(reg(s[1]).is_some() && reg(s[3]).is_some() && reg(s[1]) != reg(s[3]), "{t:?}");
                    assert_eq!(r.to - r.from, 8);
                    stores += 1;
                }
                _ => panic!("{:#018x} at {:#x}: {t:?}", r.fnv, r.from),
            }
        }
        // (the reads and stores of the seven: 8 + 4 + 2 + 1 + 2 + 9 + 9 and 4 + 4 + 2 + 1 + 2 + 2 + 2)
        assert_eq!((reads, stores), (35, 17));
        // The lamp entries: one copy each, for every read and every store of the seven, and the
        // three stores of the two screen-space writers.
        for r in LAMP_SHADOW {
            let t = text(r.words);
            assert!(t.len() == 1 && t[0].starts_with("v_mov_b32 v") && r.to - r.from == 4, "{:#018x} at {:#x}: {t:?}", r.fnv, r.from);
        }
        assert_eq!(LAMP_SHADOW.len(), reads + stores + 3);
        assert_eq!(LAMP_SHADOW.iter().filter(|r| screen_space.contains(&r.fnv)).count(), 3);
    }

    /// A [`WHOLE`] rule is tried before the stripped forms and wins where it translates: a
    /// program [`STRIPPED_GONE`] names must not also have one (the tiled shadow programs left
    /// lane pairs for the stripped form, which ended their dark blocks).
    #[test]
    fn stripped_gone_programs_have_no_whole_rule() {
        let both: Vec<String> = WHOLE
            .iter()
            .filter(|e| STRIPPED_GONE.contains(&e.0))
            .map(|e| format!("{:016x}", e.0))
            .collect();
        assert!(both.is_empty(), "WHOLE and STRIPPED_GONE both name {both:?}");
    }

    /// `LARP_HAIR_SHADOWS` only changes programs that are stripped, keep their loops open and
    /// have no whole-program rule of their own; unknown values keep the default.
    #[test]
    fn hair_shadow_forms() {
        for h in HAIR_SHADOWS {
            assert!(LOOPS_OPEN.contains(h) && STRIPPED_GONE.contains(h), "{h:016x}");
            assert!(!WHOLE.iter().any(|e| e.0 == *h), "{h:016x}");
        }
        assert!(hair_shadows_of(None) == HairShadows::Stripped);
        assert!(hair_shadows_of(Some("x")) == HairShadows::Stripped);
        assert!(hair_shadows_of(Some("stripped")) == HairShadows::Stripped);
        assert!(hair_shadows_of(Some("0")) == HairShadows::Stripped);
        assert!(hair_shadows_of(Some(" Guarded ")) == HairShadows::Guarded);
        assert!(hair_shadows_of(Some("pairs")) == HairShadows::Pairs);
    }

    /// Runs `f` with `LARP_TILED_GUARD=whole` as `on` on this thread.
    fn with_tiled_guard<R>(on: bool, f: impl FnOnce() -> R) -> R {
        let before = crate::ir::TEST_TILED_GUARD.replace(Some(on));
        let r = f();
        crate::ir::TEST_TILED_GUARD.set(before);
        r
    }

    /// The six tiled shadow programs larpcity/larp PR #432 took off lane pairs: in
    /// [`LOOPS_OPEN`], and in neither [`HAIR_SHADOWS`] nor [`TILED_PAIRS`], so no other switch
    /// decides their guard.
    const GUARD_ONLY: [u64; 6] = [
        0xf133e35efed2a48a,
        0x20b78ee12ecdb57d,
        0xce79e9eba7ae0348,
        0xfa0bd10a35bfef3c,
        0x922e1d0ee1e19a85,
        0xbe6ce5d849d51127,
    ];

    /// `LARP_TILED_GUARD=whole` (#432's final form): no tiled shadow program opens its loops,
    /// so each keeps the stall guard's cautious half and its cache key takes tag 10; unset,
    /// the six that only this switch decides open them as before (the two of
    /// `LARP_TILED_CB_LOCAL`, on by default, with that switch off).
    #[test]
    fn tiled_guard_whole_keeps_every_guard() {
        assert_eq!(LOOPS_OPEN.len(), 9);
        for h in GUARD_ONLY {
            assert!(LOOPS_OPEN.contains(&h) && STRIPPED_GONE.contains(&h), "{h:016x}");
            assert!(!HAIR_SHADOWS.contains(&h) && !TILED_PAIRS.contains(&h), "{h:016x}");
            assert!(!WHOLE.iter().any(|e| e.0 == h), "{h:016x}");
            let before = TEST_TILED_CB_LOCAL.replace(Some(false));
            assert!(with_tiled_guard(false, || loops_open_of(h)), "{h:016x} opens without the whole guard");
            TEST_TILED_CB_LOCAL.set(before);
        }
        with_tiled_guard(true, || {
            // (so `rules_for_program` feeds each its tag 10)
            for &h in LOOPS_OPEN {
                assert!(!loops_open_of(h), "{h:016x} keeps the whole guard");
            }
        });
    }

    #[test]
    fn tiled_guard_values() {
        use crate::ir::tiled_guard_whole_of as whole;
        assert!(!whole(None));
        assert!(!whole(Some("")));
        assert!(!whole(Some("0")));
        assert!(!whole(Some("1")));
        assert!(!whole(Some("pairs")));
        assert!(whole(Some("whole")));
        assert!(whole(Some(" Whole ")));
    }

    /// `LARP_TILED_CB_LOCAL` (on by default): the two CB cascade programs alone keep the whole guard (and so
    /// take tag 10); every other program of [`LOOPS_OPEN`] opens its loops as without it, and
    /// inside [`without_tiled_cb_local`] so do the two. The unspill fallback stays off.
    #[test]
    fn tiled_cb_local_closes_the_two_cb_programs_loops_alone() {
        fn with<R>(on: bool, f: impl FnOnce() -> R) -> R {
            let before = TEST_TILED_CB_LOCAL.replace(Some(on));
            let r = with_tiled_guard(false, f);
            TEST_TILED_CB_LOCAL.set(before);
            r
        }
        let open = || LOOPS_OPEN.iter().map(|&h| loops_open_of(h)).collect::<Vec<_>>();
        let plain = with(false, open);
        with(false, || assert!(TILED_CB.iter().all(|&h| loops_open_of(h) && !tiled_cb_local_changes(h))));
        with(true, || {
            for (i, &h) in LOOPS_OPEN.iter().enumerate() {
                let one = TILED_CB.contains(&h);
                assert_eq!(loops_open_of(h), plain[i] && !one, "{h:016x}");
                assert_eq!(tiled_cb_local_changes(h), one, "{h:016x}");
            }
            // (a program outside the list)
            assert!(!tiled_cb_local_changes(0xd3e5b737ea7cc150));
            let before = crate::ir::TEST_UNSPILL_FALLBACK.replace(None);
            assert_eq!(crate::ir::unspill_fallback(), dilih_core::switch::on("LARP_UNSPILL_FALLBACK"));
            crate::ir::TEST_UNSPILL_FALLBACK.set(before);
            assert_eq!(without_tiled_cb_local(open), plain);
        });
    }

    /// `LARP_TILED_GUARD=whole` also gives parked pairs' codes back (`ir::unspill_fallback`),
    /// as #432's final form does for every program.
    #[test]
    fn tiled_guard_whole_turns_the_unspill_fallback_on() {
        let before = crate::ir::TEST_UNSPILL_FALLBACK.replace(None);
        assert!(with_tiled_guard(true, crate::ir::unspill_fallback));
        crate::ir::TEST_UNSPILL_FALLBACK.set(before);
    }

    /// `LARP_TILED_SHADOWS` (lane pairs by default): larpcity/larp PR #2586's ten (aptenstudio)
    /// and MiscCB, each still in [`STRIPPED_GONE`] (its stripped form keeps its marks should lane
    /// pairs refuse it, or with `LARP_TILED_SHADOWS=0`) and with no [`WHOLE`] rule of its own (a
    /// rule would make it lane pairs whatever the switch says).
    #[test]
    fn tiled_pairs_are_2586s_ten_and_misc_cb() {
        let want: [u64; 11] = [
            0x804b342cb4b9d1e9,
            0x65de113e23fa4fdd,
            0x466ec41d3f9d24c0,
            0x56f3bf2d9388e5a7,
            0x31d703207b51549a,
            0x240cb516c1af0bc3,
            0x1d44a723bdebbf27,
            0xb4b0427232707598,
            0xabd7a22106898c66,
            0xab5455fc6abb804f,
            0xd7db57731ada919b,
        ];
        assert_eq!(TILED_PAIRS.len(), want.len());
        for h in want {
            assert!(TILED_PAIRS.contains(&h), "{h:016x}");
            assert!(STRIPPED_GONE.contains(&h), "{h:016x}");
            assert!(!WHOLE.iter().any(|e| e.0 == h), "{h:016x}");
        }
    }

    /// `LARP_DECAL_WHOLE`: off, no program takes its rule's form first; on, the two decal resolve
    /// programs (both [`Rule::ConsoleBranches`] in [`WHOLE`]) do, and no other program, not even
    /// another of that rule; `LARP_NATIVE_RULES` leaving their rules out leaves this out too.
    #[test]
    fn decal_whole_puts_only_the_decal_resolves_rule_first() {
        let before = TEST_DECAL_WHOLE.replace(Some(false));
        for h in DECAL_RESOLVE {
            assert_eq!(rule_of(h), Some(Rule::ConsoleBranches), "{h:016x}");
            assert!(!console_branches_first_of(h), "{h:016x}");
        }
        TEST_DECAL_WHOLE.set(Some(true));
        for h in DECAL_RESOLVE {
            assert!(console_branches_first_of(h), "{h:016x}");
            with_native_rules(NativeRules::None, || assert!(!console_branches_first_of(h), "{h:016x}"));
            with_native_rules(NativeRules::Only(vec![format!("{h:016x}")]), || {
                assert!(console_branches_first_of(h), "{h:016x}");
            });
        }
        let others = WHOLE.iter().map(|e| e.0).filter(|h| !DECAL_RESOLVE.contains(h));
        for h in others.chain([0, 0x1f1f_bd86_759b_3da2]) {
            assert!(!console_branches_first_of(h), "{h:016x}");
        }
        assert!(WHOLE.iter().any(|e| e.1 == Rule::ConsoleBranches && !DECAL_RESOLVE.contains(&e.0)));
        TEST_DECAL_WHOLE.set(before);
    }

    /// Runs `f` with `LARP_TILED_SHADOWS` on (`on`) or `0` on this thread.
    fn with_tiled_pairs<R>(on: bool, f: impl FnOnce() -> R) -> R {
        let before = TEST_TILED_PAIRS.replace(Some(on));
        let r = f();
        TEST_TILED_PAIRS.set(before);
        r
    }

    /// Lane pairs by default (unset is on); `0`/`off` give the stripped form back.
    #[test]
    fn tiled_shadows_values() {
        assert!(tiled_pairs_of(None));
        assert!(tiled_pairs_of(Some("pairs")));
        assert!(tiled_pairs_of(Some("1")));
        assert!(tiled_pairs_of(Some("")));
        assert!(!tiled_pairs_of(Some("0")));
        assert!(!tiled_pairs_of(Some(" OFF ")));
        assert!(!tiled_pairs_of(Some("stripped")));
    }

    /// On, each of the eleven is lane pairs and not stripped (its key: tag 3 with lane pairs, no
    /// tag 6); off, it has no rule and is stripped with marks (tag 6), as before 1.3-rc4. The
    /// three of them in [`LOOPS_OPEN`] open their loops only when stripped (tag 10 otherwise).
    #[test]
    fn tiled_shadows_on_and_off_differ_for_the_eleven_only() {
        for &h in TILED_PAIRS {
            with_tiled_pairs(true, || {
                assert!(rule_of(h) == Some(Rule::LanePairs), "{h:016x}");
                assert!(!stripped_gone_of(h) && !loops_open_of(h), "{h:016x}");
            });
            with_tiled_pairs(false, || {
                assert!(rule_of(h).is_none(), "{h:016x}");
                assert!(stripped_gone_of(h), "{h:016x}");
            });
        }
        for h in GUARD_ONLY {
            let on = with_tiled_pairs(true, || (rule_of(h).is_none(), stripped_gone_of(h)));
            let off = with_tiled_pairs(false, || (rule_of(h).is_none(), stripped_gone_of(h)));
            assert!(on == off && on == (true, true), "{h:016x}");
        }
    }
}

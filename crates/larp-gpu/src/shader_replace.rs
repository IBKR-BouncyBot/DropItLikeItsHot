//! Compiled shaders in place of the translator's output, chosen by the title
//! program's hash (the binding contract: `shaders/replace/README.md`). For
//! research only: no package has such files, and what they fixed is the
//! translator's own by its rules by hash (`docs/dev/NATIVE-RULES.md`).
//!
//! The folder ([`folder_of`]) is the one `LARP_SHADER_REPLACE=<folder>`
//! names. Unset (or `0`, `off`, `none`) there are no replacements and every
//! shader is the translation's: no folder is looked for, beside the
//! executable or anywhere else, so files an older package left behind are
//! never read. `larp run`, `translate` and `precompile` say which it is in
//! one line at their start ([`open`]) and stop only when a folder that was
//! named cannot be read.
//!
//! The folder holds `<hash>.<stage>.dxil`: the 16 hex digits the layer
//! prints for a program, and `vertex`, `pixel`, `compute` or `mesh`. Only
//! the code is replaced: the translation still runs (or comes from the
//! shader cache, which therefore never holds a replacement) and its
//! [`HostShader`] is kept, its `dxil` swapped for the file's bytes. So a
//! replacement binds a subset of what the translation binds; that is
//! checked against the container's `PSV0` at the program's first use.
//!
//! The folder is read once per process, at [`open`]; every file is checked
//! then and a file that is not a usable container is refused with one
//! line. A refused file, or a replacement whose bindings the host does not
//! declare, leaves the translation in place.
//!
//! Beside a container, `<hash>.<stage>.views` declares the structure views
//! the replacement traces with ray queries ([`View`]): what the translation
//! of a program in `sites::TABLE` declares when its walk is substituted, for
//! a program whose walk is not. [`apply`] adds them to the translation's
//! interface. A view declared with `positions` also has its top level's
//! instance array and the pool of the triangles' positions (`crate::rt`) and
//! the counters (`u252`) bound, for the replacement's position reads. A
//! `heap` line says the replacement also traces structures it picks from the
//! view heap by index, which the layer shows in their slots (`crate::rt`
//! "heap slots").
//!
//! Variants of a program's file, `<hash>.<stage>.<variant>.dxil`, are read in its place where
//! their switch is on (`.atlas`, `.hdr`, `.lamp`, `.leaf`, `.vodka`), and with
//! `LARP_FAST_REPLACE=1` the `.fast` twin of whichever file is chosen ([`Extras`]). With Vignette
//! Off no file of a final composite is taken (the `.hdr` ones apart): the translator's rule takes
//! the vignette out of the title's code ([`left_to_the_rule`]).
//!
//! A program that does not translate has no interface to take. Its
//! replacement comes with `<hash>.<stage>.interface` ([`Interface`]): the
//! interface is made from the console's layout and that file
//! ([`without_translation`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use larp_shader::emit::sites::{RTAS_VIEWS, SLOT_RT_COUNTS, SLOT_RTAS, USER_RTAS, is_rtas_slot};
use larp_shader::emit::{
    HostShader, ROOT_CBV_SPACE, SAMPLER_SPACE, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES, StaticSampler, USER_DATA_SPACE,
    USER_GROUP_BASE, UserData,
};
use larp_shader::{Container, DxilProgram, FourCC, HwStage, NativeProgram, ResourceType, RootType, ShaderKind};

mod native;
pub use native::counts as native_counts;
pub(crate) use native::{bound as native_bound, frame as native_frame, live_on as native_live, pair as native_pair, twins as native_twins};

/// The stages a replacement can be for, as the layer names them.
const STAGES: [(&str, ShaderKind); 4] = [
    ("vertex", ShaderKind::Vertex),
    ("pixel", ShaderKind::Pixel),
    ("compute", ShaderKind::Compute),
    ("mesh", ShaderKind::Mesh),
];

/// The layer's name of a translated program's stage.
pub fn stage_name(stage: HwStage) -> Option<&'static str> {
    match stage {
        HwStage::Vs => Some("vertex"),
        HwStage::Ps => Some("pixel"),
        HwStage::Cs => Some("compute"),
        HwStage::Ms => Some("mesh"),
        _ => None,
    }
}

/// A resource bound by register, as `PSV0` lists it.
#[derive(Debug, Clone, Copy)]
struct Binding {
    /// PSV resource type: 1 sampler, 2 CBV, 3 to 5 SRV (typed, raw,
    /// structured), 6 to 9 UAV (the same, and structured with a counter).
    kind: u32,
    space: u32,
    lower: u32,
    upper: u32,
    /// Whether the resource is a `RaytracingAccelerationStructure` (DXIL
    /// resource kind 16, in the records of `PSV0` version 1 and later; a raw
    /// SRV by its type).
    structure: bool,
}

/// DXIL's resource kind of a `RaytracingAccelerationStructure`.
const KIND_STRUCTURE: u32 = 16;

/// A structure view a replacement declares: the host top level bound at
/// `t<SLOT_RTAS + k> space1` is the one the title's view names that begins
/// at dword `dword` of the descriptor table at root parameter `slot`, as the
/// translation of a substituted walk declares it (`emit::sites`: root SRV
/// `SLOT_RTAS + k` and a user-data dword of kind `USER_RTAS + k` naming the
/// table and dword, which the shader does not read).
///
/// With `positions` (the word after the dword): also the root UAVs
/// `u<SLOT_INSTANCES + k> space1`, the instance array of that top level,
/// `u<SLOT_POOL> space1`, the pool of the bottom levels' copies of their
/// triangles' positions, and `u<SLOT_RT_COUNTS> space1`, the counters the
/// replacement adds to (`crate::rt::POSITION_COUNTS_AT`), all read only but
/// the counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct View {
    k: u8,
    slot: u8,
    dword: u32,
    positions: bool,
}

impl std::fmt::Display for Binding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (class, what) = match self.kind {
            4 if self.structure => ('t', "ray-tracing structure"),
            1 => ('s', "sampler"),
            2 => ('b', "constant buffer"),
            3 => ('t', "typed SRV"),
            4 => ('t', "raw SRV"),
            5 => ('t', "structured SRV"),
            6 => ('u', "typed UAV"),
            7 => ('u', "raw UAV"),
            8 => ('u', "structured UAV"),
            9 => ('u', "structured UAV with a counter"),
            _ => ('?', "resource of unknown type"),
        };
        write!(f, "{what} {class}{}", self.lower)?;
        if self.upper != self.lower {
            write!(f, "..{}", self.upper)?;
        }
        write!(f, " space{}", self.space)
    }
}

/// A usable file of the folder.
struct File {
    path: PathBuf,
    /// The container, its digest set if the file's did not match.
    bytes: Vec<u8>,
    /// Whether the file's digest was wrong (zero: compiled without
    /// validation) and was set.
    digest_set: bool,
    bindings: Vec<Binding>,
    /// The structure views its `.views` file declares (none without one).
    views: Vec<View>,
    /// Its `.views` file has a `heap` line: it picks structures from the view heap.
    heap: bool,
    /// Its `.interface` file, for a program that does not translate.
    interface: Option<Interface>,
    /// Same program and interface compiled for the 2M-slot descriptor heap.
    wide: Option<Box<File>>,
}

/// The usable files of the folder, or why the folder was not read.
static FOLDER: OnceLock<Result<HashMap<(String, &'static str), File>, String>> = OnceLock::new();

/// Whether a usable file of the folder reads the copies of positions ([`reads_positions`], its
/// wide variant too): set by [`open`]; true until then, so that nothing is left out of a
/// process that never read the folder.
static POSITIONS_READ: AtomicBool = AtomicBool::new(true);

/// Whether a replacement in use may read the copies of positions (`crate::rt`'s pool, which
/// only a replacement whose `.views` declares `positions` is bound): `LARP_RT_REHYDRATE_SLIM`
/// leaves the copies out when none does. True before [`open`] has read the folder.
pub(crate) fn positions_read() -> bool {
    POSITIONS_READ.load(Relaxed)
}

/// Programs replaced; files refused (when the folder was read, or at a
/// program's first use); files whose program does not translate.
static REPLACED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);
static UNTRANSLATED: AtomicU64 = AtomicU64::new(0);
/// Programs replaced without a translation (an interface from the layout and the file).
static WITHOUT: AtomicU64 = AtomicU64::new(0);

/// The programs whose replacement in use picks structures from the view heap, by hash.
static HEAP: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// What `<hash>.<stage>.interface` declares, one per line (`#` begins a comment):
/// - `user <index> group-base`: user-data dword `index` is the number of the first thread
///   group in x (`USER_GROUP_BASE`), which a dispatch in parts sets;
/// - `strides`: the root SRV `t<SLOT_STRIDES> space1`, the stride table of the view heap's
///   buffer views, which also has those views made ready for the dispatch;
/// - `sampler <n> <w0> <w1> <w2> <w3> [compare]`: the immediate sampler `s<n> space0`, the
///   console's four sampler words in hex (a comparison sampler with `compare`), `n` from 0
///   without gaps.
///
/// The rest of the interface is the console layout's (see [`without_translation`]).
#[derive(Debug, Clone, Default)]
struct Interface {
    group_base: Option<u32>,
    strides: bool,
    samplers: Vec<([u32; 4], bool)>,
}

/// The 6.10 variants of the replacements (`crate::posfetch`, `LARP_RT_POSITION_FETCH=1`): the
/// usable files of [`variants_folder`], read at [`open`] with the switch. Used in place of the
/// folder's own while position fetch is on.
static VARIANTS: OnceLock<HashMap<(String, &'static str), File>> = OnceLock::new();

/// The usable file for program `hash` of `stage`: its 6.10 variant while position fetch is
/// on and there is one, else the folder's.
fn file(hash: &str, stage: &str) -> Option<&'static File> {
    let key = (hash.to_owned(), STAGES.iter().find(|s| s.0 == stage)?.0);
    let variant = crate::posfetch::on().then(|| VARIANTS.get().and_then(|v| v.get(&key))).flatten();
    let file = variant.or_else(|| files().get(&key))?;
    // The wide (2,097,152-view) heap takes the variant built for it, or none.
    if larp_shader::emit::view_heap_limit() == (1 << 21) - 1 {
        return file.wide.as_deref();
    }
    Some(file)
}

/// Reads the folder `LARP_SHADER_REPLACE` names, once, and says in one line whether
/// replacements are on and from where. Called at the start of `larp run`, `translate`
/// and `precompile`, before any program is translated. No folder named is no replacements,
/// not an error; each stops on the error of a named folder that cannot be read. With
/// `LARP_RT_POSITION_FETCH=1`, also the 6.10 variants' folder ([`variants`]).
pub fn open() -> Result<(), String> {
    FOLDER
        .get_or_init(|| {
            native_rules_line();
            let Some(dir) = folder() else {
                tracing::info!("shader replacements: off (LARP_SHADER_REPLACE names no folder), every shader is the translation's");
                return Ok(HashMap::new());
            };
            read(&dir).inspect(|files| {
                tracing::info!(
                    folder = %dir.display(),
                    files = files.len(),
                    "shader replacements: on, from the folder LARP_SHADER_REPLACE names (research only)"
                );
            })
        })
        .as_ref()
        .map(|files| {
            let reads = |f: &File| reads_positions(f) || f.wide.as_deref().is_some_and(reads_positions);
            POSITIONS_READ.store(files.values().any(reads), Relaxed);
        })
        .map_err(Clone::clone)?;
    if crate::posfetch::asked() {
        VARIANTS.get_or_init(variants);
    }
    if native::asked() && let Some(dir) = folder() {
        native::open(&dir);
    }
    Ok(())
}

/// The translator's rules by hash, which do what replacements did (`LARP_NATIVE_RULES`,
/// `larp_shader::emit::native_rules`): which programs take theirs, in one line beside the
/// replacements' (the translator has no log of its own).
fn native_rules_line() {
    use larp_shader::emit::NativeRules;
    let (rules, refused) = larp_shader::emit::native_rules();
    if !refused.is_empty() {
        tracing::warn!(?refused, "LARP_NATIVE_RULES: not hash prefixes (1 to 16 hex digits), left out");
    }
    match rules {
        NativeRules::All => tracing::info!("native rules: all (LARP_NATIVE_RULES unset or all)"),
        NativeRules::None => tracing::info!("native rules: none (LARP_NATIVE_RULES), every program is the plain translation"),
        NativeRules::Only(prefixes) => tracing::info!(?prefixes, "native rules: only for these programs (LARP_NATIVE_RULES)"),
    }
    if larp_shader::emit::native_fast() {
        tracing::info!("native fast: on (LARP_NATIVE_FAST=1): the ray-tracing programs of the sites table keep their fused multiply-adds");
    }
    match larp_shader::emit::native_speed() {
        larp_shader::emit::NativeSpeed::Exact => tracing::info!("native speed: exact (LARP_NATIVE_SPEED=exact): the speed rules that leave every result as it is"),
        larp_shader::emit::NativeSpeed::All => tracing::info!("native speed: all (LARP_NATIVE_SPEED=all): every speed rule, those that change results too"),
        larp_shader::emit::NativeSpeed::Off => tracing::info!("native speed: off (LARP_NATIVE_SPEED unset or 0): no speed rule"),
    }
}

/// The 6.10 variants' folder: the folder's name with `-610` (the build's
/// `target\shader-replace-610`, from `LARP_SHADERS_610_DIR`).
fn variants_folder(dir: &Path) -> PathBuf {
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    dir.with_file_name(format!("{name}-610"))
}

/// The 6.10 variants, and whether every replacement that reads the copies of positions has
/// one (`crate::posfetch::set_covered`: only then are the copies left out).
fn variants() -> HashMap<(String, &'static str), File> {
    let found = folder().ok_or_else(|| "LARP_SHADER_REPLACE names no folder".to_owned()).and_then(|d| read(&variants_folder(&d)));
    let variants = found.unwrap_or_else(|why| {
        tracing::warn!("shader replacements: no 6.10 variants for position fetch ({why}); build with LARP_SHADERS_610_DIR");
        HashMap::new()
    });
    let mut missing: Vec<&str> =
        files().iter().filter(|(k, f)| reads_positions(f) && !variants.contains_key(*k)).map(|(k, _)| k.0.as_str()).collect();
    missing.sort_unstable();
    crate::posfetch::set_covered(missing.is_empty());
    tracing::info!(
        variants = variants.len(),
        missing = ?missing,
        "shader replacements: 6.10 variants for position fetch (LARP_RT_POSITION_FETCH=1); with any that reads the copies of \
         positions missing, the copies are kept"
    );
    variants
}

/// The usable files, read by [`open`] at the start.
fn files() -> &'static HashMap<(String, &'static str), File> {
    FOLDER.get().and_then(|f| f.as_ref().ok()).expect("shader_replace::open succeeded at the start")
}

/// A digest of every usable replacement (the folder's and, with position fetch on, the 6.10
/// variants'): each program's bytes, bindings, `.views` and `.interface`, and its wide-heap
/// form. For the pipelines' warm manifest (`pipeline::manifest`), whose blob names follow from
/// the replaced programs.
pub(crate) fn identity() -> [u8; 32] {
    static IDENTITY: OnceLock<[u8; 32]> = OnceLock::new();
    *IDENTITY.get_or_init(|| {
        fn file_into(hash: &mut blake3::Hasher, file: &File) {
            hash.update(&(file.bytes.len() as u64).to_le_bytes());
            hash.update(&file.bytes);
            hash.update(format!("{} {:?} {:?} {} {:?}", file.digest_set, file.bindings, file.views, file.heap, file.interface).as_bytes());
            match &file.wide {
                Some(wide) => {
                    hash.update(&[1]);
                    file_into(hash, wide);
                }
                None => {
                    hash.update(&[0]);
                }
            }
        }
        fn set_into(hash: &mut blake3::Hasher, set: &HashMap<(String, &'static str), File>) {
            let mut keys: Vec<&(String, &'static str)> = set.keys().collect();
            keys.sort_unstable();
            hash.update(&(keys.len() as u64).to_le_bytes());
            for key in keys {
                hash.update(&(key.0.len() as u64).to_le_bytes());
                hash.update(key.0.as_bytes());
                hash.update(key.1.as_bytes());
                file_into(hash, &set[key]);
            }
        }
        let mut hash = blake3::Hasher::new();
        match FOLDER.get() {
            Some(Ok(files)) => set_into(&mut hash, files),
            _ => {
                hash.update(b"no shader replacements");
            }
        }
        match VARIANTS.get().filter(|_| crate::posfetch::on()) {
            Some(variants) => {
                hash.update(b"position fetch variants");
                set_into(&mut hash, variants);
            }
            None => {
                hash.update(b"no variants");
            }
        }
        // (nothing with `LARP_NATIVE_DRAWS` off: the digest is then what it was)
        for (key, native) in native::all() {
            hash.update(b"native");
            hash.update(key.0.as_bytes());
            hash.update(key.1.as_bytes());
            file_into(&mut hash, &native.file);
        }
        *hash.finalize().as_bytes()
    })
}

/// Active replacements that cannot be used with the wide descriptor heap
/// (the 6.10 variants counted too while position fetch is on).
pub(super) fn missing_wide_variants() -> usize {
    let missing = |files: &HashMap<(String, &'static str), File>| files.values().filter(|f| f.wide.is_none()).count();
    let folder = FOLDER.get().and_then(|folder| folder.as_ref().ok()).map_or(0, missing);
    // (a native program has no wide form)
    folder + if crate::posfetch::on() { VARIANTS.get().map_or(0, missing) } else { 0 } + native::all().len()
}

/// The replacements' folder: the one `LARP_SHADER_REPLACE` names.
fn folder() -> Option<PathBuf> {
    folder_of(dilih_core::env::var_os("LARP_SHADER_REPLACE").as_deref())
}

/// Whether this run has the HDR tone mapping's replacement files (`<hash>.<stage>.hdr.dxil`,
/// `crate::tonemap::available`): only in the folder `LARP_SHADER_REPLACE` names. With none named
/// nothing is looked for and the answer is no (a package has no such files: the tone mapper comes
/// back as translator rules in a later version). Decided once.
pub(crate) fn tone_mapping_files() -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(|| folder().is_some_and(|dir| has_tone_mapping_files(&dir)))
}

/// Whether the folder `dir` holds a tone mapping replacement ([`tone_mapping_files`]).
fn has_tone_mapping_files(dir: &Path) -> bool {
    std::fs::read_dir(dir).into_iter().flatten().flatten().any(|e| {
        e.file_name().to_str().is_some_and(|n| n.ends_with(".hdr.dxil") || n.ends_with(".hdr.fast.dxil")) && e.path().is_file()
    })
}

/// [`folder`] for the switch's value: none unset, empty, or at `0`, `off`, `none` (trimmed).
/// No folder is looked for where none is named: a `shader-replace` beside the executable
/// (what packages had until the rules by hash took their place) is not read.
fn folder_of(value: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let value = value?;
    let off = value.to_str().is_some_and(|v| matches!(v.trim(), "" | "0" | "off" | "none"));
    (!off).then(|| PathBuf::from(value))
}

fn read(dir: &Path) -> Result<HashMap<(String, &'static str), File>, String> {
    let mut files = HashMap::new();
    let mut refused = 0u64;
    let entries = std::fs::read_dir(dir)
        .map_err(|e| format!("the replacement shaders' folder {} cannot be read: {e}", dir.display()))?;
    // (the native programs and their `.reads` are `native`'s, read with `LARP_NATIVE_DRAWS`)
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_file() && !native::is_file(p)).collect();
    paths.sort();
    let (declarations, paths): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.into_iter().partition(|p| p.extension().is_some_and(|e| e == "views"));
    let (interfaces, paths): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.into_iter().partition(|p| p.extension().is_some_and(|e| e == "interface"));
    // `<hash>.<stage>.hdr.dxil`: the HDR tone mapping's replacement of the
    // program (`crate::tonemap`), in place of its plain one where tone
    // mapping is on for the run, else not read at all (sorted after the
    // plain one: it takes its place).
    let tonemap = crate::tonemap::wanted();
    // `<hash>.<stage>.atlas.dxil`: the replacement with the ray-traced local shadows' atlas in the
    // layout `LARP_SHADOW_ATLAS_LAYOUT=1` gives every writer of it (`larp_shader` `by_hash`), in
    // place of the plain one where the switch is on, else not read (sorted before the plain one,
    // which then leaves it in place).
    let atlas = larp_shader::emit::shadow_atlas_layout();
    // Vignette Off (`LARP_NO_VIGNETTE`, settings.ini's `vignette = off`) is the translator's: its rules
    // take the vignette out of the title's own code (`larp_shader` `by_hash/no_vignette.rs`, `postfx`),
    // and a replacement file would put its own copy of the program, vignette and all, in their place.
    // So with it a composite's file is not taken and the program is translated ([`left_to_the_rule`]).
    // The `.novig` files of older packages are never read: the one there was left out only the radial
    // block and kept the darkening, so Vignette Off changed nothing visible where it was taken.
    let vignette_rule = larp_shader::emit::vignette() != larp_shader::emit::Vignette::Game;
    // On by default since 1.3 RC3 (#257: a tester's game drew the PQ output with the rebuilt program, so
    // without it no tone mapper engaged); `LARP_HDR_PQ_REBUILD=0` leaves the copy out.
    let pq_rebuild = dilih_core::switch::on("LARP_HDR_PQ_REBUILD");
    // `<hash>.<stage>.lamp.dxil` (`LARP_LAMP_SHADOW_FIX`) and `<hash>.<stage>.leaf.dxil`
    // (`LARP_SUN_LEAF_ALPHA`): zeldapkmn/larp-RT's fixes of the ray-traced lamp shadows and of the
    // sun's shadows through see-through surfaces, on since 1.4 (`=0` turns each off), in place of the
    // plain (or `.atlas`) one where the switch is on, else not read (sorted after both, each takes
    // their place). The `.lamp` ones are made from the `.atlas` ones and read the atlas in its
    // layout: read only with that layout on.
    let lamp_switch = dilih_core::switch::on("LARP_LAMP_SHADOW_FIX");
    let (lamp, leaf) = port_variants(lamp_switch, dilih_core::switch::on("LARP_SUN_LEAF_ALPHA"), atlas);
    if !lamp && lamp_switch {
        tracing::info!("shader replacement: the lamp shadow fix (LARP_LAMP_SHADOW_FIX) needs the shadow atlas layout (LARP_SHADOW_ATLAS_LAYOUT=0 is set): left out");
    }
    // `<hash>.<stage>.vodka.dxil` (`LARP_VODKA_SHADERS`, on since 1.4.1, `=0` turns it off) and
    // the `.fast` twins (`LARP_FAST_REPLACE=1`, off by default): [`extra_choice`].
    let extras = Extras {
        vodka: vodka_on(dilih_core::env::var_os("LARP_VODKA_SHADERS").as_deref()),
        fast: dilih_core::switch::on("LARP_FAST_REPLACE"),
    };
    let (twins, paths): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|p| is_fast_twin(p));
    let mut fast_taken = 0u64;
    for path in paths {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let hdr = name.ends_with(".hdr.dxil");
        if hdr && !tonemap {
            continue;
        }
        if !rebuilt_pq_taken(name, pq_rebuild) {
            tracing::info!(
                file = %path.display(),
                "shader replacement: the rebuilt PQ output's HDR tone mapping left out (LARP_HDR_PQ_REBUILD=0)"
            );
            continue;
        }
        if hdr && REBUILT_PQ_OUTPUT.iter().any(|h| name.starts_with(h)) {
            tracing::info!(
                file = %path.display(),
                "shader replacement: the rebuilt PQ output's HDR tone mapping taken: the game's highlight shoulder is skipped after RenoDRT (LARP_HDR_PQ_REBUILD, on by default)"
            );
        }
        let variant = name.ends_with(".atlas.dxil");
        if variant && !atlas {
            continue;
        }
        if name.ends_with(".novig.dxil") {
            continue;
        }
        if left_to_the_rule(name, vignette_rule) {
            tracing::info!(
                file = %path.display(),
                "shader replacement: not taken, Vignette Off translates the program (LARP_NO_VIGNETTE, settings.ini's vignette)"
            );
            continue;
        }
        let lamp_fix = name.ends_with(".lamp.dxil");
        if lamp_fix && !lamp {
            continue;
        }
        let leaf_alpha = name.ends_with(".leaf.dxil");
        if leaf_alpha && !leaf {
            continue;
        }
        let vodka = name.ends_with(".vodka.dxil");
        let Some(path) = extra_choice(&path, &twins, extras) else {
            continue;
        };
        let fast = is_fast_twin(&path);
        match load(&path) {
            Ok((key, file)) => {
                if vodka {
                    tracing::info!(file = %path.display(), "shader replacement: VODKA's (LARP_VODKA_SHADERS, on by default (=0 turns it off), skuza-oss/vodka)");
                }
                fast_taken += u64::from(fast);
                if hdr {
                    tracing::info!(file = %path.display(), "shader replacement: the HDR tone mapping's (crate::tonemap)");
                }
                if variant {
                    tracing::info!(file = %path.display(), "shader replacement: the shadow atlas layout's (LARP_SHADOW_ATLAS_LAYOUT=1)");
                }
                if lamp_fix {
                    tracing::info!(file = %path.display(), "shader replacement: the lamp shadow fix's (LARP_LAMP_SHADOW_FIX, zeldapkmn/larp-RT)");
                }
                if leaf_alpha {
                    tracing::info!(file = %path.display(), "shader replacement: the sun shadows' alpha test's (LARP_SUN_LEAF_ALPHA, zeldapkmn/larp-RT)");
                }
                if takes_place(variant || lamp_fix || leaf_alpha || vodka, atlas, files.contains_key(&key)) {
                    files.insert(key, file);
                }
            }
            Err(why) => {
                refused += 1;
                tracing::warn!(file = %path.display(), "shader replacement refused: {why}; the translation is used");
            }
        }
    }
    if extras.fast {
        tracing::info!(
            taken = fast_taken,
            "shader replacements: the `.fast` twins (LARP_FAST_REPLACE=1: compiled without `precise`) taken in place \
             of their programs' files"
        );
    }
    for path in declarations {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let declared = key(name, ".views").ok_or_else(|| {
            "not named <16 lower-case hex digits>.<vertex|pixel|compute|mesh>.views".to_owned()
        });
        let declared = declared.and_then(|(hash, stage, _)| {
            let key = (hash, stage);
            if !files.contains_key(&key) {
                return Err(format!(
                    "a declaration of structure views with no usable {}.{}.dxil beside it",
                    key.0, key.1
                ));
            }
            let views = views(&path);
            match views {
                Ok((views, heap)) => {
                    let file = files.get_mut(&key).expect("checked above");
                    file.views = views;
                    file.heap = heap;
                    Ok(())
                }
                Err(why) => {
                    // The container was written to trace these views: without them it is not used.
                    let name = files.remove(&key).map(|f| f.path.display().to_string()).unwrap_or_default();
                    Err(format!("{why}; the replacement {name} beside it is not used"))
                }
            }
        });
        if let Err(why) = declared {
            refused += 1;
            tracing::warn!(file = %path.display(), "shader replacement refused: {why}; the translation is used");
        }
    }
    for path in interfaces {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let declared = key(name, ".interface")
            .ok_or_else(|| "not named <16 lower-case hex digits>.<vertex|pixel|compute|mesh>.interface".to_owned())
            .and_then(|(hash, stage, _)| {
                let key = (hash, stage);
                if !files.contains_key(&key) {
                    return Err(format!("an interface with no usable {}.{}.dxil beside it", key.0, key.1));
                }
                let interface = read_interface(&path)?;
                files.get_mut(&key).expect("checked above").interface = Some(interface);
                Ok(())
            });
        if let Err(why) = declared {
            refused += 1;
            tracing::warn!(file = %path.display(), "shader replacement interface refused: {why}");
        }
    }
    // A wide variant inherits the portable file's interface and structure views.
    // Only installed replacements qualify, so removing one also removes its variant.
    for file in files.values_mut() {
        let path = dir.join("heap-2097152").join(file.path.file_name().expect("loaded from the folder"));
        if path.is_file() {
            match load(&path) {
                Ok((_, mut wide)) => {
                    wide.views.clone_from(&file.views);
                    wide.interface.clone_from(&file.interface);
                    wide.heap = file.heap;
                    file.wide = Some(Box::new(wide));
                }
                Err(why) => {
                    refused += 1;
                    tracing::warn!(file = %path.display(), "wide shader replacement refused: {why}");
                }
            }
        }
    }
    #[cfg(feature = "diagnostics")]
    counted_variants(dir, &mut files, &mut refused);
    REFUSED.fetch_add(refused, Relaxed);
    tracing::info!(
        folder = %dir.display(),
        usable = files.len(),
        with_structure_views = files.values().filter(|f| !f.views.is_empty()).count(),
        with_interface = files.values().filter(|f| f.interface.is_some()).count(),
        refused,
        "shader replacements: folder read"
    );
    Ok(files)
}

/// Diagnostics builds: a replacement compiled with its ray-tracing position counters
/// (`rt-counts\<name>`, the build's `-DLARP_RT_COUNTS=1` variant, larpcity/larp 5ea84561e) takes
/// the place of the plain one, which has no counters' atomics; its wide form likewise from
/// `rt-counts\heap-2097152\`. Where a variant is missing the plain file stays (its counts read 0).
#[cfg(feature = "diagnostics")]
fn counted_variants(dir: &Path, files: &mut HashMap<(String, &'static str), File>, refused: &mut u64) {
    let counted = dir.join("rt-counts");
    if !counted.is_dir() {
        return;
    }
    let mut taken = 0u64;
    for file in files.values_mut() {
        let Some(name) = file.path.file_name().map(std::ffi::OsStr::to_owned) else {
            continue;
        };
        let path = counted.join(&name);
        if !path.is_file() {
            continue;
        }
        match load(&path) {
            Ok((_, with)) => {
                file.path = with.path;
                file.bytes = with.bytes;
                file.digest_set = with.digest_set;
                file.bindings = with.bindings;
                taken += 1;
            }
            Err(why) => {
                *refused += 1;
                tracing::warn!(file = %path.display(), "shader replacement with counters refused: {why}; the plain one is used");
                continue;
            }
        }
        let wide_path = counted.join("heap-2097152").join(&name);
        if let Some(wide) = file.wide.as_mut()
            && wide_path.is_file()
        {
            match load(&wide_path) {
                Ok((_, with)) => {
                    wide.path = with.path;
                    wide.bytes = with.bytes;
                    wide.digest_set = with.digest_set;
                    wide.bindings = with.bindings;
                }
                Err(why) => {
                    *refused += 1;
                    tracing::warn!(file = %wide_path.display(), "wide shader replacement with counters refused: {why}");
                }
            }
        }
    }
    tracing::info!(taken, "shader replacements: the ray-tracing counters' variants taken (diagnostics build)");
}

/// The (hash, stage name, stage) a file of the folder is for, by its name:
/// `<16 lower-case hex digits>.<stage><suffix>`.
fn key(name: &str, suffix: &str) -> Option<(String, &'static str, ShaderKind)> {
    name.strip_suffix(suffix)
        .and_then(|stem| stem.split_once('.'))
        .filter(|(hash, _)| hash.len() == 16 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        .and_then(|(hash, stage)| STAGES.iter().find(|s| s.0 == stage).map(|s| (hash.to_owned(), s.0, s.1)))
}

/// The structure views a `.views` file declares: one per line, `<k> <root
/// parameter> <dword>` (decimal; `#` begins a comment), `k` below
/// `RTAS_VIEWS` and each at most once, the dword a multiple of 8 (a view
/// descriptor is 32 bytes), optionally followed by the word `positions`
/// ([`View`]); and a line `heap` for a replacement that also picks
/// structures from the view heap. Whether it has that line.
fn views(path: &Path) -> Result<(Vec<View>, bool), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("unreadable: {e}"))?;
    let mut views: Vec<View> = Vec::new();
    let mut heap = false;
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        if line == "heap" {
            heap = true;
            continue;
        }
        let bad =
            |what: &str| format!("line {}: {what} (a line is `<k> <root parameter> <dword>` [positions])", n + 1);
        let mut words: Vec<&str> = line.split_whitespace().collect();
        let positions = words.len() == 4 && words[3] == "positions";
        if positions {
            words.pop();
        }
        let words: Vec<u32> = words
            .into_iter()
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|_| bad("not three decimal numbers"))?;
        let &[k, slot, dword] = words.as_slice() else {
            return Err(bad("not three numbers"));
        };
        if k >= u32::from(RTAS_VIEWS) {
            return Err(bad(&format!("structure view {k}: there are {RTAS_VIEWS} (t{SLOT_RTAS}..)")));
        }
        let slot = u8::try_from(slot).map_err(|_| bad(&format!("root parameter {slot}")))?;
        if dword % 8 != 0 {
            return Err(bad(&format!("dword {dword} is not the start of a descriptor (a multiple of 8)")));
        }
        if views.iter().any(|v| u32::from(v.k) == k) {
            return Err(bad(&format!("structure view {k} declared twice")));
        }
        views.push(View { k: k as u8, slot, dword, positions });
    }
    if views.is_empty() {
        return Err("it declares no structure view".to_owned());
    }
    Ok((views, heap))
}

/// What an `.interface` file declares ([`Interface`]).
fn read_interface(path: &Path) -> Result<Interface, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("unreadable: {e}"))?;
    let mut f = Interface::default();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        let bad = |what: &str| format!("line {}: {what}", n + 1);
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["user", index, "group-base"] => {
                let index = index.parse().map_err(|_| bad("not a decimal user-data dword"))?;
                if f.group_base.replace(index).is_some() {
                    return Err(bad("the group base declared twice"));
                }
            }
            ["strides"] => f.strides = true,
            ["sampler", at, w @ ..] if (4..=5).contains(&w.len()) => {
                let at: usize = at.parse().map_err(|_| bad("not a decimal sampler number"))?;
                if at != f.samplers.len() {
                    return Err(bad(&format!("sampler {at} where s{} comes next", f.samplers.len())));
                }
                let compare = match w.get(4) {
                    None => false,
                    Some(&"compare") => true,
                    Some(_) => return Err(bad("the word after the sampler's four is not `compare`")),
                };
                let mut words = [0u32; 4];
                for (k, word) in w[..4].iter().enumerate() {
                    words[k] = u32::from_str_radix(word.trim_start_matches("0x"), 16)
                        .map_err(|_| bad("a sampler word that is not hex"))?;
                }
                f.samplers.push((words, compare));
            }
            _ => {
                return Err(bad(
                    "not `user <index> group-base`, `strides` or `sampler <n> <four hex words> [compare]`",
                ));
            }
        }
    }
    Ok(f)
}

/// Whether the `.lamp` and the `.leaf` replacements are read, from `LARP_LAMP_SHADOW_FIX` and
/// `LARP_SUN_LEAF_ALPHA` (each on since 1.4: unset is on, `0` turns it off) and whether the shadow
/// atlas layout is on (`atlas`), which the `.lamp` ones need.
fn port_variants(lamp: bool, leaf: bool, atlas: bool) -> (bool, bool) {
    (lamp && atlas, leaf)
}

/// Whether the replacement file `name` is left out because Vignette Off is the translator's rule
/// (`vignette_rule`: `larp_shader::emit::vignette` is not the title's): a file of one of the title's
/// final composites, the programs that draw the vignette (`crate::postfx::is_composite`), unless it is
/// the HDR tone mapping's (`.hdr`, read only with a tone mapper on, which has its own vignette
/// strength, `hdr_vignette`). A replacement is a copy of the whole program, so one taken would draw
/// the vignette whatever the setting says.
fn left_to_the_rule(name: &str, vignette_rule: bool) -> bool {
    vignette_rule
        && !name.ends_with(".hdr.dxil")
        && !name.ends_with(".hdr.fast.dxil")
        && file_key(name).is_some_and(|(hash, stage, _)| crate::postfx::is_composite(stage, &hash))
}

/// `LARP_VODKA_SHADERS`' value (on since 1.4.1; `0` or `off` turns it off).
fn vodka_on(value: Option<&std::ffi::OsStr>) -> bool {
    larp_core::switch::value_on_by_default("LARP_VODKA_SHADERS", value)
}

/// The two sets of extra files [`read`] takes with their switches:
/// - `vodka`, `LARP_VODKA_SHADERS` (on since 1.4.1; `=0` or `=off` turns it off, [`vodka_on`]):
///   `<hash>.<stage>.vodka.dxil`, VODKA's own replacements
///   (skuza-oss/vodka; the local shaders' `replace-vodka`). Mostly for programs with no
///   replacement of ours: such a file is the program's replacement alone. Sorted after the plain
///   file and the `.lamp`/`.leaf` ones, it would take their place where there is one. Off, the
///   files are not read at all, and the replacements read are 1.4's.
/// - `fast`, `LARP_FAST_REPLACE=1` (off by default): the `.fast` twin of a file (`<name>.fast.dxil` beside
///   `<name>.dxil`: the same source without `precise`, the local shaders' `replace-fast`) is
///   read in that file's place. It goes with whichever file the other switches choose: a
///   `.lamp`, `.leaf` or `.atlas` file has its own twin (`<hash>.compute.lamp.fast.dxil`), and a
///   file without a twin is read as it is. Off, the twins are not read at all.
#[derive(Debug, Clone, Copy, Default)]
struct Extras {
    vodka: bool,
    fast: bool,
}

/// Whether `path` names a `.fast` twin ([`Extras`]).
fn is_fast_twin(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(".fast.dxil"))
}

/// The file [`read`] loads for the folder's file `path` (not itself a twin), after the other
/// switches took it: `None` for a `.vodka` file with `LARP_VODKA_SHADERS` off; its `.fast` twin
/// where `LARP_FAST_REPLACE` is on and the folder has one (`twins`); else `path` ([`Extras`]).
fn extra_choice(path: &Path, twins: &[PathBuf], extras: Extras) -> Option<PathBuf> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    if name.ends_with(".vodka.dxil") && !extras.vodka {
        return None;
    }
    let twin = name.strip_suffix(".dxil").map(|stem| path.with_file_name(format!("{stem}.fast.dxil")));
    Some(twin.filter(|t| extras.fast && twins.contains(t)).unwrap_or_else(|| path.to_owned()))
}

/// Whether a file read for program `key` takes the place of the one read before it: a variant
/// always (it is read after the file it replaces, or there is none: a `.vodka` file for a
/// program without a replacement of ours), a plain file unless the `.atlas` variant was read
/// first with the layout on.
fn takes_place(variant: bool, atlas: bool, read_before: bool) -> bool {
    variant || !(atlas && read_before)
}

/// The (hash, stage name, stage) of a replacement file `<hash>.<stage>[.<variant>][.fast].dxil`.
fn file_key(name: &str) -> Option<(String, &'static str, ShaderKind)> {
    let plain = name.strip_suffix(".fast.dxil").map(|stem| format!("{stem}.dxil"));
    let name = plain.as_deref().unwrap_or(name);
    [".hdr.dxil", ".atlas.dxil", ".novig.dxil", ".lamp.dxil", ".leaf.dxil", ".vodka.dxil", ".dxil"]
        .iter()
        .find_map(|v| key(name, v))
        .or_else(|| native::key(name))
}

/// The game's PQ output (`PS_BlitHDRACES`, the HDR10 encode with the game's own highlight shoulder)
/// under the hashes of a rebuild of the program hdr-larp's replacement was written for
/// (`6c948c6e56430fb7.pixel.hdr.hlsl`, the local shaders' `replace-hdr`). larp-frontier's 2026.12.09
/// RC7 found its build drew the PQ output with `76cf21306691cd0c`, the same program built again
/// (checked there against its disassembly: the same table, constants, transfer modes and dither), so
/// the replacement never loaded and the game's shoulder ran after RenoDRT: HDR with a tone mapper
/// looked like the game's default. Its fix ships the same source under the new hash too; here that
/// copy sits in `replace-hdr` beside the first (`76cf21306691cd0c.pixel.hdr.hlsl`), read only where
/// HDR tone mapping is on for the run, as every `.hdr` replacement, and then only with
/// `LARP_HDR_PQ_REBUILD` (on by default since 1.3 RC3: a tester confirmed RenoDRT engages with it, #257; `=0` leaves it out). The
/// log's "shader replaced" line with `76cf21306691cd0c` shows it in use.
const REBUILT_PQ_OUTPUT: [&str; 1] = ["76cf21306691cd0c."];

/// Whether the replacement file `name` is read: anything but a [`REBUILT_PQ_OUTPUT`] HDR
/// replacement, and that only where `LARP_HDR_PQ_REBUILD` is on (`switch`, the default).
fn rebuilt_pq_taken(name: &str, switch: bool) -> bool {
    switch || !(name.ends_with(".hdr.dxil") && REBUILT_PQ_OUTPUT.iter().any(|h| name.starts_with(h)))
}

/// A file of the folder: its key (hash, stage) and contents, or why it is
/// refused.
fn load(path: &Path) -> Result<((String, &'static str), File), String> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let Some((hash, stage, kind)) = file_key(name) else {
        return Err(
            "not named <16 lower-case hex digits>.<vertex|pixel|compute|mesh>.dxil (or .views, a declaration)".to_owned()
        );
    };
    let mut bytes = std::fs::read(path).map_err(|e| format!("unreadable: {e}"))?;
    let c = Container::parse(&bytes).map_err(|e| format!("its container does not parse ({e})"))?;
    if c.size != bytes.len() {
        return Err(format!("{} bytes, its container {}", bytes.len(), c.size));
    }
    let part = c.part(FourCC::DXIL).ok_or("a container without a DXIL part")?;
    let program = DxilProgram::parse(part.data).map_err(|e| format!("its DXIL part does not parse: {e}"))?;
    if program.kind != kind {
        return Err(format!("a {:?} program, named {stage}", program.kind));
    }
    if c.part(FourCC::RTS0).is_some() {
        return Err("it has a root signature of its own (RTS0); the host's is made from the translation".to_owned());
    }
    let bindings = bindings(&c)?;
    let digest = larp_shader::emit::container_digest(&bytes);
    let digest_set = bytes[4..20] != digest;
    if digest_set {
        bytes[4..20].copy_from_slice(&digest);
    }
    let file = File {
        path: path.to_owned(),
        bytes,
        digest_set,
        bindings,
        views: Vec::new(),
        heap: false,
        interface: None,
        wide: None,
    };
    Ok(((hash, stage), file))
}

/// The resources a container binds by register (`PSV0`: the runtime
/// info's size and the info, the resource count, the record size, the
/// records, each starting type, space, lower and upper register, from
/// version 1 (24-byte records) then the resource kind and flags).
fn bindings(c: &Container) -> Result<Vec<Binding>, String> {
    let psv = c.part(FourCC::PSV0).ok_or("no PSV0 part: its bindings cannot be checked")?.data;
    let word = |at: usize| {
        psv.get(at..at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")))
            .ok_or_else(|| "a PSV0 part cut short".to_owned())
    };
    let info = word(0)? as usize;
    let count = word(4 + info)? as usize;
    if count == 0 {
        return Ok(Vec::new());
    }
    let stride = word(8 + info)? as usize;
    if stride < 16 {
        return Err(format!("PSV0 resource records of {stride} bytes"));
    }
    (0..count)
        .map(|i| {
            let at = 12 + info + i * stride;
            Ok(Binding {
                kind: word(at)?,
                space: word(at + 4)?,
                lower: word(at + 8)?,
                upper: word(at + 12)?,
                structure: stride >= 24 && word(at + 16)? == KIND_STRUCTURE,
            })
        })
        .collect()
}

/// Whether the host's root signature declares register `register` of
/// binding `b`'s kind for a stage translated as `host`
/// (`pipeline::host::HostPipeline::new`): user data as root constants at
/// `b0 space0`, root views at `b/t/u<root parameter> space1` (SRVs and UAVs
/// are raw views or, the layer's own, root descriptors), immediate samplers
/// at `s<n> space0`. A structure binds only at a host structure's slot
/// (`t<SLOT_RTAS + k>`), and nothing else does.
fn declared(host: &HostShader, b: &Binding, register: u32) -> bool {
    let root = |slots: &[u8]| b.space == ROOT_CBV_SPACE && u8::try_from(register).is_ok_and(|r| slots.contains(&r));
    // The layer's constants (`crate::tonemap`): a root parameter the host
    // pipeline adds for a replacement that binds them.
    if layer_constants_binding(b) {
        return register == crate::tonemap::LAYER_CONSTANTS_REGISTER;
    }
    match b.kind {
        2 => {
            (b.space == USER_DATA_SPACE && register == 0 && host.user_data_dwords() > 0) || root(&host.root_cbvs)
        }
        4 => root(&host.root_srvs) && u8::try_from(register).is_ok_and(is_rtas_slot) == b.structure,
        7 => root(&host.root_uavs),
        1 => b.space == SAMPLER_SPACE && (register as usize) < host.static_samplers.len(),
        _ => false,
    }
}

/// The input signature's elements (`ISG1`) a container names: semantic
/// name, index, system value and register, sorted; `None` without one.
fn inputs(bytes: &[u8]) -> Option<Vec<(String, u32, u32, u32)>> {
    let c = Container::parse(bytes).ok()?;
    let part = c.part(FourCC::ISG1)?.data;
    let word = |at: usize| part.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let (count, first) = (word(0)? as usize, word(4)? as usize);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let at = first + i * 32;
        let name_at = word(at + 4)? as usize;
        let name: String = part.get(name_at..)?.iter().take_while(|&&b| b != 0).map(|&b| char::from(b)).collect();
        // (stream at +0; index +8, system value +12, register +20)
        out.push((name.to_ascii_uppercase(), word(at + 8)?, word(at + 12)?, word(at + 20)?));
    }
    out.sort();
    Some(out)
}

/// Why a replacement's inputs are not the translation's (`translation`,
/// `replacement`: their containers), if they are not.
fn inputs_differ(translation: &[u8], replacement: &[u8]) -> Option<String> {
    let (Some(t), Some(r)) = (inputs(translation), inputs(replacement)) else {
        return None;
    };
    // The replacement may read fewer of them; each it names must be one of the translation's.
    // By semantic and index: where a subset packs, its registers may differ.
    let missing: Vec<String> = r
        .iter()
        .filter(|e| !t.iter().any(|f| (&f.0, f.1) == (&e.0, e.1)))
        .map(|e| format!("{}{} v{}", e.0, e.1, e.3))
        .collect();
    (!missing.is_empty()).then(|| {
        format!(
            "it reads {} that the translation does not have (the translation's: {})",
            missing.join(", "),
            t.iter().map(|e| format!("{}{} v{}", e.0, e.1, e.3)).collect::<Vec<_>>().join(", ")
        )
    })
}

/// Whether `b` is the layer's constants (`b13 space50`, [`crate::tonemap`]).
fn layer_constants_binding(b: &Binding) -> bool {
    b.kind == 2 && b.space == crate::tonemap::LAYER_CONSTANTS_SPACE
}

/// The programs whose replacement in use binds the layer's constants, by hash.
static LAYER: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Whether the replacement in use for program `hash` binds the layer's
/// constants (`crate::tonemap`): its pipelines get the root parameter.
pub fn layer_constants(hash: &str) -> bool {
    LAYER.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|h| h == hash)
}

/// What the host declares for a stage translated as `host`, for the log.
fn interface(host: &HostShader) -> String {
    let slots = |s: &[u8]| s.iter().map(u8::to_string).collect::<Vec<_>>().join(",");
    let user = host
        .user_data
        .iter()
        .map(|u| format!("{}:{}/{:?}/{}", u.index, u.slot, u.root, u.dword))
        .collect::<Vec<_>>()
        .join(" ");
    let (structures, raw): (Vec<u8>, Vec<u8>) = host.root_srvs.iter().partition(|&&s| is_rtas_slot(s));
    format!(
        "user data b0 space0 {} dwords [dword:root parameter/type/dword {user}]; root CBVs b space1 [{}]; raw SRVs t \
         space1 [{}]; structures t space1 [{}]; raw UAVs u space1 [{}]; immediate samplers s0..s{} space0",
        host.user_data_dwords(),
        slots(&host.root_cbvs),
        slots(&raw),
        slots(&structures),
        slots(&host.root_uavs),
        host.static_samplers.len() as i64 - 1,
    )
}

/// The declared structure views, for the log: `t<slot>=<root parameter>/<dword>`, and
/// `+positions` for one declared with them.
fn views_text(views: &[View]) -> String {
    if views.is_empty() {
        return "none declared".to_owned();
    }
    let positions = |v: &View| {
        if v.positions {
            format!("+positions(u{},u{})", crate::rt::SLOT_INSTANCES + v.k, crate::rt::SLOT_POOL)
        } else {
            String::new()
        }
    };
    views
        .iter()
        .map(|v| format!("t{}={}/{}{}", SLOT_RTAS + v.k, v.slot, v.dword, positions(v)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether a container binds the positions' pool (`u<SLOT_POOL> space1`).
fn reads_positions(file: &File) -> bool {
    file.bindings.iter().any(|b| {
        b.kind == 7 && b.space == ROOT_CBV_SPACE && (b.lower..=b.upper).contains(&u32::from(crate::rt::SLOT_POOL))
    })
}

/// vkd3d-proton's hash of a shader (`vkd3d_shader_hash`, FNV-1 over the
/// bytes): the name of its dumps (`VKD3D_SHADER_DUMP_PATH`).
fn fnv1(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| h.wrapping_mul(0x0000_0100_0000_01b3) ^ u64::from(b))
}

/// `host` with the structure views `views` declared as the translation of a
/// substituted walk declares them (`emit::sites`): root SRV `SLOT_RTAS + k`,
/// and a user-data dword of kind `USER_RTAS + k` naming the view's table and
/// dword, at the first dword after the translation's last (so the root
/// constants, `user_data_dwords`, cover it). A view the translation already
/// declares must be declared at the same place; why not otherwise.
///
/// The translation's table words (`LARP_TABLE_WORDS`) and their counters are left out: a
/// replacement reads its lists, and its root signature has no room to spare (with the words of
/// the translation, the views and the positions the five replacements that declare positions
/// passed its 64 dwords and were refused).
fn with_views(host: &HostShader, views: &[View]) -> Result<HostShader, String> {
    use larp_shader::emit::binding::{SLOT_WORD_COUNTS, USER_TABLE_WORD};
    let mut with = host.clone();
    with.user_data.retain(|u| u.root != RootType::Other(USER_TABLE_WORD));
    with.root_uavs.retain(|&slot| slot != SLOT_WORD_COUNTS);
    for v in views {
        let root = RootType::Other(USER_RTAS + u32::from(v.k));
        if let Some(u) = host.user_data.iter().find(|u| u.root == root) {
            if (u.slot, u.dword) != (v.slot, v.dword) {
                return Err(format!(
                    "it declares structure view {} at root parameter {} dword {}, the translation at root parameter {} \
                     dword {}",
                    v.k, v.slot, v.dword, u.slot, u.dword
                ));
            }
        } else {
            let index = with.user_data.iter().map(|u| u.index + 1).max().unwrap_or(0);
            with.user_data.push(UserData { index, slot: v.slot, root, dword: v.dword });
        }
        let slot = SLOT_RTAS + v.k;
        if !with.root_srvs.contains(&slot) {
            with.root_srvs.push(slot);
        }
        if v.positions {
            for slot in [crate::rt::SLOT_INSTANCES + v.k, crate::rt::SLOT_POOL, SLOT_RT_COUNTS] {
                if !with.root_uavs.contains(&slot) {
                    with.root_uavs.push(slot);
                }
            }
        }
    }
    Ok(with)
}

/// NVIDIA's version (`61664` for 616.64) of the user-mode driver version DXGI gives
/// (`a.b.1c.dddd`, e.g. 32.0.16.1664): the last digit of `c` and `d`.
pub(crate) fn nvidia_version(umd: u64) -> u32 {
    let (c, d) = ((umd >> 16) & 0xffff, umd & 0xffff);
    ((c % 10) * 10_000 + d) as u32
}

// The replacement of `CS_ShadowRenderTiledCascades` is left out by default on every card
// (`LARP_NVIDIA_SHADOW_REPLACE=1` keeps it), so the translated program runs, as DILIH ran it (it had
// no replacements; 01c550ed6, 8f0a0c248: the tiled shadows and hair masks exact on 32-lane waves).
// With the replacement, soft shadows and RT local shadows above Low left 16 x 16 tile blocks
// (#180), whose edges first show in this program's output; on Low the hair has no shadow and is
// bleached in sun. 616.x drivers also run out of memory compiling it (gamingwithhomie/larp #249).

/// Puts the replacement for program `hash` of `stage`, if the folder has a
/// usable one, in place of `host`'s code, with the structure views it
/// declares added to the interface. The file's path when it did.
pub fn apply(hash: &str, stage: &str, host: &mut HostShader) -> Option<&'static Path> {
    if hash == "191ecaed66eea3b1" && stage == "compute" {
        // Said only: the device is not made for it (it would change the translations after it).
        let version = crate::host::host_if_made().and_then(|h| h.nvidia_driver_version());
        if !dilih_core::switch::on("LARP_NVIDIA_SHADOW_REPLACE") {
            tracing::info!(
                hash,
                driver = ?version,
                "shader replacement left out: the translation runs (16 x 16 shadow blocks above Low soft and local \
                 shadows with the replacement, #180; LARP_NVIDIA_SHADOW_REPLACE=1 with LARP_DEV=1 keeps it)"
            );
            return None;
        }
    }
    // A native program for the draw (`LARP_NATIVE_DRAWS`), where its interface is the
    // translation's; refused, the program runs as without it.
    let undeclared_text = |file: &File, with: &HostShader| undeclared(file, with).map(|b| b.to_string());
    if let Some((file, with)) = native::adopt(hash, stage, host, undeclared_text) {
        return Some(install(hash, stage, host, with, file));
    }
    apply_plain(hash, stage, host)
}

/// Whether `path`, which [`apply`] gave, is a native program's.
pub(crate) fn is_native(path: &Path) -> bool {
    native::is_file(path)
}

/// [`apply`] without the native programs: what a program with one runs in the twin of its
/// pipelines (`LARP_NATIVE_DRAWS_LIVE=0`).
pub(crate) fn apply_plain(hash: &str, stage: &str, host: &mut HostShader) -> Option<&'static Path> {
    let file = file(hash, stage)?;
    let with = match with_views(host, &file.views) {
        Ok(with) => with,
        Err(why) => {
            REFUSED.fetch_add(1, Relaxed);
            tracing::warn!(
                hash,
                stage,
                file = %file.path.display(),
                "shader replacement refused: {why}; the translation is used"
            );
            return None;
        }
    };
    if let Some(b) = undeclared(file, &with) {
        REFUSED.fetch_add(1, Relaxed);
        tracing::warn!(
            hash,
            stage,
            file = %file.path.display(),
            "shader replacement refused: it binds {b}, which the host does not declare for this program (it \
             declares: {}); the translation is used",
            interface(&with)
        );
        return None;
    }
    // A pixel program's inputs are the vertex program's outputs: a
    // replacement that names them otherwise makes no pipeline.
    if stage == "pixel"
        && let Some(why) = inputs_differ(&with.dxil, &file.bytes)
    {
        REFUSED.fetch_add(1, Relaxed);
        tracing::warn!(
            hash,
            stage,
            file = %file.path.display(),
            "shader replacement refused: its inputs are not the translation's ({why}); the translation is used"
        );
        return None;
    }
    Some(install(hash, stage, host, with, file))
}

/// The first resource `file` binds that the host does not declare for a program translated as `with`.
fn undeclared<'a>(file: &'a File, with: &HostShader) -> Option<&'a Binding> {
    file.bindings.iter().find(|b| {
        let unbounded = b.upper < b.lower || b.upper - b.lower >= 256;
        unbounded || (b.lower..=b.upper).any(|r| !declared(with, b, r))
    })
}

/// Puts `file`'s code in place of `host`'s, with the interface `with`. The file's path.
fn install(hash: &str, stage: &str, host: &mut HostShader, with: HostShader, file: &'static File) -> &'static Path {
    *host = with;
    host.dxil = file.bytes.clone();
    // The replacement's own code says how it reads its views: no place is
    // shown an unsigned twin for it (`crate::halves`).
    host.half_views.clear();
    host.half_accesses = 0;
    // And it takes every entry of its tables as a view's slot alone: none
    // is named by its bytes' place for it
    // (`larp_shader::emit::BYTES_IN_HEAP`).
    host.slot_views = host
        .user_data
        .iter()
        .filter(|u| u.root == RootType::Table)
        .map(|u| (u.slot, larp_shader::emit::EVERY_ENTRY))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    // (nor are the translation's meetings its)
    host.lds_meetings = [0; 2];
    REPLACED.fetch_add(1, Relaxed);
    let layer = file.bindings.iter().any(layer_constants_binding);
    if layer {
        let mut list = LAYER.lock().unwrap_or_else(|e| e.into_inner());
        if !list.iter().any(|h| h == hash) {
            list.push(hash.to_owned());
        }
    }
    if file.heap {
        let mut heap = HEAP.lock().unwrap_or_else(|e| e.into_inner());
        if !heap.iter().any(|h| h == hash) {
            heap.push(hash.to_owned());
        }
    }
    tracing::info!(
        hash,
        stage,
        file = %file.path.display(),
        size = file.bytes.len(),
        blake3 = %&blake3::hash(&file.bytes).to_hex()[..16],
        vkd3d_hash = format_args!("{:016x}", fnv1(&file.bytes)),
        digest = if file.digest_set { "set (the file's did not match)" } else { "kept" },
        structure_views = %views_text(&file.views),
        heap_structures = file.heap,
        layer_constants = layer,
        positions = if reads_positions(file) { "read" } else { "not read" },
        interface = %interface(host),
        "shader replaced"
    );
    &file.path
}

/// Program `hash` of `stage` does not translate: said if the folder has a
/// replacement for it, which then is not used.
pub fn untranslated(hash: &str, stage: &str) {
    let Some(file) = file(hash, stage) else {
        return;
    };
    if file.interface.is_some() {
        // Its interface from the layout was refused: said there.
        return;
    }
    UNTRANSLATED.fetch_add(1, Relaxed);
    tracing::warn!(
        hash,
        stage,
        file = %file.path.display(),
        "shader replacement not used: the program does not translate, and its binding interface comes from the \
         translation"
    );
}

/// For program `hash` of `stage`, which does not translate, the interface
/// its replacement's `.interface` file asks for, if the folder has both: what
/// [`apply`] then puts the replacement in. Made from the console layout
/// `native`, as the translation binds the same parameters:
/// - user data for each `Constants` and `Table` parameter: dword `d` of the
///   parameter at index `user_data + d` (a parameter's ranges share it);
/// - the table lists `t<SLOT_TABLES>` when a table holds views;
/// - root descriptors (`Descriptor` parameters) as root views `b`, `t` or
///   `u<root parameter> space1` by the kind the used-resource list gives (a
///   root UAV gets no bias dword: the replacement reads it from its start);
/// - what the file adds ([`Interface`]).
///
/// A program with a spilled user-data table is refused (its parameters'
/// dwords are not where the layout says), as is a layout parameter of another
/// kind.
pub fn without_translation(hash: &str, stage: &str, native: &NativeProgram) -> Option<HostShader> {
    let file = file(hash, stage)?;
    let f = file.interface.as_ref()?;
    let refuse = |why: String| {
        REFUSED.fetch_add(1, Relaxed);
        tracing::warn!(hash, stage, file = %file.path.display(), "shader replacement refused: {why}");
        None
    };
    if larp_shader::spill::is_spilled(native) {
        return refuse("the program does not translate and has a spilled user-data table".to_owned());
    }
    let mut host = HostShader {
        stage: native.stage,
        dxil: Vec::new(),
        user_data: Vec::new(),
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: Vec::new(),
        root_srvs: Vec::new(),
        root_uavs: Vec::new(),
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
        lds_meetings: [0; 2],
        constant_reads: Vec::new(),
        slot_views: Vec::new(),
        const_roots: Vec::new(),
        table_roots: Vec::new(),
    };
    for p in &native.layout {
        match p.root {
            RootType::Constants | RootType::Table => {
                for dword in 0..p.sgprs.max(1) {
                    let index = u32::from(p.user_data) + dword;
                    if !host.user_data.iter().any(|u| u.index == index) {
                        host.user_data.push(UserData { index, slot: p.slot, root: p.root, dword });
                    }
                }
            }
            RootType::Descriptor => {
                let kinds: Vec<ResourceType> =
                    native.used.iter().filter(|u| u.slot == p.slot && u.root == p.root).map(|u| u.kind).collect();
                let list = match kinds.first() {
                    Some(ResourceType::Cbv) => &mut host.root_cbvs,
                    Some(ResourceType::Srv) => &mut host.root_srvs,
                    Some(ResourceType::Uav) => &mut host.root_uavs,
                    _ => return refuse(format!("root descriptor parameter {} is read as {kinds:?}", p.slot)),
                };
                if !list.contains(&p.slot) {
                    list.push(p.slot);
                }
            }
            RootType::ImmediateSampler | RootType::ResourceHeap | RootType::SamplerHeap => {}
            RootType::Other(n) => return refuse(format!("a layout parameter of kind {n}")),
        }
    }
    let views_in_tables =
        native.used.iter().any(|u| u.root == RootType::Table && !matches!(u.kind, ResourceType::Sampler));
    if views_in_tables {
        host.root_srvs.push(SLOT_TABLES);
    }
    if f.strides {
        host.root_srvs.push(SLOT_STRIDES);
    }
    // The bytes each raw buffer view of the heap begins early by, as the
    // translation binds them for a program that reads views from tables or
    // the heap.
    if views_in_tables || f.strides {
        host.root_srvs.push(SLOT_SHIFTS);
    }
    if let Some(index) = f.group_base {
        if host.user_data.iter().any(|u| u.index == index) {
            return refuse(format!("user-data dword {index} is the layout's and the group base's"));
        }
        host.user_data.push(UserData { index, slot: 0, root: RootType::Other(USER_GROUP_BASE), dword: 0 });
    }
    for &(words, compare) in &f.samplers {
        let mut s = StaticSampler::from_words(words);
        if compare {
            s.filter |= 0x80;
        }
        host.samplers.push(words);
        host.static_samplers.push(s);
    }
    host.user_data.sort_by_key(|u| u.index);
    WITHOUT.fetch_add(1, Relaxed);
    tracing::debug!(
        hash,
        stage,
        file = %file.path.display(),
        interface = %interface(&host),
        "shader replacement: the program does not translate, the replacement's interface is made from the console \
         layout and its .interface file"
    );
    Some(host)
}

/// Whether the replacement in use for program `hash` picks structures from
/// the view heap (its `.views` file's `heap` line).
pub fn heap_structures(hash: &str) -> bool {
    HEAP.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|h| h == hash)
}

/// Programs replaced, files refused and files for programs that do not
/// translate (and have no interface of their own), since the start.
pub fn counts() -> [u64; 3] {
    [REPLACED.load(Relaxed), REFUSED.load(Relaxed), UNTRANSLATED.load(Relaxed)]
}

/// The diagnostics report's line.
#[cfg(feature = "diagnostics")]
pub(crate) fn report() {
    let [replaced, refused, untranslated] = counts();
    let without_translation = WITHOUT.load(Relaxed);
    tracing::debug!(
        replaced,
        without_translation,
        refused,
        untranslated,
        "shader replacements since the start: programs replaced, of which without a translation (an interface \
         from the layout), files refused (when the folder was read or at the program's first use), files for \
         programs that do not translate"
    );
    let (adopted, refused) = native::counts();
    tracing::debug!(adopted, refused = ?refused, "native programs for draws (LARP_NATIVE_DRAWS) since the start: adopted, refused by reason");
    native::report();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Replacements are read only from a folder that is named: unset or an off word is none
    /// (no error, and no `shader-replace` beside the executable is looked for), and a named
    /// folder that does not exist is an error of its reading, with its name.
    #[test]
    fn replacements_come_only_from_a_named_folder() {
        use std::ffi::OsStr;
        assert_eq!(folder_of(None), None);
        for off in ["", "0", " off ", "none"] {
            assert_eq!(folder_of(Some(OsStr::new(off))), None, "{off:?}");
        }
        assert_eq!(folder_of(Some(OsStr::new(r"C:\research\replace"))), Some(PathBuf::from(r"C:\research\replace")));
        let missing = std::env::temp_dir().join("larp-no-such-shader-replace");
        let why = read(&missing).err().expect("a folder that does not exist");
        assert!(why.contains("larp-no-such-shader-replace"), "{why}");
        // An empty folder that is named: read, with no replacements.
        let empty = std::env::temp_dir().join(format!("larp-empty-shader-replace-{}", std::process::id()));
        std::fs::create_dir_all(&empty).expect("a temp folder");
        assert!(read(&empty).expect("an empty folder reads").is_empty());
        std::fs::remove_dir(&empty).expect("the temp folder goes");
    }

    /// The HDR tone mapper is there only with its files: none without a named folder (a package),
    /// none in a folder without a `.hdr` file, there in a folder with one.
    #[test]
    fn the_tone_mapper_needs_its_files() {
        if folder().is_none() {
            assert!(!tone_mapping_files(), "no folder named: no tone mapping files");
        }
        let dir = std::env::temp_dir().join(format!("larp-hdr-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temp folder");
        assert!(!has_tone_mapping_files(&dir), "an empty folder");
        std::fs::write(dir.join("0123456789abcdef.pixel.dxil"), b"").expect("a file");
        std::fs::write(dir.join("0123456789abcdef.pixel.hdr.hlsl"), b"").expect("a file");
        assert!(!has_tone_mapping_files(&dir), "other replacements and sources are not the tone mapper");
        std::fs::write(dir.join("0123456789abcdef.pixel.hdr.dxil"), b"").expect("a file");
        assert!(has_tone_mapping_files(&dir), "a .hdr replacement");
        std::fs::remove_dir_all(&dir).expect("the temp folder goes");
        assert!(!has_tone_mapping_files(&dir), "a folder that is not there");
    }

    /// The tests' environment names no folder: [`open`] succeeds with no replacements, and
    /// the lookups a pipeline makes find none.
    #[test]
    fn no_folder_is_no_replacements() {
        if folder().is_some() {
            return; // (a research run of the tests with its folder set)
        }
        open().expect("no folder is not an error");
        assert!(files().is_empty());
        assert!(file("0123456789abcdef", "compute").is_none());
        assert!(!positions_read());
    }

    /// The second failure of the table words' game test (2026-12-13): a replaced program kept
    /// the translation's words in its root constants, and with its structure views and their
    /// positions the root signature passed 64 dwords; the host refused it and its dispatches
    /// were dropped. A replacement's interface has no words: its root constants are the plain
    /// translation's, and the views follow them.
    #[test]
    fn a_replacement_binds_without_the_translations_table_words() {
        use larp_shader::emit::UserData;
        use larp_shader::emit::binding::{SLOT_WORD_COUNTS, USER_TABLE_WORD};
        let record = |index, slot, root, dword| UserData { index, slot, root, dword };
        let mut user_data: Vec<UserData> = (0..20).map(|i| record(i, 2, RootType::Constants, i)).collect();
        user_data[4] = record(4, 0, RootType::Table, 0);
        user_data[5] = record(5, 1, RootType::Table, 0);
        let plain = HostShader {
            stage: larp_shader::HwStage::Cs,
            dxil: Vec::new(),
            user_data,
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: vec![252, 253, 254, 255],
            root_uavs: vec![253],
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0; 2],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
            const_roots: Vec::new(),
            table_roots: Vec::new(),
        };
        // the translation with 21 words after the plain form's dwords, verifying on the card
        let mut with_words = plain.clone();
        with_words.user_data.extend((0..21).map(|k| record(20 + k, 1, RootType::Other(USER_TABLE_WORD), k)));
        with_words.root_uavs.push(SLOT_WORD_COUNTS);
        assert_eq!(with_words.user_data_dwords(), 44);
        // three structure views with positions, as the refused replacements declare
        let views: Vec<View> = (0..3).map(|k| View { k, slot: 1, dword: 16 + 8 * u32::from(k), positions: k < 2 }).collect();
        let (a, b) = (with_views(&plain, &views).unwrap(), with_views(&with_words, &views).unwrap());
        assert_eq!((&a.user_data, &a.root_srvs, &a.root_uavs), (&b.user_data, &b.root_srvs, &b.root_uavs));
        assert_eq!(b.user_data_dwords(), 24);
        assert!(b.binding_plan().words.words.is_empty());
        // (root constants, one dword for the lists' table, two a root view: within the 64)
        let dwords = |h: &HostShader| h.user_data_dwords() as usize + 1 + 2 * (h.root_srvs.len() - 1 + h.root_uavs.len());
        assert!(dwords(&b) <= 64, "{}", dwords(&b));
        let mut kept = with_words.clone();
        kept.root_srvs = b.root_srvs.clone();
        kept.root_uavs = b.root_uavs.clone();
        assert!(dwords(&kept) + 3 > 64, "with the words kept the same program does not fit: {}", dwords(&kept) + 3);
    }

    #[test]
    fn vignette_off_leaves_the_composites_to_the_translation() {
        // Every program that draws the vignette, whatever kind of file: the plain one and each variant.
        for hash in ["7c649c422f6208e4", "bfd618d6a92d6fbd", "7a5b7c591df68abf"] {
            for tail in [".pixel.dxil", ".pixel.novig.dxil", ".pixel.vodka.dxil", ".pixel.fast.dxil"] {
                assert!(left_to_the_rule(&format!("{hash}{tail}"), true), "{hash}{tail}");
                assert!(!left_to_the_rule(&format!("{hash}{tail}"), false), "{hash}{tail}: the vignette as the game draws it");
            }
            // The HDR tone mapping's has its own vignette strength.
            assert!(!left_to_the_rule(&format!("{hash}.pixel.hdr.dxil"), true));
            assert!(!left_to_the_rule(&format!("{hash}.pixel.hdr.fast.dxil"), true));
        }
        // No other program, and no other stage of the same hash.
        assert!(!left_to_the_rule("c3f65a5eb6b8cbb3.pixel.dxil", true));
        assert!(!left_to_the_rule("7c649c422f6208e4.compute.dxil", true));
        assert!(!left_to_the_rule("notes.txt", true));
    }

    #[test]
    fn the_rebuilt_pq_output_waits_for_its_switch() {
        assert!(!rebuilt_pq_taken("76cf21306691cd0c.pixel.hdr.dxil", false));
        assert!(rebuilt_pq_taken("76cf21306691cd0c.pixel.hdr.dxil", true));
        // The first build's PQ output, the composite and every other file are read as before.
        assert!(rebuilt_pq_taken("6c948c6e56430fb7.pixel.hdr.dxil", false));
        assert!(rebuilt_pq_taken("7c649c422f6208e4.pixel.hdr.dxil", false));
        assert!(rebuilt_pq_taken("76cf21306691cd0c.pixel.dxil", false));
    }

    #[test]
    fn the_variants_folder_is_beside_the_folder() {
        let at = |d: &str| variants_folder(Path::new(d));
        assert_eq!(at(r"C:\larp\target\shader-replace"), Path::new(r"C:\larp\target\shader-replace-610"));
        assert_eq!(at(r"C:\larp\target\shader-replace\"), Path::new(r"C:\larp\target\shader-replace-610"));
    }

    #[test]
    fn the_shadow_replacement_is_left_out_unless_kept() {
        // 616.64 and 617.42: 32.0.16.1664 and 32.0.16.1742 as DXGI gives them
        let umd = |c: u64, d: u64| 32 << 48 | c << 16 | d;
        assert_eq!(nvidia_version(umd(16, 1664)), 61664);
        assert_eq!(nvidia_version(umd(16, 1742)), 61742);
    }

    #[test]
    fn an_atlas_variant_names_its_program_and_is_read_before_the_plain_file() {
        let variant = "07c93bfb77fecebb.compute.atlas.dxil";
        assert_eq!(key(variant, ".atlas.dxil").map(|(h, s, _)| (h, s)), Some(("07c93bfb77fecebb".to_owned(), "compute")));
        assert!(key(variant, ".dxil").is_none());
        // `read` relies on the order: a plain file after its variant leaves the variant in place.
        let mut names = [PathBuf::from("07c93bfb77fecebb.compute.dxil"), PathBuf::from(variant)];
        names.sort();
        assert_eq!(names[0], PathBuf::from(variant));
    }

    #[test]
    fn lamp_and_leaf_variants_name_their_program_and_are_read_after_the_others() {
        for (name, suffix) in
            [("07c93bfb77fecebb.compute.lamp.dxil", ".lamp.dxil"), ("9701445db7a7e2f9.compute.leaf.dxil", ".leaf.dxil")]
        {
            let hash = &name[..16];
            assert_eq!(key(name, suffix).map(|(h, s, _)| (h, s)), Some((hash.to_owned(), "compute")));
            assert!(key(name, ".dxil").is_none(), "{name}");
        }
        // `read` relies on the order: the `.lamp` variant comes after the `.atlas` and the plain file,
        // and so takes their place.
        let mut names = [
            PathBuf::from("07c93bfb77fecebb.compute.lamp.dxil"),
            PathBuf::from("07c93bfb77fecebb.compute.dxil"),
            PathBuf::from("07c93bfb77fecebb.compute.atlas.dxil"),
        ];
        names.sort();
        assert_eq!(names[2], PathBuf::from("07c93bfb77fecebb.compute.lamp.dxil"));
        let mut names = [PathBuf::from("9701445db7a7e2f9.compute.leaf.dxil"), PathBuf::from("9701445db7a7e2f9.compute.dxil")];
        names.sort();
        assert_eq!(names[1], PathBuf::from("9701445db7a7e2f9.compute.leaf.dxil"));
        // On by default (`0` turns each off); the `.lamp` ones only with the atlas layout.
        assert_eq!(port_variants(true, true, true), (true, true));
        assert_eq!(port_variants(true, true, false), (false, true));
        assert_eq!(port_variants(false, false, true), (false, false));
        assert_eq!(port_variants(true, false, false), (false, false));
        assert_eq!(port_variants(false, true, false), (false, true));
    }

    #[test]
    fn vodka_and_fast_files_name_their_program() {
        let named = |n: &str| file_key(n).map(|(h, s, _)| (h, s));
        let program = |h: &str| Some((h.to_owned(), "compute"));
        assert_eq!(named("2dc364df5d3278b8.compute.vodka.dxil"), program("2dc364df5d3278b8"));
        assert_eq!(named("43ce3255529b200a.compute.fast.dxil"), program("43ce3255529b200a"));
        assert_eq!(named("43ce3255529b200a.compute.leaf.fast.dxil"), program("43ce3255529b200a"));
        assert_eq!(named("07c93bfb77fecebb.compute.lamp.fast.dxil"), program("07c93bfb77fecebb"));
        assert_eq!(named("07c93bfb77fecebb.compute.atlas.fast.dxil"), program("07c93bfb77fecebb"));
        // The names the folder had before are named as before.
        assert_eq!(named("43ce3255529b200a.compute.dxil"), program("43ce3255529b200a"));
        assert_eq!(named("7c649c422f6208e4.pixel.hdr.dxil"), Some(("7c649c422f6208e4".to_owned(), "pixel")));
        assert_eq!(named("43ce3255529b200a.compute.other.dxil"), None);
        assert_eq!(named("43ce3255529b200a.compute.fast.fast.dxil"), None);
    }

    #[test]
    fn a_vodka_file_is_read_only_with_its_switch_and_needs_no_plain_file() {
        let path = PathBuf::from("2dc364df5d3278b8.compute.vodka.dxil");
        let off = Extras { vodka: false, fast: false };
        let on = Extras { vodka: true, fast: false };
        assert_eq!(extra_choice(&path, &[], off), None);
        assert_eq!(extra_choice(&path, &[], on), Some(path.clone()));
        // Read for a program with no file before it, it is the program's replacement; where a file
        // was read before it (a plain one, or the `.atlas` one with the layout on) it takes its place.
        assert!(takes_place(true, true, false));
        assert!(takes_place(true, false, false));
        assert!(takes_place(true, true, true));
        // Sorted after the plain, `.lamp` and `.leaf` files of its program.
        let mut names = [
            PathBuf::from("2dc364df5d3278b8.compute.vodka.dxil"),
            PathBuf::from("2dc364df5d3278b8.compute.leaf.dxil"),
            PathBuf::from("2dc364df5d3278b8.compute.dxil"),
            PathBuf::from("2dc364df5d3278b8.compute.lamp.dxil"),
        ];
        names.sort();
        assert_eq!(names[3], path);
        // The plain files' rule is unchanged: one read after its `.atlas` variant leaves it in place.
        assert!(!takes_place(false, true, true));
        assert!(takes_place(false, false, true));
        assert!(takes_place(false, true, false));
        // `LARP_VODKA_SHADERS` (`vodka_on`): on unset and with `1` or `on`, off with `0` or `off`.
        let vodka = |v: Option<&str>| vodka_on(v.map(std::ffi::OsStr::new));
        assert!(vodka(None) && vodka(Some("1")) && vodka(Some(" 1 ")) && vodka(Some("on")));
        assert!(!vodka(Some("0")) && !vodka(Some(" 0 ")) && !vodka(Some("off")));
    }

    #[test]
    fn a_fast_twin_takes_the_place_of_the_file_the_other_switches_chose() {
        let dir = Path::new(r"C:\larp\target\shader-replace");
        let at = |n: &str| dir.join(n);
        let twins = [
            at("43ce3255529b200a.compute.fast.dxil"),
            at("43ce3255529b200a.compute.leaf.fast.dxil"),
            at("07c93bfb77fecebb.compute.lamp.fast.dxil"),
        ];
        assert!(twins.iter().all(|t| is_fast_twin(t)));
        assert!(!is_fast_twin(&at("43ce3255529b200a.compute.leaf.dxil")));
        let fast = Extras { vodka: false, fast: true };
        let choice = |n: &str, e: Extras| extra_choice(&at(n), &twins, e);
        // Each chosen file has its own twin: the plain one's, the `.leaf` one's, the `.lamp` one's.
        assert_eq!(choice("43ce3255529b200a.compute.dxil", fast), Some(twins[0].clone()));
        assert_eq!(choice("43ce3255529b200a.compute.leaf.dxil", fast), Some(twins[1].clone()));
        assert_eq!(choice("07c93bfb77fecebb.compute.lamp.dxil", fast), Some(twins[2].clone()));
        // A file without a twin is read as it is (the `.atlas` one here, and programs kept `precise`).
        assert_eq!(choice("07c93bfb77fecebb.compute.atlas.dxil", fast), Some(at("07c93bfb77fecebb.compute.atlas.dxil")));
        assert_eq!(choice("2561af9577c47289.compute.dxil", fast), Some(at("2561af9577c47289.compute.dxil")));
        // Off (the default), no twin is read.
        for n in ["43ce3255529b200a.compute.dxil", "43ce3255529b200a.compute.leaf.dxil", "07c93bfb77fecebb.compute.lamp.dxil"] {
            assert_eq!(choice(n, Extras::default()), Some(at(n)));
        }
    }
}

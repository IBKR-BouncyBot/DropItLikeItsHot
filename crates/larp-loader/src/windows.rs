//! Loading a prepared image as a real Windows module and binding it.

use std::collections::HashSet;
use std::ffi::{CString, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use anyhow::{Context, Result, bail};
use larp_pe::{ImageInfo, ImportSymbol};
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW};
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

use crate::thunks::{ImportSite, ThunkBlock, UnimplementedPolicy};
use crate::{
    DLL_PROCESS_ATTACH, DLL_PROCESS_DETACH, ImportResolver, PreparedImage, Provenance, Resolution,
    prepare,
};

/// A title image mapped into this process. A clone names the same mapping
/// (no reference of its own): unload one copy only.
#[derive(Debug, Clone)]
pub struct LoadedImage {
    module: HMODULE,
    path: PathBuf,
    info: ImageInfo,
}

// SAFETY: HMODULE is a process-wide handle (the base address); using it from
// any thread is fine.
unsafe impl Send for LoadedImage {}
// SAFETY: as above; `LoadedImage` has no interior mutability.
unsafe impl Sync for LoadedImage {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingImport {
    pub dll: String,
    pub symbol: String,
}

/// Outcome of [`LoadedImage::bind_imports`].
#[derive(Debug, Default, Clone)]
pub struct BindReport {
    pub hle: usize,
    pub host: usize,
    pub title: usize,
    pub missing: Vec<MissingImport>,
}

/// Writes the prepared copy into `dir` and maps it with the Windows loader.
///
/// `dir` receives derived game data, so it must be outside the repository.
pub fn load(prepared: &PreparedImage, dir: &Path) -> Result<LoadedImage> {
    larp_core::ensure_outside_repo(dir)?;
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let path = dir.join(prepared.file_name());
    write_if_changed(&path, &prepared.bytes)?;

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `wide` is a NUL-terminated path. The image has no entry point
    // and no imports, so loading it runs no title code.
    let module = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), 0) };
    if module.is_null() {
        bail!(
            "LoadLibraryExW({}) failed: {}{}",
            path.display(),
            std::io::Error::last_os_error(),
            if prepared.info.has_relocations {
                ""
            } else {
                " (image has no relocations; its preferred base may be taken)"
            }
        );
    }
    let loaded = LoadedImage {
        module,
        path,
        info: prepared.info.clone(),
    };
    // A DLL indexes its TLS properly; only an exe assumes index 0.
    if !loaded.info.is_dll() {
        // SAFETY: just mapped, and no title code has run.
        unsafe { crate::tls::redirect(loaded.base(), &loaded.info) }?;
    }
    tracing::debug!(
        base = format_args!("{:#x}", loaded.base()),
        preferred = format_args!("{:#x}", loaded.info.image_base),
        path = %loaded.path.display(),
        "image mapped"
    );
    crate::threads::mapped(&loaded);
    Ok(loaded)
}

/// Maps the DLLs the title ships in `title_dir` that `main` imports,
/// directly or through each other, in initialisation order (dependencies
/// first). Only DLL names `wanted` accepts are considered, so DLLs the host
/// or our runtime provide stay with them. Imports are not bound.
pub fn load_title_dlls(
    main: &ImageInfo,
    title_dir: &Path,
    cache_dir: &Path,
    wanted: &dyn Fn(&str) -> bool,
) -> Result<Vec<(String, LoadedImage)>> {
    let mut loaded = Vec::new();
    let dirs = (title_dir, cache_dir);
    map_imports(main, dirs, wanted, &mut HashSet::new(), &mut loaded)?;
    Ok(loaded)
}

/// Maps the DLL `name` from `title_dir` like [`load_title_dlls`] does, with
/// the title DLLs it imports (dependencies first, `name` last); empty if
/// `wanted` refuses it or the folder has no such file. For DLLs a title
/// loads itself; `wanted` must refuse those already mapped.
pub fn load_title_dll(
    name: &str,
    title_dir: &Path,
    cache_dir: &Path,
    wanted: &dyn Fn(&str) -> bool,
) -> Result<Vec<(String, LoadedImage)>> {
    let mut loaded = Vec::new();
    let dirs = (title_dir, cache_dir);
    map_dll(name, dirs, wanted, &mut HashSet::new(), &mut loaded)?;
    Ok(loaded)
}

fn map_imports(
    info: &ImageInfo,
    dirs: (&Path, &Path),
    wanted: &dyn Fn(&str) -> bool,
    seen: &mut HashSet<String>,
    loaded: &mut Vec<(String, LoadedImage)>,
) -> Result<()> {
    for module in info.imports.iter().chain(&info.delay_imports) {
        map_dll(&module.dll, dirs, wanted, seen, loaded)?;
    }
    Ok(())
}

fn map_dll(
    name: &str,
    dirs: (&Path, &Path),
    wanted: &dyn Fn(&str) -> bool,
    seen: &mut HashSet<String>,
    loaded: &mut Vec<(String, LoadedImage)>,
) -> Result<()> {
    let name = name.to_ascii_lowercase();
    let mut path = dirs.0.join(&name);
    if !seen.insert(name.clone()) || !wanted(&name) || !path.is_file() {
        return Ok(());
    }
    // The image keeps the name the title asked for (`name`), so its imports of `name` bind to the
    // game's own exports and `LoadLibrary(name)` finds it mapped; only the bytes come from the
    // game's renamed file.
    if dilih_core::switch::on("LARP_NO_MODS")
        && let Some(own) = game_own_beside(dirs.0, &name)
    {
        let file = own.file_name().unwrap_or_default().to_string_lossy();
        tracing::info!(
            "LARP_NO_MODS: loading the game's own {name} ({file}) instead of the mod standing in for it"
        );
        path = own;
    }
    let original = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
    let prepared = prepare(&original).with_context(|| format!("preparing {}", path.display()))?;
    let image = load(&prepared, dirs.1).with_context(|| format!("loading {}", path.display()))?;
    map_imports(&image.info, dirs, wanted, seen, loaded)?;
    loaded.push((name, image));
    Ok(())
}

/// The game's own `x.dll` in `dir` when a third-party mod stands in for it: the mod's installer
/// renamed the game's file to `x_original.dll` and put itself in as `x.dll` (truekeys as the
/// FidelityFX loader, issue #450). The original's path, only when both files are in `dir`;
/// names compare as Windows' do (any case). `LARP_NO_MODS=1` loads it in the stand-in's place.
fn game_own_beside(dir: &Path, name: &str) -> Option<PathBuf> {
    let files: Vec<String> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    original_of(name, files.iter().map(String::as_str)).map(|file| dir.join(file))
}

/// The rule of [`game_own_beside`] over a folder's file names: `name`'s `_original.dll` twin
/// among `files` (as it is spelled there), when `name` is among them too.
fn original_of<'a>(
    name: &str,
    mut files: impl Iterator<Item = &'a str> + Clone,
) -> Option<&'a str> {
    let (stem, extension) = name.rsplit_once('.')?;
    if !extension.eq_ignore_ascii_case("dll")
        || !files.clone().any(|f| f.eq_ignore_ascii_case(name))
    {
        return None;
    }
    let twin = format!("{stem}_original.dll");
    files.find(|f| f.eq_ignore_ascii_case(&twin))
}

#[cfg(test)]
mod stand_in_tests {
    use super::{game_own_beside, original_of};

    #[test]
    fn the_original_beside_a_stand_in_is_the_games_own() {
        // Issue #450's folder: truekeys as the FidelityFX loader.
        let files = [
            "amd_fidelityfx_loader_xbox.dll",
            "amd_fidelityfx_loader_xbox_original.dll",
            "bink2scarlett.dll",
            "truekeys.ini",
        ];
        assert_eq!(
            original_of("amd_fidelityfx_loader_xbox.dll", files.iter().copied()),
            Some("amd_fidelityfx_loader_xbox_original.dll")
        );
        // A DLL with no twin, a twin with no stand-in, not a DLL: untouched.
        assert_eq!(
            original_of("bink2scarlett.dll", files.iter().copied()),
            None
        );
        assert_eq!(
            original_of("x.dll", ["x_original.dll"].iter().copied()),
            None,
            "no x.dll beside it"
        );
        assert_eq!(
            original_of("x.dll", ["x.dll"].iter().copied()),
            None,
            "a single file"
        );
        assert_eq!(original_of("truekeys.ini", files.iter().copied()), None);
        assert_eq!(
            original_of("dll", ["dll", "_original.dll"].iter().copied()),
            None
        );
    }

    #[test]
    fn names_compare_in_any_case() {
        let files = [
            "AMD_FidelityFX_Loader_Xbox.DLL",
            "amd_fidelityfx_loader_xbox_ORIGINAL.dll",
        ];
        // As spelled in the folder.
        assert_eq!(
            original_of("amd_fidelityfx_loader_xbox.dll", files.iter().copied()),
            Some("amd_fidelityfx_loader_xbox_ORIGINAL.dll")
        );
        assert_eq!(
            original_of("Amd_FidelityFX_Loader_Xbox.Dll", files.iter().copied()),
            Some(files[1])
        );
    }

    #[test]
    fn a_folder_with_both_files_gives_the_original() {
        let dir = std::env::temp_dir().join(format!("larp-stand-in-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for file in [
            "Mod.DLL",
            "mod_Original.dll",
            "alone.dll",
            "lone_original.dll",
        ] {
            std::fs::write(dir.join(file), b"dummy").unwrap();
        }
        let found = [
            game_own_beside(&dir, "mod.dll"),
            game_own_beside(&dir, "alone.dll"),
            game_own_beside(&dir, "lone.dll"),
            game_own_beside(&dir.join("missing"), "mod.dll"),
        ];
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            found,
            [Some(dir.join("mod_Original.dll")), None, None, None]
        );
    }
}

/// Resolves through `inner`, then through the exports of the title's DLLs.
pub struct WithTitleDlls<'a> {
    pub inner: &'a dyn ImportResolver,
    pub dlls: &'a [(String, LoadedImage)],
}

impl ImportResolver for WithTitleDlls<'_> {
    fn resolve(&self, dll: &str, symbol: &ImportSymbol) -> Resolution {
        let found = self.inner.resolve(dll, symbol);
        if found != Resolution::Missing {
            return found;
        }
        self.dlls
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(dll))
            .and_then(|(_, image)| image.export_symbol(symbol))
            .map_or(Resolution::Missing, |address| Resolution::Found {
                address,
                provenance: Provenance::Title,
            })
    }
}

fn write_if_changed(path: &Path, bytes: &[u8]) -> Result<()> {
    if std::fs::read(path).is_ok_and(|existing| existing == bytes) {
        return Ok(());
    }
    if per_writer_staging() {
        return write_staged_per_writer(path, bytes);
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("renaming to {}", path.display()))?;
    Ok(())
}

/// `LARP_STAGE_PER_WRITER=1` (off by default; read once): a prepared image
/// is staged in a file of this process and call (`.<name>.<pid>.<n>.tmp`),
/// not the shared `<name>.tmp`, so two starts preparing the same title at
/// once (a second click, a precompile beside the game) cannot cut each
/// other's bytes short or rename a file the other already published; a
/// staging file whose rename fails is removed (a process killed between the
/// write and the rename leaves its own, which nothing sweeps). From the
/// earlier DILIH runtime (7a4f0018b).
fn per_writer_staging() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| dilih_core::switch::on("LARP_STAGE_PER_WRITER"))
}

fn write_staged_per_writer(path: &Path, bytes: &[u8]) -> Result<()> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("image");
    let sequence = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let staging = path.with_file_name(format!(".{name}.{}.{sequence}.tmp", std::process::id()));
    std::fs::write(&staging, bytes).with_context(|| format!("writing {}", staging.display()))?;
    if let Err(error) = std::fs::rename(&staging, path) {
        let _ = std::fs::remove_file(&staging);
        return Err(error).with_context(|| format!("renaming to {}", path.display()));
    }
    Ok(())
}

#[cfg(test)]
mod staging_tests {
    /// Two writers staging the same destination at once both succeed, and
    /// neither leaves a staging file behind.
    #[test]
    fn concurrent_writers_do_not_share_a_staging_file() {
        let dir = std::env::temp_dir().join(format!("larp-stage-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("image.bin");
        let bytes = b"a prepared image".to_vec();
        let threads: Vec<_> = (0..2)
            .map(|_| {
                let (path, bytes) = (path.clone(), bytes.clone());
                std::thread::spawn(move || super::write_staged_per_writer(&path, &bytes))
            })
            .collect();
        for t in threads {
            t.join().unwrap().unwrap();
        }
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let left: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path() != path)
            .collect();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(left.is_empty(), "{left:?}");
    }
}

impl LoadedImage {
    pub fn base(&self) -> usize {
        self.module as usize
    }

    /// Parsed from the original image (imports, entry point, TLS callbacks).
    pub fn info(&self) -> &ImageInfo {
        &self.info
    }

    /// Address of an export of the image, if it has one by that name.
    pub fn export(&self, name: &str) -> Option<usize> {
        let name = CString::new(name).ok()?;
        // SAFETY: valid module handle and NUL-terminated name.
        unsafe { GetProcAddress(self.module, name.as_ptr().cast()) }
            .map(|f| f as *const () as usize)
    }

    /// Address of an export, by name or ordinal.
    pub fn export_symbol(&self, symbol: &ImportSymbol) -> Option<usize> {
        match symbol {
            ImportSymbol::Name { name, .. } => self.export(name),
            // SAFETY: MAKEINTRESOURCE-style ordinal lookup on a valid module.
            ImportSymbol::Ordinal(o) => unsafe { GetProcAddress(self.module, *o as usize as _) }
                .map(|f| f as *const () as usize),
        }
    }

    /// Fills every IAT slot of the image.
    ///
    /// Each import goes to `resolver`; whatever it cannot resolve gets an
    /// unimplemented-import stub that behaves according to `policy`.
    pub fn bind_imports(
        &self,
        resolver: &dyn ImportResolver,
        policy: UnimplementedPolicy,
    ) -> Result<BindReport> {
        let mut report = BindReport::default();
        let mut slots: Vec<(u32, usize)> = Vec::with_capacity(self.info.import_count());
        let mut unresolved: Vec<(u32, &str, &ImportSymbol)> = Vec::new();

        // Delay-load slots are bound eagerly too, so the title's own
        // delay-load helper (which would ask the host) never runs.
        for module in self.info.imports.iter().chain(&self.info.delay_imports) {
            for entry in &module.entries {
                match resolver.resolve(&module.dll, &entry.symbol) {
                    Resolution::Found {
                        address,
                        provenance,
                    } => {
                        match provenance {
                            Provenance::Hle => report.hle += 1,
                            Provenance::Host => report.host += 1,
                            Provenance::Title => report.title += 1,
                        }
                        slots.push((entry.iat_slot_rva, address));
                    }
                    Resolution::Missing => {
                        unresolved.push((entry.iat_slot_rva, &module.dll, &entry.symbol));
                    }
                }
            }
        }

        if !unresolved.is_empty() {
            let mut block = ThunkBlock::new(unresolved.len())?;
            for (slot, dll, symbol) in unresolved {
                let site: &'static ImportSite = Box::leak(Box::new(ImportSite {
                    dll: dll.to_owned(),
                    symbol: symbol.to_string(),
                    policy,
                    calls: AtomicU64::new(0),
                }));
                slots.push((slot, block.emit(site)?));
                report.missing.push(MissingImport {
                    dll: site.dll.clone(),
                    symbol: site.symbol.clone(),
                });
            }
            block.seal()?;
        }

        self.write_slots(&slots)?;
        Ok(report)
    }

    /// The IAT slot (RVA) of the import of a DLL whose name holds `dll`
    /// (any case) and whose symbol name holds `symbol`, and the address it
    /// was bound to; None if the image has no such import.
    pub fn bound_import(&self, dll: &str, symbol: &str) -> Option<(u32, usize)> {
        let dll = dll.to_ascii_lowercase();
        let entry = self
            .info
            .imports
            .iter()
            .filter(|m| m.dll.to_ascii_lowercase().contains(&dll))
            .flat_map(|m| &m.entries)
            .find(
                |e| matches!(&e.symbol, ImportSymbol::Name { name, .. } if name.contains(symbol)),
            )?;
        let slot = (self.base() + entry.iat_slot_rva as usize) as *const u64;
        // SAFETY: the parser only yields slots inside the image, which are
        // readable once mapped.
        Some((entry.iat_slot_rva, unsafe { slot.read_volatile() } as usize))
    }

    /// Puts `hook` in the IAT slot [`Self::bound_import`] finds, once
    /// imports are bound; returns what the slot held (the function to call
    /// on). None if the image has no such import. The title must not run
    /// yet.
    pub fn hook_import(&self, dll: &str, symbol: &str, hook: usize) -> Result<Option<usize>> {
        let Some((rva, original)) = self.bound_import(dll, symbol) else {
            return Ok(None);
        };
        self.write_slots(&[(rva, hook)])?;
        Ok(Some(original))
    }

    fn in_code(&self, rva: u32, len: u32) -> Option<bool> {
        const SCN_MEM_EXECUTE: u32 = 0x2000_0000;
        let end = rva.checked_add(len)?;
        self.info
            .sections
            .iter()
            .find(|section| {
                let section_end = section.rva.checked_add(section.virtual_size);
                rva >= section.rva && section_end.is_some_and(|section_end| end <= section_end)
            })
            .map(|section| section.characteristics & SCN_MEM_EXECUTE != 0)
    }

    fn pointer_slot(&self, rva: u32) -> Result<*mut usize, SlotError> {
        if !rva
            .checked_add(8)
            .is_some_and(|end| end <= self.info.size_of_image)
        {
            return Err(SlotError::OutsideImage { rva });
        }
        if !rva.is_multiple_of(8) {
            return Err(SlotError::Misaligned { rva });
        }
        if self.in_code(rva, 8) != Some(false) {
            return Err(SlotError::NotData { rva });
        }
        Ok((self.base() + rva as usize) as *mut usize)
    }

    /// The address of the code at `rva`, in a code section.
    pub fn code_address(&self, rva: u32) -> Result<usize, SlotError> {
        if rva >= self.info.size_of_image {
            return Err(SlotError::OutsideImage { rva });
        }
        if self.in_code(rva, 1) != Some(true) {
            return Err(SlotError::NotCode { rva });
        }
        Ok(self.base() + rva as usize)
    }

    /// The pointer in the slot at `rva`, read before a hook is placed there.
    ///
    /// # Safety
    /// No title thread runs yet, and the slot's page is readable.
    pub unsafe fn read_pointer(&self, rva: u32) -> Result<usize, SlotError> {
        let slot = self.pointer_slot(rva)?;
        Ok(unsafe { slot.read_volatile() })
    }

    /// Puts `pointer` in the slot at `rva`, for a hook placed before the
    /// title runs.
    ///
    /// # Safety
    /// No title thread runs yet.
    pub unsafe fn write_pointer(&self, rva: u32, pointer: usize) -> Result<(), SlotError> {
        let slot = self.pointer_slot(rva)?;
        unsafe { write_slot(slot, rva, pointer) }
    }

    /// Protects and restores each slot on its own: import tables can sit in
    /// sections with different protections (delay-load tables in `.didat`).
    fn write_slots(&self, slots: &[(u32, usize)]) -> Result<()> {
        for &(rva, address) in slots {
            let slot = (self.base() + rva as usize) as *mut u64;
            let mut old = 0;
            // SAFETY: the parser only yields slots inside the image.
            if unsafe { VirtualProtect(slot as *const c_void, 8, PAGE_READWRITE, &mut old) } == 0 {
                bail!(
                    "VirtualProtect(IAT slot {rva:#x}) failed: {}",
                    std::io::Error::last_os_error()
                );
            }
            // SAFETY: inside the image, now writable, 8-byte aligned by the PE format.
            unsafe { slot.write_volatile(address as u64) };
            let mut ignored = 0;
            // SAFETY: restoring the protection we just changed.
            unsafe { VirtualProtect(slot as *const c_void, 8, old, &mut ignored) };
        }
        Ok(())
    }

    /// Calls the image's TLS callbacks with `reason` (e.g. `DLL_PROCESS_ATTACH`).
    ///
    /// # Safety
    /// Runs title code. Imports must be bound first.
    pub unsafe fn run_tls_callbacks(&self, reason: u32) {
        // SAFETY: forwarded from the caller.
        unsafe { self.tls_callbacks(reason, std::ptr::null_mut()) }
    }

    /// # Safety
    /// See [`Self::run_tls_callbacks`].
    unsafe fn tls_callbacks(&self, reason: u32, reserved: *mut c_void) {
        let Some(tls) = &self.info.tls else { return };
        for &rva in &tls.callback_rvas {
            type TlsCallback = unsafe extern "system" fn(*mut c_void, u32, *mut c_void);
            // SAFETY: the RVA came from the image's own TLS directory.
            let callback: TlsCallback = unsafe { std::mem::transmute(self.base() + rva as usize) };
            // SAFETY: the caller guarantees imports are bound.
            unsafe { callback(self.module, reason, reserved) };
        }
    }

    /// Initialises a DLL as the Windows loader would: its TLS callbacks,
    /// then `DllMain(DLL_PROCESS_ATTACH)`. From then on it hears of every
    /// thread start and end (see `threads`).
    ///
    /// # Safety
    /// Runs title code. Imports must be bound first, and the DLLs this one
    /// depends on attached.
    pub unsafe fn attach(&self) -> Result<()> {
        // SAFETY: forwarded from the caller.
        if unsafe { self.notify(DLL_PROCESS_ATTACH, true, std::ptr::null_mut()) } == Some(0) {
            bail!("DllMain returned FALSE");
        }
        crate::threads::attached(self.base());
        Ok(())
    }

    /// `DLL_PROCESS_DETACH` as `FreeLibrary` sends it (TLS callbacks, then
    /// `DllMain`); the image hears of no more threads.
    ///
    /// # Safety
    /// Runs title code. The image must have been attached (or its attach
    /// failed), and no other thread may be using it.
    pub unsafe fn detach(&self) {
        crate::threads::detached(self.base());
        // SAFETY: forwarded from the caller.
        unsafe { self.notify(DLL_PROCESS_DETACH, true, std::ptr::null_mut()) };
    }

    /// Runs the image's TLS callbacks with `reason`, then, if `dll_main` and
    /// the image is a DLL with an entry point, its `DllMain`, whose result
    /// is returned. `reserved` is the entry points' third argument.
    ///
    /// # Safety
    /// Runs title code. Imports must be bound first.
    pub(crate) unsafe fn notify(
        &self,
        reason: u32,
        dll_main: bool,
        reserved: *mut c_void,
    ) -> Option<i32> {
        // SAFETY: forwarded from the caller.
        unsafe { self.tls_callbacks(reason, reserved) };
        if !dll_main || !self.info.is_dll() || self.info.entry_rva == 0 {
            return None;
        }
        type DllMain = unsafe extern "system" fn(*mut c_void, u32, *mut c_void) -> i32;
        // SAFETY: the entry RVA came from the original image header.
        let main: DllMain =
            unsafe { std::mem::transmute(self.base() + self.info.entry_rva as usize) };
        // SAFETY: forwarded from the caller.
        Some(unsafe { main(self.module, reason, reserved) })
    }

    /// Starts the title: on a new thread with the stack size from the image
    /// header, attaches `dlls` in order (see [`Self::attach`]), runs the
    /// image's TLS callbacks (`DLL_PROCESS_ATTACH`), then its original entry
    /// point. `on_start` runs first on that thread, before any title code.
    /// Returns the thread so the caller can join it.
    ///
    /// # Safety
    /// Runs title code. Imports of the image and of `dlls` must be bound.
    pub unsafe fn spawn_main(
        self: Arc<Self>,
        dlls: Vec<(String, LoadedImage)>,
        on_start: fn(),
    ) -> Result<std::thread::JoinHandle<Result<u32>>> {
        if self.info.entry_rva == 0 {
            bail!("image has no entry point");
        }
        let stack = usize::try_from(self.info.stack_reserve)
            .unwrap_or(usize::MAX)
            .max(1 << 20);
        std::thread::Builder::new()
            .name("title-main".into())
            .stack_size(stack)
            .spawn(move || {
                on_start();
                #[cfg(feature = "diagnostics")]
                crate::tls_watch::arm_this_thread();
                for (name, dll) in &dlls {
                    // SAFETY: forwarded from the caller of `spawn_main`.
                    unsafe { dll.attach() }.with_context(|| format!("attaching {name}"))?;
                }
                // SAFETY: forwarded from the caller of `spawn_main`.
                unsafe { self.run_tls_callbacks(DLL_PROCESS_ATTACH) };
                crate::threads::attached(self.base());
                type Entry = unsafe extern "system" fn(*mut c_void) -> u32;
                // SAFETY: the entry RVA came from the original image header.
                let entry: Entry =
                    unsafe { std::mem::transmute(self.base() + self.info.entry_rva as usize) };
                // SAFETY: forwarded from the caller of `spawn_main`.
                Ok(unsafe { entry(std::ptr::null_mut()) })
            })
            .context("spawning title main thread")
    }

    /// Unmaps the image.
    ///
    /// # Safety
    /// No title code may be running or run later, and no pointer into the
    /// image may be used afterwards.
    pub unsafe fn unload(self) {
        crate::threads::unmapped(self.base());
        // SAFETY: guaranteed by the caller.
        unsafe { FreeLibrary(self.module) };
    }
}

/// Why an address in an image could not be used for a hook.
#[derive(Debug, thiserror::Error)]
pub enum SlotError {
    #[error("{rva:#x} is outside the image")]
    OutsideImage { rva: u32 },
    #[error("the pointer slot at {rva:#x} is not 8-byte aligned")]
    Misaligned { rva: u32 },
    #[error("the pointer slot at {rva:#x} is not in a data section")]
    NotData { rva: u32 },
    #[error("{rva:#x} is not in a code section")]
    NotCode { rva: u32 },
    #[error("the page of the slot at {rva:#x} could not be made writable: {error}")]
    Unwritable { rva: u32, error: std::io::Error },
}

unsafe fn write_slot(slot: *mut usize, rva: u32, value: usize) -> Result<(), SlotError> {
    let mut old = 0;
    if unsafe { VirtualProtect(slot as *const c_void, 8, PAGE_READWRITE, &mut old) } == 0 {
        return Err(SlotError::Unwritable {
            rva,
            error: std::io::Error::last_os_error(),
        });
    }
    unsafe { slot.write_volatile(value) };
    let mut ignored = 0;
    unsafe { VirtualProtect(slot as *const c_void, 8, old, &mut ignored) };
    Ok(())
}

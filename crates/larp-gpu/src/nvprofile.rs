//! The NVIDIA driver's shader heap setting for this program, written by
//! the program itself.
//!
//! NVIDIA's Windows driver keeps settings per application in profiles (its
//! driver settings database, by the program's file name) and applies a
//! process's profile to it. Setting [`SETTING`] is not in NVAPI's header:
//! it is the size in bytes of the driver's heap for shaders (512 MiB by
//! default), and at that default the title under the layer is reported to
//! crash on that driver (0x887A0005, device removed). It is set to
//! [`wanted`] (2048 MiB on cards sold as 12 GB or more, 1024 MiB below, as
//! larpcity's `nv-profile --mb`), a larger size set on purpose kept
//! ([`target`]). Until now
//! each user set it by hand with NVIDIA Profile Inspector (a profile, the
//! setting, the program added to it). Those steps are made here through
//! NVAPI's driver settings calls, before the host device is made:
//!
//! - The profile is the one the driver has for this program's path
//!   (`NvAPI_DRS_FindApplicationByName`): one a user made by hand is kept
//!   and used. With none, the program's file name is put into a profile of
//!   our own ([`PROFILE`]), made if it is not there, so a renamed program
//!   gets its own entry in the same profile.
//! - The size ([`target`]) replaces the value the profile has, and the database is
//!   saved only when the profile or the value changed: every start after
//!   the first reads and writes nothing more.
//! - The change is the user's driver configuration: it stays when the
//!   program is gone, and is undone by deleting the profile (Profile
//!   Inspector, or the driver's own settings program).
//!
//! - Writing the database needs administrator rights: NVAPI refuses
//!   `NvAPI_DRS_SetSetting` to a user without them with
//!   `NVAPI_INVALID_USER_PRIVILEGE` (-137, `nvapi_lite_common.h`), and the
//!   game is not started as administrator. So the steps are also the
//!   command `larp nvprofile` ([`command`]), whose exit code says whether
//!   it needs those rights. The launcher runs it as the user before every
//!   Play on an NVIDIA card and, where it says so, asks once and runs it
//!   again as administrator (one prompt of Windows'; its Advanced page's
//!   button "Set NVIDIA shader heap (admin)" does the same on demand;
//!   since 1.4 one run writes both CPU builds, `larp.exe` and `larp-avx2.exe` beside it ([`write`]);
//!   the package's `configure.cmd` did too, until 1.4). At each start the game takes the same
//!   steps ([`apply`]): with the setting there they read and write nothing.
//!
//! `LARP_NVPROFILE` (from GIMZZY's larp fork v3.0.0, GPL-3.0-or-later) gates only the steps at each start ([`apply`]):
//! `1` or unset, as above; `report`, the reads only and a line of what
//! would be written; `0`, nothing read or written (a warning says so). The
//! command `larp nvprofile` is asked for by name and is not gated.
//!
//! Not known: whether a write takes effect in the process that made it
//! (the driver may have read the profile already), so the line of a write
//! says that the next start has it for certain. Nothing is done under Wine,
//! whose driver has no such database, nor where the driver is not NVIDIA's.

use std::ffi::c_void;

/// NVAPI's driver settings functions, by their numbers for
/// `nvapi_QueryInterface` (`nvapi_interface.h`).
const CREATE_SESSION: u32 = 0x0694_D52E;
const DESTROY_SESSION: u32 = 0xDAD9_CFF8;
const LOAD_SETTINGS: u32 = 0x375D_BD6B;
const SAVE_SETTINGS: u32 = 0xFCBC_7E14;
const CREATE_PROFILE: u32 = 0xCC17_6068;
const FIND_PROFILE_BY_NAME: u32 = 0x7E4A_9A0B;
const CREATE_APPLICATION: u32 = 0x4347_A9DE;
const FIND_APPLICATION_BY_NAME: u32 = 0xEEE5_66B2;
const SET_SETTING: u32 = 0x577D_D202;
const GET_SETTING: u32 = 0x73BF_8338;

/// The setting: the driver's shader heap size, in bytes.
const SETTING: u32 = 0x001A_BC0F;
const MIB: u32 = 1 << 20;

/// The heap size for a card with `vram` bytes of its own memory: 2048 MiB
/// from 11 GiB up, so cards sold as 12 GB get it too (an RTX 5070 or 4070
/// reports a little under 12 GiB, #335), else 1024 MiB (0 = not known, taken
/// as a small card).
fn wanted(vram: u64) -> u32 {
    if vram >= 11 << 30 { 2048 * MIB } else { 1024 * MIB }
}

/// The value to leave in the profile: `before` where it is at least
/// `want`, else `want`. 1536 and 3072 MiB are what earlier builds made by
/// OR-ing 1024 MiB into 512 MiB or 2048 MiB (the size taken for a bit);
/// they are put right.
fn target(before: u32, want: u32) -> u32 {
    const OURS: [u32; 2] = [1536 * MIB, 3072 * MIB];
    if before >= want && !OURS.contains(&before) { before } else { want }
}

/// The largest own memory of an NVIDIA card in the system, in bytes (0
/// where none is found). Read before the host device is made.
fn nvidia_vram() -> u64 {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    // SAFETY: plain queries.
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else { return 0 };
    (0..)
        .map_while(|i| unsafe { factory.EnumAdapters1(i) }.ok())
        .filter_map(|a| unsafe { a.GetDesc1() }.ok())
        .filter(|d| d.VendorId == crate::vendor::NVIDIA)
        .map(|d| d.DedicatedVideoMemory as u64)
        .max()
        .unwrap_or(0)
}

/// The profile a program with none is put into.
const PROFILE: &str = "larp";

/// `NvAPI_Status` values with a meaning here.
const SETTING_NOT_FOUND: i32 = -160;
const PROFILE_NOT_FOUND: i32 = -163;
const EXECUTABLE_NOT_FOUND: i32 = -166;
const INVALID_USER_PRIVILEGE: i32 = -137;

/// `NvAPI_UnicodeString`.
type Text = [u16; 2048];

/// `NVDRS_PROFILE_V1`.
#[repr(C)]
struct Profile {
    version: u32,
    name: Text,
    gpu_support: u32,
    is_predefined: u32,
    applications: u32,
    settings: u32,
}

/// `NVDRS_APPLICATION_V1`.
#[repr(C)]
struct Application {
    version: u32,
    is_predefined: u32,
    name: Text,
    friendly_name: Text,
    launcher: Text,
}

/// A value of `NVDRS_SETTING_V1`: a union whose largest member is the
/// binary one (a length and 4096 bytes), packed to 4; a DWORD is its first
/// four bytes.
#[repr(C)]
struct Value {
    dword: u32,
    rest: [u8; 4096],
}

/// `NVDRS_SETTING_V1` (packed to 4, which these fields are without it).
#[repr(C)]
struct Setting {
    version: u32,
    name: Text,
    id: u32,
    /// `NVDRS_SETTING_TYPE`: 0 is a DWORD.
    kind: u32,
    location: u32,
    is_current_predefined: u32,
    is_predefined_valid: u32,
    predefined: Value,
    current: Value,
}

const _: () = assert!(
    size_of::<Profile>() == 4116 && size_of::<Application>() == 12296 && size_of::<Setting>() == 12320
);

type Handle = *mut c_void;

/// The functions, each with its signature from NVAPI's header.
struct Api {
    create_session: unsafe extern "C" fn(*mut Handle) -> i32,
    destroy_session: unsafe extern "C" fn(Handle) -> i32,
    load_settings: unsafe extern "C" fn(Handle) -> i32,
    save_settings: unsafe extern "C" fn(Handle) -> i32,
    create_profile: unsafe extern "C" fn(Handle, *mut Profile, *mut Handle) -> i32,
    find_profile_by_name: unsafe extern "C" fn(Handle, *mut u16, *mut Handle) -> i32,
    create_application: unsafe extern "C" fn(Handle, Handle, *mut Application) -> i32,
    find_application_by_name: unsafe extern "C" fn(Handle, *mut u16, *mut Handle, *mut Application) -> i32,
    set_setting: unsafe extern "C" fn(Handle, Handle, *mut Setting) -> i32,
    get_setting: unsafe extern "C" fn(Handle, Handle, u32, *mut Setting) -> i32,
}

/// A session of the settings database, ended when dropped.
struct Session<'a> {
    api: &'a Api,
    handle: Handle,
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        // SAFETY: the session this made.
        unsafe { (self.api.destroy_session)(self.handle) };
    }
}

/// What [`write`] found or did (with `dry`: found, and would do).
pub struct Done {
    /// The program was in no profile and was put into [`PROFILE`].
    pub added: bool,
    /// [`PROFILE`] was not there and was made (`dry`: would be).
    pub made_profile: bool,
    /// The setting was in the profile before.
    pub present: bool,
    /// The setting's value in the profile before, and now.
    pub before: u32,
    pub now: u32,
}

/// Why [`write`] did not finish: the step, and NVAPI's status where a call
/// refused (0 otherwise).
struct Refused {
    why: String,
    status: i32,
}

impl From<String> for Refused {
    fn from(why: String) -> Self {
        Self { why, status: 0 }
    }
}

impl From<&str> for Refused {
    fn from(why: &str) -> Self {
        why.to_owned().into()
    }
}

/// What `LARP_NVPROFILE` asks of the steps at start ([`apply`]): `1` or
/// unset, the write; `report`, read and say what would be written, write
/// nothing; `0`, nothing at all.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Write,
    Report,
    Skip,
}

fn mode() -> Mode {
    match dilih_core::env::var("LARP_NVPROFILE").as_deref().map(str::trim) {
        Err(_) | Ok("") | Ok("1") => Mode::Write,
        Ok("report") => Mode::Report,
        Ok("0") => Mode::Skip,
        Ok(other) => {
            tracing::warn!(
                value = other,
                "NVIDIA driver profile: LARP_NVPROFILE is none of 1, report and 0; 1 (write) is used"
            );
            Mode::Write
        }
    }
}

/// `text` as NVAPI takes a string; `None` if it does not fit.
fn text(text: &str) -> Option<Box<Text>> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut out: Box<Text> = Box::new([0; 2048]);
    // One unit at least stays the terminator.
    out.get_mut(..units.len()).filter(|_| units.len() < 2048)?.copy_from_slice(&units);
    Some(out)
}

/// A structure of NVAPI's, zeroed.
fn zeroed<T>() -> Box<T> {
    // SAFETY: called for the structures above, plain integers throughout.
    Box::new(unsafe { std::mem::zeroed() })
}

/// The functions; `Err` where NVAPI or its driver is not there.
fn load() -> Result<Api, String> {
    let query = crate::reflex::interface()?;
    let find = |id: u32, name: &str| {
        // SAFETY: NVAPI's one export, which takes a function's number and
        // returns the function or null.
        let f = unsafe { query(id) };
        if f.is_null() { Err(format!("NVAPI has no {name}")) } else { Ok(f) }
    };
    // SAFETY: each is NVAPI's function of that number, with its signature
    // from NVAPI's header.
    let api = unsafe {
        Api {
            create_session: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut Handle) -> i32>(find(
                CREATE_SESSION,
                "NvAPI_DRS_CreateSession",
            )?),
            destroy_session: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Handle) -> i32>(find(
                DESTROY_SESSION,
                "NvAPI_DRS_DestroySession",
            )?),
            load_settings: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Handle) -> i32>(find(
                LOAD_SETTINGS,
                "NvAPI_DRS_LoadSettings",
            )?),
            save_settings: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Handle) -> i32>(find(
                SAVE_SETTINGS,
                "NvAPI_DRS_SaveSettings",
            )?),
            create_profile: std::mem::transmute::<
                *mut c_void,
                unsafe extern "C" fn(Handle, *mut Profile, *mut Handle) -> i32,
            >(find(CREATE_PROFILE, "NvAPI_DRS_CreateProfile")?),
            find_profile_by_name: std::mem::transmute::<
                *mut c_void,
                unsafe extern "C" fn(Handle, *mut u16, *mut Handle) -> i32,
            >(find(FIND_PROFILE_BY_NAME, "NvAPI_DRS_FindProfileByName")?),
            create_application: std::mem::transmute::<
                *mut c_void,
                unsafe extern "C" fn(Handle, Handle, *mut Application) -> i32,
            >(find(CREATE_APPLICATION, "NvAPI_DRS_CreateApplication")?),
            find_application_by_name: std::mem::transmute::<
                *mut c_void,
                unsafe extern "C" fn(Handle, *mut u16, *mut Handle, *mut Application) -> i32,
            >(find(FIND_APPLICATION_BY_NAME, "NvAPI_DRS_FindApplicationByName")?),
            set_setting: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Handle, Handle, *mut Setting) -> i32>(
                find(SET_SETTING, "NvAPI_DRS_SetSetting")?,
            ),
            get_setting: std::mem::transmute::<
                *mut c_void,
                unsafe extern "C" fn(Handle, Handle, u32, *mut Setting) -> i32,
            >(find(GET_SETTING, "NvAPI_DRS_GetSetting")?),
        }
    };
    Ok(api)
}

/// `Ok` for status 0, else the call and its status.
fn ok(status: i32, call: &str) -> Result<(), Refused> {
    if status == 0 { Ok(()) } else { Err(Refused { why: format!("{call}: status {status}"), status }) }
}

/// Has the size ([`target`]) in the setting of this program's profile (the module's
/// comment), through `api`. With `dry` (`LARP_NVPROFILE=report`) only the
/// reads are made: no profile or application is created, no setting set
/// and the database not saved; what would be done is returned.
/// [`write_for`] this program and the other CPU build beside it (`larp.exe` and `larp-avx2.exe`, 1.4: the launcher
/// starts either, and the driver's profile goes by the program's file), in one run, so one administrator prompt
/// covers both. The result is this program's, with `added` and the value before of any program that changed.
/// Every program is written even when one fails (1.4 review: one refusal left the other unwritten); the first
/// failure is returned, naming each program that failed.
fn write(api: &Api, dry: bool) -> Result<Done, Refused> {
    let path = std::env::current_exe().map_err(|e| format!("the program's path: {e}"))?;
    let mut programs = vec![path.clone()];
    programs.extend(programs_beside(&path));
    let mut all: Option<Done> = None;
    let mut failed: Vec<(String, Refused)> = Vec::new();
    for program in &programs {
        let name = program.file_name().and_then(|n| n.to_str()).unwrap_or("?").to_string();
        match write_for(api, dry, program) {
            Ok(done) => merge(&mut all, done),
            Err(e) => failed.push((name, e)),
        }
    }
    finish(all, failed)
}

/// `done` (one program's) into `all`: the first is the result; any later that changed adds its `added` and value before.
fn merge(all: &mut Option<Done>, done: Done) {
    let Some(a) = all.as_mut() else {
        *all = Some(done);
        return;
    };
    if done.added || done.before != done.now {
        a.added |= done.added;
        a.made_profile |= done.made_profile;
        if a.before == a.now {
            a.before = done.before;
        }
    }
    a.present &= done.present;
}

/// The written result, or (any program failed) the failures, each program named: `larp-avx2.exe: <why>; ...`, with
/// the first one's NVAPI status.
fn finish(all: Option<Done>, failed: Vec<(String, Refused)>) -> Result<Done, Refused> {
    if failed.is_empty() {
        return all.ok_or_else(|| Refused::from("no program was written"));
    }
    let status = failed[0].1.status;
    let mut why: Vec<String> = failed.iter().map(|(n, e)| format!("{n}: {}", e.why)).collect();
    if all.is_some() {
        why.push("the other program was written".to_string());
    }
    Err(Refused { why: why.join("; "), status })
}

/// The CPU builds' programs in the folder of `path`, other than it, that are there.
fn programs_beside(path: &std::path::Path) -> Vec<std::path::PathBuf> {
    let Some(dir) = path.parent() else { return Vec::new() };
    others(path.file_name().and_then(|n| n.to_str()).unwrap_or(""))
        .into_iter()
        .map(|name| dir.join(name))
        .filter(|p| p.is_file())
        .collect()
}

/// The CPU builds' file names but `this` (case-insensitive).
fn others(this: &str) -> Vec<&'static str> {
    ["larp.exe", "larp-avx2.exe"].into_iter().filter(|n| !n.eq_ignore_ascii_case(this)).collect()
}

fn write_for(api: &Api, dry: bool, path: &std::path::Path) -> Result<Done, Refused> {
    let file = path.file_name().and_then(|n| n.to_str()).ok_or("the program's file name is not text")?;
    let mut full = path.to_str().and_then(text).ok_or("the program's path does not fit an NVAPI string")?;
    let name = text(file).ok_or("the program's file name does not fit an NVAPI string")?;

    let mut handle: Handle = std::ptr::null_mut();
    // SAFETY: an out pointer for the session's handle.
    ok(unsafe { (api.create_session)(&mut handle) }, "NvAPI_DRS_CreateSession")?;
    let session = Session { api, handle };
    // SAFETY: the session.
    ok(unsafe { (api.load_settings)(session.handle) }, "NvAPI_DRS_LoadSettings")?;

    // The profile the driver has for this program, else ours with the
    // program put into it.
    let mut profile: Handle = std::ptr::null_mut();
    let mut application = zeroed::<Application>();
    application.version = crate::reflex::version::<Application>();
    // SAFETY: the session, a terminated string of NVAPI's length, and out
    // pointers for the profile and the application's record.
    let found =
        unsafe { (api.find_application_by_name)(session.handle, full.as_mut_ptr(), &mut profile, &mut *application) };
    let added = found == EXECUTABLE_NOT_FOUND;
    let mut made_profile = false;
    if added {
        let mut ours = text(PROFILE).expect("a short name");
        // SAFETY: the session, a terminated string and an out pointer.
        let status = unsafe { (api.find_profile_by_name)(session.handle, ours.as_mut_ptr(), &mut profile) };
        made_profile = status == PROFILE_NOT_FOUND;
        if dry {
            if made_profile {
                // Nothing to read: a profile made now would hold no value.
                return Ok(Done { added, made_profile, present: false, before: 0, now: wanted(nvidia_vram()) });
            }
            ok(status, "NvAPI_DRS_FindProfileByName")?;
        } else if status == PROFILE_NOT_FOUND {
            let mut made = zeroed::<Profile>();
            made.version = crate::reflex::version::<Profile>();
            made.name = *ours;
            // SAFETY: the session, the profile's description and an out pointer.
            ok(unsafe { (api.create_profile)(session.handle, &mut *made, &mut profile) }, "NvAPI_DRS_CreateProfile")?;
        } else {
            ok(status, "NvAPI_DRS_FindProfileByName")?;
        }
        if !dry {
            let mut application = zeroed::<Application>();
            application.version = crate::reflex::version::<Application>();
            application.name = *name;
            // SAFETY: the session, the profile and the application's record.
            ok(
                unsafe { (api.create_application)(session.handle, profile, &mut *application) },
                "NvAPI_DRS_CreateApplication",
            )?;
        }
    } else {
        ok(found, "NvAPI_DRS_FindApplicationByName")?;
    }

    let mut setting = zeroed::<Setting>();
    setting.version = crate::reflex::version::<Setting>();
    // SAFETY: the session, the profile and an out structure.
    let status = unsafe { (api.get_setting)(session.handle, profile, SETTING, &mut *setting) };
    let (present, before) = match status {
        0 if setting.kind == 0 => (true, setting.current.dword),
        0 => return Err(format!("the setting is of type {}, not a DWORD", setting.kind).into()),
        SETTING_NOT_FOUND => (false, 0),
        _ => return Err(Refused { why: format!("NvAPI_DRS_GetSetting: status {status}"), status }),
    };
    let now = target(before, wanted(nvidia_vram()));
    if dry {
        return Ok(Done { added, made_profile, present, before, now });
    }
    if now != before {
        let mut setting = zeroed::<Setting>();
        setting.version = crate::reflex::version::<Setting>();
        setting.id = SETTING;
        setting.current.dword = now;
        // SAFETY: the session, the profile and the setting.
        ok(unsafe { (api.set_setting)(session.handle, profile, &mut *setting) }, "NvAPI_DRS_SetSetting")?;
    }
    if added || now != before {
        // SAFETY: the session.
        ok(unsafe { (api.save_settings)(session.handle) }, "NvAPI_DRS_SaveSettings")?;
    }
    Ok(Done { added, made_profile, present, before, now })
}

/// What [`ensure`] found or did.
pub enum Outcome {
    /// No NVAPI driver settings here (Wine, another card's driver): why.
    NotHere(String),
    /// The size was in the profile already: the setting's value.
    Set(u32),
    /// The size was written.
    Written(Done),
    /// A step failed: why, and whether it was refused for want of
    /// administrator rights.
    Refused { why: String, needs_administrator: bool },
}

/// Has the size in this program's profile (the module's comment), saying
/// what was found or done.
pub fn ensure() -> Outcome {
    if crate::host::on_wine() {
        return Outcome::NotHere("under Wine, whose driver has no settings database".to_owned());
    }
    let api = match load() {
        Ok(api) => api,
        Err(why) => return Outcome::NotHere(why),
    };
    match write(&api, false) {
        Ok(Done { added: false, before, now, .. }) if before == now => Outcome::Set(now),
        Ok(done) => Outcome::Written(done),
        Err(Refused { why, status }) => Outcome::Refused { why, needs_administrator: status == INVALID_USER_PRIVILEGE },
    }
}

/// Before the host device is made: the setting is in this program's driver
/// profile from here on (the module's comment). What was found or done is
/// said in one line; a failure leaves the steps to the user.
///
/// `LARP_NVPROFILE=0` skips it all (a warning says so); `report` reads the
/// profile and says what would be written, writing nothing.
pub(crate) fn apply() {
    match mode() {
        Mode::Write => {}
        Mode::Skip => {
            tracing::warn!(
                setting = format_args!("{SETTING:#010x}"),
                heap_mib = wanted(nvidia_vram()) >> 20,
                "NVIDIA driver profile: LARP_NVPROFILE=0, nothing read or written; without this size in the program's \
                 profile (set by hand, by `larp nvprofile`, or by an earlier start) the title is reported to crash on \
                 that driver"
            );
            return;
        }
        Mode::Report => {
            report();
            return;
        }
    }
    let setting = format_args!("{SETTING:#010x}");
    match ensure() {
        Outcome::NotHere(why) => tracing::debug!(why, "NVIDIA driver profile: nothing set, no NVAPI driver settings here"),
        Outcome::Set(now) => {
            tracing::info!(%setting, value = format_args!("{now:#010x}"), "NVIDIA driver profile: the shader heap setting is set");
        }
        Outcome::Written(Done { added, before, now, .. }) => tracing::info!(
            %setting,
            before = format_args!("{before:#010x}"),
            now = format_args!("{now:#010x}"),
            program_added_to_profile = added.then_some(PROFILE),
            "NVIDIA driver profile: the shader heap setting was written for this program; the driver may have read \
             the profile before this, the next start has it for certain"
        ),
        Outcome::Refused { why, needs_administrator: true } => tracing::warn!(
            %setting,
            heap_mib = wanted(nvidia_vram()) >> 20,
            why,
            "{NEEDS_ADMINISTRATOR}"
        ),
        Outcome::Refused { why, needs_administrator: false } => tracing::warn!(
            %setting,
            heap_mib = wanted(nvidia_vram()) >> 20,
            why,
            "NVIDIA driver profile: the shader heap setting could not be written; set it by hand in this program's \
             profile (NVIDIA Profile Inspector)"
        ),
    }
}

/// The warning at start where the setting is not there and writing it
/// needs administrator rights: the ways to write it once.
const NEEDS_ADMINISTRATOR: &str = "NVIDIA driver profile: the shader heap setting is not set, and writing it needs \
     administrator rights once: in the launcher, Advanced > Set NVIDIA shader heap (admin); without the launcher, \
     run `larp nvprofile` as administrator; or set it by hand in this \
     program's profile (NVIDIA Profile Inspector)";

/// `LARP_NVPROFILE=report` at start: the reads of [`write`] only, and one
/// line of what a write would do.
fn report() {
    if crate::host::on_wine() {
        return;
    }
    let api = match load() {
        Ok(api) => api,
        Err(why) => {
            tracing::debug!(why, "NVIDIA driver profile: nothing set, no NVAPI driver settings here");
            return;
        }
    };
    let setting = format_args!("{SETTING:#010x}");
    match write(&api, true) {
        Ok(Done { added, made_profile, present, before, now }) => tracing::info!(
            %setting,
            heap_mib = wanted(nvidia_vram()) >> 20,
            profile = if added { PROFILE } else { "the driver's profile for this program's path" },
            value_there_now = %if present { format!("{before:#010x}") } else { "absent".to_owned() },
            value_that_would_be_written = %if now != before || !present { format!("{now:#010x}") } else { "none (already set)".to_owned() },
            would_make_profile = made_profile,
            would_add_program_to_profile = added,
            would_save_database = added || now != before,
            "NVIDIA driver profile (LARP_NVPROFILE=report): nothing written; this is what a write would do"
        ),
        Err(Refused { why, .. }) => tracing::warn!(
            %setting,
            why,
            "NVIDIA driver profile (LARP_NVPROFILE=report): nothing written; the profile could not be read"
        ),
    }
}

/// `larp nvprofile`: [`ensure`], said in one line on standard output. The
/// exit code: 0 the setting is set (now or before), 1 a step failed, 2 the
/// write needs administrator rights, 3 nothing to do here (no NVIDIA
/// driver settings).
pub fn command() -> i32 {
    let path = std::env::current_exe().map_or_else(|_| "this program".to_owned(), |p| p.display().to_string());
    match ensure() {
        Outcome::NotHere(why) => {
            println!("NVIDIA driver profile: nothing to set here ({why})");
            3
        }
        Outcome::Set(now) => {
            println!("NVIDIA driver profile: the shader heap setting is set for {path} ({SETTING:#010x} = {now:#010x})");
            0
        }
        Outcome::Written(Done { added, before, now, .. }) => {
            let profile = if added { format!(" in profile \"{PROFILE}\", the program added to it") } else { String::new() };
            println!(
                "NVIDIA driver profile: the shader heap setting written for {path}{profile} ({SETTING:#010x}: \
                 {before:#010x} -> {now:#010x})"
            );
            0
        }
        Outcome::Refused { why, needs_administrator } => {
            if needs_administrator {
                println!("NVIDIA driver profile: writing the shader heap setting needs administrator rights ({why})");
                2
            } else {
                println!("NVIDIA driver profile: the shader heap setting could not be written ({why})");
                1
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn administrator_warning_names_the_ways() {
        // The launcher's button (launcher/Launcher.cs) and the command itself (the package's configure.cmd went in 1.4).
        for way in ["Advanced > Set NVIDIA shader heap (admin)", "`larp nvprofile` as administrator"] {
            assert!(NEEDS_ADMINISTRATOR.contains(way), "{way}");
        }
        assert!(!NEEDS_ADMINISTRATOR.contains("  "), "a line join left a double space");
    }

    #[test]
    fn both_cpu_builds_are_written() {
        assert_eq!(others("larp.exe"), vec!["larp-avx2.exe"]);
        assert_eq!(others("LARP-AVX2.EXE"), vec!["larp.exe"]);
        assert_eq!(others("host.exe"), vec!["larp.exe", "larp-avx2.exe"]);
        assert!(programs_beside(std::path::Path::new("Z:\\no\\such\\larp.exe")).is_empty());
    }

    #[test]
    fn a_failed_program_is_named_and_the_other_still_counts() {
        let done = |added, before, now| Done { added, made_profile: false, present: true, before, now };
        let mut all = None;
        merge(&mut all, done(false, 5, 5));
        merge(&mut all, done(true, 1, 5));
        let a = all.as_ref().expect("merged");
        assert!(a.added && a.before == 1 && a.now == 5);
        let failed = vec![("larp-avx2.exe".to_string(), Refused { why: "NvAPI_DRS_SaveSettings: status -137".into(), status: -137 })];
        let e = finish(all, failed).err().expect("refused");
        assert_eq!(e.why, "larp-avx2.exe: NvAPI_DRS_SaveSettings: status -137; the other program was written");
        assert_eq!(e.status, -137);
        assert!(finish(None, Vec::new()).is_err());
    }

    #[test]
    fn size_by_card_memory() {
        assert_eq!(wanted(0), 1024 * MIB);
        assert_eq!(wanted(8 << 30), 1024 * MIB);
        assert_eq!(wanted((11 << 30) - 1), 1024 * MIB, "a 10 or 11 GB card");
        assert_eq!(wanted(12_227 << 20), 2048 * MIB, "a 12 GB card as it reports itself (#335)");
        assert_eq!(wanted(12 << 30), 2048 * MIB);
        assert_eq!(wanted(16 << 30), 2048 * MIB);
    }

    #[test]
    fn value_left_in_the_profile() {
        let (small, large) = (1024 * MIB, 2048 * MIB);
        // Unset or the driver's 512 MiB: raised.
        assert_eq!(target(0, large), large);
        assert_eq!(target(512 * MIB, large), large);
        assert_eq!(target(512 * MIB, small), small);
        // A size already there and big enough: kept, so nothing is written.
        assert_eq!(target(large, large), large);
        assert_eq!(target(small, small), small);
        assert_eq!(target(large, small), large);
        assert_eq!(target(4095 * MIB, large), 4095 * MIB);
        // 1024 on a large card: raised to 2048.
        assert_eq!(target(small, large), large);
        // What the OR-ing builds made: put right, on both card sizes.
        assert_eq!(target(1536 * MIB, large), large);
        assert_eq!(target(1536 * MIB, small), small);
        assert_eq!(target(3072 * MIB, large), large);
        assert_eq!(target(3072 * MIB, small), small);
    }
}

//! The end of a crash: the process ends, whatever else is stuck.
//!
//! The owner's 5 h RC1 session (2026-12-17) crashed (the title wrote to
//! address 0 on one of its threads), larp wrote its whole report to the log
//! and to `crashes.log`, and then the process stayed alive, "not responding",
//! until the owner ended it. No Windows Error Reporting report or dump was
//! made, so the process never got past the unhandled-exception filters: ours
//! calls the title's own after the report, and that one never returned (the
//! title's crash reporter, which waits for things that will not come on a PC:
//! its upload, a thread or a lock of the stuck frame loop, the exit path's
//! detach).
//!
//! So, `LARP_CRASH_EXIT_S` (15 s by default; `0`: as before, left to the
//! title's filter and the system):
//!
//! - Two threads of ours start with the handlers, while nothing is stuck (a
//!   thread made in a crash can wait forever for the loader's lock):
//!   `larp-crash-dump` and `larp-crash-exit`. Both wait on one event.
//! - The first unhandled exception sets it ([`arm`]). The dump thread writes
//!   a minidump of the process (`LARP_CRASH_DUMP`, on: threads, stacks,
//!   modules; no other memory) into the logs folder (`LARP_LOG_DIR`, else
//!   beside `crashes.log`) as `larp-crash-<date>-<time>-<pid>.dmp`, for the
//!   launcher's bug report; the newest three are kept.
//! - The faulting thread writes the report (`crash::report`, line by line to
//!   the crash log and to stderr's handle, never through Rust's stderr
//!   lock), every thread's stack when it was the title's kill (a write to
//!   address 0: what the stuck threads were doing), calls the title's filter
//!   and then ends the process itself with the exception's code
//!   (`TerminateProcess`: no exit functions, no detach code, nothing that can
//!   wait for a lock a stuck thread holds).
//! - The exit thread ends it with the same code [`grace`] after the event,
//!   whatever the faulting thread is waiting for, and says so in one line to
//!   the crash log and stderr from a buffer on its stack (no allocation, no
//!   lock of ours: the heap's lock may be held by the thread that is stuck).
//!
//! A title filter that takes the exception back (`EXCEPTION_CONTINUE_EXECUTION`)
//! disarms the exit ([`cancel`]); the process goes on as before.

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_WRITE, GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::Storage::FileSystem::{
    CREATE_ALWAYS, CreateFileW, FILE_APPEND_DATA, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_ALWAYS,
    WriteFile,
};
use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE};
use windows_sys::Win32::System::Diagnostics::Debug::{
    EXCEPTION_POINTERS, MINIDUMP_EXCEPTION_INFORMATION, MiniDumpNormal, MiniDumpWithThreadInfo, MiniDumpWithUnloadedModules,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, INFINITE, SetEvent, Sleep, TerminateProcess,
    WaitForSingleObject,
};

/// The default of `LARP_CRASH_EXIT_S`: seconds from the crash to the end.
pub(crate) const DEFAULT_GRACE_S: u32 = 15;
/// The most the faulting thread waits for the dump before it reports.
const DUMP_WAIT_MS: u32 = 5_000;
/// Crash dumps kept in their folder.
const DUMPS_KEPT: usize = 3;

/// Set by [`install`]: the exit is armed on the first unhandled exception.
static ON: AtomicBool = AtomicBool::new(false);
static GRACE_MS: AtomicU32 = AtomicU32::new(DEFAULT_GRACE_S * 1000);
/// Events (manual reset): the crash happened; the dump is done; the
/// faulting thread is done (the exit need not wait the grace out).
static ARMED: AtomicUsize = AtomicUsize::new(0);
static DUMPED: AtomicUsize = AtomicUsize::new(0);
static FINISHED: AtomicUsize = AtomicUsize::new(0);
/// The first unhandled exception took the exit (later ones only wait for it).
static TAKEN: AtomicBool = AtomicBool::new(false);
static CANCELLED: AtomicBool = AtomicBool::new(false);
/// The exception: its code (the exit code), its pointers and thread.
static CODE: AtomicU32 = AtomicU32::new(1);
static INFO: AtomicUsize = AtomicUsize::new(0);
static THREAD: AtomicU32 = AtomicU32::new(0);
/// `MiniDumpWriteDump`, resolved at install (dbghelp loaded then, not in a crash).
static MINIDUMP: AtomicUsize = AtomicUsize::new(0);
/// The dump's result: 0 not yet, 1 written, else the error + 2.
static DUMP_RESULT: AtomicU32 = AtomicU32::new(0);
/// The dump's file (NUL-terminated wide) and its path as text; the crash
/// log's file (NUL-terminated wide), for the exit thread's line.
static DUMP_PATH: OnceLock<(Vec<u16>, String)> = OnceLock::new();
static LOG_PATH: OnceLock<Vec<u16>> = OnceLock::new();

type MiniDumpWriteDump = unsafe extern "system" fn(
    HANDLE,
    u32,
    HANDLE,
    i32,
    *const MINIDUMP_EXCEPTION_INFORMATION,
    *const c_void,
    *const c_void,
) -> i32;

/// `LARP_CRASH_EXIT_S`'s value: whole seconds, `0` off; unset or not a
/// number: [`DEFAULT_GRACE_S`]. Pure, for testing.
pub(crate) fn grace_from(value: Option<&str>) -> u32 {
    value.and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(DEFAULT_GRACE_S).min(600)
}

/// Starts the two threads (see the module's notes); call once, before title
/// code runs. `dump_dir`: the logs folder, if known now (else
/// [`dump_beside`] gives one).
pub(crate) fn install(dump_dir: Option<std::path::PathBuf>) {
    let grace = grace_from(dilih_core::env::var("LARP_CRASH_EXIT_S").ok().as_deref());
    if grace == 0 || ON.load(Ordering::Acquire) {
        return;
    }
    GRACE_MS.store(grace * 1000, Ordering::Relaxed);
    // SAFETY: unnamed manual-reset events, not signalled.
    let events = unsafe {
        [
            CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()),
            CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()),
            CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()),
        ]
    };
    if events.iter().any(|e| e.is_null()) {
        return;
    }
    ARMED.store(events[0] as usize, Ordering::Release);
    DUMPED.store(events[1] as usize, Ordering::Release);
    FINISHED.store(events[2] as usize, Ordering::Release);
    if dilih_core::switch::on("LARP_CRASH_DUMP") {
        let name: Vec<u16> = "dbghelp.dll\0".encode_utf16().collect();
        // SAFETY: the system's dbghelp, loaded now while no lock is held by a stuck thread.
        let module = unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if !module.is_null() {
            // SAFETY: a plain export lookup.
            if let Some(f) = unsafe { GetProcAddress(module, c"MiniDumpWriteDump".as_ptr().cast()) } {
                MINIDUMP.store(f as usize, Ordering::Release);
            }
        }
        if let Some(dir) = dump_dir {
            dump_into(&dir);
        }
        let _ = std::thread::Builder::new().name("larp-crash-dump".into()).stack_size(1 << 20).spawn(dump_thread);
    }
    let started = std::thread::Builder::new().name("larp-crash-exit".into()).stack_size(64 << 10).spawn(exit_thread);
    if started.is_ok() {
        ON.store(true, Ordering::Release);
    }
}

/// The crash log's file: the exit thread's line goes there too; and the
/// dump's folder, when no logs folder was given ([`install`]).
pub(crate) fn dump_beside(log: &std::path::Path) {
    let _ = LOG_PATH.set(wide(log));
    if let Some(dir) = log.parent() {
        dump_into(dir);
    }
}

fn wide(path: &std::path::Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// Names the dump file in `dir` (once) and leaves the newest
/// [`DUMPS_KEPT`]` - 1` older dumps there.
fn dump_into(dir: &std::path::Path) {
    if DUMP_PATH.get().is_some() || MINIDUMP.load(Ordering::Acquire) == 0 {
        return;
    }
    let path = dir.join(dump_name(local_now(), std::process::id()));
    if DUMP_PATH.set((wide(&path), path.display().to_string())).is_ok() {
        prune(dir, DUMPS_KEPT - 1);
    }
}

/// `larp-crash-YYYYMMDD-HHMMSS-<pid>.dmp`, as the launcher names its logs. Pure.
pub(crate) fn dump_name(t: [u16; 6], pid: u32) -> String {
    format!("larp-crash-{:04}{:02}{:02}-{:02}{:02}{:02}-{pid}.dmp", t[0], t[1], t[2], t[3], t[4], t[5])
}

fn local_now() -> [u16; 6] {
    // SAFETY: a zeroed SYSTEMTIME is valid; the call fills it.
    let t = unsafe {
        let mut t = std::mem::zeroed::<windows_sys::Win32::Foundation::SYSTEMTIME>();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        t
    };
    [t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond]
}

/// Deletes all but the newest `keep` crash dumps of `dir` (by name: the
/// names sort by time).
pub(crate) fn prune(dir: &std::path::Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut dumps: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("larp-crash-") && n.ends_with(".dmp")))
        .collect();
    dumps.sort();
    let old = dumps.len().saturating_sub(keep);
    for p in &dumps[..old] {
        let _ = std::fs::remove_file(p);
    }
}

fn event(slot: &AtomicUsize) -> HANDLE {
    slot.load(Ordering::Acquire) as HANDLE
}

/// The first unhandled exception: arms the exit and the dump. False when
/// the exit is off or another thread's crash has it (that one ends the
/// process; this thread only reports).
pub(crate) fn arm(info: *const EXCEPTION_POINTERS) -> bool {
    if !ON.load(Ordering::Acquire) || TAKEN.swap(true, Ordering::AcqRel) {
        return false;
    }
    // SAFETY: the system's exception pointers for the exception being dispatched.
    let code = unsafe { (*(*info).ExceptionRecord).ExceptionCode } as u32;
    CODE.store(if code == 0 { 1 } else { code }, Ordering::Release);
    INFO.store(info as usize, Ordering::Release);
    // SAFETY: a plain query.
    THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::Release);
    // SAFETY: our event.
    unsafe { SetEvent(event(&ARMED)) };
    true
}

/// Waits up to [`DUMP_WAIT_MS`] for the dump; its line for the report
/// (`None`: no dump asked for).
pub(crate) fn dump_line() -> Option<String> {
    let (_, shown) = DUMP_PATH.get()?;
    // SAFETY: our event.
    let done = unsafe { WaitForSingleObject(event(&DUMPED), DUMP_WAIT_MS) } == WAIT_OBJECT_0;
    Some(match DUMP_RESULT.load(Ordering::Acquire) {
        1 => format!("  minidump: {shown}"),
        0 if !done => format!("  minidump: not done after {} s (left to finish: {shown})", DUMP_WAIT_MS / 1000),
        e => format!("  minidump: not written ({shown}: Windows error {})", e - 2),
    })
}

/// The title's filter took the exception back: no exit.
pub(crate) fn cancel() {
    CANCELLED.store(true, Ordering::Release);
    TAKEN.store(false, Ordering::Release);
    // SAFETY: our event.
    unsafe { SetEvent(event(&FINISHED)) };
}

/// Ends the process now with the crash's code (the report is done).
pub(crate) fn end_now() -> ! {
    // SAFETY: our event; then the process ends.
    unsafe {
        SetEvent(event(&FINISHED));
        TerminateProcess(GetCurrentProcess(), CODE.load(Ordering::Acquire));
    }
    // TerminateProcess of the current process does not return.
    loop {
        // SAFETY: plain sleep.
        unsafe { Sleep(INFINITE) };
    }
}

/// Whether another thread's crash armed the exit (this thread's report is
/// said, and then it waits for the end).
pub(crate) fn taken_by_another() -> bool {
    // SAFETY: a plain query.
    ON.load(Ordering::Acquire) && TAKEN.load(Ordering::Acquire) && THREAD.load(Ordering::Acquire) != unsafe { GetCurrentThreadId() }
}

/// Another thread's crash has the exit: this one waits for the end.
pub(crate) fn wait_for_the_end() -> ! {
    loop {
        // SAFETY: plain sleep; the exit thread ends the process.
        unsafe { Sleep(INFINITE) };
    }
}

fn exit_thread() {
    // SAFETY: our events; the process's own handle.
    unsafe {
        WaitForSingleObject(event(&ARMED), INFINITE);
        let late = WaitForSingleObject(event(&FINISHED), GRACE_MS.load(Ordering::Relaxed)) != WAIT_OBJECT_0;
        if CANCELLED.load(Ordering::Acquire) {
            return;
        }
        if late {
            let line = late_line(CODE.load(Ordering::Acquire), GRACE_MS.load(Ordering::Relaxed) / 1000);
            let len = line.iter().position(|&b| b == 0).unwrap_or(line.len());
            write_raw(GetStdHandle(STD_ERROR_HANDLE), &line[..len]);
            if let Some(log) = LOG_PATH.get() {
                let file = CreateFileW(
                    log.as_ptr(),
                    FILE_APPEND_DATA,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    std::ptr::null(),
                    OPEN_ALWAYS,
                    FILE_ATTRIBUTE_NORMAL,
                    std::ptr::null_mut(),
                );
                if file != INVALID_HANDLE_VALUE {
                    write_raw(file, &line[..len]);
                    CloseHandle(file);
                }
            }
        }
        TerminateProcess(GetCurrentProcess(), CODE.load(Ordering::Acquire));
    }
}

fn dump_thread() {
    // SAFETY: our event; the dump goes to a file of ours with the
    // exception's pointers, which stay valid while the faulting thread is in
    // the filter (it waits for this, then for the end).
    unsafe {
        WaitForSingleObject(event(&ARMED), INFINITE);
        let f = MINIDUMP.load(Ordering::Acquire);
        let result = match DUMP_PATH.get() {
            Some((path, _)) if f != 0 => {
                let file = CreateFileW(
                    path.as_ptr(),
                    GENERIC_WRITE,
                    0,
                    std::ptr::null(),
                    CREATE_ALWAYS,
                    FILE_ATTRIBUTE_NORMAL,
                    std::ptr::null_mut(),
                );
                if file == INVALID_HANDLE_VALUE {
                    GetLastError() + 2
                } else {
                    let exception = MINIDUMP_EXCEPTION_INFORMATION {
                        ThreadId: THREAD.load(Ordering::Acquire),
                        ExceptionPointers: INFO.load(Ordering::Acquire) as *mut EXCEPTION_POINTERS,
                        ClientPointers: 0,
                    };
                    let write: MiniDumpWriteDump = std::mem::transmute(f);
                    let ok = write(
                        GetCurrentProcess(),
                        GetCurrentProcessId(),
                        file,
                        MiniDumpNormal | MiniDumpWithThreadInfo | MiniDumpWithUnloadedModules,
                        &exception,
                        std::ptr::null(),
                        std::ptr::null(),
                    ) != 0;
                    let r = if ok { 1 } else { GetLastError() + 2 };
                    CloseHandle(file);
                    r
                }
            }
            _ => 2,
        };
        DUMP_RESULT.store(result, Ordering::Release);
        SetEvent(event(&DUMPED));
        // Parked for good: a thread that ends runs the title images' thread notices.
        Sleep(INFINITE);
    }
}

/// Writes `bytes` to `handle` (stderr, a file) with no lock of ours.
fn write_raw(handle: HANDLE, bytes: &[u8]) {
    let mut written = 0;
    // SAFETY: a plain write of a buffer we own.
    unsafe { WriteFile(handle, bytes.as_ptr(), bytes.len() as u32, &mut written, std::ptr::null_mut()) };
}

/// Writes `text` to stderr's handle, past Rust's stderr lock (another
/// thread may hold it for good when the process is stuck).
pub(crate) fn write_stderr(text: &str) {
    // SAFETY: a plain query.
    write_raw(unsafe { GetStdHandle(STD_ERROR_HANDLE) }, text.as_bytes());
}

/// The exit thread's line, NUL padded, from a stack buffer: `larp: the crash
/// handlers did not end the process in <s> s; larp ends it (exit code
/// 0x<code>)`. Pure, for testing.
pub(crate) fn late_line(code: u32, seconds: u32) -> [u8; 160] {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = [0u8; 160];
    let mut n = 0;
    let mut put = |bytes: &[u8]| {
        for &b in bytes {
            if n < out.len() {
                out[n] = b;
                n += 1;
            }
        }
    };
    put(b"larp: the crash handlers (the title's own after the report) did not end the process in ");
    let mut digits = [0u8; 10];
    let mut d = 0;
    let mut v = seconds;
    loop {
        digits[d] = b'0' + (v % 10) as u8;
        d += 1;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    for i in (0..d).rev() {
        put(&[digits[i]]);
    }
    put(b" s; larp ends it (exit code 0x");
    for i in (0..8).rev() {
        put(&[HEX[((code >> (i * 4)) & 15) as usize]]);
    }
    put(b")\r\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grace_reads_seconds_and_zero_turns_it_off() {
        assert_eq!(grace_from(None), DEFAULT_GRACE_S);
        assert_eq!(grace_from(Some(" 4 ")), 4);
        assert_eq!(grace_from(Some("0")), 0);
        assert_eq!(grace_from(Some("soon")), DEFAULT_GRACE_S);
        assert_eq!(grace_from(Some("100000")), 600);
    }

    #[test]
    fn the_late_line_names_the_seconds_and_the_code() {
        let line = late_line(0xc000_0005, 15);
        let len = line.iter().position(|&b| b == 0).unwrap();
        let text = std::str::from_utf8(&line[..len]).unwrap();
        assert_eq!(
            text,
            "larp: the crash handlers (the title's own after the report) did not end the process in 15 s; larp ends it \
             (exit code 0xc0000005)\r\n"
        );
    }

    #[test]
    fn dumps_are_named_like_the_logs_and_the_oldest_go() {
        assert_eq!(dump_name([2026, 12, 17, 5, 42, 9], 47344), "larp-crash-20261217-054209-47344.dmp");
        let dir = std::env::temp_dir().join(format!("larp-crash-prune-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for t in ["20261215-010101-1", "20261216-010101-2", "20261217-010101-3", "20261217-020202-4"] {
            std::fs::write(dir.join(format!("larp-crash-{t}.dmp")), b"x").unwrap();
        }
        std::fs::write(dir.join("larp-20261215-010101.log"), b"log").unwrap();
        prune(&dir, 2);
        let mut left: Vec<String> =
            std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["larp-20261215-010101.log", "larp-crash-20261217-010101-3.dmp", "larp-crash-20261217-020202-4.dmp"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

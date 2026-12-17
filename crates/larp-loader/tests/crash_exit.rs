//! A crash ends the process, whatever is stuck: the test runs itself again as
//! a child process that installs the crash handlers, holds Rust's stderr lock
//! on another thread for good (a log lock taken by a stuck thread), registers
//! a title filter like the HLE's, and faults on a thread of its own with a
//! write to address 0 (as the title's watchdog does). The parent waits for the
//! child to end and reads what it left: the exit code, `crashes.log` and the
//! minidump in the logs folder.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Diagnostics::Debug::{EXCEPTION_POINTERS, SetUnhandledExceptionFilter};

/// The child's marker: `<mode> <folder>` (not a larp switch).
const CHILD: &str = "CRASH_EXIT_TEST_CHILD";
const ACCESS_VIOLATION: u32 = 0xc000_0005;

/// What the child's "title" filter does: 0 hangs for good, 1 returns
/// `EXCEPTION_CONTINUE_SEARCH` at once.
static TITLE_FILTER_MODE: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn title_filter(_: *const EXCEPTION_POINTERS) -> i32 {
    if TITLE_FILTER_MODE.load(Ordering::Relaxed) == 0 {
        loop {
            std::thread::sleep(Duration::from_secs(3600));
        }
    }
    0
}

/// The HLE's filter: `larp_loader::end_unhandled` with the title's after it.
unsafe extern "system" fn hle_filter(info: *const EXCEPTION_POINTERS) -> i32 {
    // SAFETY: the system's exception pointers; a filter of the right type.
    unsafe { larp_loader::end_unhandled(info, Some(title_filter)) }
}

/// The child's side: set up, take stderr's lock for good, then fault.
fn child(dir: &Path, mode: u32) -> ! {
    TITLE_FILTER_MODE.store(mode, Ordering::Relaxed);
    larp_loader::report_crashes();
    larp_loader::log_crashes_to(dir.join("crashes.log"));
    // SAFETY: registers a filter of the right type, as the HLE's SetUnhandledExceptionFilter does.
    unsafe { SetUnhandledExceptionFilter(Some(hle_filter)) };
    let (took, taken) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let lock = std::io::stderr().lock();
        took.send(()).unwrap();
        std::thread::sleep(Duration::from_secs(3600));
        drop(lock);
    });
    taken.recv().unwrap();
    let faulting = std::thread::Builder::new().name("title watchdog".into()).spawn(|| {
        // SAFETY: none: a write to address 0 on purpose, the fault under test.
        unsafe { std::arch::asm!("mov dword ptr [{0}], 0x4d8bd421", in(reg) 0usize) };
    });
    let _ = faulting.unwrap().join();
    // The fault ends the process; reaching here is a failure.
    std::process::exit(99)
}

fn run_child(name: &str, mode: u32, grace_s: u32) -> (Option<i32>, Duration, PathBuf) {
    let dir = std::env::temp_dir().join(format!("larp-crash-exit-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let started = Instant::now();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([name, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD, format!("{mode} {}", dir.display()))
        .env("LARP_LOG_DIR", &dir)
        .env("LARP_CRASH_EXIT_S", grace_s.to_string())
        .env("LARP_CRASH_DUMP", "1")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(120);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    (status.and_then(|s| s.code()), started.elapsed(), dir)
}

/// In the child (the variable set): runs [`child`], which does not return.
fn the_child_if_asked() -> bool {
    let Ok(asked) = std::env::var("CRASH_EXIT_TEST_CHILD") else { return false };
    let (mode, dir) = asked.split_once(' ').unwrap();
    child(Path::new(dir), mode.parse().unwrap())
}

fn dumps(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "dmp"))
        .collect()
}

/// The owner's case: the title's filter never returns and a log lock is held
/// for good. The process still ends, within the grace, with the crash's code,
/// and leaves the report, the line of the end and a minidump.
#[test]
fn a_crash_ends_the_process_when_the_title_filter_hangs_and_stderr_is_held() {
    const NAME: &str = "a_crash_ends_the_process_when_the_title_filter_hangs_and_stderr_is_held";
    if the_child_if_asked() {
        return;
    }
    let (code, took, dir) = run_child(NAME, 0, 8);
    assert_eq!(code, Some(ACCESS_VIOLATION as i32), "the child did not end with the crash's code (None: killed after 120 s)");
    assert!(took < Duration::from_secs(60), "{took:?}");
    let log = std::fs::read_to_string(dir.join("crashes.log")).unwrap();
    assert!(log.contains("larp: unhandled exception 0xc0000005"), "{log}");
    assert!(log.contains("(write 0x0: nothing mapped there)"), "{log}");
    assert!(log.contains("minidump: "), "{log}");
    assert!(log.contains("the title ended itself (a write to address 0"), "{log}");
    assert!(log.contains("larp: stacks of "), "{log}");
    assert!(log.contains("did not end the process in 8 s; larp ends it (exit code 0xc0000005)"), "{log}");
    let dumps = dumps(&dir);
    assert_eq!(dumps.len(), 1, "{dumps:?}");
    assert!(std::fs::metadata(&dumps[0]).unwrap().len() > 4096, "{dumps:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A title filter that returns: the process ends at once, not after the grace.
#[test]
fn a_crash_ends_the_process_at_once_when_the_title_filter_returns() {
    const NAME: &str = "a_crash_ends_the_process_at_once_when_the_title_filter_returns";
    if the_child_if_asked() {
        return;
    }
    let (code, took, dir) = run_child(NAME, 1, 60);
    assert_eq!(code, Some(ACCESS_VIOLATION as i32));
    assert!(took < Duration::from_secs(45), "waited the grace out: {took:?}");
    let log = std::fs::read_to_string(dir.join("crashes.log")).unwrap();
    assert!(log.contains("larp: the process ends (exit code 0xc0000005)"), "{log}");
    assert!(!log.contains("did not end the process"), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

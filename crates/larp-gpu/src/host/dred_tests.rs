use super::{DRED_MARK, DRED_MARK_STARTS, dred_captured, dred_removed_without, dred_start, dred_wanted};
use std::path::PathBuf;

/// The removal report's words for the ops issue #444's runs stopped at: 46 the list's
/// beginning (`D3D12_AUTO_BREADCRUMB_OP_BEGIN_COMMAND_LIST`), 6 a dispatch, 5 an indirect
/// execution, 31 a structure build (the Windows SDK's `d3d12.h` numbers).
#[test]
fn the_ops_of_444_are_named() {
    assert!(super::breadcrumb_op_name(46).contains("never started"));
    assert_eq!(super::breadcrumb_op_name(6), ", a dispatch");
    assert_eq!(super::breadcrumb_op_name(5), ", an indirect execution");
    assert_eq!(super::breadcrumb_op_name(31), ", a structure build");
    assert_eq!(super::breadcrumb_op_name(0), "");
}

/// A fresh `pipelines` folder (not made yet) under a temp folder of this test's own.
fn folder(test: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("larp-dred-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    (dir.clone(), dir.join("pipelines"))
}

fn marked(folder: &std::path::Path) -> bool {
    folder.join(DRED_MARK).exists()
}

#[test]
fn device_removed_data_follows_the_switch_then_the_mark() {
    assert!(dred_wanted(Some("1"), false));
    assert!(!dred_wanted(Some("0"), true));
    assert!(!dred_wanted(Some("0 "), true), "cmd's `set LARP_D3D12_DRED=0 && ...`");
    assert!(!dred_wanted(Some("off"), true));
    assert!(dred_wanted(None, true));
    assert!(!dred_wanted(None, false));
}

/// A removal without the data marks the next starts (the folder is made if it is not there);
/// the report says so. No folder to write in: said, not panicked.
#[test]
fn dred_mark_is_set_after_a_crash_without_data() {
    let (dir, folder) = folder("set");
    let text = dred_removed_without(None, Some(&folder));
    assert!(marked(&folder));
    assert!(text.contains("the next starts turn it on until a crash is captured (at most 5)"), "{text}");
    assert!(dred_removed_without(None, None).contains("LARP_D3D12_DRED=1 turns it on"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The start after the removal has the data on and keeps the mark, so a start that does not
/// crash does not spend it; the next start has it on again. A process that does not play the
/// title (`larp precompile`, no folder) neither takes the mark nor turns the data on.
#[test]
fn dred_mark_is_kept_across_a_start() {
    let (dir, folder) = folder("kept");
    dred_removed_without(None, Some(&folder));
    assert_eq!(dred_start(None, None), (false, None), "the precompile");
    assert!(marked(&folder));
    assert_eq!(dred_start(None, Some(&folder)), (true, Some(1)));
    assert!(marked(&folder), "kept after a start without a crash");
    assert_eq!(dred_start(None, Some(&folder)), (true, Some(2)));
    assert!(marked(&folder));
    // A 1.3 mark (empty) counts as no starts yet.
    std::fs::write(folder.join(DRED_MARK), b"").expect("written");
    assert_eq!(dred_start(None, Some(&folder)), (true, Some(1)));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A removal reported with the data on deletes the mark: the next start is off.
#[test]
fn dred_mark_is_cleared_after_a_crash_with_data() {
    let (dir, folder) = folder("captured");
    dred_removed_without(None, Some(&folder));
    assert_eq!(dred_start(None, Some(&folder)), (true, Some(1)));
    dred_captured(Some(&folder));
    assert!(!marked(&folder));
    assert_eq!(dred_start(None, Some(&folder)), (false, None));
    // Nothing to delete, or no folder: no harm.
    dred_captured(Some(&folder));
    dred_captured(None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Without a crash the mark turns the data on for 5 starts, the last of which deletes it.
#[test]
fn dred_mark_is_cleared_after_five_starts() {
    let (dir, folder) = folder("five");
    dred_removed_without(None, Some(&folder));
    for n in 1..=DRED_MARK_STARTS {
        assert_eq!(dred_start(None, Some(&folder)), (true, Some(n)));
        assert_eq!(marked(&folder), n < DRED_MARK_STARTS, "after start {n}");
    }
    assert_eq!(dred_start(None, Some(&folder)), (false, None), "the sixth start");
    // A new removal without the data starts the count again.
    dred_removed_without(None, Some(&folder));
    assert_eq!(dred_start(None, Some(&folder)), (true, Some(1)));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `LARP_D3D12_DRED=0`: off whatever the mark, which a start neither takes nor counts, and a
/// removal leaves no mark.
#[test]
fn dred_switch_zero_keeps_it_off_and_writes_no_mark() {
    let (dir, folder) = folder("zero");
    let text = dred_removed_without(Some("0"), Some(&folder));
    assert!(!marked(&folder));
    assert!(text.contains("off by LARP_D3D12_DRED=0"), "{text}");
    dred_removed_without(None, Some(&folder));
    assert_eq!(dred_start(Some("0"), Some(&folder)), (false, None));
    assert_eq!(std::fs::read_to_string(folder.join(DRED_MARK)).expect("kept"), "0", "not counted");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `LARP_D3D12_DRED=1`: on every start, with or without a mark, which it neither takes nor
/// counts.
#[test]
fn dred_switch_one_keeps_it_on() {
    let (dir, folder) = folder("one");
    assert_eq!(dred_start(Some("1"), Some(&folder)), (true, None));
    assert_eq!(dred_start(Some("1"), None), (true, None));
    dred_removed_without(None, Some(&folder));
    assert_eq!(dred_start(Some("1"), Some(&folder)), (true, None));
    assert_eq!(std::fs::read_to_string(folder.join(DRED_MARK)).expect("kept"), "0", "not counted");
    let _ = std::fs::remove_dir_all(&dir);
}

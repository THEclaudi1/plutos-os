//! agentd asks "is this file open in Office, with edits not saved?" before it
//! edits or puts back a file (agent mode design 1.2 and 3.3).
use pikko_agent::editors::OpenFiles;
use pikko_doc::editing::{EditGate, EditorLocks, LockState, Owner};
use std::path::Path;

fn me() -> Owner {
    // This test process: alive, start time unknown (0 is how a Mac writes it).
    Owner {
        pid: std::process::id(),
        start: 0,
    }
}

#[test]
fn a_file_with_no_window_is_free_and_the_tool_goes_ahead() {
    let d = tempfile::tempdir().unwrap();
    let open = OpenFiles::new(d.path().to_path_buf());
    let f = Path::new("/home/me/a.pikkodoc");
    assert_eq!(open.status(f), LockState::Free);
    assert_eq!(open.edit_gate(f), EditGate::Go);
    assert_eq!(open.undo_gate(f), EditGate::Go);
}

#[test]
fn a_saved_open_file_may_be_edited_and_one_with_unsaved_edits_asks() {
    let d = tempfile::tempdir().unwrap();
    let open = OpenFiles::new(d.path().to_path_buf());
    let locks = EditorLocks::new(d.path());
    let f = Path::new("/home/me/a.pikkodoc");
    locks.hold(f, me(), 1, "h", false).unwrap();
    assert_eq!(open.edit_gate(f), EditGate::Go);
    locks.hold(f, me(), 1, "h", true).unwrap();
    assert!(matches!(open.edit_gate(f), EditGate::Ask(_)));
    assert!(matches!(open.undo_gate(f), EditGate::Ask(_)));
}

#[test]
fn a_window_that_died_with_unsaved_edits_does_not_block_forever() {
    let d = tempfile::tempdir().unwrap();
    let open = OpenFiles::new(d.path().to_path_buf());
    let locks = EditorLocks::new(d.path());
    let f = Path::new("/home/me/a.pikkodoc");
    // A process that has already exited.
    let mut child = std::process::Command::new("true").spawn().unwrap();
    let pid = child.id();
    child.wait().unwrap();
    locks
        .hold(f, Owner { pid, start: 0 }, 1, "h", true)
        .unwrap();
    assert_eq!(open.edit_gate(f), EditGate::Go);
}

#[test]
fn a_reused_pid_with_another_start_time_is_not_the_window() {
    // Linux only: only there is a start time to compare.
    if !cfg!(target_os = "linux") {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let open = OpenFiles::new(d.path().to_path_buf());
    let locks = EditorLocks::new(d.path());
    let f = Path::new("/home/me/a.pikkodoc");
    let other_start = Owner {
        pid: std::process::id(),
        start: 1,
    };
    locks.hold(f, other_start, 1, "h", true).unwrap();
    assert_eq!(open.edit_gate(f), EditGate::Go);
}

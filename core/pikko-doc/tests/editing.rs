//! A file changed from outside while a window has it open: what the window does
//! (design 3.3), and the editor lock agentd reads before it edits an open file.

use pikko_doc::editing::{
    EditGate, EditorLocks, LockState, Outside, Owner, Stamp, check, edit_gate, undo_gate,
};
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

fn write(p: &Path, text: &str) {
    fs::write(p, text).unwrap();
}

/// Moves a file's modification time without changing its bytes.
fn touch(p: &Path, secs: u64) {
    let f = fs::OpenOptions::new().write(true).open(p).unwrap();
    f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
        .unwrap();
}

#[test]
fn an_untouched_file_is_unchanged() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a.pikkodoc");
    write(&p, "one");
    let s = Stamp::read(&p).unwrap();
    let (o, _) = check(&s, &p, false);
    assert_eq!(o, Outside::Unchanged);
    let (o, _) = check(&s, &p, true);
    assert_eq!(o, Outside::Unchanged);
}

#[test]
fn a_change_with_nothing_unsaved_reloads() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a.pikkodoc");
    write(&p, "one");
    let s = Stamp::read(&p).unwrap();
    write(&p, "two!");
    let (o, now) = check(&s, &p, false);
    assert_eq!(o, Outside::Reload);
    assert_eq!(now.unwrap(), Stamp::read(&p).unwrap());
}

#[test]
fn a_change_with_unsaved_edits_asks() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a.pikkodoc");
    write(&p, "one");
    let s = Stamp::read(&p).unwrap();
    write(&p, "two!");
    assert_eq!(check(&s, &p, true).0, Outside::Ask);
}

#[test]
fn the_same_bytes_with_a_new_time_are_not_a_change() {
    // A backup tool or `touch`: nobody edited anything.
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a.pikkodoc");
    write(&p, "one");
    touch(&p, 1_000_000);
    let s = Stamp::read(&p).unwrap();
    touch(&p, 2_000_000);
    let (o, now) = check(&s, &p, true);
    assert_eq!(o, Outside::Unchanged);
    // The new time is remembered, so the next look is cheap.
    assert_ne!(now.unwrap().mtime_ns, s.mtime_ns);
}

#[test]
fn a_change_the_same_size_is_still_seen_when_the_time_moved() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a.pikkodoc");
    write(&p, "aaaa");
    touch(&p, 1_000_000);
    let s = Stamp::read(&p).unwrap();
    write(&p, "bbbb");
    touch(&p, 2_000_000);
    assert_eq!(check(&s, &p, false).0, Outside::Reload);
}

#[test]
fn a_file_that_is_gone_is_reported_as_gone() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a.pikkodoc");
    write(&p, "one");
    let s = Stamp::read(&p).unwrap();
    fs::remove_file(&p).unwrap();
    let (o, now) = check(&s, &p, false);
    assert_eq!(o, Outside::Gone);
    assert!(now.is_none());
    // Gone is gone, unsaved edits or not: the window keeps what it has.
    assert_eq!(check(&s, &p, true).0, Outside::Gone);
}

#[test]
fn an_unreadable_file_changes_nothing() {
    // A folder where the file was: not the file's change to act on.
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a.pikkodoc");
    write(&p, "one");
    let s = Stamp::read(&p).unwrap();
    fs::remove_file(&p).unwrap();
    fs::create_dir(&p).unwrap();
    assert_eq!(check(&s, &p, false).0, Outside::Unchanged);
}

// ------------------------------------------------------------ editor lock

fn me() -> Owner {
    Owner { pid: 10, start: 5 }
}

fn alive(pid: u32, _start: u64) -> bool {
    pid != 99
}

#[test]
fn a_file_nobody_has_open_is_free() {
    let d = tempfile::tempdir().unwrap();
    let locks = EditorLocks::new(d.path());
    assert_eq!(
        locks.status(Path::new("/h/a.pikkodoc"), &alive),
        LockState::Free
    );
}

#[test]
fn an_open_file_shows_whether_it_has_unsaved_edits() {
    let d = tempfile::tempdir().unwrap();
    let locks = EditorLocks::new(d.path());
    let f = Path::new("/h/a.pikkodoc");
    locks.hold(f, me(), 1, "h1", false).unwrap();
    assert_eq!(
        locks.status(f, &alive),
        LockState::Open {
            unsaved: false,
            saved_hash: "h1".into()
        }
    );
    locks.hold(f, me(), 1, "h1", true).unwrap();
    assert!(matches!(
        locks.status(f, &alive),
        LockState::Open { unsaved: true, .. }
    ));
    locks.release(f, me(), 1);
    assert_eq!(locks.status(f, &alive), LockState::Free);
}

#[test]
fn two_windows_on_one_file_count_as_unsaved_if_either_is() {
    let d = tempfile::tempdir().unwrap();
    let locks = EditorLocks::new(d.path());
    let f = Path::new("/h/a.pikkodoc");
    locks.hold(f, me(), 1, "h", false).unwrap();
    locks.hold(f, me(), 2, "h", true).unwrap();
    assert!(matches!(
        locks.status(f, &alive),
        LockState::Open { unsaved: true, .. }
    ));
    locks.release(f, me(), 2);
    assert!(matches!(
        locks.status(f, &alive),
        LockState::Open { unsaved: false, .. }
    ));
}

#[test]
fn a_lock_whose_owner_is_gone_is_ignored_and_cleaned_up() {
    let d = tempfile::tempdir().unwrap();
    let locks = EditorLocks::new(d.path());
    let f = Path::new("/h/a.pikkodoc");
    let dead = Owner { pid: 99, start: 1 };
    locks.hold(f, dead, 1, "h", true).unwrap();
    assert_eq!(locks.status(f, &alive), LockState::Free);
    assert_eq!(fs::read_dir(d.path().join("editors")).unwrap().count(), 0);
}

#[test]
fn a_lock_is_per_file() {
    let d = tempfile::tempdir().unwrap();
    let locks = EditorLocks::new(d.path());
    locks
        .hold(Path::new("/h/a.pikkodoc"), me(), 1, "h", true)
        .unwrap();
    assert_eq!(
        locks.status(Path::new("/h/b.pikkodoc"), &alive),
        LockState::Free
    );
}

#[test]
fn a_damaged_lock_file_is_ignored() {
    let d = tempfile::tempdir().unwrap();
    let locks = EditorLocks::new(d.path());
    let f = Path::new("/h/a.pikkodoc");
    locks.hold(f, me(), 1, "h", true).unwrap();
    for e in fs::read_dir(d.path().join("editors")).unwrap() {
        fs::write(e.unwrap().path(), "{ not json").unwrap();
    }
    assert_eq!(locks.status(f, &alive), LockState::Free);
}

#[test]
fn a_lock_file_name_is_never_the_path() {
    // The file name is a hash, never the path: a path with odd characters is fine.
    let d = tempfile::tempdir().unwrap();
    let locks = EditorLocks::new(d.path());
    let f = Path::new("/h/../../etc/a b\u{202e}.pikkodoc");
    locks.hold(f, me(), 1, "h", false).unwrap();
    for e in fs::read_dir(d.path().join("editors")).unwrap() {
        let name = e.unwrap().file_name().into_string().unwrap();
        assert!(
            name.chars()
                .all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
        );
    }
}

#[test]
fn tools_edit_a_file_that_is_free_or_saved_and_ask_when_it_has_unsaved_edits() {
    assert_eq!(edit_gate(&LockState::Free), EditGate::Go);
    let saved = LockState::Open {
        unsaved: false,
        saved_hash: "h".into(),
    };
    assert_eq!(edit_gate(&saved), EditGate::Go);
    let unsaved = LockState::Open {
        unsaved: true,
        saved_hash: "h".into(),
    };
    match edit_gate(&unsaved) {
        EditGate::Ask(words) => {
            assert!(words.contains("changes I haven't seen"), "{words}")
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_undo_waits_for_the_person_when_the_file_has_unsaved_edits() {
    assert_eq!(undo_gate(&LockState::Free), EditGate::Go);
    let saved = LockState::Open {
        unsaved: false,
        saved_hash: "h".into(),
    };
    assert_eq!(undo_gate(&saved), EditGate::Go);
    let unsaved = LockState::Open {
        unsaved: true,
        saved_hash: "h".into(),
    };
    match undo_gate(&unsaved) {
        EditGate::Ask(words) => assert!(words.contains("save or close"), "{words}"),
        other => panic!("{other:?}"),
    }
}

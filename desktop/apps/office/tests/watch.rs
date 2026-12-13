//! A file open in an Office window that something else changes (agent mode
//! design 3.3): the window reloads when it has nothing unsaved, asks when it
//! has, never saves over a change it has not been told about, and tells agentd
//! it has the file open.
use std::fs;
use std::path::Path;

use pikko_doc::editing::{EditorLocks, LockState, Outside};
use pikko_office::watch::{CHANGED_OUTSIDE, Editors};

fn alive(_pid: u32, _start: u64) -> bool {
    true
}

fn setup() -> (tempfile::TempDir, Editors, EditorLocks) {
    let d = tempfile::tempdir().unwrap();
    let state = d.path().join("state");
    let editors = Editors::new(&state, 4242, 7, true);
    let locks = EditorLocks::new(&state);
    (d, editors, locks)
}

fn open(editors: &Editors, f: &Path) -> pikko_office::watch::Watching {
    let before = pikko_office::watch::mtime_before_read(f);
    let bytes = fs::read(f).unwrap();
    editors.opened(1, f, before, &bytes).unwrap()
}

#[test]
fn opening_a_file_tells_agentd_it_is_open_and_saved() {
    let (d, editors, locks) = setup();
    let f = d.path().join("a.pikkodoc");
    fs::write(&f, "one").unwrap();
    assert_eq!(locks.status(&f, &alive), LockState::Free);
    let _w = open(&editors, &f);
    assert!(matches!(
        locks.status(&f, &alive),
        LockState::Open { unsaved: false, .. }
    ));
}

#[test]
fn a_look_reports_unsaved_edits_to_agentd() {
    let (d, editors, locks) = setup();
    let f = d.path().join("a.pikkodoc");
    fs::write(&f, "one").unwrap();
    let mut w = open(&editors, &f);
    assert_eq!(editors.look(1, &mut w, true), Outside::Unchanged);
    assert!(matches!(
        locks.status(&f, &alive),
        LockState::Open { unsaved: true, .. }
    ));
    assert_eq!(editors.look(1, &mut w, false), Outside::Unchanged);
    assert!(matches!(
        locks.status(&f, &alive),
        LockState::Open { unsaved: false, .. }
    ));
}

#[test]
fn an_outside_change_with_nothing_unsaved_says_reload() {
    let (d, editors, _) = setup();
    let f = d.path().join("a.pikkodoc");
    fs::write(&f, "one").unwrap();
    let mut w = open(&editors, &f);
    fs::write(&f, "two!").unwrap();
    assert_eq!(editors.look(1, &mut w, false), Outside::Reload);
}

#[test]
fn an_outside_change_with_unsaved_edits_asks_every_time_until_answered() {
    let (d, editors, _) = setup();
    let f = d.path().join("a.pikkodoc");
    fs::write(&f, "one").unwrap();
    let mut w = open(&editors, &f);
    fs::write(&f, "two!").unwrap();
    assert_eq!(editors.look(1, &mut w, true), Outside::Ask);
    assert_eq!(editors.look(1, &mut w, true), Outside::Ask);
}

#[test]
fn a_save_over_a_change_the_window_was_never_told_about_is_refused() {
    let (d, editors, _) = setup();
    let f = d.path().join("a.pikkodoc");
    fs::write(&f, "one").unwrap();
    let w = open(&editors, &f);
    assert!(editors.allow_save(&w).is_ok());
    fs::write(&f, "two!").unwrap();
    let err = editors.allow_save(&w).unwrap_err();
    assert!(err.starts_with(CHANGED_OUTSIDE), "{err}");
    // The refusal changed nothing on disk.
    assert_eq!(fs::read_to_string(&f).unwrap(), "two!");
}

#[test]
fn keeping_mine_lets_the_next_save_through() {
    let (d, editors, _) = setup();
    let f = d.path().join("a.pikkodoc");
    fs::write(&f, "one").unwrap();
    let mut w = open(&editors, &f);
    fs::write(&f, "two!").unwrap();
    assert_eq!(editors.look(1, &mut w, true), Outside::Ask);
    editors.keep_mine(1, &mut w);
    assert!(editors.allow_save(&w).is_ok());
    assert_eq!(editors.look(1, &mut w, true), Outside::Unchanged);
    // A change after that is a new one.
    fs::write(&f, "three!!").unwrap();
    assert_eq!(editors.look(1, &mut w, true), Outside::Ask);
}

#[test]
fn our_own_save_is_not_an_outside_change() {
    let (d, editors, _) = setup();
    let f = d.path().join("a.pikkodoc");
    fs::write(&f, "one").unwrap();
    let _old = open(&editors, &f);
    fs::write(&f, "saved by the window").unwrap();
    let mut w = editors.saved(1, &f, b"saved by the window").unwrap();
    assert_eq!(editors.look(1, &mut w, false), Outside::Unchanged);
}

#[test]
fn a_file_that_vanished_can_still_be_saved_again() {
    let (d, editors, _) = setup();
    let f = d.path().join("a.pikkodoc");
    fs::write(&f, "one").unwrap();
    let mut w = open(&editors, &f);
    fs::remove_file(&f).unwrap();
    assert_eq!(editors.look(1, &mut w, true), Outside::Gone);
    assert!(editors.allow_save(&w).is_ok());
}

#[test]
fn closing_releases_the_lock() {
    let (d, editors, locks) = setup();
    let f = d.path().join("a.pikkodoc");
    fs::write(&f, "one").unwrap();
    let w = open(&editors, &f);
    editors.close(1, &w);
    assert_eq!(locks.status(&f, &alive), LockState::Free);
}

#[test]
fn a_file_that_cannot_be_read_is_simply_not_watched() {
    let (d, editors, _) = setup();
    let missing = d.path().join("nope.pikkodoc");
    let before = pikko_office::watch::mtime_before_read(&missing);
    assert!(editors.opened(1, &missing, before, b"x").is_none());
}

#[test]
fn with_agent_mode_off_nothing_is_watched_and_no_lock_is_written() {
    let d = tempfile::tempdir().unwrap();
    let state = d.path().join("state");
    let editors = Editors::new(&state, 4242, 7, false);
    let f = d.path().join("a.pikkodoc");
    fs::write(&f, "one").unwrap();
    let before = pikko_office::watch::mtime_before_read(&f);
    assert!(editors.opened(1, &f, before, b"one").is_none());
    assert!(editors.saved(1, &f, b"one").is_none());
    assert!(!state.exists(), "no folder is made either");
}

#[test]
fn agent_mode_is_on_by_the_variable_or_the_file_agentd_reads() {
    let d = tempfile::tempdir().unwrap();
    let cfg = d.path().join("pikko");
    assert!(!pikko_office::watch::agent_mode_on(&cfg, None));
    assert!(pikko_office::watch::agent_mode_on(&cfg, Some("1")));
    assert!(!pikko_office::watch::agent_mode_on(&cfg, Some("0")));
    fs::create_dir_all(&cfg).unwrap();
    fs::write(cfg.join("agent_mode"), "").unwrap();
    assert!(pikko_office::watch::agent_mode_on(&cfg, None));
}

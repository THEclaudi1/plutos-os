//! Print (Task 23): the screenshot's name, where it goes and how it is
//! written. The PNG goes only to the user's Pictures/Screenshots folder,
//! which is made when missing and never reached through a symlink.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;

use chrono::NaiveDate;
use pikko_shell_core::screenshot::{self, FOLDER, OPEN_ACTION, OPEN_LABEL, SAVED};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pikko-shot-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn at() -> chrono::NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 12, 2)
        .unwrap()
        .and_hms_opt(9, 5, 7)
        .unwrap()
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nnot really a png";

#[test]
fn screenshot_names_follow_the_brief() {
    assert_eq!(FOLDER, "Screenshots");
    assert_eq!(
        screenshot::file_name(at(), 1),
        "Screenshot from 2026-12-02 09-05-07.png"
    );
    assert_eq!(
        screenshot::file_name(at(), 2),
        "Screenshot from 2026-12-02 09-05-07 (2).png"
    );
}

#[test]
fn the_notification_is_fixed_words_and_the_file_name() {
    let n = screenshot::saved_notification("Screenshot from 2026-12-02 09-05-07.png");
    assert_eq!(SAVED, "Screenshot saved");
    assert_eq!(n.summary, SAVED);
    assert_eq!(n.body, "Screenshot from 2026-12-02 09-05-07.png");
    assert_eq!(
        n.actions,
        vec![(OPEN_ACTION.to_owned(), OPEN_LABEL.to_owned())]
    );
    assert_eq!(OPEN_LABEL, "Open");
    assert_eq!(n.replaces_id, 0);
    assert!(n.expire_timeout < 0, "the server's own timeout");
    let failed = screenshot::failed_notification();
    assert_eq!(failed.summary, "Screenshot not saved");
    assert!(failed.actions.is_empty());
}

#[test]
fn saves_into_pictures_screenshots_making_the_folders() {
    let home = scratch("make");
    let pictures = home.join("Pictures");
    let path = screenshot::save(&pictures, PNG, at()).unwrap();
    assert_eq!(
        path,
        pictures
            .join("Screenshots")
            .join("Screenshot from 2026-12-02 09-05-07.png")
    );
    assert_eq!(fs::read(&path).unwrap(), PNG);
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        mode & 0o600,
        0o600,
        "the user reads and writes it: {mode:o}"
    );
    assert_eq!(
        mode & 0o133,
        0,
        "nobody else writes it, nothing runs it: {mode:o}"
    );
    let folder = fs::metadata(pictures.join("Screenshots")).unwrap();
    assert!(folder.is_dir());
    assert_eq!(
        folder.permissions().mode() & 0o022,
        0,
        "the folder is the user's"
    );
    // Nothing else was written anywhere under home.
    let mut all = Vec::new();
    for e in walk(&home) {
        all.push(e.strip_prefix(&home).unwrap().to_owned());
    }
    all.sort();
    assert_eq!(
        all,
        [
            PathBuf::from("Pictures"),
            PathBuf::from("Pictures/Screenshots"),
            PathBuf::from("Pictures/Screenshots/Screenshot from 2026-12-02 09-05-07.png"),
        ]
    );
}

#[test]
fn a_second_shot_in_the_same_second_gets_its_own_name() {
    let home = scratch("twice");
    let pictures = home.join("Pictures");
    let first = screenshot::save(&pictures, PNG, at()).unwrap();
    let second = screenshot::save(&pictures, b"second", at()).unwrap();
    assert_ne!(first, second);
    assert_eq!(
        second.file_name().unwrap(),
        "Screenshot from 2026-12-02 09-05-07 (2).png"
    );
    assert_eq!(
        fs::read(&first).unwrap(),
        PNG,
        "the first is never overwritten"
    );
    assert_eq!(fs::read(&second).unwrap(), b"second");
}

#[test]
fn never_through_a_symlinked_screenshots_folder() {
    let home = scratch("linkdir");
    let pictures = home.join("Pictures");
    let elsewhere = home.join("elsewhere");
    fs::create_dir_all(&pictures).unwrap();
    fs::create_dir_all(&elsewhere).unwrap();
    symlink(&elsewhere, pictures.join("Screenshots")).unwrap();
    assert!(screenshot::save(&pictures, PNG, at()).is_err());
    assert_eq!(
        fs::read_dir(&elsewhere).unwrap().count(),
        0,
        "nothing written there"
    );
    assert!(
        fs::symlink_metadata(pictures.join("Screenshots"))
            .unwrap()
            .file_type()
            .is_symlink(),
        "the link is left as it was"
    );
}

#[test]
fn a_planted_symlink_in_place_of_the_file_is_never_followed() {
    let home = scratch("linkfile");
    let pictures = home.join("Pictures");
    let folder = pictures.join("Screenshots");
    fs::create_dir_all(&folder).unwrap();
    let target = home.join("target");
    fs::write(&target, b"keep me").unwrap();
    symlink(&target, folder.join(screenshot::file_name(at(), 1))).unwrap();
    let path = screenshot::save(&pictures, PNG, at()).unwrap();
    assert_eq!(path.file_name().unwrap(), &*screenshot::file_name(at(), 2));
    assert_eq!(fs::read(&target).unwrap(), b"keep me");
}

#[test]
fn a_file_in_place_of_the_folder_is_refused() {
    let home = scratch("file");
    let pictures = home.join("Pictures");
    fs::create_dir_all(&pictures).unwrap();
    fs::write(pictures.join("Screenshots"), b"x").unwrap();
    assert!(screenshot::save(&pictures, PNG, at()).is_err());
    assert_eq!(fs::read(pictures.join("Screenshots")).unwrap(), b"x");
}

#[test]
fn pictures_itself_may_be_a_symlink() {
    // People move Pictures to another disk with a link: that is theirs.
    let home = scratch("picslink");
    let real = home.join("disk/Pictures");
    fs::create_dir_all(&real).unwrap();
    symlink(&real, home.join("Pictures")).unwrap();
    let path = screenshot::save(&home.join("Pictures"), PNG, at()).unwrap();
    assert_eq!(
        fs::read(real.join("Screenshots").join(path.file_name().unwrap())).unwrap(),
        PNG
    );
}

fn walk(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        out.push(p.clone());
        if fs::symlink_metadata(&p).unwrap().is_dir() {
            out.extend(walk(&p));
        }
    }
    out
}

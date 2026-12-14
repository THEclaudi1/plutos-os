//! The lock screen's pure parts: how an agentd answer becomes a lock card,
//! and the "While you slept" cards read from the system's own files.

use std::fs;
use std::path::PathBuf;

use chrono::{NaiveDate, NaiveDateTime};
use pikko_bridge::{LockCard, SleptKind};
use pikko_ipc::{Response, Where};
use pikko_lock::ask::prepare;
use pikko_lock::cards::lock_card;
use pikko_lock::slept::{Sources, gather_from};
use pikko_signin_core::slept::since_file;
use uuid::Uuid;

const AFTER_UNLOCK: &str = "I can do that after you unlock.";

fn at(h: u32, m: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 11, 27)
        .unwrap()
        .and_hms_opt(h, m, 0)
        .unwrap()
}

// ----------------------------------------------------------- cards

#[test]
fn needs_approval_becomes_after_unlock_words() {
    let r = Response::NeedsApproval {
        id: Uuid::nil(),
        summary: "Free up 2 GB".into(),
        details: vec!["Empty the bin".into()],
        not_run: vec![],
        approve_label: None,
        place: Some(Where::Cloud),
    };
    assert_eq!(
        lock_card(r),
        LockCard::Refused {
            message: AFTER_UNLOCK.into()
        }
    );
    // Every other kind of answer is the same plain refusal, never its content.
    for other in [
        Response::Error {
            message: "secret detail".into(),
        },
        Response::CloudUse { active: true },
        Response::DeviceOnly { on: true },
        Response::History(vec![]),
        Response::Changed {
            change_id: None,
            summary: "x".into(),
        },
    ] {
        assert_eq!(
            lock_card(other),
            LockCard::Refused {
                message: AFTER_UNLOCK.into()
            }
        );
    }
}

#[test]
fn refused_keeps_words() {
    let r = Response::Refused {
        message: "I can do that after you unlock.".into(),
        place: Some(Where::Device),
    };
    assert_eq!(
        lock_card(r),
        LockCard::Refused {
            message: AFTER_UNLOCK.into()
        }
    );
    let r = Response::Refused {
        message: "No music is open.".into(),
        place: None,
    };
    assert_eq!(
        lock_card(r),
        LockCard::Refused {
            message: "No music is open.".into()
        }
    );
}

#[test]
fn done_passes_through() {
    let r = Response::Done {
        message: "Playing.".into(),
        place: Some(Where::Cloud),
        change_id: Some(Uuid::nil()),
        result: None,
    };
    assert_eq!(
        lock_card(r),
        LockCard::Done {
            message: "Playing.".into()
        }
    );
    assert_eq!(
        lock_card(Response::Working {
            place: Some(Where::Cloud)
        }),
        LockCard::Working
    );
}

#[test]
fn ask_text_is_trimmed_and_limited() {
    assert_eq!(
        prepare("  pause the music \n").as_deref(),
        Some("pause the music")
    );
    assert_eq!(prepare("   "), None);
    assert_eq!(prepare(&"a".repeat(501)), None);
    assert!(prepare(&"a".repeat(500)).is_some());
}

// ----------------------------------------------------------- slept

const LOG: &str = "\
2026-11-27 01:00:00 upgrade libfoo:amd64 1.0 1.1
2026-11-27 01:00:01 upgrade libbar:amd64 1.0 1.1
2026-11-27 03:10:00 upgrade libfoo:amd64 1.1 1.2
2026-11-27 03:10:05 install newpkg:amd64 <none> 1.0
2026-11-27 03:20:00 upgrade libbaz:all 2.0 2.1
";

struct Fixture {
    dir: PathBuf,
    src: Sources,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let dir =
            std::env::temp_dir().join(format!("pikko-lock-slept-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("dpkg.log"), LOG).unwrap();
        let src = Sources {
            dpkg_log: dir.join("dpkg.log"),
            reboot_required: dir.join("reboot-required"),
            lock_since: dir.join("lock-since"),
        };
        Fixture { dir, src }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn gather_without_lock_since_has_no_card() {
    let f = Fixture::new("none");
    assert!(gather_from(&f.src, "7", at(8, 0)).is_empty());
}

#[test]
fn gather_counts_only_upgrades_after_lock_since() {
    let f = Fixture::new("count");
    // Locked at 02:00: libfoo (again) and libbaz upgraded after it; the
    // install and the 01:00 upgrades do not count.
    fs::write(&f.src.lock_since, since_file("7", at(2, 0))).unwrap();
    let cards = gather_from(&f.src, "7", at(8, 0));
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].kind, SleptKind::Updates);
    assert_eq!(
        cards[0].text,
        "2 updates installed. Nothing needs a restart."
    );
    // A restart-needed marker changes the second sentence.
    fs::write(&f.src.reboot_required, "*** System restart required ***\n").unwrap();
    let cards = gather_from(&f.src, "7", at(8, 0));
    assert_eq!(cards[0].text, "2 updates installed. Restart to finish.");
    // Locked after every upgrade: nothing to say.
    fs::write(&f.src.lock_since, since_file("7", at(4, 0))).unwrap();
    assert!(gather_from(&f.src, "7", at(8, 0)).is_empty());
}

#[test]
fn gather_ignores_another_sessions_file() {
    let f = Fixture::new("other");
    fs::write(&f.src.lock_since, since_file("8", at(2, 0))).unwrap();
    assert!(gather_from(&f.src, "7", at(8, 0)).is_empty());
    // Garbage and a time in the future are the same: nothing, not old upgrades.
    fs::write(&f.src.lock_since, "not a lock-since file").unwrap();
    assert!(gather_from(&f.src, "7", at(8, 0)).is_empty());
    fs::write(&f.src.lock_since, since_file("7", at(9, 0))).unwrap();
    assert!(gather_from(&f.src, "7", at(8, 0)).is_empty());
}

use pikko_os_core::*;
use std::cell::RefCell;
use std::io;
use std::path::Path;

fn sample() -> Journal {
    let mut j = Journal::new(Profile::Converted, 1_700_000_000);
    j.snapshot = Some(SnapshotRef {
        path: "/.snapshots/pre-pikko".into(),
    });
    j.steps.push(Entry {
        step: Step::Divert { path: "/a".into() },
        status: StepStatus::Done,
    });
    j.steps.push(Entry {
        step: Step::Divert { path: "/b".into() },
        status: StepStatus::Intent,
    });
    j
}

struct Failing {
    fail_rename: bool,
    log: RefCell<Vec<&'static str>>,
}

impl FsOps for Failing {
    fn write_synced(&self, p: &Path, d: &[u8]) -> io::Result<()> {
        self.log.borrow_mut().push("write_synced");
        RealFs.write_synced(p, d)
    }
    fn rename(&self, f: &Path, t: &Path) -> io::Result<()> {
        self.log.borrow_mut().push("rename");
        if self.fail_rename {
            return Err(io::Error::other("injected rename failure"));
        }
        RealFs.rename(f, t)
    }
    fn sync_dir(&self, d: &Path) -> io::Result<()> {
        self.log.borrow_mut().push("sync_dir");
        RealFs.sync_dir(d)
    }
    fn create_dir_all(&self, d: &Path) -> io::Result<()> {
        RealFs.create_dir_all(d)
    }
}

#[test]
fn save_is_atomic_and_fsynced() {
    let dir = tempdir("atomic");
    let path = dir.join("conversion.json");
    let old = sample();
    old.save(&path).unwrap();

    let mut newer = old.clone();
    newer.state = JournalState::Applied;
    let fs = Failing {
        fail_rename: true,
        log: RefCell::new(vec![]),
    };
    assert!(newer.save_with(&path, &fs).is_err());
    assert_eq!(
        Journal::load(&path).unwrap().unwrap(),
        old,
        "old file intact"
    );

    let fs = Failing {
        fail_rename: false,
        log: RefCell::new(vec![]),
    };
    newer.save_with(&path, &fs).unwrap();
    assert_eq!(*fs.log.borrow(), ["write_synced", "rename", "sync_dir"]);
    assert_eq!(Journal::load(&path).unwrap().unwrap(), newer);
    assert!(!dir.join("conversion.json.tmp").exists());
}

#[test]
fn intent_entries_are_undone_too() {
    let mut j = sample();
    j.steps.push(Entry {
        step: Step::Divert { path: "/c".into() },
        status: StepStatus::Reverted,
    });
    assert_eq!(j.pending_undo(), vec![1, 0]);
}

#[test]
fn unknown_version_is_refused() {
    let dir = tempdir("version");
    let path = dir.join("conversion.json");
    let mut v = serde_json::to_value(sample()).unwrap();
    v["version"] = serde_json::json!(99);
    std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
    let err = Journal::load(&path).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    assert!(Journal::load(&dir.join("missing.json")).unwrap().is_none());
}

#[test]
fn journal_never_stores_secrets() {
    fn walk(v: &serde_json::Value, bad: &mut Vec<String>) {
        match v {
            serde_json::Value::Object(m) => {
                for (k, val) in m {
                    let l = k.to_lowercase();
                    if ["password", "secret", "key", "token"]
                        .iter()
                        .any(|w| l.contains(w))
                    {
                        bad.push(k.clone());
                    }
                    walk(val, bad);
                }
            }
            serde_json::Value::Array(a) => a.iter().for_each(|x| walk(x, bad)),
            _ => {}
        }
    }
    let mut bad = vec![];
    walk(&serde_json::to_value(sample()).unwrap(), &mut bad);
    assert!(bad.is_empty(), "secret-like fields: {bad:?}");
}

#[test]
fn target_rejects_relative_and_dotdot_and_metachar_paths() {
    let dir = tempdir("target");
    assert!(Target::root(&dir).is_ok());
    assert!(Target::root("/").is_ok(), "library allows /");
    assert_eq!(
        Target::root_from_command_line("/"),
        Err(TargetError::RootRefusedOnCommandLine)
    );
    assert_eq!(Target::root("relative/dir"), Err(TargetError::NotAbsolute));
    assert_eq!(
        Target::root("/tmp/../etc"),
        Err(TargetError::ParentComponent)
    );
    assert_eq!(
        Target::root("/nonexistent-pikko-dir"),
        Err(TargetError::DoesNotExist)
    );
    for bad in [
        "/tmp/a;b",
        "/tmp/a b",
        "/tmp/$HOME",
        "/tmp/`x`",
        "/tmp/a|b",
        "/tmp/a&b",
        "/tmp/*",
        "/tmp/a\nb",
    ] {
        assert!(
            matches!(Target::root(bad), Err(TargetError::ShellMetacharacter(_))),
            "{bad:?} accepted"
        );
    }
    assert_eq!(Target::Host.path(), None);
}

#[test]
fn recorder_records_argv() {
    let r = Recorder::new();
    assert!(
        r.run(&["systemctl", "--root=/x", "enable", "greetd"])
            .unwrap()
            .status
            .success()
    );
    assert_eq!(
        r.calls(),
        vec![vec!["systemctl", "--root=/x", "enable", "greetd"]]
    );
}

fn tempdir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("pikko-core-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

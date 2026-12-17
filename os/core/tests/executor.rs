use pikko_os_core::*;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;
use std::process::Output;
use std::sync::atomic::{AtomicUsize, Ordering};

static N: AtomicUsize = AtomicUsize::new(0);

/// A fresh temp directory (a plain directory, never a real root).
fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "pikko-exec-{}-{}-{}",
        name,
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn facts() -> SystemFacts {
    SystemFacts {
        os_id: "ubuntu".into(),
        version_id: "26.04".into(),
        display_manager: Some("gdm3".into()),
        installed: BTreeSet::new(),
        free_mb_root: 10_000,
        power: PowerFacts {
            has_battery: false,
            on_ac: false,
            battery_percent: None,
        },
        root_fstype: "ext4".into(),
        dpkg_locked: false,
        apt_working: true,
        existing_journal: None,
        in_gnome_session: true,
        session_files: diverted_sessions().iter().map(|s| s.to_string()).collect(),
    }
}

fn converted_steps() -> Vec<Step> {
    plan(Profile::Converted, &facts())
}

/// Records every argv; fails the `fail_at`-th call (0-based) when set, or any
/// call for which `fail_if` is true.
struct Flaky {
    calls: RefCell<Vec<Vec<String>>>,
    fail_nth: Option<usize>,
    fail_if: Option<fn(&[String]) -> bool>,
}

impl Flaky {
    fn ok() -> Flaky {
        Flaky {
            calls: RefCell::new(vec![]),
            fail_nth: None,
            fail_if: None,
        }
    }
    fn nth(n: usize) -> Flaky {
        Flaky {
            fail_nth: Some(n),
            ..Flaky::ok()
        }
    }
    fn when(f: fn(&[String]) -> bool) -> Flaky {
        Flaky {
            fail_if: Some(f),
            ..Flaky::ok()
        }
    }
    fn calls(&self) -> Vec<Vec<String>> {
        self.calls.borrow().clone()
    }
}

fn status(code: i32) -> Output {
    use std::os::unix::process::ExitStatusExt;
    Output {
        status: std::process::ExitStatus::from_raw(code << 8),
        stdout: vec![],
        stderr: vec![],
    }
}

impl Runner for Flaky {
    fn run(&self, argv: &[&str]) -> io::Result<Output> {
        let v: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
        let n = self.calls.borrow().len();
        let fail = self.fail_nth == Some(n) || self.fail_if.is_some_and(|f| f(&v));
        self.calls.borrow_mut().push(v);
        Ok(status(if fail { 1 } else { 0 }))
    }
}

fn noop(_: Progress) {}

fn step_argvs(steps: &[Step], d: Direction, t: &Target) -> Vec<Vec<String>> {
    steps.iter().flat_map(|s| argv(s, d, t)).collect()
}

#[test]
fn apply_then_undo_replays_backwards() {
    let dir = tmp("backwards");
    let jp = dir.join("conversion.json");
    let steps = converted_steps();
    let r = Recorder::new();
    let seen = RefCell::new(Vec::new());
    let progress = |p: Progress| seen.borrow_mut().push((p.done, p.total, p.words));
    let ex = Executor {
        runner: &r,
        target: Target::Host,
        journal_path: jp.clone(),
        progress: &progress,
    };
    ex.apply(steps.clone()).unwrap();

    let applied = Journal::load(&jp).unwrap().unwrap();
    assert_eq!(applied.state, JournalState::Applied);
    assert!(applied.steps.iter().all(|e| e.status == StepStatus::Done));
    let seen = seen.borrow();
    assert_eq!(seen.len(), steps.len());
    assert_eq!(
        seen.last().map(|p| (p.0, p.1)),
        Some((steps.len(), steps.len()))
    );
    assert!(seen.iter().all(|p| !p.2.is_empty()));

    ex.undo().unwrap();
    let mut want = step_argvs(&steps, Direction::Apply, &Target::Host);
    let mut back: Vec<Vec<String>> = Vec::new();
    for s in steps.iter().rev() {
        back.extend(argv(s, Direction::Undo, &Target::Host));
    }
    want.extend(back);
    assert_eq!(r.calls(), want);

    let undone = Journal::load(&jp).unwrap().unwrap();
    assert_eq!(undone.state, JournalState::Undone);
    assert!(
        undone
            .steps
            .iter()
            .all(|e| e.status == StepStatus::Reverted)
    );
}

#[test]
fn failing_step_triggers_automatic_undo_of_done_steps() {
    let dir = tmp("fail");
    let jp = dir.join("conversion.json");
    let steps = converted_steps();
    assert!(steps.len() >= 4);
    // Call 0 is step 0, call 1 is step 1, call 2 is step 2 (one argv each): fail step 2.
    let r = Flaky::nth(2);
    let ex = Executor {
        runner: &r,
        target: Target::Host,
        journal_path: jp.clone(),
        progress: &noop,
    };
    let err = ex.apply(steps.clone()).unwrap_err();
    match err {
        ConvertError::Step { index, words } => {
            assert_eq!(index, 2);
            assert!(!words.is_empty());
        }
        other => panic!("wrong error {other:?}"),
    }
    let mut want = step_argvs(&steps[..3], Direction::Apply, &Target::Host);
    for s in steps[..3].iter().rev() {
        want.extend(argv(s, Direction::Undo, &Target::Host));
    }
    assert_eq!(
        r.calls(),
        want,
        "the failed step is undone too, newest first"
    );
    let j = Journal::load(&jp).unwrap().unwrap();
    assert_eq!(j.state, JournalState::Undone);
    assert_eq!(j.steps.len(), 3, "later steps never started");
    assert!(j.steps.iter().all(|e| e.status == StepStatus::Reverted));
}

#[test]
fn undo_is_idempotent_after_a_crash() {
    let dir = tmp("idem");
    let jp = dir.join("conversion.json");
    let steps = converted_steps();
    // A crash in the middle: step 0 done, step 1 done, step 2 intent only.
    let mut j = Journal::new(Profile::Converted, 1);
    for (i, st) in [StepStatus::Done, StepStatus::Done, StepStatus::Intent]
        .into_iter()
        .enumerate()
    {
        j.steps.push(Entry {
            step: steps[i].clone(),
            status: st,
        });
    }
    j.save(&jp).unwrap();

    let r = Recorder::new();
    let ex = Executor {
        runner: &r,
        target: Target::Host,
        journal_path: jp.clone(),
        progress: &noop,
    };
    ex.undo().unwrap();
    let mut want = Vec::new();
    for s in steps[..3].iter().rev() {
        want.extend(argv(s, Direction::Undo, &Target::Host));
    }
    assert_eq!(r.calls(), want);
    let first = Journal::load(&jp).unwrap().unwrap();
    assert_eq!(first.state, JournalState::Undone);
    assert!(first.steps.iter().all(|e| e.status == StepStatus::Reverted));

    // Running it again changes nothing and is not an error.
    ex.undo().unwrap();
    assert_eq!(r.calls(), want);

    // An undo that itself crashed half way: only the unreverted entries replay.
    let mut half = first.clone();
    half.state = JournalState::Undoing;
    half.steps[0].status = StepStatus::Done;
    half.steps[1].status = StepStatus::Done;
    half.save(&jp).unwrap();
    let r2 = Recorder::new();
    let ex2 = Executor {
        runner: &r2,
        target: Target::Host,
        journal_path: jp.clone(),
        progress: &noop,
    };
    ex2.undo().unwrap();
    let mut want2 = Vec::new();
    for s in steps[..2].iter().rev() {
        want2.extend(argv(s, Direction::Undo, &Target::Host));
    }
    assert_eq!(r2.calls(), want2);

    // No journal at all: nothing to undo.
    let none = Executor {
        runner: &r2,
        target: Target::Host,
        journal_path: dir.join("missing.json"),
        progress: &noop,
    };
    none.undo().unwrap();
}

#[test]
fn apply_refuses_to_overwrite_a_live_journal() {
    let dir = tmp("live");
    let jp = dir.join("conversion.json");
    let steps = converted_steps();
    let r = Recorder::new();
    let ex = Executor {
        runner: &r,
        target: Target::Host,
        journal_path: jp,
        progress: &noop,
    };
    ex.apply(steps.clone()).unwrap();
    let n = r.calls().len();
    assert!(matches!(ex.apply(steps), Err(ConvertError::Journal(_))));
    assert_eq!(r.calls().len(), n, "nothing ran the second time");
}

#[test]
fn journal_hash_of_home_is_irrelevant() {
    let dir = tmp("home");
    let jp = dir.join("conversion.json");
    let r = Recorder::new();
    let root = Target::root(&dir).unwrap();
    let ex = Executor {
        runner: &r,
        target: root,
        journal_path: jp,
        progress: &noop,
    };
    ex.apply(converted_steps()).unwrap();
    ex.undo().unwrap();
    assert!(!r.calls().is_empty());
    for call in r.calls() {
        for a in &call {
            assert!(!a.starts_with("/home") && !a.contains("/home/"), "{call:?}");
        }
    }
    let host = Recorder::new();
    let ex = Executor {
        runner: &host,
        target: Target::Host,
        journal_path: tmp("home2").join("j.json"),
        progress: &noop,
    };
    ex.apply(converted_steps()).unwrap();
    ex.undo().unwrap();
    for call in host.calls() {
        assert!(call.iter().all(|a| !a.contains("/home")), "{call:?}");
    }
}

fn is_mount(c: &[String]) -> bool {
    c.first().map(String::as_str) == Some("mount")
}
fn is_umount(c: &[String]) -> bool {
    c.first().map(String::as_str) == Some("umount")
}

#[test]
fn chroot_binds_are_unmounted_even_on_failure() {
    let dir = tmp("chroot");
    let root = dir.to_string_lossy().into_owned();
    let jp = dir.join("conversion.json");
    let steps = plan_image(); // enable greetd, then BootTheme (chroot)
    // Fail the boot-theme enable (the chroot call).
    let r = Flaky::when(|c| {
        c.first().map(String::as_str) == Some("chroot")
            && c.last().map(String::as_str) == Some("enable")
    });
    let ex = Executor {
        runner: &r,
        target: Target::root(&dir).unwrap(),
        journal_path: jp.clone(),
        progress: &noop,
    };
    assert!(matches!(
        ex.apply(steps.clone()),
        Err(ConvertError::Step { index: 1, .. })
    ));
    let calls = r.calls();
    let binds: Vec<&Vec<String>> = calls.iter().filter(|c| is_mount(c)).collect();
    assert_eq!(binds.len(), 3);
    for (b, d) in binds.iter().zip(["proc", "sys", "dev"]) {
        assert_eq!(
            **b,
            vec![
                "mount".to_string(),
                "--bind".into(),
                format!("/{d}"),
                format!("{root}/{d}")
            ]
        );
    }
    // All binds come before any step, all unmounts after the last call that is not an unmount.
    assert!(calls[..3].iter().all(|c| is_mount(c)));
    let tail = &calls[calls.len() - 3..];
    assert_eq!(
        tail,
        [
            vec!["umount".to_string(), format!("{root}/dev")],
            vec!["umount".to_string(), format!("{root}/sys")],
            vec!["umount".to_string(), format!("{root}/proc")],
        ]
    );
    assert_eq!(calls.iter().filter(|c| is_umount(c)).count(), 3);
    // The automatic undo (disable of the theme, then greetd) ran inside the binds.
    let undo_theme = calls
        .iter()
        .position(|c| {
            c.first().map(String::as_str) == Some("chroot")
                && c.last().map(String::as_str) == Some("disable")
        })
        .expect("boot theme undone");
    assert!(undo_theme < calls.len() - 3);

    // A standalone undo binds and unmounts too; a Host target never mounts.
    let r2 = Recorder::new();
    let ex2 = Executor {
        runner: &r2,
        target: Target::root(&dir).unwrap(),
        journal_path: jp,
        progress: &noop,
    };
    let mut j = Journal::new(Profile::Image, 1);
    j.steps.push(Entry {
        step: Step::BootTheme,
        status: StepStatus::Done,
    });
    j.save(&ex2.journal_path).unwrap();
    ex2.undo().unwrap();
    let c2 = r2.calls();
    assert_eq!(c2.iter().filter(|c| is_mount(c)).count(), 3);
    assert_eq!(c2.iter().filter(|c| is_umount(c)).count(), 3);

    let r3 = Recorder::new();
    let ex3 = Executor {
        runner: &r3,
        target: Target::Host,
        journal_path: tmp("hostbind").join("j.json"),
        progress: &noop,
    };
    ex3.apply(steps).unwrap();
    assert!(r3.calls().iter().all(|c| !is_mount(c) && !is_umount(c)));
}

#[test]
fn journal_path_is_inside_a_root_target() {
    let dir = tmp("jp");
    let t = Target::root(&dir).unwrap();
    assert_eq!(
        journal_path_for(&t),
        dir.join("var/lib/pikko/conversion.json")
    );
    assert_eq!(journal_path_for(&Target::Host), PathBuf::from(JOURNAL_PATH));
}

fn image_root(os_release: bool) -> PathBuf {
    let d = tmp("image");
    std::fs::create_dir_all(d.join("etc")).unwrap();
    if os_release {
        std::fs::write(d.join("etc/os-release"), "ID=ubuntu\n").unwrap();
    }
    d
}

fn args(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn image_steps_refuses_slash_and_extra_args() {
    let good = image_root(true);
    let g = good.to_string_lossy().into_owned();
    let file = good.join("etc/os-release");
    let f = file.to_string_lossy().into_owned();
    let noosr = image_root(false);
    let n = noosr.to_string_lossy().into_owned();
    let link = good.join("link-to-slash");
    std::os::unix::fs::symlink("/", &link).unwrap();
    let l = link.to_string_lossy().into_owned();

    let bad: Vec<Vec<String>> = vec![
        args(&[]),
        args(&["apply"]),
        args(&["apply", "--root"]),
        args(&["apply", "--root", "/"]),
        args(&["apply", "--root", "//"]),
        args(&["apply", "--root", "/."]),
        args(&["apply", "--root", &l]),
        args(&["apply", "--root", &f]),
        args(&["apply", "--root", &n]),
        args(&["apply", "--root", "relative/dir"]),
        args(&["apply", "--root", "/definitely/not/here"]),
        args(&["apply", "--root", &g, "extra"]),
        args(&["apply", "--root", &g, "--profile", "converted"]),
        args(&["apply", &format!("--root={g}")]),
        args(&["undo", "--root", &g]),
        args(&["--root", &g, "apply"]),
    ];
    for a in &bad {
        let r = Recorder::new();
        assert!(image_steps(a, &r).is_err(), "should refuse {a:?}");
        assert!(r.calls().is_empty(), "ran something for {a:?}");
    }

    // The real binary agrees (refusals run nothing, so this is safe anywhere).
    let exe = env!("CARGO_BIN_EXE_pikko-image-steps");
    for a in [
        args(&["apply", "--root", "/"]),
        args(&["apply", "--root", &g, "x"]),
    ] {
        let out = std::process::Command::new(exe).args(&a).output().unwrap();
        assert!(!out.status.success(), "{a:?}");
    }
    assert!(!good.join("var/lib/pikko/conversion.json").exists());
}

#[test]
fn image_steps_applies_the_image_profile_to_a_root() {
    let good = std::fs::canonicalize(image_root(true)).unwrap(); // the tool resolves symlinks
    let g = good.to_string_lossy().into_owned();
    let r = Recorder::new();
    image_steps(&args(&["apply", "--root", &g]), &r).unwrap();
    let calls = r.calls();
    assert!(calls.iter().any(|c| c
        == &vec![
            "systemctl".to_string(),
            format!("--root={g}"),
            "enable".into(),
            "greetd.service".into()
        ]));
    assert!(
        calls
            .iter()
            .any(|c| c.first().map(String::as_str) == Some("chroot")
                && c.last().map(String::as_str) == Some("enable"))
    );
    let j = Journal::load(&good.join("var/lib/pikko/conversion.json"))
        .unwrap()
        .unwrap();
    assert_eq!(j.profile, Profile::Image);
    assert_eq!(j.state, JournalState::Applied);
}

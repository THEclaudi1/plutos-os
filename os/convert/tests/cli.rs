//! The helper, the CLI and the UI backend, with a recording runner and a throwaway
//! directory standing in for the system. Nothing here touches the real system.

use pikko_convert::cli::{self, CliEnv};
use pikko_convert::helper::{self, HelperEnv, parse_args};
use pikko_convert::launcher::RecordingLauncher;
use pikko_convert::status::ConvertStatus;
use pikko_convert::ui_backend::{ConvertCall, UiBackend};
use pikko_convert::{HELPER_PATH, PROGRESS_PATH};
use pikko_os_core::{
    Entry, JOURNAL_PATH, Journal, JournalState, Profile, Recorder, SnapshotRef, Step, StepStatus,
    Target,
};
use std::path::{Path, PathBuf};
use std::process::Command;

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

/// A tree that looks like a stock Ubuntu 26.04 desktop to the preflight.
fn fake_root(btrfs: bool) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    let w = |p: &str, c: &str| {
        let f = r.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, c).unwrap();
    };
    w("etc/os-release", "ID=ubuntu\nVERSION_ID=\"26.04\"\n");
    w("etc/X11/default-display-manager", "/usr/sbin/gdm3\n");
    w(
        "usr/share/wayland-sessions/ubuntu.desktop",
        "[Desktop Entry]\n",
    );
    let fs = if btrfs { "btrfs" } else { "ext4" };
    w(
        "proc/self/mountinfo",
        &format!("25 1 0:23 / / rw,relatime - {fs} /dev/vda2 rw\n"),
    );
    d
}

struct Fixture {
    root: tempfile::TempDir,
    rec: Recorder,
}

impl Fixture {
    fn new(btrfs: bool) -> Self {
        Fixture {
            root: fake_root(btrfs),
            rec: Recorder::new(),
        }
    }
    fn journal_path(&self) -> PathBuf {
        self.root.path().join(JOURNAL_PATH.trim_start_matches('/'))
    }
    fn progress_path(&self) -> PathBuf {
        self.root.path().join("run/pikko/convert-progress")
    }
    fn env(&self, is_root: bool, now: u64) -> HelperEnv<'_> {
        HelperEnv {
            runner: &self.rec,
            target: Target::root(self.root.path()).unwrap(),
            is_root,
            now_unix: now,
            progress_path: self.progress_path(),
        }
    }
    fn run(&self, is_root: bool, now: u64, args: &[&str]) -> (i32, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = helper::run(&s(args), &self.env(is_root, now), &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }
    fn journal(&self) -> Journal {
        Journal::load(&self.journal_path()).unwrap().unwrap()
    }
}

fn applied_journal(unused_since: Option<u64>) -> Journal {
    let mut j = Journal::new(Profile::Converted, 1_000);
    j.state = JournalState::Applied;
    j.snapshot = Some(SnapshotRef {
        path: "/.snapshots/pikko-pre-convert".into(),
    });
    j.gnome_unused_since_unix = unused_since;
    j.steps.push(Entry {
        step: Step::BootTheme,
        status: StepStatus::Done,
    });
    j
}

#[test]
fn helper_rejects_unknown_subcommand_and_extra_args() {
    let bad: &[&[&str]] = &[
        &[],
        &["frobnicate"],
        &["apply", "extra"],
        &["apply", "--root", "/tmp"],
        &["--root", "/tmp", "apply"],
        &["undo", "/etc"],
        &["undo", "--root=/"],
        &["status", "--json", "x"],
        &["status", "--yaml"],
        &["remove-gnome", "gdm3"],
        &["APPLY"],
        &["apply", ""],
    ];
    for args in bad {
        assert_eq!(parse_args(&s(args)), None, "{args:?} must not parse");
        let out = Command::new(env!("CARGO_BIN_EXE_pikko-convert-helper"))
            .args(*args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?} must exit 2");
        assert!(out.stdout.is_empty(), "{args:?} printed to stdout");
    }
    for (args, want) in [
        (&["apply"][..], "apply"),
        (&["undo"][..], "undo"),
        (&["status"][..], "status"),
        (&["status", "--json"][..], "status-json"),
        (&["remove-gnome"][..], "remove-gnome"),
    ] {
        let got = parse_args(&s(args)).unwrap_or_else(|| panic!("{args:?} should parse"));
        assert_eq!(got.name(), want);
    }
}

#[test]
fn status_json_round_trips() {
    let f = Fixture::new(false);
    let mut j = applied_journal(Some(1_000));
    j.state = JournalState::Applied;
    j.save(&f.journal_path()).unwrap();
    let now = 1_000 + 31 * 86_400;
    let (code, out, _) = f.run(false, now, &["status", "--json"]);
    assert_eq!(code, 0);
    let st: ConvertStatus = serde_json::from_str(&out).expect("status --json is a ConvertStatus");
    assert_eq!(st.state, JournalState::Applied);
    assert!(st.can_undo);
    assert_eq!(
        st.snapshot.as_deref(),
        Some("/.snapshots/pikko-pre-convert")
    );
    let offer = st.removal_offer.clone().expect("30 days passed");
    assert_eq!(offer.words, "Remove the old Ubuntu desktop (frees ~1.5 GB)");
    let again: ConvertStatus = serde_json::from_str(&serde_json::to_string(&st).unwrap()).unwrap();
    assert_eq!(again, st);
    // Reading the status needs no root and runs nothing.
    assert!(f.rec.calls().is_empty());

    // Before 30 days: no offer.
    let (_, out, _) = f.run(false, 1_000 + 5 * 86_400, &["status", "--json"]);
    let st: ConvertStatus = serde_json::from_str(&out).unwrap();
    assert_eq!(st.removal_offer, None);
}

#[test]
fn status_without_a_journal_means_nothing_converted() {
    let f = Fixture::new(false);
    let (code, out, _) = f.run(false, 5, &["status", "--json"]);
    assert_eq!(code, 0);
    let st: ConvertStatus = serde_json::from_str(&out).unwrap();
    assert_eq!(st.state, JournalState::Undone);
    assert!(!st.can_undo);
    assert_eq!(st.snapshot, None);
    let (_, text, _) = f.run(false, 5, &["status"]);
    assert!(text.contains("not switched"), "{text}");
}

#[test]
fn undo_without_journal_says_nothing_to_undo() {
    let f = Fixture::new(false);
    let (code, out, _) = f.run(true, 5, &["undo"]);
    assert_eq!(code, 0);
    assert!(out.to_lowercase().contains("nothing to undo"), "{out}");
    assert!(f.rec.calls().is_empty(), "nothing may run");
    // Not even root is needed to be told there is nothing to do.
    let (code, out, _) = f.run(false, 5, &["undo"]);
    assert_eq!(code, 0);
    assert!(out.to_lowercase().contains("nothing to undo"), "{out}");
}

#[test]
fn cli_undo_as_root_does_not_call_pkexec() {
    let l = RecordingLauncher::new(0);
    let env = |is_root| CliEnv {
        launcher: &l,
        is_root,
        journal_path: PathBuf::from("/nonexistent/conversion.json"),
        now_unix: 1,
    };
    let (mut o, mut e) = (Vec::new(), Vec::new());
    assert_eq!(cli::run(&s(&["--undo"]), &env(true), &mut o, &mut e), 0);
    assert_eq!(l.calls(), vec![s(&[HELPER_PATH, "undo"])]);
    assert!(l.calls().iter().all(|c| c[0] != "pkexec"));

    let l2 = RecordingLauncher::new(0);
    let env2 = CliEnv {
        launcher: &l2,
        is_root: false,
        journal_path: PathBuf::from("/nonexistent/conversion.json"),
        now_unix: 1,
    };
    assert_eq!(cli::run(&s(&["--undo"]), &env2, &mut o, &mut e), 0);
    assert_eq!(l2.calls(), vec![s(&["pkexec", HELPER_PATH, "undo"])]);

    // The helper's exit code is the CLI's.
    let l3 = RecordingLauncher::new(1);
    let env3 = CliEnv {
        launcher: &l3,
        is_root: true,
        journal_path: PathBuf::from("/nonexistent/conversion.json"),
        now_unix: 1,
    };
    assert_eq!(cli::run(&s(&["--undo"]), &env3, &mut o, &mut e), 1);
}

#[test]
fn cli_refuses_anything_else() {
    let l = RecordingLauncher::new(0);
    let env = CliEnv {
        launcher: &l,
        is_root: true,
        journal_path: PathBuf::from("/nonexistent/conversion.json"),
        now_unix: 1,
    };
    for args in [
        &["--root", "/"][..],
        &["--undo", "now"],
        &["--status", "--yaml"],
        &["apply"],
        &["/etc"],
    ] {
        let (mut o, mut e) = (Vec::new(), Vec::new());
        assert_eq!(cli::run(&s(args), &env, &mut o, &mut e), 2, "{args:?}");
    }
    assert!(l.calls().is_empty());
}

#[test]
fn cli_status_reads_the_journal_without_running_anything() {
    let dir = tempfile::tempdir().unwrap();
    let jp = dir.path().join("conversion.json");
    applied_journal(None).save(&jp).unwrap();
    let l = RecordingLauncher::new(0);
    let env = CliEnv {
        launcher: &l,
        is_root: false,
        journal_path: jp,
        now_unix: 2_000,
    };
    let (mut o, mut e) = (Vec::new(), Vec::new());
    assert_eq!(
        cli::run(&s(&["--status", "--json"]), &env, &mut o, &mut e),
        0
    );
    let st: ConvertStatus = serde_json::from_slice(&o).unwrap();
    assert!(st.can_undo);
    let (mut o, mut e) = (Vec::new(), Vec::new());
    assert_eq!(cli::run(&s(&["--status"]), &env, &mut o, &mut e), 0);
    let text = String::from_utf8(o).unwrap();
    assert!(text.contains("sudo pikko-convert --undo"), "{text}");
    assert!(l.calls().is_empty());
}

#[test]
fn apply_needs_root_and_runs_nothing_without_it() {
    let f = Fixture::new(false);
    let (code, _, err) = f.run(false, 5, &["apply"]);
    assert_eq!(code, 1);
    assert!(err.contains("administrator"), "{err}");
    assert!(f.rec.calls().is_empty());
    assert!(!f.journal_path().exists());
}

#[test]
fn apply_refuses_in_plain_words_before_any_change() {
    let f = Fixture::new(false);
    std::fs::write(
        f.root.path().join("etc/os-release"),
        "ID=debian\nVERSION_ID=\"13\"\n",
    )
    .unwrap();
    let (code, _, err) = f.run(true, 5, &["apply"]);
    assert_eq!(code, 1);
    assert!(err.contains("26.04"), "{err}");
    assert!(!f.journal_path().exists(), "no journal on a refusal");
    // Only the read-only package query may have run.
    assert!(f.rec.calls().iter().all(|c| c[0] == "dpkg-query"));
}

#[test]
fn apply_on_ext4_records_steps_and_streams_progress() {
    let f = Fixture::new(false);
    let (code, _, err) = f.run(true, 7_777, &["apply"]);
    assert_eq!(code, 0, "{err}");
    let j = f.journal();
    assert_eq!(j.state, JournalState::Applied);
    assert_eq!(j.profile, Profile::Converted);
    assert_eq!(j.gnome_unused_since_unix, Some(7_777));
    assert_eq!(j.snapshot, None, "no snapshot on ext4");
    assert!(
        !f.rec.calls().iter().any(|c| c[0] == "btrfs"),
        "no btrfs command on ext4"
    );
    let text = std::fs::read_to_string(f.progress_path()).unwrap();
    let lines: Vec<serde_json::Value> = text
        .lines()
        .map(|l| serde_json::from_str(l).expect("NDJSON"))
        .collect();
    assert!(!lines.is_empty());
    let last = lines.last().unwrap();
    assert_eq!(last["done"], last["total"]);
    assert!(last["words"].is_string());
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(f.progress_path())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o644);
    }
    // No secret-looking names anywhere in what is streamed or recorded.
    let all = format!(
        "{text}{}",
        std::fs::read_to_string(f.journal_path()).unwrap()
    );
    for w in ["password", "passphrase", "secret", "token"] {
        assert!(!all.to_lowercase().contains(w), "{w} in the record");
    }
    // A second apply is refused: the first is still undoable.
    let (code, _, err) = f.run(true, 8_000, &["apply"]);
    assert_eq!(code, 1);
    assert!(!err.is_empty());
}

#[test]
fn apply_on_btrfs_takes_the_snapshot_first() {
    let f = Fixture::new(true);
    let (code, _, err) = f.run(true, 9, &["apply"]);
    assert_eq!(code, 0, "{err}");
    let root = f.root.path().to_string_lossy().into_owned();
    let calls = f.rec.calls();
    let first_non_query = calls.iter().find(|c| c[0] != "dpkg-query").unwrap();
    assert_eq!(
        first_non_query,
        &s(&[
            "btrfs",
            "subvolume",
            "snapshot",
            "-r",
            &root,
            &format!("{root}/.snapshots/pikko-pre-convert"),
        ])
    );
    let j = f.journal();
    assert_eq!(
        j.snapshot,
        Some(SnapshotRef {
            path: format!("{root}/.snapshots/pikko-pre-convert")
        })
    );
    assert!(matches!(j.steps[0].step, Step::SnapshotTaken { .. }));
}

#[test]
fn undo_replays_the_journal() {
    let f = Fixture::new(false);
    assert_eq!(f.run(true, 1, &["apply"]).0, 0);
    let before = f.rec.calls().len();
    let (code, out, err) = f.run(true, 2, &["undo"]);
    assert_eq!(code, 0, "{err}");
    assert!(f.rec.calls().len() > before);
    assert_eq!(f.journal().state, JournalState::Undone);
    assert!(out.contains("back"), "{out}");
    // Undo needs root once there is something to do.
    assert_eq!(f.run(true, 3, &["apply"]).0, 0);
    let (code, _, err) = f.run(false, 4, &["undo"]);
    assert_eq!(code, 1);
    assert!(err.contains("administrator"), "{err}");
}

#[test]
fn remove_gnome_waits_for_the_offer_then_removes_and_blocks_undo() {
    let f = Fixture::new(false);
    applied_journal(Some(1_000))
        .save(&f.journal_path())
        .unwrap();
    let (code, _, err) = f.run(true, 1_000 + 86_400, &["remove-gnome"]);
    assert_eq!(code, 1);
    assert!(!err.is_empty());
    assert!(f.rec.calls().is_empty());

    let (code, _, err) = f.run(true, 1_000 + 31 * 86_400, &["remove-gnome"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        f.rec.calls(),
        vec![pikko_os_core::removal_argv()],
        "exactly the fixed removal argv"
    );
    assert_eq!(f.journal().state, JournalState::GnomeRemoved);
    let (code, _, err) = f.run(true, 1_000 + 32 * 86_400, &["undo"]);
    assert_eq!(code, 1);
    assert!(err.contains("ubuntu-desktop-minimal"), "{err}");
}

#[test]
fn release_helper_has_no_test_hooks() {
    const HOOK: &[u8] = b"PIKKO_CONVERT_OFFLINE";
    fn contains(hay: &[u8]) -> bool {
        hay.windows(HOOK.len()).any(|w| w == HOOK)
    }
    // Positive control: a build with the feature has the hook.
    if cfg!(feature = "test-hooks") {
        let hooked = std::fs::read(env!("CARGO_BIN_EXE_pikko-convert-helper")).unwrap();
        assert!(contains(&hooked), "the test-hooks build lost its hook");
    }
    // The shipped build: no features, release profile, own target directory.
    let dir = tempfile::tempdir().unwrap();
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let st = Command::new(cargo)
        .args([
            "build",
            "--release",
            "--quiet",
            "--bin",
            "pikko-convert-helper",
        ])
        .arg("--manifest-path")
        .arg(&manifest)
        .env("CARGO_TARGET_DIR", dir.path())
        .status()
        .unwrap();
    assert!(st.success(), "release build failed");
    let bin = std::fs::read(dir.path().join("release/pikko-convert-helper")).unwrap();
    assert!(!contains(&bin), "the release helper contains the test hook");
    let cli = std::fs::read(dir.path().join("release/pikko-convert")).unwrap_or_default();
    assert!(!contains(&cli));
}

#[test]
fn the_feature_is_not_a_default() {
    let toml =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap();
    assert!(!toml.contains("default ="), "no default features at all");
}

// ---- ui_backend -------------------------------------------------------------------

fn backend<'a>(f: &'a Fixture, l: &'a RecordingLauncher, is_root: bool, now: u64) -> UiBackend<'a> {
    UiBackend {
        runner: &f.rec,
        launcher: l,
        is_root,
        facts_root: f.root.path().to_path_buf(),
        journal_path: f.journal_path(),
        progress_path: f.progress_path(),
        now_unix: now,
    }
}

#[test]
fn ui_start_and_undo_go_through_the_polkit_helper() {
    let f = Fixture::new(false);
    let l = RecordingLauncher::new(0);
    let b = backend(&f, &l, false, 1);
    b.handle(ConvertCall::Start).unwrap();
    b.handle(ConvertCall::Undo).unwrap();
    assert_eq!(
        l.spawned(),
        vec![
            s(&["pkexec", HELPER_PATH, "apply"]),
            s(&["pkexec", HELPER_PATH, "undo"])
        ]
    );
}

#[test]
fn ui_restart_asks_logind_to_reboot_with_the_interactive_flag() {
    let f = Fixture::new(false);
    let l = RecordingLauncher::new(0);
    backend(&f, &l, false, 1)
        .handle(ConvertCall::Restart)
        .unwrap();
    assert_eq!(
        f.rec.calls(),
        vec![s(&[
            "busctl",
            "call",
            "org.freedesktop.login1",
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
            "Reboot",
            "b",
            "true"
        ])]
    );
}

#[test]
fn ui_preflight_status_and_removal() {
    let f = Fixture::new(false);
    let l = RecordingLauncher::new(0);
    let b = backend(&f, &l, false, 1);
    let v = b.handle(ConvertCall::Preflight).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["refusals"].as_array().unwrap().len(), 0);

    std::fs::write(f.root.path().join("etc/os-release"), "ID=debian\n").unwrap();
    let v = b.handle(ConvertCall::Preflight).unwrap();
    assert_eq!(v["ok"], false);
    assert!(v["refusals"][0].as_str().unwrap().contains("26.04"));

    // Status carries the ConvertStatus and the last progress line.
    applied_journal(Some(1_000))
        .save(&f.journal_path())
        .unwrap();
    std::fs::create_dir_all(f.progress_path().parent().unwrap()).unwrap();
    std::fs::write(
        f.progress_path(),
        "{\"done\":1,\"total\":3,\"words\":\"a\"}\n{\"done\":2,\"total\":3,\"words\":\"b\"}\n",
    )
    .unwrap();
    let v = b.handle(ConvertCall::Status).unwrap();
    assert_eq!(v["status"]["state"], "Applied");
    assert_eq!(v["progress"]["done"], 2);

    // Removing the old desktop is refused before the 30 days are up, nothing is launched.
    assert!(b.handle(ConvertCall::RemoveOldDesktop).is_err());
    assert!(l.spawned().is_empty());
    let late = backend(&f, &l, false, 1_000 + 31 * 86_400);
    late.handle(ConvertCall::RemoveOldDesktop).unwrap();
    assert_eq!(
        l.spawned(),
        vec![s(&["pkexec", HELPER_PATH, "remove-gnome"])]
    );
}

#[test]
fn convert_call_has_no_variant_that_takes_a_path() {
    // Exhaustive match: adding a variant with a payload breaks this test's compile.
    for c in [
        ConvertCall::Preflight,
        ConvertCall::Start,
        ConvertCall::Status,
        ConvertCall::Undo,
        ConvertCall::RemoveOldDesktop,
        ConvertCall::Restart,
    ] {
        match c {
            ConvertCall::Preflight
            | ConvertCall::Start
            | ConvertCall::Status
            | ConvertCall::Undo
            | ConvertCall::RemoveOldDesktop
            | ConvertCall::Restart => {}
        }
    }
    assert_eq!(PROGRESS_PATH, "/run/pikko/convert-progress");
}

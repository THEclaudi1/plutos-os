//! `pikko-convert-helper {apply|undo|status [--json]|remove-gnome}`.
//!
//! Runs as root on the live system. Only these exact command lines are accepted;
//! there is no root, path or package argument, and anything else exits 2 before
//! doing a thing. Polkit's `org.pikkoos.convert` action names this program, so
//! Ubuntu's own prompt asks for the password.

use crate::status::{self, load_status};
use pikko_os_core::{
    ConvertError, Executor, Journal, JournalState, Profile, Progress, Refusal, Runner, SnapshotRef,
    Step, Target, facts_from_root, journal_path_for, mark_removed, plan, preflight, removal_argv,
    removal_offer,
};
use std::io::Write;
use std::path::{Path, PathBuf};

const NEED_ADMIN: &str = "This needs the computer's administrator. \
    Run it with pikko-convert, which asks for the password the usual way.";
const NOTHING_TO_UNDO: &str = "There is nothing to undo.";
const SNAPSHOT_DIR: &str = ".snapshots";
const SNAPSHOT_NAME: &str = "pikko-pre-convert";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperCmd {
    Apply,
    Undo,
    Status { json: bool },
    RemoveGnome,
}

impl HelperCmd {
    pub fn name(&self) -> &'static str {
        match self {
            HelperCmd::Apply => "apply",
            HelperCmd::Undo => "undo",
            HelperCmd::Status { json: false } => "status",
            HelperCmd::Status { json: true } => "status-json",
            HelperCmd::RemoveGnome => "remove-gnome",
        }
    }
}

/// The accepted command lines, exactly. `None` for everything else.
pub fn parse_args(args: &[String]) -> Option<HelperCmd> {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["apply"] => Some(HelperCmd::Apply),
        ["undo"] => Some(HelperCmd::Undo),
        ["status"] => Some(HelperCmd::Status { json: false }),
        ["status", "--json"] => Some(HelperCmd::Status { json: true }),
        ["remove-gnome"] => Some(HelperCmd::RemoveGnome),
        _ => None,
    }
}

pub struct HelperEnv<'a> {
    pub runner: &'a dyn Runner,
    /// `Host` in a release build; `Root("/")` only with the `test-hooks` feature.
    pub target: Target,
    pub is_root: bool,
    pub now_unix: u64,
    pub progress_path: PathBuf,
}

fn facts_root(t: &Target) -> PathBuf {
    t.path()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| "/".into())
}

fn say(w: &mut dyn Write, text: &str) {
    let _ = writeln!(w, "{text}");
}

pub fn run(args: &[String], env: &HelperEnv, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let Some(cmd) = parse_args(args) else {
        say(
            err,
            "usage: pikko-convert-helper apply|undo|status [--json]|remove-gnome",
        );
        return 2;
    };
    match cmd {
        HelperCmd::Status { json } => cmd_status(env, json, out, err),
        HelperCmd::Undo => cmd_undo(env, out, err),
        HelperCmd::Apply => cmd_apply(env, out, err),
        HelperCmd::RemoveGnome => cmd_remove_gnome(env, out, err),
    }
}

fn cmd_status(env: &HelperEnv, json: bool, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    match load_status(&journal_path_for(&env.target), env.now_unix) {
        Ok(st) => {
            if json {
                say(out, &serde_json::to_string_pretty(&st).unwrap_or_default());
            } else {
                say(out, &status::words(&st));
            }
            0
        }
        Err(e) => {
            say(
                err,
                &format!("The conversion record could not be read: {e}"),
            );
            1
        }
    }
}

fn cmd_undo(env: &HelperEnv, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let jp = journal_path_for(&env.target);
    match Journal::load(&jp) {
        Ok(None) => {
            say(out, NOTHING_TO_UNDO);
            return 0;
        }
        Ok(Some(j)) if j.state == JournalState::Undone => {
            say(out, NOTHING_TO_UNDO);
            return 0;
        }
        Ok(Some(_)) => {}
        Err(e) => {
            say(
                err,
                &format!("The conversion record could not be read: {e}"),
            );
            return 1;
        }
    }
    if !env.is_root {
        say(err, NEED_ADMIN);
        return 1;
    }
    let progress = |p: Progress| eprintln!("[{}/{}] {}", p.done, p.total, p.words);
    let ex = Executor {
        runner: env.runner,
        target: env.target.clone(),
        journal_path: jp,
        progress: &progress,
    };
    match ex.undo() {
        Ok(()) => {
            say(
                out,
                "Everything is back as it was. Restart to see the Ubuntu desktop again.",
            );
            0
        }
        Err(e) => {
            say(err, &e.to_string());
            1
        }
    }
}

fn write_progress_line(path: &Path, line: &serde_json::Value) {
    use std::io::Write as _;
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
}

fn reset_progress(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755));
    }
    let f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .open(path)?;
    // The process umask may have narrowed the mode.
    f.set_permissions(std::fs::Permissions::from_mode(0o644))
}

fn cmd_apply(env: &HelperEnv, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    if !env.is_root {
        say(err, NEED_ADMIN);
        return 1;
    }
    let root = facts_root(&env.target);
    let facts = match facts_from_root(&root, env.runner) {
        Ok(f) => f,
        Err(e) => {
            say(err, &format!("Plutos could not look at this computer: {e}"));
            return 1;
        }
    };
    let refusals: Vec<Refusal> = preflight(&facts);
    if !refusals.is_empty() {
        for r in &refusals {
            say(err, &r.words());
        }
        return 1;
    }

    let mut steps = plan(Profile::Converted, &facts);
    let mut snapshot = None;
    if facts.root_fstype == "btrfs" {
        match take_snapshot(env, &root) {
            Ok(path) => {
                steps.insert(0, Step::SnapshotTaken { id: path.clone() });
                snapshot = Some(SnapshotRef { path });
            }
            Err(words) => {
                say(err, &words);
                return 1;
            }
        }
    }

    if let Err(e) = reset_progress(&env.progress_path) {
        say(
            err,
            &format!("Plutos could not prepare its progress file: {e}"),
        );
        return 1;
    }
    let pp = env.progress_path.clone();
    let progress = move |p: Progress| {
        write_progress_line(
            &pp,
            &serde_json::json!({"done": p.done, "total": p.total, "words": p.words}),
        );
        eprintln!("[{}/{}] {}", p.done, p.total, p.words);
    };
    let jp = journal_path_for(&env.target);
    let ex = Executor {
        runner: env.runner,
        target: env.target.clone(),
        journal_path: jp.clone(),
        progress: &progress,
    };
    let total = steps.len();
    if let Err(e) = ex.apply_as(Profile::Converted, steps) {
        let index = match &e {
            ConvertError::Step { index, .. } => *index,
            _ => 0,
        };
        write_progress_line(
            &env.progress_path,
            &serde_json::json!({
                "done": index, "total": total, "words": e.to_string(), "failed": true
            }),
        );
        say(err, &e.to_string());
        return 1;
    }

    // Start the 30-day clock for the old desktop and record the snapshot.
    match Journal::load(&jp) {
        Ok(Some(mut j)) => {
            j.gnome_unused_since_unix = Some(env.now_unix);
            j.snapshot = snapshot;
            if let Err(e) = j.save(&jp) {
                say(
                    err,
                    &format!("The conversion record could not be saved: {e}"),
                );
                return 1;
            }
        }
        _ => {
            say(err, "The conversion record is missing after the switch.");
            return 1;
        }
    }
    say(out, "Plutos is now your desktop. Restart to start it.");
    0
}

/// `btrfs subvolume snapshot -r / /.snapshots/pikko-pre-convert`, with the root
/// being the target's root. An older snapshot of the same name belongs to a
/// conversion that was undone (preflight refuses anything else) and is replaced.
fn take_snapshot(env: &HelperEnv, root: &Path) -> Result<String, String> {
    let dir = root.join(SNAPSHOT_DIR);
    let dst = dir.join(SNAPSHOT_NAME);
    let (src, dst_s) = (
        root.to_string_lossy().into_owned(),
        dst.to_string_lossy().into_owned(),
    );
    let fail =
        || "Plutos could not save a copy of the system first, so nothing was changed.".to_string();
    std::fs::create_dir_all(&dir).map_err(|_| fail())?;
    let run = |a: &[&str]| matches!(env.runner.run(a), Ok(o) if o.status.success());
    if dst.exists() && !run(&["btrfs", "subvolume", "delete", &dst_s]) {
        return Err(fail());
    }
    if !run(&["btrfs", "subvolume", "snapshot", "-r", &src, &dst_s]) {
        return Err(fail());
    }
    Ok(dst_s)
}

fn cmd_remove_gnome(env: &HelperEnv, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    if !env.is_root {
        say(err, NEED_ADMIN);
        return 1;
    }
    let jp = journal_path_for(&env.target);
    let mut j = match Journal::load(&jp) {
        Ok(Some(j)) => j,
        Ok(None) => {
            say(
                err,
                "This computer has not switched to Plutos, so there is nothing to remove.",
            );
            return 1;
        }
        Err(e) => {
            say(
                err,
                &format!("The conversion record could not be read: {e}"),
            );
            return 1;
        }
    };
    if removal_offer(&j, env.now_unix, 0).is_none() {
        say(
            err,
            "The old Ubuntu desktop can be removed once it has gone unused for 30 days.",
        );
        return 1;
    }
    let argv = removal_argv();
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    if !matches!(env.runner.run(&refs), Ok(o) if o.status.success()) {
        say(
            err,
            "The old Ubuntu desktop could not be removed. Nothing was recorded; you can try again.",
        );
        return 1;
    }
    mark_removed(&mut j);
    if let Err(e) = j.save(&jp) {
        say(
            err,
            &format!("The conversion record could not be saved: {e}"),
        );
        return 1;
    }
    say(out, "The old Ubuntu desktop is removed.");
    0
}

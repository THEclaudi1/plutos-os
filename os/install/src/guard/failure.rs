//! When an install fails: put the drive back where that is allowed, then keep
//! the log where the person can find it (plan Task 29).
//!
//! The live stick is read-only, so "save the log" means two places: the
//! start-up partition of the drive being installed to (next to the journal,
//! where Resume also looks) and, if the person picks one, any other drive they
//! can write to ("Save log"). Log lines never hold a secret (the stages are
//! told so), and nothing here reads one.

use crate::disk::{DiskSetup, rollback_detailed};
use crate::journal::InstallJournal;
use crate::stages::{StageError, StageId, stage_started};
use pikko_os_core::Runner;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The log's file name, saved next to the journal.
pub const LOG_FILE: &str = "install-log.txt";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RollbackOutcome {
    /// The install had not changed the drive yet.
    NothingToUndo,
    /// Our new partitions are gone and the saved table is back.
    RolledBack,
    /// Going back was not allowed or did not work; the reason, in plain words.
    NotAllowed(String),
    /// Going back began (something was written) but could not be finished or
    /// checked; the reason, in plain words.
    Incomplete(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailureReport {
    pub rollback: RollbackOutcome,
    /// Where the log was saved on the drive's start-up partition.
    pub log_on_esp: Option<PathBuf>,
    /// What to tell the person, in plain words.
    pub words: String,
}

fn error_text(e: &StageError) -> String {
    match e {
        StageError::Failed(m) | StageError::Journal(m) => m.clone(),
        StageError::Paused(r) => format!("paused: {r:?}"),
    }
}

fn log_text(journal: &InstallJournal, error: &StageError, log: &[String]) -> String {
    let done: Vec<&str> = journal.done.iter().map(|s| s.name()).collect();
    let mut t = String::from("Plutos OS install log\n");
    t += &format!("What went wrong: {}\n", error_text(error));
    t += &format!("Finished steps: {}\n", done.join(", "));
    if let Some((id, units)) = journal.current {
        t += &format!("Was working on: {} ({units} done)\n", id.name());
    }
    t += "\nNotes\n";
    for l in log {
        t += l;
        t += "\n";
    }
    t
}

fn write_synced(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    if let Some(dir) = path.parent() {
        std::fs::File::open(dir)?.sync_all()?;
    }
    Ok(())
}

/// Save the log into a folder the person picked on a drive they can write to.
pub fn save_log_to(
    dir: &Path,
    journal: &InstallJournal,
    error: &StageError,
    log: &[String],
) -> io::Result<PathBuf> {
    let dst = dir.join(LOG_FILE);
    write_synced(&dst, &log_text(journal, error, log))?;
    Ok(dst)
}

/// Mounted places the person could save a log to: writable, on a real device,
/// not the live medium and not below the install target. From `/proc/mounts` text.
pub fn writable_drives(mounts: &str, target: &Path) -> Vec<PathBuf> {
    mounts
        .lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let (src, mnt, _fs, opts) = (f.next()?, f.next()?, f.next()?, f.next()?);
            let rw = opts.split(',').any(|o| o == "rw");
            let real = src.starts_with("/dev/") && !src.starts_with("/dev/loop");
            let live = mnt == "/cdrom" || mnt == "/";
            let inside_target = Path::new(mnt).starts_with(target);
            (rw && real && !live && !inside_target).then(|| PathBuf::from(mnt))
        })
        .collect()
}

/// Roll back where allowed, then save the log on the start-up partition.
///
/// `journal_path` is the journal on the start-up partition; the log goes in the
/// same folder. Never panics and never returns an error: a failed install must
/// still end with words for the person.
pub fn failure_report(
    setup: &DiskSetup,
    runner: &dyn Runner,
    journal_path: &Path,
    journal: &InstallJournal,
    error: &StageError,
    log: &[String],
) -> FailureReport {
    failure_report_at(setup, runner, journal_path, journal, error, log, true)
}

/// [`failure_report`], saying where the log really is: `on_drive` is false
/// while the journal (and so the log) is still kept in memory (`/run`)
/// because the install has no start-up partition of its own yet.
pub fn failure_report_at(
    setup: &DiskSetup,
    runner: &dyn Runner,
    journal_path: &Path,
    journal: &InstallJournal,
    error: &StageError,
    log: &[String],
    on_drive: bool,
) -> FailureReport {
    let outcome = if !stage_started(journal, StageId::CreatePartitions) {
        RollbackOutcome::NothingToUndo
    } else {
        let text = |e: StageError| match e {
            StageError::Failed(m) | StageError::Journal(m) => m,
            StageError::Paused(_) => "going back was interrupted".to_string(),
        };
        match rollback_detailed(setup, runner, journal_path, journal) {
            Ok(()) => RollbackOutcome::RolledBack,
            Err((false, e)) => RollbackOutcome::NotAllowed(text(e)),
            Err((true, e)) => RollbackOutcome::Incomplete(text(e)),
        }
    };
    let log_path = journal_path.with_file_name(LOG_FILE);
    let log_on_esp = write_synced(&log_path, &log_text(journal, error, log))
        .ok()
        .map(|()| log_path);
    let first = match &outcome {
        RollbackOutcome::NothingToUndo => {
            "The install stopped before it changed anything on the drive.".to_string()
        }
        RollbackOutcome::RolledBack => "The install stopped, so Plutos put the drive back the way \
            it was. Your other system and your files were not changed."
            .to_string(),
        RollbackOutcome::NotAllowed(_) => "The install stopped, and putting the drive back \
            was not safe from here, so Plutos left the drive as it is and did not remove anything."
            .to_string(),
        RollbackOutcome::Incomplete(_) => {
            "The install stopped. Plutos began to put the drive back \
            but could not finish it, so some partitions Plutos made may still be on the drive. \
            Plutos never removes Windows' own partitions. Next: start the installer again. It \
            shows which partitions to remove in Windows' Disk Management, or you can choose \
            Replace to use the whole drive, which erases everything on it."
                .to_string()
        }
    };
    let second = match &log_on_esp {
        Some(_) if on_drive => " A log of what happened was saved on the drive. You can also \
            choose \"Save log\" to keep a copy on another drive."
            .to_string(),
        Some(_) => " A log of what happened was kept for this session only: it is gone once \
            the computer restarts. Choose \"Save log\" to keep a copy on another drive."
            .to_string(),
        None => " The log could not be saved on the drive. Choose \"Save log\" to keep a copy \
            on another drive."
            .to_string(),
    };
    FailureReport {
        rollback: outcome,
        log_on_esp,
        words: format!("{first}{second}"),
    }
}

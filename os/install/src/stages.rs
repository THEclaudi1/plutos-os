//! The stage engine: runs the install stages in order, writes the journal
//! before each one starts, pauses for secrets it does not hold, and decides
//! whether a half-finished install may carry on.

use crate::guard::{Guard, first_pause};
use crate::journal::{InstallJournal, resume_detect};
use crate::plan::{DiskFacts, Mode};
use crate::progress::Progress;
use crate::secrets::{SecretKind, Secrets};
use pikko_os_core::Runner;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Exact order. (Resize stages were removed on 30 Nov: Windows is shrunk
/// inside Windows.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum StageId {
    Checks,
    SavePtable,
    CreatePartitions,
    Format,
    MountTarget,
    CopySystem,
    Configure,
    Bootloader,
    Finish,
}

impl StageId {
    pub fn name(self) -> &'static str {
        match self {
            StageId::Checks => "Checks",
            StageId::SavePtable => "SavePtable",
            StageId::CreatePartitions => "CreatePartitions",
            StageId::Format => "Format",
            StageId::MountTarget => "MountTarget",
            StageId::CopySystem => "CopySystem",
            StageId::Configure => "Configure",
            StageId::Bootloader => "Bootloader",
            StageId::Finish => "Finish",
        }
    }

    pub fn from_name(s: &str) -> Option<StageId> {
        [
            StageId::Checks,
            StageId::SavePtable,
            StageId::CreatePartitions,
            StageId::Format,
            StageId::MountTarget,
            StageId::CopySystem,
            StageId::Configure,
            StageId::Bootloader,
            StageId::Finish,
        ]
        .into_iter()
        .find(|i| i.name() == s)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PauseReason {
    PlugIn,
    PutStickBack,
    NeedSecrets(Vec<SecretKind>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageError {
    Paused(PauseReason),
    Failed(String),
    /// The journal could not be written; nothing further is run.
    Journal(String),
}

pub struct Ctx<'a> {
    pub secrets: &'a Secrets,
    pub runner: &'a dyn Runner,
    pub journal_path: &'a Path,
    /// A copy of the journal for stages to read (mode, answers, done).
    pub journal: InstallJournal,
    stage: StageId,
    stage_number: usize,
    stage_count: usize,
    log: &'a mut Vec<String>,
    progress: &'a dyn Fn(Progress),
    guards: &'a [Box<dyn Guard>],
    journal_mount: Option<&'a Path>,
    /// The stage says it may be stopped between reports.
    interruptible: bool,
}

/// `Ok` when there is no mount to check, or `dir` is still a mount point (another device than
/// its parent folder). Otherwise the partition went away under the install: its journal must
/// not be written to the empty folder left behind (a later step would read the drive's older
/// journal and refuse, or a restart would lose the progress).
fn journal_still_mounted(dir: Option<&Path>) -> Result<(), StageError> {
    use std::os::unix::fs::MetadataExt;
    let Some(dir) = dir else { return Ok(()) };
    let dev = |p: &Path| std::fs::metadata(p).map(|m| m.dev()).ok();
    let Some(parent) = dir.parent() else {
        return Ok(()); // "/" is always a mount point
    };
    match (dev(dir), dev(parent)) {
        (Some(here), Some(parent)) if here != parent => Ok(()),
        _ => Err(StageError::Journal(
            "The drive's start-up partition was closed by something else while installing, so \
             the install stopped before writing its progress anywhere else. Start the installer \
             again: it carries on from the last step that finished."
                .into(),
        )),
    }
}

/// Puts everything written so far on the disks. The journal says "done" only for work that
/// would survive a power cut: without this, files a stage wrote can still be in memory when
/// the journal (fsynced itself) already counts them, and a resume after a cut skips them.
fn flush_all_disks() {
    unsafe extern "C" {
        fn sync();
    }
    // SAFETY: sync(2) takes nothing, returns nothing and cannot fail.
    unsafe { sync() }
}

impl Ctx<'_> {
    /// Say how many units this stage has finished. It is saved to the journal
    /// first, so a stopped install resumes from here.
    pub fn report(&mut self, units: u64) -> Result<(), StageError> {
        flush_all_disks();
        journal_still_mounted(self.journal_mount)?;
        self.journal.current = Some((self.stage, units));
        self.journal
            .save(self.journal_path)
            .map_err(|e| StageError::Journal(e.to_string()))?;
        kill_point(self.stage, Some(units));
        (self.progress)(Progress {
            stage: self.stage,
            stage_number: self.stage_number,
            stage_count: self.stage_count,
            units_done: units,
        });
        // A report is a safe point for a stage that says it may be stopped:
        // the journal already holds `units`, so the pause resumes from here.
        if self.interruptible
            && let Some(why) = first_pause(self.guards)
        {
            return Err(StageError::Paused(why));
        }
        Ok(())
    }

    /// Plain progress notes. Never put a secret in one.
    pub fn log(&mut self, line: impl Into<String>) {
        self.log.push(line.into());
    }
}

pub trait Stage {
    fn id(&self) -> StageId;
    fn needs(&self, j: &InstallJournal) -> &'static [SecretKind];
    fn run(&self, ctx: &mut Ctx, resume_from: u64) -> Result<(), StageError>;
    /// True where the stick may be removed or the power cut without harm.
    fn safe_point(&self) -> bool;
    /// True for a stage whose work does not survive a restart (mounts): it runs again on Resume
    /// even when the journal lists it as done. It must be idempotent.
    fn runs_again_after_a_restart(&self) -> bool {
        false
    }
}

pub struct Engine {
    stages: Vec<Box<dyn Stage>>,
    runner: Box<dyn Runner>,
    journal_path: PathBuf,
    secrets: Secrets,
    log: Vec<String>,
    guards: Vec<Box<dyn Guard>>,
    journal_mount: Option<PathBuf>,
}

impl Engine {
    pub fn new(
        stages: Vec<Box<dyn Stage>>,
        runner: Box<dyn Runner>,
        journal_path: PathBuf,
    ) -> Engine {
        Engine {
            stages,
            runner,
            journal_path,
            secrets: Secrets::default(),
            log: Vec::new(),
            guards: Vec::new(),
            journal_mount: None,
        }
    }

    /// The journal lives on a partition mounted at `dir` (the drive's ESP). Before every write
    /// the engine checks that `dir` is still a mount point, so the journal never goes to the
    /// plain folder left behind when something else unmounts the partition.
    pub fn with_journal_mount(mut self, dir: PathBuf) -> Engine {
        self.journal_mount = Some(dir);
        self
    }

    /// Guards asked at every safe point (see `guard`).
    pub fn with_guards(mut self, guards: Vec<Box<dyn Guard>>) -> Engine {
        self.guards = guards;
        self
    }

    pub fn secrets_mut(&mut self) -> &mut Secrets {
        &mut self.secrets
    }

    pub fn log(&self) -> &[String] {
        &self.log
    }

    pub fn resume_detect(esps: &[PathBuf]) -> Option<InstallJournal> {
        resume_detect(esps)
    }

    pub fn run(
        &mut self,
        journal: &mut InstallJournal,
        p: &dyn Fn(Progress),
    ) -> Result<(), StageError> {
        let count = self.stages.len();
        let Engine {
            stages,
            runner,
            journal_path,
            secrets,
            log,
            guards,
            journal_mount,
        } = self;
        let journal_mount = journal_mount.as_deref();
        let save = |j: &InstallJournal| {
            journal_still_mounted(journal_mount)?;
            j.save(journal_path)
                .map_err(|e| StageError::Journal(e.to_string()))
        };
        for (idx, st) in stages.iter().enumerate() {
            let id = st.id();
            if journal.done.contains(&id) && !st.runs_again_after_a_restart() {
                continue;
            }
            // Between two stages is always a safe point: the journal is whole.
            if let Some(why) = first_pause(guards) {
                return Err(StageError::Paused(why));
            }
            let missing: Vec<SecretKind> = st
                .needs(journal)
                .iter()
                .copied()
                .filter(|k| !secrets.has(*k))
                .collect();
            if !missing.is_empty() {
                return Err(StageError::Paused(PauseReason::NeedSecrets(missing)));
            }
            let resume_from = match journal.current {
                Some((c, u)) if c == id => u,
                _ => 0,
            };
            // The journal says what is about to happen before it happens.
            journal.current = Some((id, resume_from));
            save(journal)?;
            kill_point(id, None);
            p(Progress {
                stage: id,
                stage_number: idx + 1,
                stage_count: count,
                units_done: resume_from,
            });
            let mut ctx = Ctx {
                secrets,
                runner: runner.as_ref(),
                journal_path,
                journal: journal.clone(),
                stage: id,
                stage_number: idx + 1,
                stage_count: count,
                log,
                progress: p,
                guards,
                journal_mount,
                interruptible: st.safe_point(),
            };
            let result = st.run(&mut ctx, resume_from);
            let units = ctx.journal.current.map_or(resume_from, |c| c.1);
            match result {
                Ok(()) => {
                    flush_all_disks();
                    if !journal.done.contains(&id) {
                        journal.done.push(id);
                    }
                    journal.current = None;
                    save(journal)?;
                }
                Err(e) => {
                    journal.current = Some((id, units));
                    save(journal)?;
                    // A read that failed because the stick or the power went
                    // away is a pause, not a failure: say so, and carry on later.
                    if matches!(e, StageError::Failed(_))
                        && let Some(why) = first_pause(guards)
                    {
                        return Err(StageError::Paused(why));
                    }
                    return Err(e);
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resume {
    Continue,
    Refuse(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    start_mb: u64,
    size_mb: u64,
}

/// Partitions of an `sfdisk -d` dump as (node, start, size) in whole MiB,
/// rounded down, the same way the disk facts are made.
fn parse_dump(dump: &str) -> Vec<(String, Row)> {
    let mut out = vec![];
    for line in dump.lines() {
        let Some((dev, rest)) = line.split_once(" : ") else {
            continue;
        };
        if !dev.starts_with('/') {
            continue;
        }
        let node = dev.rsplit('/').next().unwrap_or(dev).to_string();
        let field = |key: &str| {
            rest.split(',')
                .find_map(|kv| kv.trim().strip_prefix(key))
                .and_then(|v| v.trim().strip_prefix('='))
                .and_then(|v| v.trim().parse::<u64>().ok())
        };
        if let (Some(s), Some(z)) = (field("start"), field("size")) {
            out.push((
                node,
                Row {
                    start_mb: s / 2048,
                    size_mb: z / 2048,
                },
            ));
        }
    }
    out
}

pub(crate) fn stage_started(j: &InstallJournal, id: StageId) -> bool {
    j.done.contains(&id) || j.current.is_some_and(|c| c.0 == id)
}

/// May a stopped install carry on? The read-only checks are not run again
/// here; the caller re-checks only power and that the stick is in.
pub fn resume_verdict(j: &InstallJournal, now: &DiskFacts) -> Resume {
    let no = |w: &str| Resume::Refuse(w.to_string());
    if j.rollback_incomplete {
        return no(
            "The install stopped and Plutos could not finish putting the drive back, so it \
            won't carry on from where it was.",
        );
    }
    // 1. The same disk.
    if now.id != j.original.disk_id || now.size_mb != j.original.disk_size_mb {
        return no(
            "This is not the drive the install started on, so it won't carry on. \
            Nothing was changed. Put the drive back, or start the install again.",
        );
    }
    // 2. The plan still hashes to what was saved (same mode, same original facts).
    if crate::journal::plan_hash(j.version, &j.mode, &j.original) != j.plan_hash {
        return no(
            "The saved install no longer matches itself (the choices or the drive's \
            original layout changed), so it won't carry on. Nothing more was changed. \
            Start the install again.",
        );
    }
    // 3. The table matches the stages marked done.
    if matches!(j.mode, Mode::Advanced) {
        return Resume::Continue;
    }
    let original = parse_dump(&j.original.ptable_dump);
    let began_create = stage_started(j, StageId::CreatePartitions);
    let wiped = matches!(j.mode, Mode::Replace { .. }) && began_create;
    if !wiped {
        for (node, row) in &original {
            match now.partitions.iter().find(|p| p.node == *node) {
                Some(p) if p.start_mb == row.start_mb && p.size_mb == row.size_mb => {}
                _ => {
                    return no("A partition that was on the drive before the install has \
                        changed. If it is Windows, it is not safe to carry on. Nothing more \
                        was changed. Start Windows to check it, then start the install again.");
                }
            }
        }
    }
    let ours: Vec<_> = now
        .partitions
        .iter()
        .filter(|p| wiped || !original.iter().any(|(n, _)| *n == p.node))
        .collect();
    let allowed = match (&j.mode, began_create) {
        (_, false) => 0,
        (Mode::Beside { .. }, true) => 2,
        (_, true) => 3,
    };
    if ours.len() > allowed {
        return no(
            "The drive has partitions the install did not plan, so it won't carry on. \
            Nothing more was changed.",
        );
    }
    if !wiped {
        for p in &ours {
            let overlaps = original.iter().any(|(_, r)| {
                p.start_mb < r.start_mb + r.size_mb && r.start_mb < p.start_mb + p.size_mb
            });
            if overlaps {
                return no(
                    "A new partition overlaps one that was already on the drive, so it \
                    won't carry on. Nothing more was changed.",
                );
            }
        }
    }
    Resume::Continue
}

/// `PIKKO_INSTALL_KILL_AT=<StageId>[:<units>]` exits 137, like a kill -9.
/// Without units: right after the journal says the stage is starting.
/// With units: when the stage reports at least that many.
#[cfg(feature = "fault-injection")]
fn kill_point(id: StageId, units: Option<u64>) {
    let Ok(spec) = std::env::var("PIKKO_INSTALL_KILL_AT") else {
        return;
    };
    let (name, want) = match spec.split_once(':') {
        Some((n, u)) => (n, u.parse::<u64>().ok()),
        None => (spec.as_str(), None),
    };
    if name != id.name() {
        return;
    }
    let hit = match (want, units) {
        (None, None) => true,
        (Some(w), Some(u)) => u >= w,
        _ => false,
    };
    if hit {
        std::process::exit(137);
    }
}

#[cfg(not(feature = "fault-injection"))]
fn kill_point(_: StageId, _: Option<u64>) {}

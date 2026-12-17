//! The journalled executor: runs typed steps one at a time, writes `Intent`
//! before and `Done` after each (fsync every time), and undoes them in reverse
//! order, on the first failure or when asked.

use crate::journal::{Entry, JOURNAL_PATH, Journal, JournalState, Profile, StepStatus};
use crate::steps::{Direction, Step, argv, plan_image};
use crate::tools::{Runner, Target};
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

/// Shown to the person while steps run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub words: String,
}

#[derive(Debug)]
pub enum ConvertError {
    /// A step failed (and what had been done was undone, when possible).
    Step {
        index: usize,
        words: String,
    },
    Journal(io::Error),
    /// Undo is not possible any more (the old desktop was removed).
    Refused(String),
}

impl std::fmt::Display for ConvertError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConvertError::Step { words, .. } => write!(f, "{words}"),
            ConvertError::Journal(e) => write!(f, "the conversion record could not be used: {e}"),
            ConvertError::Refused(words) => write!(f, "{words}"),
        }
    }
}

impl std::error::Error for ConvertError {}

impl From<io::Error> for ConvertError {
    fn from(e: io::Error) -> Self {
        ConvertError::Journal(e)
    }
}

/// Where the journal lives: inside the root for `Root`, the system path for `Host`.
pub fn journal_path_for(target: &Target) -> PathBuf {
    match target {
        Target::Host => PathBuf::from(JOURNAL_PATH),
        Target::Root(r) => r.join(JOURNAL_PATH.trim_start_matches('/')),
    }
}

pub struct Executor<'a> {
    pub runner: &'a dyn Runner,
    pub target: Target,
    pub journal_path: PathBuf,
    pub progress: &'a dyn Fn(Progress),
}

const BIND_DIRS: [&str; 3] = ["proc", "sys", "dev"];

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Plain words for one step.
fn step_words(step: &Step) -> String {
    let name = |p: &str| {
        Path::new(p)
            .file_name()
            .and_then(OsStr::to_str)
            .unwrap_or(p)
            .to_string()
    };
    match step {
        Step::Divert { path } => format!("Hiding the other sign-in choice {}", name(path)),
        Step::UnitDisable { unit, .. } => {
            if unit.starts_with("gdm") {
                "Turning off the Ubuntu sign-in screen".into()
            } else {
                format!("Turning off {unit}")
            }
        }
        Step::UnitEnable { unit } => {
            if unit.starts_with("greetd") {
                "Turning on Plutos's sign-in screen".into()
            } else {
                format!("Turning on {unit}")
            }
        }
        Step::BootTheme => "Switching the start-up look to Plutos's".into(),
        Step::SnapshotTaken { .. } => "Saving a copy of the system".into(),
    }
}

#[cfg(feature = "fault-injection")]
fn fault_point(i: usize) {
    if let Ok(v) = std::env::var("PIKKO_CONVERT_FAIL_AT")
        && v.trim().parse::<usize>().ok() == Some(i)
    {
        std::process::exit(137);
    }
}

#[cfg(not(feature = "fault-injection"))]
fn fault_point(_: usize) {}

impl Executor<'_> {
    /// Apply as the profile a target implies: `Host` is a conversion, `Root`
    /// an image. Use `apply_as` to say it.
    pub fn apply(&self, steps: Vec<Step>) -> Result<(), ConvertError> {
        let profile = match self.target {
            Target::Host => Profile::Converted,
            Target::Root(_) => Profile::Image,
        };
        self.apply_as(profile, steps)
    }

    pub fn apply_as(&self, profile: Profile, steps: Vec<Step>) -> Result<(), ConvertError> {
        // Never overwrite a journal that still holds undo information.
        if let Some(old) = Journal::load(&self.journal_path)?
            && old.state != JournalState::Undone
        {
            return Err(ConvertError::Journal(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "an earlier switch is recorded and not undone",
            )));
        }
        let mut journal = Journal::new(profile, now_unix());
        journal.save(&self.journal_path)?;
        self.with_binds(&steps, || self.apply_inner(&mut journal, &steps))
    }

    /// Replay every entry that is not `Reverted`, newest first. Safe to run
    /// again after a crash, including a crash during undo.
    pub fn undo(&self) -> Result<(), ConvertError> {
        let Some(mut journal) = Journal::load(&self.journal_path)? else {
            return Ok(());
        };
        if journal.state == JournalState::Undone {
            return Ok(());
        }
        if journal.state == JournalState::GnomeRemoved {
            return Err(ConvertError::Refused(
                crate::removal::UNDO_AFTER_REMOVAL.into(),
            ));
        }
        let steps: Vec<Step> = journal.steps.iter().map(|e| e.step.clone()).collect();
        self.with_binds(&steps, || self.undo_inner(&mut journal))
    }

    fn apply_inner(&self, journal: &mut Journal, steps: &[Step]) -> Result<(), ConvertError> {
        let total = steps.len();
        for (i, step) in steps.iter().enumerate() {
            journal.steps.push(Entry {
                step: step.clone(),
                status: StepStatus::Intent,
            });
            let idx = journal.steps.len() - 1;
            journal.save(&self.journal_path)?;
            let ok = self.run_all(argv(step, Direction::Apply, &self.target));
            if !ok {
                let words = step_words(step);
                let words = match self.undo_inner(journal) {
                    Ok(()) => words,
                    Err(_) => format!(
                        "{words}. Putting things back did not finish either; run the undo again"
                    ),
                };
                return Err(ConvertError::Step { index: i, words });
            }
            fault_point(i);
            journal.steps[idx].status = StepStatus::Done;
            journal.save(&self.journal_path)?;
            (self.progress)(Progress {
                done: i + 1,
                total,
                words: step_words(step),
            });
        }
        journal.state = JournalState::Applied;
        journal.save(&self.journal_path)?;
        Ok(())
    }

    fn undo_inner(&self, journal: &mut Journal) -> Result<(), ConvertError> {
        journal.state = JournalState::Undoing;
        journal.save(&self.journal_path)?;
        for idx in journal.pending_undo() {
            let step = journal.steps[idx].step.clone();
            if !self.run_all(argv(&step, Direction::Undo, &self.target)) {
                return Err(ConvertError::Step {
                    index: idx,
                    words: step_words(&step),
                });
            }
            journal.steps[idx].status = StepStatus::Reverted;
            journal.save(&self.journal_path)?;
        }
        journal.state = JournalState::Undone;
        journal.save(&self.journal_path)?;
        Ok(())
    }

    fn run_all(&self, lists: Vec<Vec<String>>) -> bool {
        lists.iter().all(|a| self.run_one(a))
    }

    fn run_one(&self, a: &[String]) -> bool {
        let refs: Vec<&str> = a.iter().map(String::as_str).collect();
        matches!(self.runner.run(&refs), Ok(o) if o.status.success())
    }

    fn needs_chroot(&self, steps: &[Step]) -> bool {
        matches!(self.target, Target::Root(_))
            && steps.iter().any(|s| {
                [Direction::Apply, Direction::Undo]
                    .into_iter()
                    .flat_map(|d| argv(s, d, &self.target))
                    .any(|a| a.first().map(String::as_str) == Some("chroot"))
            })
    }

    /// Runs `f`; when the argv use `chroot`, `/proc`, `/sys` and `/dev` are
    /// bound into the root first and always unmounted afterwards.
    fn with_binds<T>(
        &self,
        steps: &[Step],
        f: impl FnOnce() -> Result<T, ConvertError>,
    ) -> Result<T, ConvertError> {
        let Target::Root(root) = &self.target else {
            return f();
        };
        if !self.needs_chroot(steps) {
            return f();
        }
        let root = root.to_string_lossy().into_owned();
        let mut bound: Vec<&str> = Vec::new();
        for d in BIND_DIRS {
            let ok = self.run_one(&[
                "mount".into(),
                "--bind".into(),
                format!("/{d}"),
                format!("{root}/{d}"),
            ]);
            if !ok {
                self.unbind(&root, &bound);
                return Err(ConvertError::Journal(io::Error::other(format!(
                    "could not prepare /{d} inside the target"
                ))));
            }
            bound.push(d);
        }
        let result = f();
        self.unbind(&root, &bound);
        result
    }

    fn unbind(&self, root: &str, bound: &[&str]) {
        for d in bound.iter().rev() {
            let _ = self.run_one(&["umount".into(), format!("{root}/{d}")]);
        }
    }
}

/// Why `pikko-image-steps` did not run.
#[derive(Debug)]
pub enum ImageStepsError {
    Usage,
    Refused(String),
    Convert(ConvertError),
}

impl std::fmt::Display for ImageStepsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImageStepsError::Usage => write!(f, "usage: pikko-image-steps apply --root DIR"),
            ImageStepsError::Refused(m) => write!(f, "refused: {m}"),
            ImageStepsError::Convert(e) => write!(f, "failed: {e}"),
        }
    }
}

impl std::error::Error for ImageStepsError {}

/// The body of `pikko-image-steps apply --root DIR`. Only that exact command
/// line is accepted; the profile is always `Image`; `/` (also through a
/// symlink), a non-directory and a tree without `etc/os-release` are refused
/// before anything runs.
pub fn image_steps(args: &[String], runner: &dyn Runner) -> Result<(), ImageStepsError> {
    let [cmd, flag, dir] = args else {
        return Err(ImageStepsError::Usage);
    };
    if cmd != "apply" || flag != "--root" {
        return Err(ImageStepsError::Usage);
    }
    let target =
        Target::root_from_command_line(dir).map_err(|e| ImageStepsError::Refused(e.to_string()))?;
    let Target::Root(root) = &target else {
        return Err(ImageStepsError::Usage);
    };
    let real = std::fs::canonicalize(root).map_err(|e| ImageStepsError::Refused(e.to_string()))?;
    if real == Path::new("/") {
        return Err(ImageStepsError::Refused(
            "the real root \"/\" is not accepted".into(),
        ));
    }
    if !real.join("etc/os-release").is_file() {
        return Err(ImageStepsError::Refused(
            "there is no etc/os-release under that directory".into(),
        ));
    }
    // Work on the resolved path so a later symlink swap cannot redirect it.
    let target = Target::root(&real).map_err(|e| ImageStepsError::Refused(e.to_string()))?;
    let report = |p: Progress| eprintln!("[{}/{}] {}", p.done, p.total, p.words);
    let ex = Executor {
        runner,
        journal_path: journal_path_for(&target),
        target,
        progress: &report,
    };
    ex.apply_as(Profile::Image, plan_image())
        .map_err(ImageStepsError::Convert)
}

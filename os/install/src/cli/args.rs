//! The fixed argv, the exit codes and the stage order.

use super::payload::ModeName;
use crate::stages::{PauseReason, StageError, StageId};
use std::path::{Component, Path, PathBuf};

/// The exit codes. 20-22 are pauses the job shows its own screen for.
pub mod exit {
    pub const DONE: i32 = 0;
    pub const FAILED: i32 = 1;
    pub const USAGE: i32 = 2;
    pub const REFUSED: i32 = 3;
    pub const PLUG_IN: i32 = 20;
    pub const STICK: i32 = 21;
    pub const SECRETS: i32 = 22;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Check,
    /// `check --json --disk ID`: the same, for the drive the person picked.
    CheckDisk(String),
    Stage {
        id: StageId,
        /// Only `MountTarget` in Advanced: Calamares's `rootMountPoint`.
        target: Option<PathBuf>,
    },
    VerifyBoot,
    Resume,
}

/// Why the argv was refused. Never holds the argv itself (a caller could have
/// put a secret there by mistake).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageError(pub &'static str);

impl std::fmt::Display for UsageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

const USAGE: &str = "pikko-install takes only: check --json [--disk ID] | stage <step> [--target DIR] | \
    verify-boot | resume. Everything else, secrets included, goes on stdin.";

/// An absolute folder below `/`, written plainly (no `..`, no `.`).
fn plain_dir(p: &Path) -> bool {
    p.is_absolute()
        && p.components().count() >= 2
        && p.components()
            .all(|c| matches!(c, Component::RootDir | Component::Normal(_)))
}

pub fn parse_args(a: &[String]) -> Result<Command, UsageError> {
    let a: Vec<&str> = a.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["check", "--json"] => Ok(Command::Check),
        ["check", "--json", "--disk", id]
            if !id.is_empty()
                && id.len() <= 32
                && id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') =>
        {
            Ok(Command::CheckDisk((*id).to_string()))
        }
        ["verify-boot"] => Ok(Command::VerifyBoot),
        ["resume"] => Ok(Command::Resume),
        ["stage", id] => Ok(Command::Stage {
            id: StageId::from_name(id).ok_or(UsageError("unknown step name"))?,
            target: None,
        }),
        ["stage", id, "--target", dir] => {
            let id = StageId::from_name(id).ok_or(UsageError("unknown step name"))?;
            if id != StageId::MountTarget {
                return Err(UsageError("--target is only for MountTarget"));
            }
            let dir = PathBuf::from(dir);
            if !plain_dir(&dir) {
                return Err(UsageError(
                    "--target must be an absolute folder below /, written plainly",
                ));
            }
            Ok(Command::Stage {
                id,
                target: Some(dir),
            })
        }
        _ => Err(UsageError(USAGE)),
    }
}

/// Mount points of `/proc/self/mountinfo` text (field 5, `\040` is a space).
fn mount_points(mountinfo: &str) -> Vec<PathBuf> {
    mountinfo
        .lines()
        .filter_map(|l| l.split(' ').nth(4))
        .map(|m| PathBuf::from(m.replace("\\040", " ")))
        .collect()
}

/// `--target` is taken only in Advanced and only when it is a mount point
/// (spike B P4b): Calamares's own mount module made it.
pub fn target_allowed(target: &Path, mode: ModeName, mountinfo: &str) -> bool {
    mode == ModeName::Advanced
        && plain_dir(target)
        && mount_points(mountinfo).iter().any(|m| m == target)
}

pub fn code_for(e: &StageError) -> i32 {
    match e {
        StageError::Paused(PauseReason::PlugIn) => exit::PLUG_IN,
        StageError::Paused(PauseReason::PutStickBack) => exit::STICK,
        StageError::Paused(PauseReason::NeedSecrets(_)) => exit::SECRETS,
        StageError::Failed(_) | StageError::Journal(_) => exit::FAILED,
    }
}

/// The stages of a mode, in the engine's fixed order. Advanced skips our disk
/// stages: Calamares's partition module did that work (R1).
pub fn stages_for(mode: ModeName) -> Vec<StageId> {
    use StageId::*;
    let all = vec![
        Checks,
        SavePtable,
        CreatePartitions,
        Format,
        MountTarget,
        CopySystem,
        Configure,
        Bootloader,
        Finish,
    ];
    match mode {
        ModeName::Advanced => all
            .into_iter()
            .filter(|s| !matches!(s, SavePtable | CreatePartitions | Format))
            .collect(),
        _ => all,
    }
}

/// The first stage of the mode, before `id`, that is not done yet.
pub fn stage_before(mode: ModeName, id: StageId, done: &[StageId]) -> Option<StageId> {
    let order = stages_for(mode);
    let pos = order.iter().position(|s| *s == id)?;
    order[..pos].iter().copied().find(|s| !done.contains(s))
}

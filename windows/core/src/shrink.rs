//! Make room for Pikko inside Windows (30 Nov decision: the installer never
//! resizes NTFS). The backend uses the Storage Management API on the system
//! volume only; here are the rules around it. No shell command is built and
//! the only value passed on is a number of megabytes.

use crate::actions::Backup;
use crate::checks::{BitLocker, WinProbe};
pub use crate::checks::MIN_LINUX_MB;

/// Kept above the smallest size Windows reports (my call).
pub const MARGIN_MB: u64 = 10 * 1024;
pub const SHRINK_CONFIRM_WORD: &str = "confirm-make-room";

#[derive(Debug, PartialEq, Eq)]
pub enum ShrinkError {
    Unsupported(String),
    Failed(String),
}

/// The only two calls the make-room step makes.
pub trait Shrinker {
    fn supported_range_mb(&self) -> Result<(u64, u64), ShrinkError>;
    fn resize_system_volume_mb(&self, new_mb: u64) -> Result<(), ShrinkError>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShrinkPlan {
    pub want_free_mb: u64,
    pub current_mb: u64,
    /// Size C: gets (equal to `current_mb` when nothing needs shrinking).
    pub new_mb: u64,
    pub resize_needed: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ShrinkRefusal {
    BitLocker { steps: Vec<String> },
    NotEnough { want_mb: u64, can_make_mb: u64 },
    NeedConfirmation,
    NeedBackup,
    WindowsSaid(String),
}

fn gb(mb: u64) -> u64 {
    mb / 1024
}

impl ShrinkRefusal {
    pub fn words(&self) -> String {
        match self {
            ShrinkRefusal::BitLocker { steps } => format!(
                "Your drive is locked with BitLocker, so it can't be made smaller yet. {}",
                steps.join(" ")
            ),
            ShrinkRefusal::NotEnough { want_mb, can_make_mb } => format!(
                "Windows can only make about {} GB free, and Plutos OS needs {} GB. To make more room: free up space on C: by deleting or moving big files, run Disk Cleanup, and turn off hibernation. Then try again. Or choose Replace, which uses the whole disk and needs no room from Windows (back up first).",
                gb(*can_make_mb),
                gb(*want_mb)
            ),
            ShrinkRefusal::NeedConfirmation => "Please confirm that you want to make Windows smaller.".into(),
            ShrinkRefusal::NeedBackup => "Please back up your files first, or choose to skip by typing: I understand".into(),
            ShrinkRefusal::WindowsSaid(m) => format!("Windows would not make the drive smaller. {m} Nothing was changed."),
        }
    }
}

fn bitlocker_steps() -> Vec<String> {
    vec![
        "Suspend (pause) BitLocker first (the PC check has a button for it), then try again.".into(),
    ]
}

pub fn shrink_plan(p: &dyn WinProbe, want_free_mb: u64) -> Result<ShrinkPlan, ShrinkRefusal> {
    if p.bitlocker() == BitLocker::On {
        return Err(ShrinkRefusal::BitLocker { steps: bitlocker_steps() });
    }
    let want = want_free_mb.max(MIN_LINUX_MB);
    let (smallest, current) = p.shrink_range_mb();
    let have = p.unallocated_mb();
    let need = want.saturating_sub(have);
    if need == 0 {
        return Ok(ShrinkPlan { want_free_mb: want, current_mb: current, new_mb: current, resize_needed: false });
    }
    let floor = smallest.saturating_add(MARGIN_MB);
    let can = have.saturating_add(current.saturating_sub(floor));
    match current.checked_sub(need) {
        Some(new_mb) if new_mb >= floor => {
            Ok(ShrinkPlan { want_free_mb: want, current_mb: current, new_mb, resize_needed: true })
        }
        _ => Err(ShrinkRefusal::NotEnough { want_mb: want, can_make_mb: can }),
    }
}

/// Proof that the person confirmed this exact plan.
#[derive(Debug, PartialEq, Eq)]
pub struct ShrinkConfirmation {
    new_mb: u64,
    want_free_mb: u64,
}

impl ShrinkConfirmation {
    pub fn new(plan: &ShrinkPlan, word: &str) -> Option<ShrinkConfirmation> {
        (word == SHRINK_CONFIRM_WORD)
            .then_some(ShrinkConfirmation { new_mb: plan.new_mb, want_free_mb: plan.want_free_mb })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ShrinkReport {
    pub unallocated_after_mb: u64,
    pub enough: bool,
    pub words: String,
}

pub fn run_shrink(
    plan: &ShrinkPlan,
    p: &dyn WinProbe,
    s: &dyn Shrinker,
    confirm: Option<&ShrinkConfirmation>,
    backup: Option<&Backup>,
) -> Result<ShrinkReport, ShrinkRefusal> {
    match confirm {
        Some(c) if c.new_mb == plan.new_mb && c.want_free_mb == plan.want_free_mb => {}
        _ => return Err(ShrinkRefusal::NeedConfirmation),
    }
    if backup.is_none() {
        return Err(ShrinkRefusal::NeedBackup);
    }
    // Locked again since the plan was made.
    if p.bitlocker() == BitLocker::On {
        return Err(ShrinkRefusal::BitLocker { steps: bitlocker_steps() });
    }
    if plan.resize_needed {
        // Windows' own answer, asked again right now, has the last word.
        let (smallest, current) = s.supported_range_mb().map_err(|e| ShrinkRefusal::WindowsSaid(err_text(e)))?;
        if plan.new_mb < smallest.saturating_add(MARGIN_MB) || plan.new_mb > current {
            return Err(ShrinkRefusal::NotEnough {
                want_mb: plan.want_free_mb,
                can_make_mb: p.unallocated_mb().saturating_add(current.saturating_sub(smallest.saturating_add(MARGIN_MB))),
            });
        }
        s.resize_system_volume_mb(plan.new_mb).map_err(|e| ShrinkRefusal::WindowsSaid(err_text(e)))?;
    }
    let after = p.unallocated_mb();
    let enough = after >= plan.want_free_mb.min(MIN_LINUX_MB);
    let words = if enough {
        format!("Done. There is now {} GB of free room for Plutos OS. Your Windows files were not touched.", gb(after))
    } else {
        format!(
            "Windows made {} GB free, which is not enough (Plutos OS needs {} GB). Your files are fine. Free up more space and try again, or choose Replace.",
            gb(after),
            gb(MIN_LINUX_MB)
        )
    };
    Ok(ShrinkReport { unallocated_after_mb: after, enough, words })
}

fn err_text(e: ShrinkError) -> String {
    match e {
        ShrinkError::Unsupported(_) => "This drive can't be made smaller.".into(),
        ShrinkError::Failed(_) => "Something went wrong while resizing.".into(),
    }
}

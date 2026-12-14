//! Things that can make a running install stop and wait, and the report when it
//! fails (plan Task 29).
//!
//! A [`Guard`] is asked at every safe point: between two stages, and at each
//! progress report of a stage that says it can be interrupted. A guard that
//! says "pause" makes the engine return `Paused(..)` with the journal saved, so
//! the install carries on from exactly there once the cause is gone, or after
//! booting the stick again.

mod failure;
mod inhibit;
mod medium;
mod power;

pub use failure::{
    FailureReport, LOG_FILE, RollbackOutcome, failure_report, failure_report_at, save_log_to,
    writable_drives,
};
pub use inhibit::{INHIBIT_WHAT, Inhibit, inhibit_argv};
pub use medium::{
    MediumWatch, StickPolicy, copy_squashfs_to_ram, disk_of, medium_disks_in, medium_node,
    medium_node_in, mem_available_mb, stick_policy,
};
pub use power::PowerWatch;

use crate::stages::PauseReason;

/// Asked at safe points. `None` means carry on.
pub trait Guard {
    fn check(&self) -> Option<PauseReason>;
}

/// The first guard that wants a pause. The stick comes first: with it gone,
/// nothing else matters.
pub fn first_pause(guards: &[Box<dyn Guard>]) -> Option<PauseReason> {
    guards.iter().find_map(|g| g.check())
}

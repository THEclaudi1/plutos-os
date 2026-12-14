//! Pause on battery (R12): the one shared rule, read from `/sys/class/power_supply`.

use super::Guard;
use crate::stages::PauseReason;
use pikko_os_core::{power_facts_from, power_ok};
use std::path::PathBuf;

/// Pauses with `PlugIn` while the computer has a real battery, is not on
/// mains and is at 50% or less. A computer with no battery never pauses.
pub struct PowerWatch {
    root: PathBuf,
}

impl PowerWatch {
    /// Watches the running system.
    pub fn new() -> PowerWatch {
        PowerWatch::with_root("/")
    }

    /// Watches `<root>/sys/class/power_supply` (tests use a fake tree).
    pub fn with_root(root: impl Into<PathBuf>) -> PowerWatch {
        PowerWatch { root: root.into() }
    }
}

impl Default for PowerWatch {
    fn default() -> Self {
        PowerWatch::new()
    }
}

impl Guard for PowerWatch {
    fn check(&self) -> Option<PauseReason> {
        if power_ok(&power_facts_from(&self.root)) {
            None
        } else {
            Some(PauseReason::PlugIn)
        }
    }
}

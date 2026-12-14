//! The 30-day offer to remove the old Ubuntu desktop, and what removing it
//! runs. Nothing here runs anything: the caller asks first, then runs
//! `removal_argv()` through a `Runner` and calls `mark_removed`.

use crate::journal::{Journal, JournalState};
use serde::{Deserialize, Serialize};

const PACKAGES: &str = include_str!("../data/gnome-remove.list");
const THIRTY_DAYS: u64 = 30 * 86_400;
/// About 1.5 GB, as the copy says.
const SIZE_MB: u64 = 1536;

/// Shown after removal when someone tries to undo the conversion.
pub const UNDO_AFTER_REMOVAL: &str =
    "The old Ubuntu desktop was removed. To go back, install ubuntu-desktop-minimal first.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemovalOffer {
    pub size_mb: u64,
    pub words: String,
}

/// The package names in `gnome-remove.list`.
pub fn removal_packages() -> Vec<&'static str> {
    PACKAGES
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

/// Offered only for an applied conversion whose old desktop has been unused
/// for 30 days. Removing frees space, so free space never blocks the offer.
pub fn removal_offer(j: &Journal, now_unix: u64, _free_mb: u64) -> Option<RemovalOffer> {
    if j.state != JournalState::Applied {
        return None;
    }
    let since = j.gnome_unused_since_unix?;
    if now_unix.saturating_sub(since) < THIRTY_DAYS {
        return None;
    }
    Some(RemovalOffer {
        size_mb: SIZE_MB,
        words: "Remove the old Ubuntu desktop (frees ~1.5 GB)".into(),
    })
}

pub fn removal_argv() -> Vec<String> {
    let mut v: Vec<String> = ["apt-get", "-y", "remove"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    v.extend(removal_packages().into_iter().map(String::from));
    v
}

/// Record that the old desktop is gone: undo is refused from now on.
pub fn mark_removed(j: &mut Journal) {
    j.state = JournalState::GnomeRemoved;
}

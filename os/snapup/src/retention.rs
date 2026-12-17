use crate::state::{Snap, SnapKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const DAY: u64 = 86_400;
const KEEP_UPDATES: usize = 3;
const KEEP_MAJOR_DAYS: u64 = 30;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Retention {
    pub keep: Vec<String>,
    pub delete: Vec<String>,
    pub keep_kernels: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryRow {
    pub id: String,
    pub kind: crate::state::SnapKind,
    pub created_unix: u64,
    pub kernel: String,
    pub summary: String,
}

/// STALE_RULE (Spike C): stale when sha256 of /var/lib/dpkg/status now differs from the one
/// taken at snapshot time.
pub fn is_stale(prepared: &Snap, current_dpkg_sha: &str) -> bool {
    prepared.dpkg_status_sha != current_dpkg_sha
}

/// Retention with no snapshot ids pinned. `referenced_kernels` are kernels boot entries still
/// use; they are always kept (KERNEL_KEEP) but do not by themselves pin a snapshot, because
/// snapshots share kernel versions. Callers that know which snapshot ids a boot entry or
/// `LastGood` names must use [`retain_with`].
pub fn retain(snaps: &[Snap], now: u64, referenced_kernels: &BTreeSet<String>) -> Retention {
    retain_with(snaps, now, referenced_kernels, &BTreeSet::new())
}

/// Keep the newest 3 `Update` snapshots, any `Major` for 30 days, every `PreConvert` (the
/// way back from a conversion), and every id in `referenced_ids`. Never keeps fewer kernels
/// than the kept snapshots use plus `referenced_kernels`.
pub fn retain_with(
    snaps: &[Snap],
    now: u64,
    referenced_kernels: &BTreeSet<String>,
    referenced_ids: &BTreeSet<String>,
) -> Retention {
    let mut updates: Vec<&Snap> = snaps
        .iter()
        .filter(|s| s.kind == SnapKind::Update)
        .collect();
    updates.sort_by(|a, b| b.created_unix.cmp(&a.created_unix).then(b.id.cmp(&a.id)));
    let newest: BTreeSet<&str> = updates
        .iter()
        .take(KEEP_UPDATES)
        .map(|s| s.id.as_str())
        .collect();

    let mut out = Retention {
        keep_kernels: referenced_kernels.clone(),
        ..Default::default()
    };
    for s in snaps {
        let keep = referenced_ids.contains(&s.id)
            || match s.kind {
                SnapKind::Update => newest.contains(s.id.as_str()),
                SnapKind::Major => now.saturating_sub(s.created_unix) <= KEEP_MAJOR_DAYS * DAY,
                SnapKind::PreConvert => true,
            };
        if keep {
            out.keep_kernels.insert(s.kernel.clone());
            out.keep.push(s.id.clone());
        } else {
            out.delete.push(s.id.clone());
        }
    }
    out
}

/// "Go back to before this update": every snapshot, newest first.
pub fn history(snaps: &[Snap]) -> Vec<HistoryRow> {
    let mut v: Vec<&Snap> = snaps.iter().collect();
    v.sort_by(|a, b| b.created_unix.cmp(&a.created_unix).then(b.id.cmp(&a.id)));
    v.into_iter()
        .map(|s| HistoryRow {
            id: s.id.clone(),
            kind: s.kind,
            created_unix: s.created_unix,
            kernel: s.kernel.clone(),
            summary: s.summary.clone(),
        })
        .collect()
}

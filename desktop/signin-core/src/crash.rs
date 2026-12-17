//! Crash notice: the session writes a marker at start and removes it on clean exit.

use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Marker {
    pub uid: u32,
    pub mtime: u64,
}

pub const CRASH_NOTICE: &str = "Your last session stopped unexpectedly. Your files are safe.";

/// The newest marker with no live session and an `mtime` newer than what the greeter acknowledged.
pub fn crash_notice(
    markers: &[Marker],
    live_uids: &[u32],
    acked: &BTreeMap<u32, u64>,
) -> Option<(u32, u64)> {
    markers
        .iter()
        .filter(|m| !live_uids.contains(&m.uid))
        .filter(|m| acked.get(&m.uid).is_none_or(|a| m.mtime > *a))
        .max_by_key(|m| m.mtime)
        .map(|m| (m.uid, m.mtime))
}

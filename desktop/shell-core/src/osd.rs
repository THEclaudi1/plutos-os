//! The on-screen display (design 9.2.7): the volume and brightness keys
//! (`pikko-shellctl volume-up` and the rest) change the level through the
//! shell, which shows it for [`OSD_SHOWN`] after the last change.

use std::time::Duration;

use pikko_bridge::{Event, OsdKind};

/// How long the OSD stays after the last change.
pub const OSD_SHOWN: Duration = Duration::from_millis(1500);

/// `current` (taken as at most 100) moved by `step` percentage points,
/// within 0 and 100.
pub fn stepped(current: u8, step: i32) -> u8 {
    let level = i64::from(current.min(100)) + i64::from(step);
    u8::try_from(level.clamp(0, 100)).unwrap_or(100)
}

/// The `osd` event for `kind` at `percent` (at most 100).
pub fn osd_event(kind: OsdKind, percent: u8) -> Event {
    Event::Osd {
        kind,
        percent: percent.min(100),
    }
}

/// What the OSD shows for the volume: muted, or the level.
pub fn volume_kind(muted: bool) -> OsdKind {
    if muted {
        OsdKind::Muted
    } else {
        OsdKind::Volume
    }
}

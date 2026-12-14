//! The on-screen display for the volume and brightness keys: how a step
//! moves a level, what the OSD shows, and for how long.

use std::time::Duration;

use pikko_bridge::{Event, OsdKind};
use pikko_shell_core::osd::{OSD_SHOWN, osd_event, stepped, volume_kind};

#[test]
fn a_step_moves_the_level_within_0_and_100() {
    assert_eq!(stepped(40, 5), 45);
    assert_eq!(stepped(40, -5), 35);
    assert_eq!(stepped(98, 5), 100);
    assert_eq!(stepped(3, -5), 0);
    assert_eq!(stepped(100, 5), 100);
    assert_eq!(stepped(0, -5), 0);
    assert_eq!(stepped(50, i32::MAX), 100);
    assert_eq!(stepped(50, i32::MIN), 0);
    // A level above 100 (wpctl can report more) steps from 100.
    assert_eq!(stepped(150, -5), 95);
}

#[test]
fn the_osd_shows_for_one_and_a_half_seconds() {
    assert_eq!(OSD_SHOWN, Duration::from_millis(1500));
}

#[test]
fn the_osd_names_what_changed() {
    assert_eq!(
        osd_event(OsdKind::Volume, 45),
        Event::Osd {
            kind: OsdKind::Volume,
            percent: 45
        }
    );
    assert_eq!(
        osd_event(OsdKind::Brightness, 250),
        Event::Osd {
            kind: OsdKind::Brightness,
            percent: 100
        },
        "never more than 100%"
    );
}

#[test]
fn a_muted_output_shows_as_muted() {
    assert_eq!(volume_kind(false), OsdKind::Volume);
    assert_eq!(volume_kind(true), OsdKind::Muted);
}

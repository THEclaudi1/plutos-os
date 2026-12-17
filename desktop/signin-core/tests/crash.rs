use pikko_signin_core::crash::*;
use std::collections::BTreeMap;

#[test]
fn marker_without_live_session_shows_notice() {
    let m = [Marker {
        uid: 1000,
        mtime: 50,
    }];
    assert_eq!(crash_notice(&m, &[], &BTreeMap::new()), Some((1000, 50)));
    assert!(CRASH_NOTICE.contains("Your files are safe."));
}

#[test]
fn live_session_marker_is_ignored() {
    let m = [Marker {
        uid: 1000,
        mtime: 50,
    }];
    assert_eq!(crash_notice(&m, &[1000], &BTreeMap::new()), None);
}

#[test]
fn acked_marker_not_shown_twice() {
    let m = [Marker {
        uid: 1000,
        mtime: 50,
    }];
    let a = BTreeMap::from([(1000, 50)]);
    assert_eq!(crash_notice(&m, &[], &a), None);
}

#[test]
fn newer_marker_shows_again() {
    let m = [Marker {
        uid: 1000,
        mtime: 60,
    }];
    let a = BTreeMap::from([(1000, 50)]);
    assert_eq!(crash_notice(&m, &[], &a), Some((1000, 60)));
}

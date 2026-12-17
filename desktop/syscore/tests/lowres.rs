use pikko_syscore::lowres::*;

const GIB: u64 = 1 << 30;

#[test]
fn disk_warns_once_then_rearms() {
    let total = 20 * GIB;
    let mut m = DiskMonitor::default();
    assert!(m.update(10 * GIB, total).is_none());
    assert!(m.update(GIB * 19 / 10, total).is_some());
    assert!(m.update(GIB * 18 / 10, total).is_none());
    assert!(m.update(GIB * 31 / 10, total).is_none()); // re-arms
    assert!(m.update(GIB * 19 / 10, total).is_some());
}

#[test]
fn disk_threshold_is_five_percent_on_big_disks() {
    let total = 500 * GIB; // 25 GiB threshold
    let mut m = DiskMonitor::default();
    assert!(m.update(24 * GIB, total).is_some());
    assert!(m.update(30 * GIB, total).is_none()); // < 1.5x, still disarmed
    assert!(m.update(24 * GIB, total).is_none());
    assert!(m.update(40 * GIB, total).is_none()); // re-arm
    assert!(m.update(24 * GIB, total).is_some());
}

#[test]
fn oom_copy_exact() {
    assert_eq!(
        oom_copy("GIMP"),
        "GIMP was using most of your memory, so it was closed to keep the computer running."
    );
    assert_eq!(DISK_COPY, "Your disk is nearly full.");
    assert_eq!(DISK_ACTION, "Free up space");
}

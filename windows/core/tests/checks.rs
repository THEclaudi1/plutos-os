mod common;
use common::*;
use pikko_win_core::actions::*;
use pikko_win_core::checks::*;

#[test]
fn forty_gb_boundary() {
    // Needs 40 GB that can be made free: unallocated + (current - smallest).
    let mut p = good();
    p.range = (100 * 1024, 140 * 1024); // can shrink by exactly 40 GB
    assert_eq!(find(&pc_report(&p), CheckId::Space).status, Status::Pass);
    p.range = (100 * 1024, 140 * 1024 - 1); // 1 MB short
    assert_eq!(find(&pc_report(&p), CheckId::Space).status, Status::Block);
    // Space already free on the disk counts.
    *p.unalloc.borrow_mut() = 1;
    assert_eq!(find(&pc_report(&p), CheckId::Space).status, Status::Pass);
    // Windows says it cannot shrink at all (current < smallest): no underflow.
    p.range = (140 * 1024, 100 * 1024);
    *p.unalloc.borrow_mut() = 0;
    assert_eq!(find(&pc_report(&p), CheckId::Space).status, Status::Block);
}

#[test]
fn cpu_and_ram_rules() {
    let mut p = good();
    assert!(pc_report(&p).iter().all(|c| c.status != Status::Block));
    p.cpu64 = false;
    assert_eq!(find(&pc_report(&p), CheckId::Cpu).status, Status::Block);
    p = good();
    p.ram = 8 * 1024 - 1;
    assert_eq!(find(&pc_report(&p), CheckId::Ram).status, Status::Block);
    p.ram = 8 * 1024;
    assert_eq!(find(&pc_report(&p), CheckId::Ram).status, Status::Pass);
}

#[test]
fn bitlocker_on_blocks_with_suspend_steps() {
    let mut p = good();
    p.bl = BitLocker::On;
    let r = pc_report(&p);
    let c = find(&r, CheckId::BitLocker);
    assert_eq!(c.status, Status::Block);
    assert!(c.actions.contains(&ActionId::SuspendBitLocker));
    assert!(!c.steps.is_empty());
    assert!(c.steps.join(" ").to_lowercase().contains("suspend"));
    p.bl = BitLocker::Suspended;
    assert_eq!(find(&pc_report(&p), CheckId::BitLocker).status, Status::Pass);
    p.bl = BitLocker::Off;
    assert_eq!(find(&pc_report(&p), CheckId::BitLocker).status, Status::Pass);
}

#[test]
fn rst_blocks_with_ahci_steps_and_safeboot_actions() {
    let mut p = good();
    p.mode = DiskMode::IntelRst;
    let r = pc_report(&p);
    let c = find(&r, CheckId::DiskMode);
    assert_eq!(c.status, Status::Block);
    assert!(c.actions.contains(&ActionId::SafeBootOn));
    assert!(c.actions.contains(&ActionId::SafeBootOff));
    let steps = c.steps.join(" ");
    assert!(steps.contains("AHCI"));
    assert!(c.steps.len() >= 4);
    // Windows must still start after the switch: safe mode is mentioned.
    assert!(steps.to_lowercase().contains("safe mode"));
    p.mode = DiskMode::Unknown;
    assert_eq!(find(&pc_report(&p), CheckId::DiskMode).status, Status::Warn);
}

#[test]
fn fast_startup_and_hibernation_offer_the_one_action() {
    let mut p = good();
    p.fast = true;
    let r = pc_report(&p);
    assert_eq!(find(&r, CheckId::FastStartup).status, Status::Warn);
    assert_eq!(find(&r, CheckId::FastStartup).actions, vec![ActionId::DisableHibernation]);
    p = good();
    p.hib = true;
    let r = pc_report(&p);
    assert_eq!(find(&r, CheckId::Hibernation).actions, vec![ActionId::DisableHibernation]);
    assert_eq!(find(&pc_report(&good()), CheckId::Hibernation).status, Status::Pass);
}

#[test]
fn secure_boot_and_uefi() {
    let mut p = good();
    p.sb = None;
    assert_eq!(find(&pc_report(&p), CheckId::SecureBoot).status, Status::Warn);
    p.sb = Some(false);
    assert_ne!(find(&pc_report(&p), CheckId::SecureBoot).status, Status::Block);
    p.uefi = false;
    assert_eq!(find(&pc_report(&p), CheckId::Uefi).status, Status::Block);
}

#[test]
fn every_check_speaks_plain_words() {
    let mut p = good();
    p.bl = BitLocker::On;
    p.mode = DiskMode::IntelRst;
    p.fast = true;
    p.hib = true;
    p.uefi = false;
    p.cpu64 = false;
    p.ram = 1024;
    p.range = (1, 2);
    for c in pc_report(&p) {
        let text = format!("{} {} {}", c.title, c.words, c.steps.join(" "));
        for j in JARGON {
            assert!(!text.contains(j), "{j} in {text}");
        }
        assert!(!c.words.is_empty());
    }
}

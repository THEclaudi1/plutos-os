#![allow(dead_code)]
use pikko_win_core::checks::*;
use std::cell::RefCell;

#[derive(Clone)]
pub struct Fake {
    pub cpu64: bool,
    pub ram: u64,
    pub free: u64,
    pub sb: Option<bool>,
    pub bl: BitLocker,
    pub mode: DiskMode,
    pub fast: bool,
    pub hib: bool,
    pub uefi: bool,
    pub unalloc: RefCell<u64>,
    pub range: (u64, u64),
}

pub fn good() -> Fake {
    Fake {
        cpu64: true,
        ram: 16 * 1024,
        free: 200 * 1024,
        sb: Some(true),
        bl: BitLocker::Off,
        mode: DiskMode::Ahci,
        fast: false,
        hib: false,
        uefi: true,
        unalloc: RefCell::new(0),
        range: (60 * 1024, 200 * 1024),
    }
}

impl WinProbe for Fake {
    fn cpu_is_64bit(&self) -> bool { self.cpu64 }
    fn ram_mb(&self) -> u64 { self.ram }
    fn free_gb(&self) -> u64 { self.free / 1024 }
    fn secure_boot(&self) -> Option<bool> { self.sb }
    fn bitlocker(&self) -> BitLocker { self.bl }
    fn disk_mode(&self) -> DiskMode { self.mode }
    fn fast_startup(&self) -> bool { self.fast }
    fn hibernation(&self) -> bool { self.hib }
    fn uefi(&self) -> bool { self.uefi }
    fn unallocated_mb(&self) -> u64 { *self.unalloc.borrow() }
    fn shrink_range_mb(&self) -> (u64, u64) { self.range }
}

pub fn find(r: &[WinCheck], id: CheckId) -> &WinCheck {
    r.iter().find(|c| c.id == id).expect("check present")
}

pub const JARGON: [&str; 7] = ["GPT", "ESP", "LUKS", "subvolume", "initramfs", "grub", "fsck"];

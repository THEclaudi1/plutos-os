//! The PC check (main design 8.3). Read-only: it asks a `WinProbe` and says
//! in plain words what is fine, what to fix and which fixed actions can help.

use crate::actions::ActionId;
use serde::{Deserialize, Serialize};

/// Room Linux needs, in MB (main design: 40 GB). Same number as the
/// installer's `MIN_LINUX_MB`.
pub const MIN_LINUX_MB: u64 = 40 * 1024;
/// Memory the machine needs, in MB.
pub const MIN_RAM_MB: u64 = 8 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BitLocker {
    Off,
    On,
    Suspended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiskMode {
    Ahci,
    IntelRst,
    Unknown,
}

pub trait WinProbe {
    fn cpu_is_64bit(&self) -> bool;
    fn ram_mb(&self) -> u64;
    fn free_gb(&self) -> u64;
    fn secure_boot(&self) -> Option<bool>;
    fn bitlocker(&self) -> BitLocker;
    fn disk_mode(&self) -> DiskMode;
    fn fast_startup(&self) -> bool;
    fn hibernation(&self) -> bool;
    fn uefi(&self) -> bool;
    /// Free space already on the system disk.
    fn unallocated_mb(&self) -> u64;
    /// (smallest, current) size Windows reports for C:.
    fn shrink_range_mb(&self) -> (u64, u64);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CheckId {
    Cpu,
    Ram,
    Space,
    Uefi,
    SecureBoot,
    BitLocker,
    DiskMode,
    FastStartup,
    Hibernation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Pass,
    /// Worth a look or a fix, does not stop the install.
    Warn,
    /// Must be fixed first.
    Block,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WinCheck {
    pub id: CheckId,
    pub status: Status,
    pub title: String,
    pub words: String,
    /// Plain numbered steps for the person, empty when there is nothing to do.
    pub steps: Vec<String>,
    /// Fixed actions the person may choose to run (each needs a confirmation).
    pub actions: Vec<ActionId>,
}

fn mk(id: CheckId, status: Status, title: &str, words: &str) -> WinCheck {
    WinCheck { id, status, title: title.into(), words: words.into(), steps: vec![], actions: vec![] }
}

fn steps(mut c: WinCheck, s: &[&str], a: &[ActionId]) -> WinCheck {
    c.steps = s.iter().map(|x| x.to_string()).collect();
    c.actions = a.to_vec();
    c
}

/// How much room could be made on the system disk: what is already free
/// plus what Windows says C: can shrink by.
pub fn room_mb(p: &dyn WinProbe) -> u64 {
    let (smallest, current) = p.shrink_range_mb();
    p.unallocated_mb().saturating_add(current.saturating_sub(smallest))
}

pub fn pc_report(p: &dyn WinProbe) -> Vec<WinCheck> {
    use Status::*;
    let mut out = Vec::new();

    out.push(if p.cpu_is_64bit() {
        mk(CheckId::Cpu, Pass, "Processor", "Your processor is 64-bit, which Plutos OS needs.")
    } else {
        mk(CheckId::Cpu, Block, "Processor", "Plutos OS needs a 64-bit processor, and this one is older. You can't install it on this computer.")
    });

    out.push(if p.ram_mb() >= MIN_RAM_MB {
        mk(CheckId::Ram, Pass, "Memory", "This computer has enough memory (8 GB or more).")
    } else {
        mk(CheckId::Ram, Block, "Memory", "Plutos OS needs at least 8 GB of memory, and this computer has less.")
    });

    let room = room_mb(p);
    out.push(if room >= MIN_LINUX_MB {
        mk(CheckId::Space, Pass, "Space", "There is room for Plutos OS (40 GB can be made free).")
    } else {
        steps(
            mk(CheckId::Space, Block, "Space", "Plutos OS needs 40 GB of free room and this computer can't make that much yet."),
            &[
                "Free space on C: by deleting or moving big files, for example to an external drive.",
                "Run Disk Cleanup (search for it in the Start menu).",
                "Turn off hibernation if you use it (the Hibernation check below).",
                "Run this check again.",
            ],
            &[ActionId::DisableHibernation],
        )
    });

    out.push(if p.uefi() {
        mk(CheckId::Uefi, Pass, "Start-up mode", "This computer starts in the modern way, which Plutos OS installs beside Windows with.")
    } else {
        mk(CheckId::Uefi, Block, "Start-up mode", "This computer starts in an older way. Plutos OS can't be installed beside Windows on it yet. You can still try it.")
    });

    out.push(match p.secure_boot() {
        Some(true) => mk(CheckId::SecureBoot, Pass, "Secure Boot", "Secure Boot is on. Plutos OS works with it on."),
        Some(false) => mk(CheckId::SecureBoot, Pass, "Secure Boot", "Secure Boot is off. Plutos OS works either way."),
        None => mk(CheckId::SecureBoot, Warn, "Secure Boot", "We couldn't tell if Secure Boot is on. Plutos OS works either way."),
    });

    out.push(match p.bitlocker() {
        BitLocker::Off => mk(CheckId::BitLocker, Pass, "BitLocker", "Your drive is not locked with BitLocker."),
        BitLocker::Suspended => mk(CheckId::BitLocker, Pass, "BitLocker", "BitLocker is paused, so the drive can be changed safely. It turns itself back on after two restarts, so install soon."),
        BitLocker::On => steps(
            mk(CheckId::BitLocker, Block, "BitLocker", "Your drive is locked with BitLocker. Pause it first, because Plutos OS must not change a locked drive."),
            &[
                "Make sure you have your BitLocker recovery key somewhere safe (it is in your Microsoft account).",
                "Choose Pause (suspend) BitLocker here and confirm. It stays paused for the next two restarts.",
                "Start the install soon, before BitLocker turns itself back on.",
            ],
            &[ActionId::SuspendBitLocker],
        ),
    });

    out.push(match p.disk_mode() {
        DiskMode::Ahci => mk(CheckId::DiskMode, Pass, "Disk mode", "Your disk is in the standard mode, so Plutos OS can see it."),
        DiskMode::Unknown => mk(CheckId::DiskMode, Warn, "Disk mode", "We couldn't tell the disk mode. If Plutos OS can't see your disk later, switch it to AHCI in the computer's settings."),
        DiskMode::IntelRst => steps(
            mk(CheckId::DiskMode, Block, "Disk mode", "Your disk is in Intel RST mode, and Plutos OS can't see it like that. It needs the standard AHCI mode, and Windows must be told first or it won't start."),
            &[
                "Choose Start Windows in safe mode next time here and confirm. This lets Windows start after the switch.",
                "Restart the computer and open its start-up settings (often the F2, F10 or Delete key as it turns on).",
                "Change the disk mode from Intel RST (or RAID) to AHCI, save and exit.",
                "Windows starts in safe mode. Then choose Go back to normal start-up here and confirm, and restart.",
                "Run this check again.",
            ],
            &[ActionId::SafeBootOn, ActionId::SafeBootOff],
        ),
    });

    out.push(if p.fast_startup() {
        steps(
            mk(CheckId::FastStartup, Warn, "Fast Startup", "Fast Startup leaves Windows half asleep, which is not safe for sharing the drive. Turn it off."),
            &["Choose Turn off Fast Startup and hibernation here and confirm."],
            &[ActionId::DisableHibernation],
        )
    } else {
        mk(CheckId::FastStartup, Pass, "Fast Startup", "Fast Startup is off.")
    });

    out.push(if p.hibernation() {
        steps(
            mk(CheckId::Hibernation, Warn, "Hibernation", "Hibernation keeps Windows half asleep and is not safe for sharing the drive. Turn it off."),
            &["Choose Turn off Fast Startup and hibernation here and confirm."],
            &[ActionId::DisableHibernation],
        )
    } else {
        mk(CheckId::Hibernation, Pass, "Hibernation", "Hibernation is off.")
    });

    out
}

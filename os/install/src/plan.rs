//! Turn a chosen mode and the disk's facts into a safe ordered list of disk
//! operations, or a refusal. The planner only ever creates partitions in free
//! space that already exists; it never resizes or edits an existing partition.

use crate::refusal::Refusal;
use serde::{Deserialize, Serialize};

pub const MIN_LINUX_MB: u64 = 40 * 1024;
pub const BOOT_MB: u64 = 1024;
/// Size of a new ESP when Replace has to make one.
pub const ESP_MB: u64 = 512;

/// R3: btrfs subvolumes of the installed system.
pub const SUBVOLS: [&str; 8] = [
    "@",
    "@home",
    "@log",
    "@flatpak",
    "@snapshots",
    "@roots",
    "@snapd",
    "@varsnap",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Table {
    Gpt,
    Mbr,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Encrypted {
    No,
    BitLocker,
    Luks,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PartKind {
    Esp,
    WindowsNtfs { used_mb: u64 },
    WindowsRecovery,
    Linux { fs: String },
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartFacts {
    pub node: String,
    pub start_mb: u64,
    pub size_mb: u64,
    pub kind: PartKind,
    pub encrypted: Encrypted,
}

/// Unallocated space, from `sfdisk -F`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreeExtent {
    pub start_mb: u64,
    pub size_mb: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskFacts {
    pub id: String,
    pub name: String,
    pub size_mb: u64,
    pub table: Table,
    pub partitions: Vec<PartFacts>,
    pub free: Vec<FreeExtent>,
    pub removable: bool,
    /// The live system itself booted via UEFI.
    pub uefi_boot: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    /// `linux_mb` (boot included) must fit in one existing free extent.
    Beside {
        windows_node: String,
        linux_mb: u64,
    },
    Replace {
        disk_id: String,
        typed_name: String,
    },
    Advanced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    Esp,
    Boot,
    Root,
}

/// There is deliberately no operation that resizes, moves or edits an existing
/// partition. `WipeDisk` exists only for Replace, after the typed-name check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiskOp {
    SavePtable,
    WipeDisk,
    Create { role: Role, size_mb: Option<u64> },
    Format { role: Role },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Layout {
    pub subvols: [&'static str; 8],
    pub boot_mb: u64,
    /// Where our new partitions go (always an existing free extent for Beside).
    pub region: Option<FreeExtent>,
    /// An existing ESP that is reused, never reformatted.
    pub reuse_esp: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PartitionPlan {
    pub ops: Vec<DiskOp>,
    pub layout: Layout,
}

fn layout(region: Option<FreeExtent>, reuse_esp: Option<String>) -> Layout {
    Layout {
        subvols: SUBVOLS,
        boot_mb: BOOT_MB,
        region,
        reuse_esp,
    }
}

pub fn plan(mode: &Mode, disk: &DiskFacts) -> Result<PartitionPlan, Refusal> {
    // R2: the live session works on BIOS, installing does not, in every mode.
    if !disk.uefi_boot {
        return Err(Refusal::BiosBoot);
    }
    match mode {
        Mode::Advanced => Ok(PartitionPlan {
            ops: vec![DiskOp::SavePtable],
            layout: layout(None, None),
        }),
        Mode::Replace {
            disk_id,
            typed_name,
        } => {
            if *disk_id != disk.id {
                return Err(Refusal::UnsupportedLayout(
                    "that is not the chosen drive".into(),
                ));
            }
            // Exact match only: no trimming, no case folding.
            if typed_name.is_empty() || *typed_name != disk.name {
                return Err(Refusal::DiskNameMismatch);
            }
            let need = ESP_MB + MIN_LINUX_MB;
            if disk.size_mb < need {
                return Err(Refusal::NotEnoughSpace {
                    need_mb: need,
                    have_mb: disk.size_mb,
                });
            }
            Ok(PartitionPlan {
                ops: vec![
                    DiskOp::SavePtable,
                    DiskOp::WipeDisk,
                    DiskOp::Create {
                        role: Role::Esp,
                        size_mb: Some(ESP_MB),
                    },
                    DiskOp::Create {
                        role: Role::Boot,
                        size_mb: Some(BOOT_MB),
                    },
                    DiskOp::Create {
                        role: Role::Root,
                        size_mb: None,
                    },
                    DiskOp::Format { role: Role::Esp },
                    DiskOp::Format { role: Role::Boot },
                    DiskOp::Format { role: Role::Root },
                ],
                layout: layout(None, None),
            })
        }
        Mode::Beside {
            windows_node,
            linux_mb,
        } => {
            if disk.table != Table::Gpt {
                return Err(Refusal::NoUefiWindows);
            }
            let win = disk
                .partitions
                .iter()
                .find(|p| p.node == *windows_node)
                .ok_or_else(|| Refusal::UnsupportedLayout("Windows was not found".into()))?;
            if win.encrypted == Encrypted::BitLocker {
                return Err(Refusal::BitLocker);
            }
            let esp = disk
                .partitions
                .iter()
                .find(|p| p.kind == PartKind::Esp)
                .ok_or_else(|| Refusal::UnsupportedLayout("no boot partition found".into()))?;
            // Below the minimum is refused, never rounded up behind the user's back.
            let need = if *linux_mb < MIN_LINUX_MB {
                MIN_LINUX_MB
            } else {
                *linux_mb
            };
            let undersized = *linux_mb < MIN_LINUX_MB;
            // One existing free extent only; the smallest that fits, lowest first.
            let region = disk
                .free
                .iter()
                .filter(|f| !undersized && f.size_mb >= need)
                .min_by_key(|f| (f.size_mb, f.start_mb))
                .copied();
            let Some(region) = region else {
                let have = disk.free.iter().map(|f| f.size_mb).max().unwrap_or(0);
                return Err(Refusal::NotEnoughSpace {
                    need_mb: need,
                    have_mb: have,
                });
            };
            Ok(PartitionPlan {
                ops: vec![
                    DiskOp::SavePtable,
                    DiskOp::Create {
                        role: Role::Boot,
                        size_mb: Some(BOOT_MB),
                    },
                    DiskOp::Create {
                        role: Role::Root,
                        size_mb: Some(need - BOOT_MB),
                    },
                    DiskOp::Format { role: Role::Boot },
                    DiskOp::Format { role: Role::Root },
                ],
                layout: layout(
                    Some(FreeExtent {
                        start_mb: region.start_mb,
                        size_mb: need,
                    }),
                    Some(esp.node.clone()),
                ),
            })
        }
    }
}

//! Settings' Storage & Bin and Security pages: the reply types of the
//! `Storage*` and `Security*` calls. Plain numbers and plain words only; no
//! field carries a path, a device name or an address.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// One drive or volume that is mounted now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct StorageDriveView {
    pub label: String,
    /// Bytes used; zero when it doesn't say.
    #[ts(type = "number")]
    pub used: u64,
    /// Bytes in all; zero when it doesn't say.
    #[ts(type = "number")]
    pub total: u64,
    /// A stick or card that can be pulled out.
    pub removable: bool,
}

/// The old desktop's row: present only on a converted machine 30 days after
/// the conversion. It always asks first; the removal itself is not built yet,
/// so the page shows the row without a button while `can_remove` is false.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct OldDesktopView {
    pub label: String,
    pub can_remove: bool,
}

/// The reply to `StorageInfo`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct StorageInfoReply {
    /// Bytes used on the main disk.
    #[ts(type = "number")]
    pub used: u64,
    #[ts(type = "number")]
    pub total: u64,
    /// "You are using 112 of 256 GB." (empty when the disk can't be read).
    pub plain_words: String,
    /// The disk is nearly full: the page says so and offers Free up space.
    pub low: bool,
    /// The sentence for a nearly full disk; empty otherwise.
    pub low_words: String,
    pub drives: Vec<StorageDriveView>,
    pub old_desktop: Option<OldDesktopView>,
}

/// The reply to `StorageBinInfo`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct BinInfoReply {
    pub items: u32,
    #[ts(type = "number")]
    pub size: u64,
    /// "3 items, 1.2 GB" or "The Bin is empty."
    pub size_words: String,
    /// Items in the Bin go by themselves after this many days.
    pub auto_delete_days: u32,
}

/// The reply to `StorageBinEmptyConfirm`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct BinEmptyDone {
    pub message: String,
    pub deleted: u32,
    pub failed: u32,
}

/// One read-only row of the Security page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct SecurityRow {
    /// "Firewall".
    pub name: String,
    /// "on", "off", "unknown", "can't tell" or "not supported".
    pub state: String,
    /// What it is, in plain words.
    pub explanation: String,
}

/// The reply to `SecurityInfo`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct SecurityInfoReply {
    pub rows: Vec<SecurityRow>,
}

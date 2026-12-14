//! Settings' Date & time, About and For developers pages. The page names a
//! zone from the list of the last reply, or a switch; it never sends a path,
//! a unit name or a command.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The reply to every `Time*` call: the page as it now stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct TimeInfoReply {
    /// Whether the clock is set from the network.
    pub ntp: bool,
    /// Whether timedated can set it from the network at all.
    pub can_ntp: bool,
    /// The time zone now (`Asia/Kolkata`).
    pub zone: String,
    /// Every zone `zone1970.tab` lists, sorted.
    pub zones: Vec<String>,
}

/// The reply to `AboutInfo`. Plain text only: the page shows each as text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct AboutInfoReply {
    /// "Plutos OS 1.0 on Ubuntu 26.04 LTS".
    pub title: String,
    pub cpu: String,
    /// "7.6 GB".
    pub memory: String,
    pub model: Option<String>,
    /// How memory is used now, in the sentence `pikko-mem` gives.
    pub memory_words: String,
    /// "120 GB free of 500 GB", or empty when it can't be read.
    pub disk: String,
}

/// The remote-login service, when the computer has one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct SshState {
    /// Turned on for every start.
    pub enabled: bool,
    /// Running now.
    pub active: bool,
}

/// The reply to `DevInfo` (and `DevSetSsh`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct DevInfoReply {
    /// Whether the assistant shows how it did a thing.
    pub show_me_how: bool,
    /// `None` when `ssh.service` doesn't exist: the row is hidden.
    pub ssh: Option<SshState>,
}

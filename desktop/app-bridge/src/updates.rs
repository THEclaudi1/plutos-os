//! Settings' Updates & recovery page: the reply types of the `Updates*` calls
//! and the three ways of installing updates. Plain words and small numbers
//! only; no field carries a path, a package name, an address or a command.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// How updates are installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub enum UpdateMode {
    /// Installed by themselves in the overnight window.
    Automatic,
    /// Found by themselves; installed when the person says so.
    TellMe,
    /// Looked for only when the person asks.
    Manual,
}

/// One update waiting to be installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct UpdateItemView {
    pub id: String,
    pub name: String,
    /// "48 MB".
    pub size_words: String,
    /// What's new, in plain words; may be empty.
    pub whats_new: String,
}

/// One update already installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct UpdateRecordView {
    pub id: String,
    pub name: String,
    /// "3 December, 02:10".
    pub when: String,
    /// Whether the system can go back to before this update.
    pub can_go_back: bool,
}

/// A bigger upgrade (a new version of the system) that is on offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct MajorUpgradeView {
    pub title: String,
    pub words: String,
}

/// The reply to every `Updates*` call. While `available` is false only
/// `words` is meaningful, and the page shows that sentence alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct UpdatesReply {
    pub available: bool,
    /// The plain sentence when not available; empty otherwise.
    pub words: String,
    pub mode: UpdateMode,
    /// The overnight window's start and end, whole hours (0 to 23).
    pub window_from_hour: u8,
    pub window_to_hour: u8,
    /// Which kind of safety this machine has: "snapshot" or "package history".
    pub safety_kind: String,
    /// That kind of safety said in a sentence.
    pub safety_words: String,
    pub pending: Vec<UpdateItemView>,
    pub history: Vec<UpdateRecordView>,
    /// "Why updates are safe here", as steps.
    pub safe_steps: Vec<String>,
    pub major: Option<MajorUpgradeView>,
}

/// Which stream of updates this computer follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub enum UpdateChannel {
    /// Only releases.
    Stable,
    /// Test builds of the next release, for people helping to test Plutos.
    Testing,
}

/// The reply to every `UpdatesChannel*` call and to `UpdatesNow`. While
/// `available` is false the page shows nothing about channels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct UpdateChannelReply {
    /// Whether this computer was installed from the Plutos update source, so
    /// a channel can be chosen and "Update now" works.
    pub available: bool,
    pub channel: UpdateChannel,
    /// The installed Plutos version, in words ("0.4.0"); empty when unknown.
    pub version: String,
    /// What the last change or "Update now" said, in plain words; empty for
    /// a plain read.
    pub words: String,
}

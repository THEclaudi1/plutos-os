//! Settings' Notifications & Focus page: what each app may do when it posts.
//! There is no lock-screen switch: the lock screen shows only a count.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// One app's rule. Both on is the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct NotifyRule {
    /// Show banners (off: the notification goes to history only).
    pub banners: bool,
    /// Play the alert sound with each banner.
    pub sound: bool,
}

/// One installed app and its rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct NotifyAppView {
    /// The app's desktop id, without `.desktop`.
    pub desktop_id: String,
    /// The app's name, cleaned.
    pub name: String,
    pub rule: NotifyRule,
}

/// The reply to `NotifyRulesList` and `NotifyRuleSet`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct NotifyRulesReply {
    pub apps: Vec<NotifyAppView>,
}

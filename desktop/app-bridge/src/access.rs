//! Settings' Accessibility page: the reply of `AccessInfo`. The switches and
//! sliders on the page are plain `PrefsSet` calls; this reply only says what
//! the computer offers.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The reply to `AccessInfo`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct AccessReply {
    /// Whether the running compositor has sticky keys (it says so with
    /// `+stickykeys` in `labwc --version`). The row is shown only then.
    pub sticky_keys: bool,
}

//! The fixed asks Settings and the dock may send to the agent without typing.
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export, export_to = "../../ui/src/gen/")]
pub enum CannedAsk {
    FreeUpSpace,
    SetUpDevTools,
}

impl CannedAsk {
    /// Every kind, in a fixed order.
    pub const ALL: [CannedAsk; 2] = [CannedAsk::FreeUpSpace, CannedAsk::SetUpDevTools];

    pub fn from_wire(s: &str) -> Option<CannedAsk> {
        match s {
            "free-up-space" => Some(CannedAsk::FreeUpSpace),
            "set-up-dev-tools" => Some(CannedAsk::SetUpDevTools),
            _ => None,
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            CannedAsk::FreeUpSpace => "Free up space on this computer",
            CannedAsk::SetUpDevTools => "Set up developer tools",
        }
    }
}

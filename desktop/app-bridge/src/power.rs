//! Settings' Power page: the reply of `PowerInfo` and the power profiles it
//! may switch between. The page names a profile only by one of the three
//! names below; the host checks it against the list power-profiles-daemon
//! gave a moment ago and refuses anything else.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A power profile of power-profiles-daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub enum Profile {
    #[serde(rename = "power-saver")]
    #[ts(rename = "power-saver")]
    PowerSaver,
    #[serde(rename = "balanced")]
    #[ts(rename = "balanced")]
    Balanced,
    #[serde(rename = "performance")]
    #[ts(rename = "performance")]
    Performance,
}

impl Profile {
    /// The name power-profiles-daemon uses.
    pub fn wire(self) -> &'static str {
        match self {
            Profile::PowerSaver => "power-saver",
            Profile::Balanced => "balanced",
            Profile::Performance => "performance",
        }
    }

    pub fn from_wire(s: &str) -> Option<Profile> {
        match s {
            "power-saver" => Some(Profile::PowerSaver),
            "balanced" => Some(Profile::Balanced),
            "performance" => Some(Profile::Performance),
            _ => None,
        }
    }
}

/// What the battery is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub enum BatteryState {
    Charging,
    Discharging,
    Full,
    Empty,
}

/// The laptop's battery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct Battery {
    /// 0 to 100.
    pub percent: u8,
    pub state: BatteryState,
    /// How much of its original capacity the battery still holds, 0 to 100;
    /// none when UPower doesn't know.
    pub health_percent: Option<u8>,
}

/// The reply to `PowerInfo`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct PowerReply {
    /// None on a desktop computer (no battery).
    pub battery: Option<Battery>,
    /// The profile in use; none when power-profiles-daemon isn't there.
    pub profile: Option<Profile>,
    /// The profiles that can be chosen (empty without the daemon).
    pub profiles: Vec<Profile>,
    /// Whether "Restart into Windows" is offered: only when the boot loader
    /// lists the Windows entry.
    pub windows_entry: bool,
}

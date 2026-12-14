//! Settings' Bluetooth page: the argument and reply types of the `Bt*` calls.
//! Devices are named to the page only by host-issued tokens, valid for the
//! list that issued them; no field carries an address or a path. A pairing
//! code or PIN is shown to the person and, for a legacy PIN, typed back in the
//! prompt the host raised (`BtPromptView`), nothing more.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// What a device is, for its icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub enum BtKind {
    Phone,
    Computer,
    Headphones,
    Speaker,
    Keyboard,
    Mouse,
    Gamepad,
    Watch,
    Other,
}

/// One device, nearby or paired. The name is outside text, cleaned and capped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct BtDeviceView {
    pub token: String,
    pub name: String,
    pub kind: BtKind,
    pub paired: bool,
    pub trusted: bool,
    pub connected: bool,
    /// 0 to 100, when the device says.
    pub battery: Option<u8>,
}

/// The reply to `BtList`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct BtListReply {
    pub has_adapter: bool,
    pub powered: bool,
    /// Looking for devices now.
    pub scanning: bool,
    pub devices: Vec<BtDeviceView>,
}

/// What a pairing prompt asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub enum BtPromptKind {
    /// "Does this code match the one on the device?" (`code` is 6 digits).
    ConfirmCode,
    /// Type this code on the device (`code` is 6 digits).
    ShowCode,
    /// Type this PIN on the device (`code` is the PIN).
    ShowPin,
    /// The device wants a PIN typed here.
    AskPin,
    /// The device wants a 6 digit code typed here.
    AskCode,
    /// The device asks to pair or to use a service.
    Authorize,
}

/// A pairing prompt for the page to show; answered by `BtAnswer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct BtPromptView {
    pub id: u32,
    pub kind: BtPromptKind,
    pub device: String,
    pub code: Option<String>,
}

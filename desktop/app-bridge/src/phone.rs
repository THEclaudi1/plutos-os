//! Settings' "Control from your phone" card: the replies of the `Phone*`
//! calls. Nothing here holds a key or a secret except the one thing the card
//! must show: the link in the QR (its `#` part is the one-time pairing
//! secret, good for five minutes) and the grid drawn from it.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// What a paired phone may do. "Remote hands" is not offered yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub enum PhoneLevel {
    ViewOnly,
    ViewAndApprove,
}

/// One paired phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct PhoneView {
    /// What `PhoneRemove` takes.
    pub id: String,
    /// The phone's own name for itself: outside text, shown as text only.
    pub name: String,
    pub level: PhoneLevel,
    #[ts(type = "number")]
    pub paired_unix: u64,
    /// This phone is connected now.
    pub connected: bool,
}

/// Where a pairing is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub enum PhonePairing {
    Idle,
    /// The QR is up and nobody has used it.
    Waiting {
        expires_in: u32,
    },
    /// A phone shook hands: show its name and this code, wait for Allow.
    Request {
        name: String,
        code: String,
        expires_in: u32,
    },
}

/// The reply to `PhoneInfo` and to every call that changes something.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct PhoneInfoReply {
    /// A relay and a phone page are set up. False means "isn't available yet".
    pub available: bool,
    /// The switch.
    pub on: bool,
    /// The service is answering (it takes a moment to start after the switch).
    pub running: bool,
    pub phones: Vec<PhoneView>,
    pub pairing: PhonePairing,
}

/// The reply to `PhonePairStart`: the QR, as rows of `0` and `1` (one
/// character per square, no quiet zone), and the link it holds, for people
/// who cannot scan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct PhoneQrReply {
    pub rows: Vec<String>,
    pub link: String,
    pub expires_in: u32,
}

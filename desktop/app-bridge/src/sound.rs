//! Settings' Sound page: the reply of the `Sound*` calls and the one alert
//! sound list. A sound device or an app's stream is named by the node number
//! the last `SoundList` gave; the host refuses any other. Names come from the
//! devices and apps themselves: the host makes them plain and short, and the
//! page shows them as text only. Nothing here names a path or a command.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// One sound output (a speaker) or input (a microphone).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct SoundDeviceView {
    pub node: u32,
    pub name: String,
    /// The one in use now.
    pub default: bool,
}

/// One app that is playing sound.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct SoundAppView {
    pub node: u32,
    /// The app's own name, cleaned.
    pub name: String,
    /// 0 to 100.
    pub percent: u8,
}

/// The reply to `SoundList` and every call that changes the sound.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct SoundReply {
    pub outputs: Vec<SoundDeviceView>,
    pub inputs: Vec<SoundDeviceView>,
    pub apps: Vec<SoundAppView>,
    /// The volume of the output in use, 0 to 100; none without an output.
    pub volume: Option<u8>,
    pub muted: bool,
}

/// The alert sounds the page can play as a preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub enum AlertSound {
    Message,
    Bell,
    Complete,
}

impl AlertSound {
    /// The fixed sound file for this alert.
    pub fn file(self) -> &'static str {
        match self {
            AlertSound::Message => "/usr/share/sounds/freedesktop/stereo/message.oga",
            AlertSound::Bell => "/usr/share/sounds/freedesktop/stereo/bell.oga",
            AlertSound::Complete => "/usr/share/sounds/freedesktop/stereo/complete.oga",
        }
    }
}

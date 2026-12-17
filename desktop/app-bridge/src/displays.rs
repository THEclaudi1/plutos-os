//! Settings' Displays page: the reply and event types of the `Displays*`
//! calls. A screen is named by its connector (`eDP-1`, `HEADLESS-2`), which
//! the host checks against the screens plugged in now; a mode is named by the
//! id the list gave (`1920x1080@60000`). Nothing here names a path or a
//! command. Numbers are whole (a scale travels as thousandths, like
//! `PrefValue::Milli`, because a call carries integers only).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// One mode a screen can be set to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct DisplayModeView {
    /// What `DisplaysSetMode` takes back: `<width>x<height>@<refresh in mHz>`.
    pub id: String,
    pub width: u32,
    pub height: u32,
    /// Thousandths of a hertz (60000 is 60 Hz).
    pub refresh_mhz: u32,
    /// The mode the screen is set to.
    pub current: bool,
    /// The mode the screen itself prefers.
    pub preferred: bool,
}

/// One screen, as laid out now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct DisplayHeadView {
    pub name: String,
    /// The monitor's model (or "Monitor"), already cleaned and short.
    pub label: String,
    /// The laptop's own screen.
    pub internal: bool,
    pub enabled: bool,
    pub main: bool,
    /// Shows another screen instead of its own part of the desktop.
    pub mirroring: bool,
    /// Where its top left corner is, in the desktop's own units.
    pub x: i32,
    pub y: i32,
    /// Its size in those units (its pixels over its scale).
    pub width: u32,
    pub height: u32,
    /// Thousandths: 1250 is 1.25.
    pub scale_milli: u32,
    /// The scale suggested for its size, in thousandths.
    pub suggested_scale_milli: u32,
    /// The id of the mode it is set to ("" when none is known).
    pub mode_id: String,
    pub modes: Vec<DisplayModeView>,
}

/// The reply to `DisplaysList` and every call that changes a screen, and the
/// data of the `displays` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct DisplaysReply {
    pub heads: Vec<DisplayHeadView>,
    /// The main display's connector.
    pub main: Option<String>,
    /// Two or more screens are on: the arrangement and the main display rows
    /// are shown only then.
    pub arrangeable: bool,
}

//! Settings' Printers & scanners page: the reply types of the `Print*` and
//! `Scan*` calls. Printers are named by their queue name from the latest
//! list; printers found on the network and scanners are named by host-issued
//! tokens valid for the list that issued them. No field carries a path, an
//! address, a command or a scanner's device name.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// What a printer is doing now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub enum PrinterStateView {
    Idle,
    Printing,
    /// Can't be reached.
    Offline,
    /// Paused.
    Disabled,
}

/// One ink or toner level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct InkView {
    pub name: String,
    /// 0 to 100.
    pub percent: u8,
    /// Low enough to warn about.
    pub low: bool,
}

/// One printer the computer has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct PrinterView {
    /// The name shown; also what later calls name it by, when `actionable`.
    pub name: String,
    pub state: PrinterStateView,
    pub is_default: bool,
    /// Whether the page may change or remove it (its name is a plain one).
    pub actionable: bool,
    /// Empty when the printer doesn't say.
    pub ink: Vec<InkView>,
}

/// The reply to `PrintList` and to the calls that change a printer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct PrintListReply {
    /// Whether the printing service is there at all.
    pub available: bool,
    pub printers: Vec<PrinterView>,
}

/// A printer found on the network, not yet added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct FoundPrinterView {
    pub token: String,
    pub name: String,
}

/// The reply to `PrintDiscover`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct PrintDiscoverReply {
    pub found: Vec<FoundPrinterView>,
}

/// A scanner the computer can reach.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct ScannerView {
    pub token: String,
    pub name: String,
}

/// The reply to `ScanList`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct ScanListReply {
    pub scanners: Vec<ScannerView>,
}

/// The reply to `ScanToPdf`: the saved file's name (in Documents).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct ScanDoneReply {
    pub name: String,
}

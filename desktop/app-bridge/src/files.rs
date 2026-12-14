//! What Files' calls answer with. Every location is a token the host issued;
//! nothing here carries a path (a name or a home-relative folder is text for
//! people, never something a call accepts back).

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub enum PlaceKind {
    Home,
    Desktop,
    Documents,
    Downloads,
    Pictures,
    Music,
    Videos,
    Recent,
    Bin,
}

/// One place in Files' sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct Place {
    pub id: String,
    pub label: String,
    pub kind: PlaceKind,
    pub token: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct Crumb {
    pub label: String,
    pub token: String,
}

/// What a file is, for its icon and for sorting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub enum FileKind {
    Folder,
    Pdf,
    Document,
    Spreadsheet,
    Presentation,
    Image,
    Archive,
    Audio,
    Video,
    Text,
    Other,
}

/// One row of a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct Entry {
    pub token: String,
    /// Safe to show: bidi and control characters are already replaced.
    pub name: String,
    pub kind: FileKind,
    #[ts(type = "number")]
    pub size: u64,
    /// Unix seconds.
    #[ts(type = "number")]
    pub modified: i64,
    pub is_dir: bool,
    pub hidden: bool,
    /// A link whose target is outside home and drives.
    pub link_outside: bool,
}

/// One page of a folder (500 entries), or the matches of a search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct Listing {
    pub crumbs: Vec<Crumb>,
    pub entries: Vec<Entry>,
    /// The `offset` to ask for the next page with, when there is one.
    pub next_offset: Option<u32>,
}

/// The reply to `FilesOpen`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub enum OpenReply {
    /// The file was handed to the program that opens it.
    Opened,
    /// A folder: the page shows it.
    Folder,
}

/// A program that can open a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct OpenWithApp {
    pub desktop_id: String,
    pub name: String,
}

/// The reply to an operation that changed things: plain words for the
/// person, and whether `FilesUndo` can take it back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct FilesDone {
    pub message: String,
    /// How many items it changed.
    pub count: u32,
    /// How many could not be done (their reasons are in `message`).
    pub failed: u32,
    pub undoable: bool,
}

/// One item in the Bin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct BinItem {
    pub token: String,
    pub name: String,
    /// The folder it came from, from `~` inside home.
    pub original_dir: String,
    /// Unix seconds; none when the Bin doesn't know.
    #[ts(type = "number | null")]
    pub deleted_at: Option<i64>,
    /// Days until it goes by itself; none while Plutos isn't sure of the date.
    pub goes_in_days: Option<u32>,
}

/// One change Plutos made to files that can still be undone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct MovedItem {
    pub change_id: Uuid,
    pub summary: String,
    /// "Today", "Yesterday", "3 days ago".
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct BinListReply {
    pub items: Vec<BinItem>,
    pub moved: Vec<MovedItem>,
}

/// The reply to `FilesBinEmptyRequest`: the question to ask, in the host's words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct BinEmptyAsk {
    pub count: u32,
    pub message: String,
    pub confirm: String,
    pub cancel: String,
}

/// The reply to `FilesPreview`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub enum Preview {
    /// The start of the file (first 4 KB).
    Text {
        head: String,
    },
    /// A PNG of at most 512 px, at `pikko://app/files/thumb/<token>`.
    Image {
        thumb: String,
    },
    None {
        reason: String,
    },
}

/// Files' deterministic smart folders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub enum SmartFolder {
    Recent,
    Pictures,
    Documents,
    LargeFiles,
}

/// One drive or network folder in Files' sidebar. Never a path or an address:
/// `token` is the host's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct DriveView {
    pub label: String,
    /// To browse it when `mounted`; to hand to `FilesMount` when not.
    pub token: String,
    pub mounted: bool,
    /// A stick or card that can be pulled out (the page shows Eject).
    pub removable: bool,
    /// A network folder (the page shows Disconnect, not Eject).
    pub network: bool,
}

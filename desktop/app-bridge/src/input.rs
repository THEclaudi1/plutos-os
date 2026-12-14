//! Settings' Keyboard, mouse & touchpad page: the shortcut list. Pointer and
//! touchpad rows are plain `PrefsSet` calls.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// One remappable shortcut.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct ShortcutRow {
    /// The shortcut's id (`OpenTerminal`), as `InputSetShortcut` takes it.
    pub id: String,
    /// What it does, in words.
    pub label: String,
    /// The keys, as shown and as typed ("Super+Shift+L").
    pub key_display: String,
    /// Whether the keys are the ones Plutos ships.
    pub is_default: bool,
}

/// The reply to `InputShortcuts`, `InputSetShortcut`, `InputResetShortcut`
/// and `InputResetAll`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct InputShortcutsReply {
    pub shortcuts: Vec<ShortcutRow>,
}

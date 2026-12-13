//! Settings' Updates & recovery page. The page follows a port: SP6 supplies
//! the updater that implements [`UpdatesPort`]. Until then [`UnavailablePort`]
//! is the real one and says, in one plain sentence, that Ubuntu still updates
//! this computer; it refuses every write in plain words and changes nothing.
//!
//! The page names an update only by an id from the port's own history, and the
//! overnight window only in whole hours; nothing it sends is a path, a package
//! name or a command.

use std::rc::Rc;

use chrono::{NaiveTime, Timelike};
pub use pikko_app_bridge::UpdateMode;
use pikko_app_bridge::{MajorUpgradeView, UpdateItemView, UpdateRecordView, UpdatesReply};
use serde_json::Value;

const FAILED: &str = "I couldn't read that.";
pub const UNAVAILABLE_WORDS: &str =
    "Plutos's updater arrives with Plutos OS 1.0. Until then Ubuntu updates this computer.";
const REFUSED: &str = "Updates can't be changed here yet. Ubuntu updates this computer for now.";
const BAD_WINDOW: &str = "The window must start at least an hour before it ends.";
const NO_SUCH_UPDATE: &str = "I can't find that update any more. Look at the list again.";

/// The default overnight window: 1 to 5 AM.
pub const DEFAULT_FROM_HOUR: u32 = 1;
pub const DEFAULT_TO_HOUR: u32 = 5;

/// Which kind of safety net this machine has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Safety {
    /// A snapshot of the system is taken before each update.
    Snapshot,
    /// The package history is kept, and an update is undone from it.
    PackageHistory,
}

impl Safety {
    fn kind(self) -> &'static str {
        match self {
            Safety::Snapshot => "snapshot",
            Safety::PackageHistory => "package history",
        }
    }
    fn words(self) -> &'static str {
        match self {
            Safety::Snapshot => {
                "Before each update this computer takes a snapshot of the system, so it can go back exactly as it was."
            }
            Safety::PackageHistory => {
                "This computer keeps a history of what each update changed, so it can undo an update from that."
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateItem {
    pub id: String,
    pub name: String,
    pub size_words: String,
    pub whats_new: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateRecord {
    pub id: String,
    pub name: String,
    pub when: String,
    pub can_go_back: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MajorUpgrade {
    pub title: String,
    pub words: String,
}

/// What the updater reports when it is there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdatesInfo {
    pub mode: UpdateMode,
    pub window_from: NaiveTime,
    pub window_to: NaiveTime,
    pub safety: Safety,
    pub pending: Vec<UpdateItem>,
    pub major: Option<MajorUpgrade>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdatesState {
    Unavailable { words: String },
    Available(UpdatesInfo),
}

/// The updater, as the page sees it (SP6 implements it).
pub trait UpdatesPort {
    fn state(&self) -> UpdatesState;
    fn set_mode(&self, m: UpdateMode) -> Result<(), String>;
    fn set_window(&self, from: NaiveTime, to: NaiveTime) -> Result<(), String>;
    fn history(&self) -> Vec<UpdateRecord>;
    /// Goes back to before update `id`; the computer restarts once.
    fn rollback(&self, id: &str) -> Result<(), String>;
}

/// SP4's real port: there is no updater yet.
pub struct UnavailablePort;

impl UpdatesPort for UnavailablePort {
    fn state(&self) -> UpdatesState {
        UpdatesState::Unavailable {
            words: UNAVAILABLE_WORDS.to_owned(),
        }
    }
    fn set_mode(&self, _m: UpdateMode) -> Result<(), String> {
        Err(REFUSED.to_owned())
    }
    fn set_window(&self, _from: NaiveTime, _to: NaiveTime) -> Result<(), String> {
        Err(REFUSED.to_owned())
    }
    fn history(&self) -> Vec<UpdateRecord> {
        Vec::new()
    }
    fn rollback(&self, _id: &str) -> Result<(), String> {
        Err(REFUSED.to_owned())
    }
}

/// "Why updates are safe here", one step each.
const SAFE_STEPS: [&str; 4] = [
    "Plutos checks that every update really comes from Plutos.",
    "Before it installs anything, Plutos keeps a way back.",
    "If something goes wrong, you can go back to before the update.",
    "Your files and apps are never touched by an update.",
];

pub struct Updates {
    port: Rc<dyn UpdatesPort>,
}

fn hour_time(h: u8) -> Option<NaiveTime> {
    NaiveTime::from_hms_opt(u32::from(h), 0, 0)
}

fn hour_of(t: NaiveTime) -> u8 {
    t.hour() as u8
}

impl Updates {
    pub fn production() -> Updates {
        Updates::with_port(Rc::new(UnavailablePort))
    }

    pub fn with_port(port: Rc<dyn UpdatesPort>) -> Updates {
        Updates { port }
    }

    fn reply(&self) -> Result<Value, String> {
        let reply = match self.port.state() {
            UpdatesState::Unavailable { words } => UpdatesReply {
                available: false,
                words,
                mode: UpdateMode::Manual,
                window_from_hour: DEFAULT_FROM_HOUR as u8,
                window_to_hour: DEFAULT_TO_HOUR as u8,
                safety_kind: String::new(),
                safety_words: String::new(),
                pending: Vec::new(),
                history: Vec::new(),
                safe_steps: Vec::new(),
                major: None,
            },
            UpdatesState::Available(i) => UpdatesReply {
                available: true,
                words: String::new(),
                mode: i.mode,
                window_from_hour: hour_of(i.window_from),
                window_to_hour: hour_of(i.window_to),
                safety_kind: i.safety.kind().to_owned(),
                safety_words: i.safety.words().to_owned(),
                pending: i
                    .pending
                    .into_iter()
                    .map(|u| UpdateItemView {
                        id: u.id,
                        name: u.name,
                        size_words: u.size_words,
                        whats_new: u.whats_new,
                    })
                    .collect(),
                history: self
                    .port
                    .history()
                    .into_iter()
                    .map(|r| UpdateRecordView {
                        id: r.id,
                        name: r.name,
                        when: r.when,
                        can_go_back: r.can_go_back,
                    })
                    .collect(),
                safe_steps: SAFE_STEPS.iter().map(|s| (*s).to_owned()).collect(),
                major: i.major.map(|m| MajorUpgradeView {
                    title: m.title,
                    words: m.words,
                }),
            },
        };
        serde_json::to_value(reply).map_err(|_| FAILED.to_owned())
    }

    /// `UpdatesInfo`.
    pub fn info(&self) -> Result<Value, String> {
        self.reply()
    }

    /// `UpdatesSetMode`.
    pub fn set_mode(&self, mode: UpdateMode) -> Result<Value, String> {
        self.port.set_mode(mode)?;
        self.reply()
    }

    /// `UpdatesSetWindow`: whole hours, the start at least an hour before the
    /// end, both in the same day.
    pub fn set_window(&self, from_hour: u8, to_hour: u8) -> Result<Value, String> {
        let (Some(from), Some(to)) = (hour_time(from_hour), hour_time(to_hour)) else {
            return Err(BAD_WINDOW.to_owned());
        };
        if to_hour < from_hour.saturating_add(1) {
            return Err(BAD_WINDOW.to_owned());
        }
        self.port.set_window(from, to)?;
        self.reply()
    }

    /// `UpdatesRollback`: only an update the port's own history lists, and
    /// only one it says the system can go back from.
    pub fn rollback(&self, id: &str) -> Result<Value, String> {
        let known = self
            .port
            .history()
            .into_iter()
            .any(|r| r.id == id && r.can_go_back);
        if !known {
            return Err(NO_SUCH_UPDATE.to_owned());
        }
        self.port.rollback(id)?;
        self.reply()
    }
}

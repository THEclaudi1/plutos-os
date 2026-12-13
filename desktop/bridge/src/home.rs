//! The conversation home's own types (docs/design/2026-12-13-conversation-home.md).
//!
//! The job types mirror `pikko_ipc`'s (agentd's wire types, which stay free
//! of ts-rs) with the same serde shapes, so the host converts with
//! `serde_json` and a test here checks each pair reads the other's JSON.
//! Times are seconds since 1970 as `u32` (no 64-bit numbers cross the bridge).

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

/// What a standing job's run may touch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/")]
pub enum HomeScope {
    Files,
    Documents,
    Apps,
    Storage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/")]
pub enum HomeDay {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

/// When a job runs, in the person's local time. `at` is "HH:MM".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/")]
pub enum HomeSchedule {
    Daily { at: String },
    Weekly { day: HomeDay, at: String },
    Manual,
}

/// A job as the confirmed card gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "../../ui/src/gen/")]
pub struct HomeJobSpec {
    pub name: String,
    pub what: String,
    pub schedule: HomeSchedule,
    pub looks_at: Vec<HomeScope>,
    pub does: String,
    pub asks_first: Vec<String>,
    pub never: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/")]
pub enum HomeJobState {
    Idle,
    Running,
    Waiting,
    Paused,
}

/// One job in the rail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/")]
pub struct HomeJob {
    pub id: Uuid,
    pub name: String,
    pub what: String,
    pub schedule: HomeSchedule,
    pub looks_at: Vec<HomeScope>,
    pub does: String,
    pub asks_first: Vec<String>,
    pub never: Vec<String>,
    /// `"brief"` for the morning brief.
    pub builtin: Option<String>,
    pub state: HomeJobState,
    pub step: Option<u32>,
    pub of: Option<u32>,
    /// One line of plain words about what it is doing or did last.
    pub status: String,
    pub last_run_unix: Option<u32>,
    pub next_run_unix: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/")]
pub enum HomeJobEventKind {
    Started,
    Progress,
    Result,
    Question,
    Failed,
    Brief,
}

/// What a job card's button does to a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/")]
pub enum HomeJobAct {
    Pause,
    Resume,
    Delete,
    RunNow,
}

/// Which app a file card's button opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/")]
pub enum HomeOpenWith {
    /// The app the desktop uses for that kind of file (Office, Viewer…).
    Default,
    /// Files, showing the folder it is in.
    Files,
    /// A terminal.
    Terminal,
}

/// One file in an answer. `token` is the host's own handle for it (valid for
/// this session and kept in the saved thread by the host); the page never
/// sees a path. `folder` is the last two folders' names, for display.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/")]
pub struct HomeFile {
    pub token: String,
    pub name: String,
    pub folder: String,
    pub size_kb: Option<u32>,
    pub modified_unix: Option<u32>,
}

/// How the assistant runs, for the composer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/")]
pub enum HomeAssistantMode {
    /// In the cloud, with the person's key.
    Cloud,
    /// On this computer only (no key, or "This device only").
    Device,
    /// agentd isn't running.
    Off,
}

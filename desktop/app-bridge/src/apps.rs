//! Settings' Apps page: default apps, apps that start at sign-in, and what
//! each app may use. The page names an app by its desktop id (or the portal's
//! app id) from the last list; it never sends a path or a command.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The kinds of default app the page offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub enum DefaultKind {
    Browser,
    Mail,
    Music,
    Pdf,
    Text,
    Folders,
}

/// An app that can be chosen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct AppChoice {
    /// The app's desktop id, without `.desktop`.
    pub desktop_id: String,
    /// The app's name, cleaned.
    pub name: String,
}

/// One kind of default app and the apps that can be it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct DefaultRow {
    pub kind: DefaultKind,
    /// "Web browser", "Email", ...
    pub label: String,
    /// The desktop id now chosen (without `.desktop`), if any.
    pub current: Option<String>,
    pub candidates: Vec<AppChoice>,
}

/// The reply to `AppsDefaultsList` and `AppsDefaultSet`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct AppsDefaultsReply {
    pub rows: Vec<DefaultRow>,
}

/// One app that starts when the person signs in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct StartupRow {
    pub desktop_id: String,
    pub name: String,
    pub on: bool,
    /// A helper Plutos itself needs: shown, never changed from here.
    pub locked: bool,
}

/// The reply to `AppsStartupList` and `AppsStartupSet`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct AppsStartupReply {
    pub apps: Vec<StartupRow>,
    /// Installed apps that could be added to the list.
    pub addable: Vec<AppChoice>,
}

/// The permission tables the page reads (the portal's permission store).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub enum PermTable {
    Devices,
    Location,
    Notifications,
    Screenshot,
}

/// One thing an app was allowed to use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct PermGrant {
    pub table: PermTable,
    /// "Camera", "Location", ...
    pub label: String,
}

/// One app and what it may use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct PermApp {
    /// The portal's id for the app, as `AppsRevoke` takes it.
    pub app_id: String,
    /// The app's name when it is installed, else its id; cleaned.
    pub name: String,
    pub grants: Vec<PermGrant>,
}

/// The reply to `AppsPermissions` and `AppsRevoke`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct AppsPermissionsReply {
    pub apps: Vec<PermApp>,
}

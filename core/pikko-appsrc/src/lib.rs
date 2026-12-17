//! Pure catalogue logic for the App store: one model for three sources.
//! No GTK, no glib, no network.

pub mod appstream;
pub mod backend;
pub mod model;
pub mod perms;
pub mod rank;
pub mod search;

pub use appstream::parse_appstream;
pub use backend::{InstallPlan, InstalledApp, Progress, SourceBackend, SourceError};
pub use model::{AppEntry, AppRef, RefError, Source};
pub use perms::{Level, Metadata, PermissionLine, permissions_in_words};
pub use rank::{AppRow, merge};
pub use search::search;

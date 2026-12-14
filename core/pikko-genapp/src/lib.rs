//! Apps Pikko makes for a person: a folder with `app.json`, HTML, CSS and JS,
//! its data, and every version it ever had.
//!
//! Nothing here runs an app or talks to a model. The runtime's CSP is what
//! really keeps an app offline; [`scan`] is a second line of defence.

pub mod launcher;
pub mod manifest;
pub mod scan;
pub mod store;

pub use manifest::{Capability, Manifest, ManifestError, valid_id};
pub use scan::{ScanError, scan};
pub use store::{Store, StoreError};

/// The three files of one version of an app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    pub index_html: String,
    pub app_css: String,
    pub app_js: String,
}

/// The most all of an app's files may add up to.
pub const MAX_TOTAL_BYTES: usize = 1024 * 1024;

pub use launcher::desktop_entry;

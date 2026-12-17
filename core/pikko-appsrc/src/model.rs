//! One catalogue model for all three sources, and the id gate every backend uses.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Apt,
    Snap,
    Flatpak,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Apt => "Ubuntu",
            Source::Snap => "Snap Store",
            Source::Flatpak => "Flathub",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AppRef {
    pub source: Source,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefError {
    pub source: Source,
    pub reason: &'static str,
}

impl fmt::Display for RefError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "not a valid {} app id: {}",
            self.source.label(),
            self.reason
        )
    }
}

impl std::error::Error for RefError {}

fn is_apt(id: &str) -> bool {
    // ^[a-z0-9][a-z0-9+.\-]{1,99}$
    let b = id.as_bytes();
    (2..=100).contains(&b.len())
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b[1..].iter().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'+' | b'.' | b'-')
        })
}

fn is_snap(id: &str) -> bool {
    // ^[a-z0-9]([a-z0-9-]{0,38}[a-z0-9])?$
    let b = id.as_bytes();
    let alnum = |c: &u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    (1..=40).contains(&b.len())
        && alnum(&b[0])
        && alnum(&b[b.len() - 1])
        && b.iter().all(|c| alnum(c) || *c == b'-')
}

fn is_flatpak(id: &str) -> bool {
    // ^[A-Za-z0-9_]+(\.[A-Za-z0-9_-]+){2,}$ and at most 200 chars
    if id.len() > 200 || !id.is_ascii() {
        return false;
    }
    let mut parts = id.split('.');
    let first_ok = parts.next().is_some_and(|p| {
        !p.is_empty() && p.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
    });
    let mut rest = 0;
    for p in parts {
        if p.is_empty()
            || !p
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        {
            return false;
        }
        rest += 1;
    }
    first_ok && rest >= 2
}

impl AppRef {
    /// Every backend, the helper and agentd call this before an id goes anywhere.
    pub fn parse(source: Source, id: &str) -> Result<AppRef, RefError> {
        let ok = match source {
            Source::Apt => is_apt(id),
            Source::Snap => is_snap(id),
            Source::Flatpak => is_flatpak(id),
        };
        if ok {
            Ok(AppRef {
                source,
                id: id.to_string(),
            })
        } else {
            Err(RefError {
                source,
                reason: "does not match the allowed pattern",
            })
        }
    }
}

/// Remove control characters and cut to `max` characters.
pub fn clean(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

pub const NAME_MAX: usize = 100;
pub const SUMMARY_MAX: usize = 300;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppEntry {
    pub app: AppRef,
    pub name: String,
    pub summary: String,
    /// A file in the local cache, never a URL.
    pub icon: Option<PathBuf>,
    pub categories: Vec<String>,
    pub download_size: u64,
    pub installed_size: u64,
    pub version: String,
    pub updated_unix: Option<i64>,
    pub publisher: Option<String>,
    pub verified: bool,
    pub appstream_id: Option<String>,
}

impl AppEntry {
    /// Text is cleaned here: control characters stripped, name at most 100
    /// characters, summary at most 300. Markup is left alone: it is only ever text.
    pub fn new(app: AppRef, name: &str, summary: &str) -> AppEntry {
        AppEntry {
            app,
            name: clean(name, NAME_MAX),
            summary: clean(summary, SUMMARY_MAX),
            icon: None,
            categories: Vec::new(),
            download_size: 0,
            installed_size: 0,
            version: String::new(),
            updated_unix: None,
            publisher: None,
            verified: false,
            appstream_id: None,
        }
    }
}

//! Files for the command bar's All mode (design 9.2.8): the recently used
//! files GTK apps record (`~/.local/share/recently-used.xbel`), and a
//! bounded search by name under the home folder. There is no indexer and
//! nothing runs in the background: a name search looks at most
//! [`SearchBudget::DEFAULT`]'s entries, depth and time, skips dot-folders
//! and dot-files, and never follows a symbolic link (so it never leaves the
//! home folder). File names are outside text: they reach a surface only
//! made plain, and never reach agentd or the network.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::Read;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How far a name search may go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchBudget {
    /// Folders below home looked into: home's own entries are at depth 1.
    pub max_depth: usize,
    /// Directory entries read, at most.
    pub max_entries: usize,
    pub max_time: Duration,
}

impl SearchBudget {
    pub const DEFAULT: SearchBudget = SearchBudget {
        max_depth: 4,
        max_entries: 5000,
        max_time: Duration::from_millis(300),
    };
}

impl Default for SearchBudget {
    fn default() -> Self {
        SearchBudget::DEFAULT
    }
}

/// What a name search did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SearchStats {
    /// Directory entries read.
    pub visited: usize,
    pub elapsed: Duration,
    /// The budget ended it before every folder in reach was read.
    pub stopped: bool,
}

/// The most matches a name search keeps.
pub const MAX_FOUND: usize = 50;
/// The largest `recently-used.xbel` read.
pub const MAX_XBEL_BYTES: u64 = 4 * 1024 * 1024;

/// The files in GTK's `recently-used.xbel` that still exist, the most
/// recently changed first, at most `max`. Only `file://` entries count.
pub fn recent_files(xbel: &Path, max: usize) -> Vec<PathBuf> {
    let Ok(file) = std::fs::File::open(xbel) else {
        return Vec::new();
    };
    let mut text = String::new();
    if file.take(MAX_XBEL_BYTES).read_to_string(&mut text).is_err() {
        return Vec::new();
    }
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    for tag in text.split("<bookmark ").skip(1) {
        let tag = tag.split('>').next().unwrap_or_default();
        let Some(href) = attribute(tag, "href") else {
            continue;
        };
        let Some(path) = file_uri_path(&unescape_xml(&href)) else {
            continue;
        };
        let when = attribute(tag, "modified")
            .or_else(|| attribute(tag, "visited"))
            .or_else(|| attribute(tag, "added"))
            .unwrap_or_default();
        found.push((when, path));
    }
    // ISO 8601 times in UTC sort as text; the newest first, each file once.
    found.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out: Vec<PathBuf> = Vec::new();
    for (_, path) in found {
        if out.len() >= max {
            break;
        }
        if !out.contains(&path) && path.exists() {
            out.push(path);
        }
    }
    out
}

/// The value of `name="…"` in a tag's attributes.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag;
    loop {
        let at = rest.find(name)?;
        let before_ok = at == 0 || rest.as_bytes()[at - 1].is_ascii_whitespace();
        let after = &rest[at + name.len()..];
        if before_ok && let Some(v) = after.strip_prefix("=\"") {
            return v.split('"').next().map(str::to_owned);
        }
        rest = after;
    }
}

fn unescape_xml(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// The local path a `file://` URI names (percent escapes decoded to bytes).
fn file_uri_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    // Only local files: "file:///p" or "file://localhost/p".
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    if out.contains(&0) {
        return None;
    }
    Some(PathBuf::from(OsString::from_vec(out)))
}

/// Files and folders under `home` whose name contains `needle` (ignoring
/// case), within `budget` (see the module notes), nearest first.
pub fn name_search(home: &Path, needle: &str, budget: SearchBudget) -> Vec<PathBuf> {
    name_search_stats(home, needle, budget).0
}

/// [`name_search`], and what it did.
pub fn name_search_stats(
    home: &Path,
    needle: &str,
    budget: SearchBudget,
) -> (Vec<PathBuf>, SearchStats) {
    let started = Instant::now();
    let needle = needle.trim().to_lowercase();
    let mut stats = SearchStats::default();
    let mut found = Vec::new();
    if needle.is_empty() || budget.max_depth == 0 {
        return (found, stats);
    }
    // Breadth first: (folder, depth of its entries).
    let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::from([(home.to_path_buf(), 1)]);
    'folders: while let Some((dir, depth)) = queue.pop_front() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries {
            if stats.visited >= budget.max_entries || started.elapsed() >= budget.max_time {
                stats.stopped = true;
                break 'folders;
            }
            stats.visited += 1;
            let Ok(entry) = entry else { continue };
            let name = entry.file_name();
            let lossy = name.to_string_lossy();
            if lossy.starts_with('.') {
                continue;
            }
            // The entry's own type: a symbolic link is never followed.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            if lossy.to_lowercase().contains(&needle) && found.len() < MAX_FOUND {
                found.push(entry.path());
            }
            if kind.is_dir() && depth < budget.max_depth {
                queue.push_back((entry.path(), depth + 1));
            }
        }
    }
    if !queue.is_empty() {
        stats.stopped = true;
    }
    stats.elapsed = started.elapsed();
    (found, stats)
}

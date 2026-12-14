//! A file open in an editor window while something else changes it (agent mode
//! design, sections 1.2 and 3.3).
//!
//! Two small pieces, both plain files so the editor and agentd need no link
//! between them:
//!
//! - [`Stamp`] and [`check`]: what a window last read or wrote, and what to do
//!   when the file on disk is no longer that.
//! - [`EditorLocks`]: a record per open window that agentd reads before it edits
//!   or puts back a file ([`edit_gate`], [`undo_gate`]).

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// What a window knows about the file on disk: when it was last changed, how
/// big it was and a hash of its bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub mtime_ns: u128,
    pub len: u64,
    /// Lower-case sha256 of the file's bytes.
    pub hash: String,
}

fn hex(bytes: &[u8]) -> String {
    crate::AssetId::of(bytes).0
}

/// The hash a [`Stamp`] holds, for bytes the caller already has (a save).
pub fn hash_of(bytes: &[u8]) -> String {
    hex(bytes)
}

fn mtime_ns(meta: &fs::Metadata) -> u128 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

/// The file's modification time in nanoseconds, if it can be read.
pub fn mtime_of(path: &Path) -> Option<u128> {
    fs::metadata(path).ok().map(|m| mtime_ns(&m))
}

impl Stamp {
    /// Reads the file and hashes it.
    pub fn read(path: &Path) -> io::Result<Stamp> {
        let meta = fs::metadata(path)?;
        if !meta.is_file() {
            return Err(io::Error::other("not a file"));
        }
        let bytes = fs::read(path)?;
        Ok(Stamp {
            mtime_ns: mtime_ns(&meta),
            len: bytes.len() as u64,
            hash: hex(&bytes),
        })
    }

    /// The stamp of bytes just read from a file whose time was taken (with [`mtime_of`]) just
    /// before the read: a change that lands in between shows up as a time that differs, never
    /// as a stamp that wrongly agrees with the new bytes.
    pub fn of_read(mtime_ns: u128, bytes: &[u8]) -> Stamp {
        Stamp {
            mtime_ns,
            len: bytes.len() as u64,
            hash: hex(bytes),
        }
    }

    /// The stamp of bytes this process has just written to `path`.
    pub fn of_written(path: &Path, bytes: &[u8]) -> io::Result<Stamp> {
        let meta = fs::metadata(path)?;
        Ok(Stamp {
            mtime_ns: mtime_ns(&meta),
            len: bytes.len() as u64,
            hash: hex(bytes),
        })
    }
}

/// What a window should do about the file on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outside {
    /// Nothing to do.
    Unchanged,
    /// Changed from outside and the window has no unsaved edits: load it again.
    Reload,
    /// Changed from outside and the window has unsaved edits: the person chooses.
    Ask,
    /// The file is not there any more. The window keeps what it has.
    Gone,
}

/// Compares the file with `last`. The second value is the stamp to remember:
/// the new one when the file's time moved but its bytes did not (so the next
/// look is cheap), and `None` when the file is gone.
///
/// A file whose time and size are as `last` says is taken to be the same
/// without reading it; any other difference is settled by the hash, so a
/// `touch` or a backup tool is never a change.
pub fn check(last: &Stamp, path: &Path, unsaved: bool) -> (Outside, Option<Stamp>) {
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return (Outside::Gone, None),
        Err(_) => return (Outside::Unchanged, Some(last.clone())),
    };
    if !meta.is_file() {
        return (Outside::Unchanged, Some(last.clone()));
    }
    if mtime_ns(&meta) == last.mtime_ns && meta.len() == last.len {
        return (Outside::Unchanged, Some(last.clone()));
    }
    let now = match Stamp::read(path) {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return (Outside::Gone, None),
        Err(_) => return (Outside::Unchanged, Some(last.clone())),
    };
    if now.hash == last.hash {
        return (Outside::Unchanged, Some(now));
    }
    let o = if unsaved {
        Outside::Ask
    } else {
        Outside::Reload
    };
    (o, Some(now))
}

// ------------------------------------------------------------ editor lock

/// The process that holds a window: `start` tells a reused pid from the real one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owner {
    pub pid: u32,
    pub start: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    owner: Owner,
    window: u32,
    /// Hash of the bytes the window last read or saved.
    saved_hash: String,
    unsaved: bool,
}

/// Whether a file is open in an editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockState {
    Free,
    Open {
        /// Some window has edits it has not saved.
        unsaved: bool,
        /// What the window last read or saved (the other windows', when there are several, are
        /// not told apart).
        saved_hash: String,
    },
}

/// The records live in `<state_dir>/editors/`, one small file per open window.
/// A file's name is a hash, never the path.
pub struct EditorLocks {
    dir: PathBuf,
}

impl EditorLocks {
    pub fn new(state_dir: &Path) -> EditorLocks {
        EditorLocks {
            dir: state_dir.join("editors"),
        }
    }

    fn key(file: &Path) -> String {
        // The same file by two spellings (a link, `..`) is one file when it exists.
        let p = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
        hex(p.to_string_lossy().as_bytes())
    }

    fn name(file: &Path, owner: Owner, window: u32) -> String {
        format!(
            "{}.{}-{}.{}.json",
            Self::key(file),
            owner.pid,
            owner.start,
            window
        )
    }

    /// Records that `window` of `owner` has `file` open. Called again on every look, so the
    /// record always says what the window last reported.
    pub fn hold(
        &self,
        file: &Path,
        owner: Owner,
        window: u32,
        saved_hash: &str,
        unsaved: bool,
    ) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o700));
        }
        let rec = Record {
            owner,
            window,
            saved_hash: saved_hash.to_owned(),
            unsaved,
        };
        let bytes = serde_json::to_vec(&rec).map_err(io::Error::other)?;
        let path = self.dir.join(Self::name(file, owner, window));
        let tmp = self
            .dir
            .join(format!(".{}.tmp", Self::name(file, owner, window)));
        fs::write(&tmp, bytes)?;
        fs::rename(&tmp, path)
    }

    /// The window closed or moved to another file.
    pub fn release(&self, file: &Path, owner: Owner, window: u32) {
        let _ = fs::remove_file(self.dir.join(Self::name(file, owner, window)));
    }

    /// Whether `file` is open, by the records whose owner `alive` still finds. Records of
    /// owners that are gone, and files that are not records, are removed or ignored.
    pub fn status(&self, file: &Path, alive: &dyn Fn(u32, u64) -> bool) -> LockState {
        let prefix = format!("{}.", Self::key(file));
        let Ok(rd) = fs::read_dir(&self.dir) else {
            return LockState::Free;
        };
        let mut open = false;
        let mut unsaved = false;
        let mut saved_hash = String::new();
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.starts_with(&prefix) || !name.ends_with(".json") {
                continue;
            }
            let Some(rec) = fs::read(e.path())
                .ok()
                .and_then(|b| serde_json::from_slice::<Record>(&b).ok())
            else {
                continue;
            };
            if !alive(rec.owner.pid, rec.owner.start) {
                let _ = fs::remove_file(e.path());
                continue;
            }
            open = true;
            if rec.unsaved || saved_hash.is_empty() {
                saved_hash = rec.saved_hash;
            }
            unsaved |= rec.unsaved;
        }
        if open {
            LockState::Open {
                unsaved,
                saved_hash,
            }
        } else {
            LockState::Free
        }
    }
}

/// What a tool does about a file that may be open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditGate {
    Go,
    /// Ask first, with these words.
    Ask(String),
}

/// A tool that edits `file`. Open and saved: it edits, and the window loads the new file.
/// Open with unsaved edits: it asks, because the person's edits are not in the file.
pub fn edit_gate(state: &LockState) -> EditGate {
    match state {
        LockState::Open { unsaved: true, .. } => EditGate::Ask(
            "You have this open with changes I haven't seen. Save or close it first, or tell me to go ahead.".into(),
        ),
        _ => EditGate::Go,
    }
}

/// An undo that puts an older file back. With unsaved edits in the window, the window
/// would write over it on its next save, so the person is told to save or close first.
pub fn undo_gate(state: &LockState) -> EditGate {
    match state {
        LockState::Open { unsaved: true, .. } => EditGate::Ask(
            "This is open with changes that aren't saved. Please save or close it, then try again."
                .into(),
        ),
        _ => EditGate::Go,
    }
}

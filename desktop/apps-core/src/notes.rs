//! Notes store: one JSON file per note under `<root>/<id>.json`, atomic saves,
//! a 30-day bin in `<root>/deleted/`, and the draft-recovery rule (ruling 23).
//! Times are Unix seconds.

use crate::drafts::{Draft, sync_dir, write_atomic};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub const MAX_BODY_BYTES: usize = 1_000_000;
const BIN_DAYS: i64 = 30;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: Uuid,
    pub created: i64,
    pub updated: i64,
    pub pinned: bool,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteMeta {
    pub id: Uuid,
    pub title: String,
    pub updated: i64,
    pub pinned: bool,
}

#[derive(Debug)]
pub enum NotesError {
    TooBig,
    Io(io::Error),
}

impl From<io::Error> for NotesError {
    fn from(e: io::Error) -> Self {
        NotesError::Io(e)
    }
}

impl std::fmt::Display for NotesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotesError::TooBig => write!(f, "This note is too long to save (over 1 MB)."),
            NotesError::Io(e) => write!(f, "Could not save the note: {e}"),
        }
    }
}

impl std::error::Error for NotesError {}

/// First non-blank line, trimmed, at most 80 characters.
pub fn title_of(body: &str) -> String {
    body.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.chars().take(80).collect())
        .unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChecklistItem {
    pub line: usize,
    pub done: bool,
    pub text: String,
}

fn parse_item(line: &str) -> Option<(bool, &str)> {
    let l = line.trim_start();
    if let Some(t) = l.strip_prefix("- [ ] ") {
        Some((false, t))
    } else if let Some(t) = l
        .strip_prefix("- [x] ")
        .or_else(|| l.strip_prefix("- [X] "))
    {
        Some((true, t))
    } else {
        None
    }
}

pub fn checklist_items(body: &str) -> Vec<ChecklistItem> {
    body.split('\n')
        .enumerate()
        .filter_map(|(line, l)| {
            parse_item(l).map(|(done, t)| ChecklistItem {
                line,
                done,
                text: t.trim_end().to_string(),
            })
        })
        .collect()
}

/// Flips the box on `line`. Any other line, or a line out of range, leaves the body unchanged.
pub fn toggle_item(body: &str, line: usize) -> String {
    body.split('\n')
        .enumerate()
        .map(|(i, l)| match (i == line, parse_item(l)) {
            (true, Some((done, _))) => {
                let indent = &l[..l.len() - l.trim_start().len()];
                let rest = &l.trim_start()[6..];
                format!("{indent}- [{}] {rest}", if done { ' ' } else { 'x' })
            }
            _ => l.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub struct NotesStore {
    root: PathBuf,
}

impl NotesStore {
    pub fn open(root: &Path) -> io::Result<NotesStore> {
        fs::create_dir_all(root.join("deleted"))?;
        Ok(NotesStore {
            root: root.to_path_buf(),
        })
    }

    fn path(&self, id: Uuid) -> PathBuf {
        self.root.join(format!("{id}.json"))
    }
    fn prev_path(&self, id: Uuid) -> PathBuf {
        self.root.join(format!("{id}.prev"))
    }
    fn bin_path(&self, id: Uuid) -> PathBuf {
        self.root.join("deleted").join(format!("{id}.json"))
    }

    fn read(path: &Path) -> io::Result<Note> {
        serde_json::from_slice(&fs::read(path)?)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    pub fn list(&self) -> io::Result<Vec<NoteMeta>> {
        let mut out = Vec::new();
        for e in fs::read_dir(&self.root)?.flatten() {
            let p = e.path();
            let id = match (
                p.extension().is_some_and(|x| x == "json"),
                p.file_stem().and_then(|s| s.to_str()),
            ) {
                (true, Some(s)) => match s.parse::<Uuid>() {
                    Ok(id) => id,
                    Err(_) => continue,
                },
                _ => continue,
            };
            let Ok(n) = Self::read(&p) else { continue };
            if n.id != id {
                continue;
            }
            out.push(NoteMeta {
                id,
                title: title_of(&n.body),
                updated: n.updated,
                pinned: n.pinned,
            });
        }
        out.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then(b.updated.cmp(&a.updated))
                .then(a.id.cmp(&b.id))
        });
        Ok(out)
    }

    /// The body a recovery replaced (`<id>.prev`), when there is one.
    pub fn backup(&self, id: Uuid) -> Option<String> {
        fs::read_to_string(self.prev_path(id)).ok()
    }

    pub fn get(&self, id: Uuid) -> io::Result<Note> {
        Self::read(&self.path(id))
    }

    pub fn save(&self, n: &Note) -> Result<(), NotesError> {
        if n.body.len() > MAX_BODY_BYTES {
            return Err(NotesError::TooBig);
        }
        let bytes = serde_json::to_vec(n).map_err(io::Error::other)?;
        write_atomic(&self.path(n.id), &bytes)?;
        Ok(())
    }

    /// Moves the note to `deleted/`; the bin clock starts now.
    pub fn delete(&self, id: Uuid) -> io::Result<()> {
        let to = self.bin_path(id);
        fs::rename(self.path(id), &to)?;
        // The bin age is the file's modification time, so touch it at deletion.
        fs::OpenOptions::new()
            .write(true)
            .open(&to)?
            .set_modified(std::time::SystemTime::now())?;
        sync_dir(&self.root)?;
        sync_dir(&self.root.join("deleted"))
    }

    pub fn restore(&self, id: Uuid) -> io::Result<()> {
        if self.path(id).exists() {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "note exists"));
        }
        fs::rename(self.bin_path(id), self.path(id))?;
        sync_dir(&self.root)
    }

    /// Removes bin entries deleted more than 30 days before `now`. Returns how many.
    pub fn purge_deleted(&self, now: i64) -> usize {
        let Ok(rd) = fs::read_dir(self.root.join("deleted")) else {
            return 0;
        };
        let mut n = 0;
        for e in rd.flatten() {
            let Some(at) = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
            else {
                continue;
            };
            if now - at > BIN_DAYS * 86_400 && fs::remove_file(e.path()).is_ok() {
                n += 1;
            }
        }
        n
    }

    /// Creates and saves an empty note at once, so a draft always names an existing file.
    pub fn new_note(&self, now: i64) -> io::Result<Note> {
        let n = Note {
            id: Uuid::new_v4(),
            created: now,
            updated: now,
            pinned: false,
            body: String::new(),
        };
        match self.save(&n) {
            Ok(()) => Ok(n),
            Err(NotesError::Io(e)) => Err(e),
            Err(NotesError::TooBig) => unreachable!("empty body"),
        }
    }

    /// Removes notes nobody typed into: empty body and `created == updated`.
    pub fn purge_empty(&self) -> usize {
        let Ok(rd) = fs::read_dir(&self.root) else {
            return 0;
        };
        let mut n = 0;
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_none_or(|x| x != "json") {
                continue;
            }
            if let Ok(note) = Self::read(&p)
                && note.body.is_empty()
                && note.created == note.updated
                && fs::remove_file(&p).is_ok()
            {
                n += 1;
            }
        }
        n
    }

    /// Applies the draft as the body. The old body goes to `<id>.prev` (one backup, overwritten).
    /// A missing note file is re-created from the draft, with no backup.
    pub fn recover(&self, d: &Draft) -> Result<Note, NotesError> {
        let id: Uuid = d.doc.parse().map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "draft does not name a note")
        })?;
        if d.text.len() > MAX_BODY_BYTES {
            return Err(NotesError::TooBig);
        }
        let note = match self.get(id) {
            Ok(old) => {
                write_atomic(&self.prev_path(id), old.body.as_bytes())?;
                Note {
                    updated: d.saved_at.max(old.updated),
                    body: d.text.clone(),
                    ..old
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Note {
                id,
                created: d.saved_at,
                updated: d.saved_at,
                pinned: false,
                body: d.text.clone(),
            },
            Err(e) => return Err(e.into()),
        };
        self.save(&note)?;
        Ok(note)
    }
}

/// The drafts (app `notes`) that a recovery would change something for: non-blank text that
/// differs from the committed body, or whose note file is missing and not in `deleted/`.
/// The one place that decides what counts (ruling 23).
pub fn pending_recoveries(store: &NotesStore, orphans: Vec<Draft>) -> Vec<Draft> {
    orphans
        .into_iter()
        .filter(|d| {
            if d.app != "notes" || d.text.trim().is_empty() {
                return false;
            }
            let Ok(id) = d.doc.parse::<Uuid>() else {
                return false;
            };
            match store.get(id) {
                Ok(n) => n.body != d.text,
                Err(e) if e.kind() == io::ErrorKind::NotFound => !store.bin_path(id).exists(),
                Err(_) => true,
            }
        })
        .collect()
}

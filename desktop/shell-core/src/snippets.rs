//! Snippets for the command bar's Snippets mode (design 9.2.8): short
//! names for text the user pastes often ("addr", "sig"). Create, search,
//! paste; saved to `~/.config/pikko/snippets.json`, readable by the user
//! alone.
//!
//! "Paste" copies the snippet to the clipboard and says "Copied. Press
//! Ctrl+V to paste." (ruling): typing into apps needs the input-method
//! design, which comes later. Snippets are the user's own words; they go
//! nowhere but the clipboard (never to agentd, a log or the network).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::clip::{read_capped, write_private};
use crate::menubar::plain_text;

/// The snippets file, under `$XDG_CONFIG_HOME` (`~/.config`).
pub const SNIPPETS_FILE: &str = "pikko/snippets.json";
/// The longest short name (characters) and text (bytes) kept.
pub const MAX_SHORT: usize = 40;
pub const MAX_TEXT: usize = 16 * 1024;
/// How many snippets one user may keep.
pub const MAX_SNIPPETS: usize = 500;

/// One snippet. `id` is the store's counter (a `u32`, ruling P19), valid
/// for this session; it is not saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    pub id: u32,
    pub short: String,
    pub text: String,
}

/// Why a snippet wasn't saved or deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnippetError {
    NoShort,
    NoText,
    TooLong,
    /// Another snippet has that short name (in any case).
    Taken,
    /// No snippet has that id.
    Gone,
    /// The file couldn't be written; nothing changed.
    NotSaved,
}

impl SnippetError {
    /// The words the command bar shows.
    pub fn words(&self) -> &'static str {
        match self {
            SnippetError::NoShort => "Give the snippet a short name.",
            SnippetError::NoText => "Type the text the snippet pastes.",
            SnippetError::TooLong => "That snippet is too long.",
            SnippetError::Taken => "Another snippet already has that short name.",
            SnippetError::Gone => "That snippet is gone.",
            SnippetError::NotSaved => "Plutos couldn't save your snippets.",
        }
    }
}

#[derive(Serialize, Deserialize)]
struct SnippetsFile {
    snippets: Vec<Saved>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    short: String,
    text: String,
}

/// The user's snippets, in the order they were made.
#[derive(Debug, Default)]
pub struct Store {
    path: PathBuf,
    items: Vec<Snippet>,
    last_id: u32,
}

impl Store {
    /// The snippets saved at `path` (none when it is missing or damaged).
    pub fn load(path: impl AsRef<Path>) -> Store {
        let path = path.as_ref().to_path_buf();
        let saved = read_capped(&path, MAX_SNIPPETS * (MAX_TEXT + MAX_SHORT * 4 + 64), false)
            .and_then(|b| serde_json::from_slice::<SnippetsFile>(&b).ok())
            .map(|f| f.snippets)
            .unwrap_or_default();
        let mut store = Store {
            path,
            ..Store::default()
        };
        for s in saved.into_iter().take(MAX_SNIPPETS) {
            let (Ok(short), Ok(text)) = (clean_short(&s.short), clean_text(&s.text)) else {
                continue;
            };
            if store.taken(&short, None) {
                continue;
            }
            let id = store.next_id();
            store.items.push(Snippet { id, short, text });
        }
        store
    }

    fn next_id(&mut self) -> u32 {
        loop {
            self.last_id = self.last_id.wrapping_add(1);
            if self.last_id != 0 && !self.items.iter().any(|s| s.id == self.last_id) {
                return self.last_id;
            }
        }
    }

    fn taken(&self, short: &str, except: Option<u32>) -> bool {
        let lower = short.to_lowercase();
        self.items
            .iter()
            .any(|s| Some(s.id) != except && s.short.to_lowercase() == lower)
    }

    /// Saves a new snippet (`id` `None`) or changes snippet `id`, then
    /// writes the file. Returns its id. Nothing changes on an error.
    pub fn save(&mut self, id: Option<u32>, short: &str, text: &str) -> Result<u32, SnippetError> {
        let short = clean_short(short)?;
        let text = clean_text(text)?;
        if let Some(id) = id
            && self.get(id).is_none()
        {
            return Err(SnippetError::Gone);
        }
        if self.taken(&short, id) {
            return Err(SnippetError::Taken);
        }
        let before = self.items.clone();
        let saved_id = match id {
            Some(id) => {
                if let Some(s) = self.items.iter_mut().find(|s| s.id == id) {
                    s.short = short;
                    s.text = text;
                }
                id
            }
            None => {
                if self.items.len() >= MAX_SNIPPETS {
                    return Err(SnippetError::TooLong);
                }
                let id = self.next_id();
                self.items.push(Snippet { id, short, text });
                id
            }
        };
        if let Err(e) = self.write() {
            self.items = before;
            return Err(e);
        }
        Ok(saved_id)
    }

    /// Deletes snippet `id` and writes the file. Nothing changes on an error.
    pub fn delete(&mut self, id: u32) -> Result<(), SnippetError> {
        let i = self
            .items
            .iter()
            .position(|s| s.id == id)
            .ok_or(SnippetError::Gone)?;
        let removed = self.items.remove(i);
        if let Err(e) = self.write() {
            self.items.insert(i, removed);
            return Err(e);
        }
        Ok(())
    }

    fn write(&self) -> Result<(), SnippetError> {
        let file = SnippetsFile {
            snippets: self
                .items
                .iter()
                .map(|s| Saved {
                    short: s.short.clone(),
                    text: s.text.clone(),
                })
                .collect(),
        };
        let json = serde_json::to_vec_pretty(&file).map_err(|_| SnippetError::NotSaved)?;
        write_private(&self.path, &json, false).map_err(|_| SnippetError::NotSaved)
    }

    pub fn get(&self, id: u32) -> Option<&Snippet> {
        self.items.iter().find(|s| s.id == id)
    }

    pub fn all(&self) -> &[Snippet] {
        &self.items
    }

    /// The snippets matching `query`, any case: short names equal to it,
    /// then starting with it, then containing it, then those whose text
    /// contains it; by short name within each. Every snippet, by short
    /// name, when `query` is blank.
    pub fn search(&self, query: &str) -> Vec<&Snippet> {
        let q = query.trim().to_lowercase();
        let rank = |s: &Snippet| -> Option<u8> {
            if q.is_empty() {
                return Some(0);
            }
            let short = s.short.to_lowercase();
            if short == q {
                Some(0)
            } else if short.starts_with(&q) {
                Some(1)
            } else if short.contains(&q) {
                Some(2)
            } else if s.text.to_lowercase().contains(&q) {
                Some(3)
            } else {
                None
            }
        };
        let mut found: Vec<(u8, &Snippet)> = self
            .items
            .iter()
            .filter_map(|s| rank(s).map(|r| (r, s)))
            .collect();
        found.sort_by(|(ra, a), (rb, b)| {
            ra.cmp(rb)
                .then_with(|| a.short.to_lowercase().cmp(&b.short.to_lowercase()))
                .then_with(|| a.id.cmp(&b.id))
        });
        found.into_iter().map(|(_, s)| s).collect()
    }
}

/// A short name as kept: plain, trimmed, at most [`MAX_SHORT`] characters.
fn clean_short(short: &str) -> Result<String, SnippetError> {
    let plain = plain_text(short, usize::MAX);
    if plain.is_empty() {
        return Err(SnippetError::NoShort);
    }
    if plain.chars().count() > MAX_SHORT {
        return Err(SnippetError::TooLong);
    }
    Ok(plain)
}

/// A snippet's text as kept: line breaks as `\n`, no other control
/// characters but tabs, at most [`MAX_TEXT`] bytes, not blank.
fn clean_text(text: &str) -> Result<String, SnippetError> {
    let clean: String = text
        .replace("\r\n", "\n")
        .chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .collect();
    if clean.trim().is_empty() {
        return Err(SnippetError::NoText);
    }
    if clean.len() > MAX_TEXT {
        return Err(SnippetError::TooLong);
    }
    Ok(clean)
}

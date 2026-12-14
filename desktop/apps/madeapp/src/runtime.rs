//! An app's data: `<key>.json` files in its `data/` folder, and nothing else.
//!
//! A key is `^[a-z0-9_-]{1,40}$` (so never a path), a value is at most
//! 256 KB of JSON, and an app has at most 200 keys. A symlink in `data/` is
//! never followed: reads refuse it, listings skip it, and a write replaces it
//! with a real file instead of writing through it. Writes go to a temporary
//! file first and are renamed into place.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

/// The most bytes of JSON one value may take.
pub const MAX_VALUE_BYTES: usize = 256 * 1024;
/// The most keys one app may have.
pub const MAX_KEYS: usize = 200;

const SUFFIX: &str = ".json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataError {
    BadKey,
    TooBig,
    TooManyKeys,
    /// `data/` is not a plain folder (a link, or something else).
    Unsafe,
    Io,
}

impl DataError {
    /// Plain words for the page's reply.
    pub fn words(self) -> &'static str {
        match self {
            DataError::BadKey => {
                "A name here is 1 to 40 lowercase letters, digits, dashes or underscores."
            }
            DataError::TooBig => "That is more than an app can keep in one place (256 KB).",
            DataError::TooManyKeys => "This app already keeps as many things as it can (200).",
            DataError::Unsafe => "This app's data folder isn't safe to use.",
            DataError::Io => "I couldn't reach this app's data just now.",
        }
    }
}

impl std::fmt::Display for DataError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.words())
    }
}

impl std::error::Error for DataError {}

/// True for `^[a-z0-9_-]{1,40}$`.
pub fn valid_key(key: &str) -> bool {
    (1..=40).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// One app's `data/` folder.
#[derive(Debug, Clone)]
pub struct DataDir {
    dir: PathBuf,
}

impl DataDir {
    pub fn new(dir: PathBuf) -> DataDir {
        DataDir { dir }
    }

    fn file(&self, key: &str) -> Result<PathBuf, DataError> {
        if valid_key(key) {
            Ok(self.dir.join(format!("{key}{SUFFIX}")))
        } else {
            Err(DataError::BadKey)
        }
    }

    /// The folder must be a real folder, not a link to somewhere else.
    fn check_dir(&self) -> Result<(), DataError> {
        match fs::symlink_metadata(&self.dir) {
            Ok(m) if m.is_dir() => Ok(()),
            Ok(_) => Err(DataError::Unsafe),
            Err(_) => Err(DataError::Io),
        }
    }

    /// The value kept under `key`, or `None` when there is none.
    pub fn get(&self, key: &str) -> Result<Option<Value>, DataError> {
        let path = self.file(key)?;
        self.check_dir()?;
        match fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() => {}
            Ok(_) => return Err(DataError::Unsafe),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(DataError::Io),
        }
        let text = read_capped(&path)?;
        // A file that no longer parses is treated as not there rather than
        // handing the page half of something.
        Ok(serde_json::from_slice(&text).ok())
    }

    /// Keeps `value` under `key`, replacing what was there.
    pub fn set(&self, key: &str, value: &Value) -> Result<(), DataError> {
        let path = self.file(key)?;
        let bytes = serde_json::to_vec(value).map_err(|_| DataError::Io)?;
        if bytes.len() > MAX_VALUE_BYTES {
            return Err(DataError::TooBig);
        }
        self.check_dir()?;
        let existing = self.keys()?;
        if existing.len() >= MAX_KEYS && !existing.iter().any(|k| k == key) {
            return Err(DataError::TooManyKeys);
        }
        let tmp = self.dir.join(format!(
            ".tmp-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let written = (|| -> std::io::Result<()> {
            let mut f = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)?;
            f.write_all(&bytes)?;
            f.sync_all()?;
            // `rename` replaces a link at `path` itself; it never writes through it.
            fs::rename(&tmp, &path)
        })();
        if written.is_err() {
            let _ = fs::remove_file(&tmp);
            return Err(DataError::Io);
        }
        Ok(())
    }

    /// Every key, sorted. Links, folders and odd names are not keys.
    pub fn keys(&self) -> Result<Vec<String>, DataError> {
        self.check_dir()?;
        let rd = fs::read_dir(&self.dir).map_err(|_| DataError::Io)?;
        let mut keys: Vec<String> = rd
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let key = name.strip_suffix(SUFFIX)?;
                valid_key(key).then(|| key.to_owned())
            })
            .collect();
        keys.sort_unstable();
        Ok(keys)
    }
}

/// Reads a file we wrote, refusing one that has grown past the value limit.
fn read_capped(path: &Path) -> Result<Vec<u8>, DataError> {
    let len = fs::metadata(path).map_err(|_| DataError::Io)?.len();
    if len > MAX_VALUE_BYTES as u64 {
        return Err(DataError::TooBig);
    }
    fs::read(path).map_err(|_| DataError::Io)
}

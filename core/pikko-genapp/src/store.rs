//! `~/.local/share/pikko/apps/<id>/`:
//! `versions/<n>/{app.json,index.html,app.css,app.js}` (read-only once written),
//! `data/` (the app's only writable place) and `current` (a version number).
//! Every version is kept; `revert` only moves `current`. Writes go to a
//! temporary folder first and are renamed into place.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use pikko_ipc::MadeApp;

use crate::Files;
use crate::launcher::{self, LauncherError};
use crate::manifest::{Manifest, ManifestError, valid_id};
use crate::scan::{ScanError, scan};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("That isn't a valid app id.")]
    BadId,
    #[error("There is already an app with that id.")]
    Exists,
    #[error("I can't find that app.")]
    NotFound,
    #[error("That app has no version {0}.")]
    NoSuchVersion(u32),
    #[error("{0}")]
    Scan(#[from] ScanError),
    #[error("{0}")]
    Manifest(#[from] ManifestError),
    #[error("{0}")]
    Launcher(#[from] LauncherError),
    #[error("I couldn't save that app.")]
    Io,
}

impl From<io::Error> for StoreError {
    fn from(_: io::Error) -> Self {
        StoreError::Io
    }
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_name(tag: &str) -> String {
    format!(
        ".tmp-{tag}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
    launchers: Option<PathBuf>,
}

impl Store {
    pub fn new(root: PathBuf) -> Store {
        Store {
            root,
            launchers: None,
        }
    }

    /// Where `.desktop` entries go (`~/.local/share/applications`).
    pub fn with_launchers(mut self, dir: PathBuf) -> Store {
        self.launchers = Some(dir);
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn launchers_dir(&self) -> Option<&Path> {
        self.launchers.as_deref()
    }

    fn checked(&self, id: &str) -> Result<PathBuf, StoreError> {
        if valid_id(id) {
            Ok(self.root.join(id))
        } else {
            Err(StoreError::BadId)
        }
    }

    /// The app's folder, for an id that is valid (it need not exist).
    pub fn app_dir(&self, id: &str) -> Result<PathBuf, StoreError> {
        self.checked(id)
    }

    /// The app's launcher file, when launchers are kept and it is ours.
    pub fn launcher_path(&self, id: &str) -> Option<PathBuf> {
        let dir = self.launchers.as_deref()?;
        valid_id(id)
            .then(|| launcher::entry_path(dir, id))
            .filter(|p| launcher::is_ours(p))
    }

    pub fn exists(&self, id: &str) -> bool {
        self.checked(id).is_ok_and(|d| d.join("current").is_file())
    }

    pub fn current(&self, id: &str) -> Result<u32, StoreError> {
        let dir = self.checked(id)?;
        let text = fs::read_to_string(dir.join("current")).map_err(|_| StoreError::NotFound)?;
        text.trim().parse().map_err(|_| StoreError::NotFound)
    }

    /// Every version number that exists, oldest first.
    pub fn versions(&self, id: &str) -> Result<Vec<u32>, StoreError> {
        let dir = self.checked(id)?.join("versions");
        let mut v: Vec<u32> = fs::read_dir(&dir)
            .map_err(|_| StoreError::NotFound)?
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.parse().ok())
            .collect();
        v.sort_unstable();
        Ok(v)
    }

    pub fn manifest(&self, id: &str, version: u32) -> Result<Manifest, StoreError> {
        let dir = self.checked(id)?.join("versions").join(version.to_string());
        let text = fs::read_to_string(dir.join("app.json"))
            .map_err(|_| StoreError::NoSuchVersion(version))?;
        Ok(Manifest::from_json(&text)?)
    }

    pub fn read_files(&self, id: &str, version: u32) -> Result<Files, StoreError> {
        let dir = self.checked(id)?.join("versions").join(version.to_string());
        let read = |n: &str| {
            fs::read_to_string(dir.join(n)).map_err(|_| StoreError::NoSuchVersion(version))
        };
        Ok(Files {
            index_html: read("index.html")?,
            app_css: read("app.css")?,
            app_js: read("app.js")?,
        })
    }

    /// Writes a version folder (files read-only) at `dir`.
    fn write_version(dir: &Path, m: &Manifest, files: &Files) -> Result<(), StoreError> {
        fs::create_dir_all(dir)?;
        for (name, text) in [
            ("app.json", m.to_json()),
            ("index.html", files.index_html.clone()),
            ("app.css", files.app_css.clone()),
            ("app.js", files.app_js.clone()),
        ] {
            let p = dir.join(name);
            fs::write(&p, text)?;
            let mut perm = fs::metadata(&p)?.permissions();
            perm.set_readonly(true);
            fs::set_permissions(&p, perm)?;
        }
        Ok(())
    }

    fn write_current(dir: &Path, n: u32) -> Result<(), StoreError> {
        let tmp = dir.join(temp_name("current"));
        fs::write(&tmp, format!("{n}\n"))?;
        fs::rename(&tmp, dir.join("current")).inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })?;
        Ok(())
    }

    /// Makes a new app at version 1 and its launcher. Nothing is left behind on failure.
    pub fn create(&self, m: &Manifest, files: &Files) -> Result<u32, StoreError> {
        m.validate()?;
        scan(files)?;
        let dir = self.checked(&m.id)?;
        if fs::symlink_metadata(&dir).is_ok() {
            return Err(StoreError::Exists);
        }
        fs::create_dir_all(&self.root)?;
        let tmp = self.root.join(temp_name(&m.id));
        let mut first = m.clone();
        first.version = 1;
        let built = (|| -> Result<(), StoreError> {
            Self::write_version(&tmp.join("versions").join("1"), &first, files)?;
            fs::create_dir_all(tmp.join("data"))?;
            Self::write_current(&tmp, 1)?;
            Ok(())
        })();
        if let Err(e) = built {
            let _ = remove_all(&tmp);
            return Err(e);
        }
        if let Err(e) = fs::rename(&tmp, &dir) {
            let _ = remove_all(&tmp);
            return Err(e.into());
        }
        if let Some(l) = &self.launchers
            && let Err(e) = launcher::write(l, &first)
        {
            let _ = remove_all(&dir);
            return Err(e.into());
        }
        Ok(1)
    }

    /// Adds the next version and makes it current. The data folder is untouched.
    pub fn add_version(&self, id: &str, files: &Files) -> Result<u32, StoreError> {
        let dir = self.checked(id)?;
        scan(files)?;
        let cur = self.current(id)?;
        let mut m = self.manifest(id, cur)?;
        let next = self.versions(id)?.into_iter().max().unwrap_or(cur).max(cur) + 1;
        m.version = next;
        let tmp = dir.join(temp_name("version"));
        if let Err(e) = Self::write_version(&tmp, &m, files) {
            let _ = remove_all(&tmp);
            return Err(e);
        }
        if let Err(e) = fs::rename(&tmp, dir.join("versions").join(next.to_string())) {
            let _ = remove_all(&tmp);
            return Err(e.into());
        }
        Self::write_current(&dir, next)?;
        Ok(next)
    }

    /// Makes an older (or newer) kept version current. Nothing is deleted.
    pub fn revert(&self, id: &str, to: u32) -> Result<(), StoreError> {
        let dir = self.checked(id)?;
        self.current(id)?;
        if !dir
            .join("versions")
            .join(to.to_string())
            .join("app.json")
            .is_file()
        {
            return Err(StoreError::NoSuchVersion(to));
        }
        Self::write_current(&dir, to)
    }

    pub fn list(&self) -> Vec<MadeApp> {
        let Ok(rd) = fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut apps: Vec<MadeApp> = rd
            .flatten()
            .filter_map(|e| {
                let id = e.file_name().into_string().ok()?;
                let version = self.current(&id).ok()?;
                let m = self.manifest(&id, version).ok()?;
                let updated_unix = fs::metadata(e.path().join("current"))
                    .and_then(|md| md.modified())
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs());
                Some(MadeApp {
                    id: m.id,
                    name: m.name,
                    version,
                    updated_unix,
                })
            })
            .collect();
        apps.sort_by(|a, b| a.id.cmp(&b.id));
        apps
    }

    /// Deletes an app, its data and its launcher for good. (The assistant's own
    /// removal moves the folder aside instead, so it can be put back.)
    pub fn remove(&self, id: &str) -> Result<(), StoreError> {
        let dir = self.checked(id)?;
        if !self.exists(id) {
            return Err(StoreError::NotFound);
        }
        if let Some(l) = &self.launchers {
            launcher::remove(l, id);
        }
        remove_all(&dir)?;
        Ok(())
    }
}

/// Removes a folder whose files may be read-only.
fn remove_all(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

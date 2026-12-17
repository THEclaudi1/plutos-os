//! The `.desktop` entry that makes a made app show in the Apps grid.
//! Only files carrying [`KEY`] are ever replaced or removed.

use std::fs;
use std::path::{Path, PathBuf};

use crate::manifest::Manifest;

pub const KEY: &str = "X-Pikko-MadeApp=true";

#[derive(Debug, thiserror::Error)]
pub enum LauncherError {
    #[error("A different app already uses that launcher, so I left it alone.")]
    Foreign,
    #[error("I couldn't save the app's launcher.")]
    Io,
}

pub fn entry_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("pikko-made-{id}.desktop"))
}

fn one_line(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

/// The entry's text. `Exec` is fixed apart from the id, which is `[a-z0-9-]`.
pub fn desktop_entry(m: &Manifest) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={}\nExec=pikko-app made {}\nIcon=pikko-made-app\nTerminal=false\nStartupWMClass=org.pikkoos.MadeApp\n{KEY}\n",
        one_line(&m.name),
        m.id
    )
}

/// True when the file is a regular file (not a link) that carries the key.
pub fn is_ours(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    meta.is_file() && fs::read_to_string(path).is_ok_and(|t| t.lines().any(|l| l.trim() == KEY))
}

/// Writes the entry. Refuses to replace a file that doesn't carry the key.
pub fn write(dir: &Path, m: &Manifest) -> Result<(), LauncherError> {
    if !crate::valid_id(&m.id) {
        return Err(LauncherError::Io);
    }
    let path = entry_path(dir, &m.id);
    if fs::symlink_metadata(&path).is_ok() && !is_ours(&path) {
        return Err(LauncherError::Foreign);
    }
    fs::create_dir_all(dir).map_err(|_| LauncherError::Io)?;
    let tmp = dir.join(format!(".pikko-made-{}.tmp", m.id));
    fs::write(&tmp, desktop_entry(m)).map_err(|_| LauncherError::Io)?;
    fs::rename(&tmp, &path).map_err(|_| {
        let _ = fs::remove_file(&tmp);
        LauncherError::Io
    })
}

/// Removes the entry if it is ours. Returns whether anything was removed.
pub fn remove(dir: &Path, id: &str) -> bool {
    if !crate::valid_id(id) {
        return false;
    }
    let path = entry_path(dir, id);
    is_ours(&path) && fs::remove_file(&path).is_ok()
}

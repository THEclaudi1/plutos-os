//! The first-run state on disk: `$XDG_STATE_HOME/pikko/first-run.json`
//! (`~/.local/state` by default). It holds the phase, the screen and the
//! choices made, and never a key (the key lives in agentd). Written whole
//! to a temporary file and renamed over the old one, after every step
//! change and phase change, so a kill at any moment leaves either the old
//! state or the new one.

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;

use gtk4::glib;
use pikko_signin_core::firstrun::FirstRunState;

const FILE: &str = "first-run.json";

fn dir() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| glib::home_dir().join(".local/state"))
        .join("pikko")
}

/// The saved state. No file, an unreadable one or corrupt text starts
/// first-run from the beginning; a newer file version counts as done (see
/// [`FirstRunState::load`]).
pub fn load() -> FirstRunState {
    match fs::read_to_string(dir().join(FILE)) {
        Ok(text) => FirstRunState::load(&text),
        Err(_) => FirstRunState::fresh(),
    }
}

/// Saves `state` atomically (temporary file, flush, rename).
pub fn save(state: &FirstRunState) -> io::Result<()> {
    let dir = dir();
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    let temp = dir.join(format!("{FILE}.tmp"));
    {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&temp)?;
        f.write_all(state.to_json().as_bytes())?;
        f.sync_all()?;
    }
    fs::rename(&temp, dir.join(FILE))
}

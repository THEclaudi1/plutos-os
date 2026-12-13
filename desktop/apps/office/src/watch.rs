//! What a window does about its file changing underneath it (agent mode design
//! 3.3), shared by Docs and Sheets.
//!
//! Each window with a file keeps a [`Watching`]: what it last read or saved.
//! [`Editors::look`] runs on every window focus and every two seconds while the
//! window is visible. It also tells agentd, through the editor lock, that the
//! file is open and whether the window has unsaved edits, so a tool asks
//! before it edits over them.
use std::path::{Path, PathBuf};

use pikko_doc::editing::{EditorLocks, Outside, Owner, Stamp, check, mtime_of};

/// The start of the error a save returns when the file changed from outside and the person
/// has not been asked. The page matches on it.
pub const CHANGED_OUTSIDE: &str = "changed_outside";

/// What one window knows of its file on disk.
#[derive(Debug, Clone)]
pub struct Watching {
    file: PathBuf,
    stamp: Stamp,
}

impl Watching {
    pub fn file(&self) -> &Path {
        &self.file
    }
}

/// The time of `file` now, to take just before reading it (see [`Editors::opened`]).
pub fn mtime_before_read(file: &Path) -> Option<u128> {
    mtime_of(file)
}

/// One per module: the editor lock records of this process's windows.
pub struct Editors {
    locks: EditorLocks,
    owner: Owner,
    /// Agent mode is on. Off, nothing is watched and nothing is written, so a window works as
    /// it always did.
    enabled: bool,
}

/// Agent mode is on by `PIKKO_AGENT_MODE=1` or a file named `agent_mode` in agentd's config
/// folder (`config`), the rule agentd itself uses.
pub fn agent_mode_on(config: &Path, var: Option<&str>) -> bool {
    var == Some("1") || config.join("agent_mode").exists()
}

/// [`agent_mode_on`] for this process's environment.
pub fn agent_mode_from_env() -> bool {
    let config = match std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()) {
        Some(d) => PathBuf::from(d).join("pikko"),
        None => std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config/pikko"),
    };
    agent_mode_on(&config, std::env::var("PIKKO_AGENT_MODE").ok().as_deref())
}

impl Editors {
    pub fn new(state_dir: &Path, pid: u32, pid_start: u64, enabled: bool) -> Editors {
        Editors {
            locks: EditorLocks::new(state_dir),
            owner: Owner {
                pid,
                start: pid_start,
            },
            enabled,
        }
    }

    /// Whether agent mode is on, so windows are watched.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    fn hold(&self, win: u32, w: &Watching, unsaved: bool) {
        // Best effort: a lock that cannot be written only means agentd cannot see the window,
        // and it then treats the file as one nobody has open.
        let _ = self
            .locks
            .hold(&w.file, self.owner, win, &w.stamp.hash, unsaved);
    }

    /// `file` was just read (`bytes`, after its time `mtime_before` was taken). `None` when
    /// the file cannot be watched; the window works as it did before.
    pub fn opened(
        &self,
        win: u32,
        file: &Path,
        mtime_before: Option<u128>,
        bytes: &[u8],
    ) -> Option<Watching> {
        if !self.enabled {
            return None;
        }
        let w = Watching {
            file: file.to_path_buf(),
            stamp: Stamp::of_read(mtime_before?, bytes),
        };
        self.hold(win, &w, false);
        Some(w)
    }

    /// The window just wrote `bytes` to `file`: from here that is what it has.
    pub fn saved(&self, win: u32, file: &Path, bytes: &[u8]) -> Option<Watching> {
        if !self.enabled {
            return None;
        }
        let w = Watching {
            file: file.to_path_buf(),
            stamp: Stamp::of_written(file, bytes).ok()?,
        };
        self.hold(win, &w, false);
        Some(w)
    }

    /// Compares the file with what the window has. `unsaved` is whether the window holds edits
    /// the file does not.
    pub fn look(&self, win: u32, w: &mut Watching, unsaved: bool) -> Outside {
        let (outside, now) = check(&w.stamp, &w.file, unsaved);
        if outside == Outside::Unchanged
            && let Some(now) = now
        {
            w.stamp = now;
        }
        self.hold(win, w, unsaved);
        outside
    }

    /// The person chose to keep their edits over the file's change: what is on disk now is
    /// what the window has seen, so the next save goes through.
    pub fn keep_mine(&self, win: u32, w: &mut Watching) {
        if let Ok(now) = Stamp::read(&w.file) {
            w.stamp = now;
        }
        self.hold(win, w, true);
    }

    /// Whether a save may write over the file. A file that changed from outside and was not
    /// answered stays as it is; a file that is gone is written again.
    pub fn allow_save(&self, w: &Watching) -> Result<(), String> {
        match check(&w.stamp, &w.file, true).0 {
            Outside::Ask | Outside::Reload => Err(format!(
                "{CHANGED_OUTSIDE}: This file was changed by something else after you opened it, so I haven't saved over it."
            )),
            Outside::Unchanged | Outside::Gone => Ok(()),
        }
    }

    /// The window closed or moved to another file.
    pub fn close(&self, win: u32, w: &Watching) {
        self.locks.release(&w.file, self.owner, win);
    }
}

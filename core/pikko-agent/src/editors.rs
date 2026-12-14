//! Which files are open in an Office window, and whether the window holds edits the file does
//! not (agent mode design 1.2 and 3.3).
//!
//! Office writes one small record per open window (`pikko_doc::editing`); this reads them. A
//! record whose window's process is gone is ignored, so a crash never blocks a file.
use std::path::{Path, PathBuf};

use pikko_doc::editing::{EditGate, EditorLocks, LockState, edit_gate, undo_gate};

/// The folder Office keeps its records in: `$XDG_STATE_HOME/pikko` (or `~/.local/state/pikko`).
pub fn default_state_dir() -> Option<PathBuf> {
    match std::env::var_os("XDG_STATE_HOME").filter(|d| !d.is_empty()) {
        Some(d) => Some(PathBuf::from(d).join("pikko")),
        None => std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state/pikko")),
    }
}

#[cfg(target_os = "linux")]
fn start_of(pid: u32) -> Option<u64> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command name (field 2) may hold spaces and parentheses: split after the last ')'.
    let rest = &s[s.rfind(')')? + 1..];
    rest.split_whitespace().nth(19)?.parse().ok()
}

/// Whether the process `pid` is running, and (where the system can say) started at `start`.
/// A start time of 0 is how a system without `/proc` writes it: only the pid is checked.
fn alive(pid: u32, start: u64) -> bool {
    #[cfg(target_os = "linux")]
    {
        match start_of(pid) {
            None => false,
            Some(now) => start == 0 || now == start,
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = start;
        // Signal 0 sends nothing; it only says whether the process exists and is ours.
        let r = unsafe { libc::kill(pid as libc::pid_t, 0) };
        r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
}

pub struct OpenFiles {
    locks: EditorLocks,
}

impl OpenFiles {
    pub fn new(state_dir: PathBuf) -> OpenFiles {
        OpenFiles {
            locks: EditorLocks::new(&state_dir),
        }
    }

    pub fn status(&self, file: &Path) -> LockState {
        self.locks.status(file, &alive)
    }

    /// May a tool edit `file` now, or must it ask first?
    pub fn edit_gate(&self, file: &Path) -> EditGate {
        edit_gate(&self.status(file))
    }

    /// May an undo put an older `file` back now, or must the person save or close first?
    pub fn undo_gate(&self, file: &Path) -> EditGate {
        undo_gate(&self.status(file))
    }
}

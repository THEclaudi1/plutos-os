//! Switch an Ubuntu desktop to Pikko OS, and go back.
//!
//! - `helper`: the privileged helper's fixed subcommands (`apply`, `undo`, `status`,
//!   `remove-gnome`). No root or path comes from a caller.
//! - `cli`: `/usr/bin/pikko-convert`.
//! - `ui_backend`: what the guided app may ask for. Nothing takes a path.

pub mod cli;
pub mod helper;
pub mod launcher;
pub mod status;
pub mod ui_backend;

/// The only program polkit's `org.pikkoos.convert` action covers.
pub const HELPER_PATH: &str = "/usr/libexec/pikko/pikko-convert-helper";
/// Progress as NDJSON, one line per finished step (0644, nothing secret).
pub const PROGRESS_PATH: &str = "/run/pikko/convert-progress";

/// Seconds since the epoch.
pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// True when this process runs as root.
pub fn running_as_root() -> bool {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() == 0 }
}

/// The argv that runs one fixed helper subcommand: directly when already root
/// (so `sudo pikko-convert --undo` works), otherwise through `pkexec`.
pub fn helper_argv(sub: &str, is_root: bool) -> Vec<String> {
    let mut v = Vec::new();
    if !is_root {
        v.push("pkexec".to_string());
    }
    v.push(HELPER_PATH.to_string());
    v.push(sub.to_string());
    v
}

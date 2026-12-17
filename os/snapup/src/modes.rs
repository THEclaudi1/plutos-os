//! The update mode, the window and the "tonight" choice. Config lives in `/etc/pikko/snapup.toml`.
use crate::schedule::Window;
use crate::status::warn_security_pause;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const CONFIG_PATH: &str = "/etc/pikko/snapup.toml";
/// Same file `pikko updates off` renames aside: one switch for both kinds of update.
pub const APT_DROPIN: &str = "/etc/apt/apt.conf.d/52pikko-auto-updates";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// Prepare in the window; restart tonight or when the person agrees.
    #[default]
    Automatic,
    /// Prepare in the window, but nothing restarts until the person says so.
    TellMeFirst,
    /// Nothing runs on its own.
    Manual,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub mode: Mode,
    pub window_start_hour: u32,
    pub window_end_hour: u32,
    /// Big downloads on a metered connection only when the person allowed it.
    pub allow_metered: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            mode: Mode::Automatic,
            window_start_hour: 1,
            window_end_hour: 5,
            allow_metered: false,
        }
    }
}

impl Config {
    /// A missing or unreadable file means the defaults; a bad hour falls back to the default window.
    pub fn load(path: &Path) -> Config {
        let mut c: Config = std::fs::read_to_string(path)
            .ok()
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default();
        if c.window_start_hour > 23 || c.window_end_hour > 23 {
            let d = Config::default();
            c.window_start_hour = d.window_start_hour;
            c.window_end_hour = d.window_end_hour;
        }
        c
    }

    pub fn window(&self) -> Window {
        Window {
            start_hour: self.window_start_hour,
            end_hour: self.window_end_hour,
            allow_metered: self.allow_metered,
        }
    }
}

/// Updates are on when the Pikko apt drop-in is in place (`pikko updates on`).
pub fn updates_on(dropin: &Path) -> bool {
    dropin.exists()
}

/// `pikko-snapup tonight --can`: the restart toast shows "Tonight at 1 AM" only then.
pub fn tonight_can(updates_on: bool, mode: Mode) -> bool {
    updates_on && mode != Mode::Manual
}

/// Manual mode never installs anything, so after 14 days without a security update say so.
pub fn manual_warning(mode: Mode, last_security_update_unix: Option<u64>, now: u64) -> bool {
    mode == Mode::Manual && warn_security_pause(last_security_update_unix, now)
}

pub fn tonight_file(var: &Path) -> PathBuf {
    var.join("snapup/tonight")
}

/// Records "restart tonight". Nothing restarts now; the restart service decides later.
pub fn record_tonight(var: &Path, now: u64) -> std::io::Result<()> {
    let f = tonight_file(var);
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = f.with_extension("tmp");
    std::fs::write(&tmp, format!("{now}\n"))?;
    std::fs::rename(tmp, f)
}

pub fn tonight_recorded(var: &Path) -> bool {
    tonight_file(var).exists()
}

pub fn clear_tonight(var: &Path) {
    let _ = std::fs::remove_file(tonight_file(var));
}

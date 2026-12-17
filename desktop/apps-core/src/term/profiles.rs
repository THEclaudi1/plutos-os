//! Terminal profiles and the config file at `~/.config/pikko/terminal.json`.

use serde::{Deserialize, Serialize};

pub const MAX_PROFILES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scheme {
    FollowSystem,
    Light,
    Dark,
    HighContrast,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub shell: String,
    pub font: String,
    pub size: u32,
    pub scheme: Scheme,
    pub start_dir: Option<String>,
    pub copy_on_select: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub profiles: Vec<Profile>,
    #[serde(default)]
    pub default_profile: Option<String>,
    /// Commands kept under a name (see `saved.rs`).
    #[serde(default)]
    pub saved: Vec<super::saved::SavedCommand>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    Invalid(String),
    TooManyProfiles,
}

impl Config {
    /// Parses the config. Unknown fields and more than 16 profiles are refused.
    pub fn parse(json: &str) -> Result<Config, ConfigError> {
        let c: Config =
            serde_json::from_str(json).map_err(|e| ConfigError::Invalid(e.to_string()))?;
        if c.profiles.len() > MAX_PROFILES {
            return Err(ConfigError::TooManyProfiles);
        }
        let mut c = c;
        c.sanitize_saved();
        Ok(c)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into())
    }

    pub fn add_profile(&mut self, p: Profile) -> Result<(), ConfigError> {
        if self.profiles.len() >= MAX_PROFILES {
            return Err(ConfigError::TooManyProfiles);
        }
        self.profiles.push(p);
        Ok(())
    }
}

/// Shells listed in `/etc/shells` (no comments, absolute paths only, no repeats) that exist.
pub fn available_shells(etc_shells: &str, installed: &dyn Fn(&str) -> bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for l in etc_shells.lines() {
        let l = l.trim();
        if l.is_empty() || l.starts_with('#') || !l.starts_with('/') {
            continue;
        }
        if !out.iter().any(|s| s == l) && installed(l) {
            out.push(l.to_string());
        }
    }
    out
}

//! agentd's `[pap]` table in `~/.config/pikko/config.toml` (the file that
//! has `[models]`). Each key is read on its own: a value that is missing or
//! of the wrong kind leaves that key at its default, and a file that can't
//! be read or parsed gives the defaults.

use std::path::Path;

/// The `[pap]` values agentd uses itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PapSettings {
    /// `[pap] interim`: start the helper with the stage 2 PAP socket on
    /// (`PIKKO_PAP_INTERIM=1`), so Plutos's own apps can send it their
    /// trees. Off by default; on in the rig, the benchmark runs and the
    /// reference laptop (F43).
    pub interim: bool,
    /// `[pap] invoke_timeout_ms`: how long an app has to answer a named
    /// action (Task 17). 2000 by default; 100 to 10000 (the helper answers within its 15 s).
    pub invoke_timeout_ms: u32,
}

impl Default for PapSettings {
    fn default() -> Self {
        PapSettings {
            interim: false,
            invoke_timeout_ms: 2000,
        }
    }
}

impl PapSettings {
    /// The settings in a config file's text.
    pub fn from_toml(text: &str) -> PapSettings {
        let mut s = PapSettings::default();
        let Ok(table) = text.parse::<toml::Table>() else {
            return s;
        };
        let Some(pap) = table.get("pap").and_then(toml::Value::as_table) else {
            return s;
        };
        if let Some(v) = pap.get("interim").and_then(toml::Value::as_bool) {
            s.interim = v;
        }
        if let Some(v) = pap
            .get("invoke_timeout_ms")
            .and_then(toml::Value::as_integer)
            .and_then(|v| u32::try_from(v).ok())
            .filter(|v| (100..=super::MAX_INVOKE_TIMEOUT_MS).contains(v))
        {
            s.invoke_timeout_ms = v;
        }
        s
    }

    /// The settings in agentd's config file; the defaults if it is absent
    /// or unreadable.
    pub fn load(path: &Path) -> PapSettings {
        std::fs::read_to_string(path)
            .map(|t| PapSettings::from_toml(&t))
            .unwrap_or_default()
    }
}

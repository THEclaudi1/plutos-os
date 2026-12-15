//! agentd's `[pap]` table in `~/.config/pikko/config.toml` (the file that
//! has `[models]`). Each key is read on its own: a value that is missing or
//! of the wrong kind leaves that key at its default, and a file that can't
//! be read or parsed gives the defaults.

use std::path::Path;

/// The `[pap]` values agentd uses itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PapSettings {
    /// `[pap] interim`: start the helper with the stage 2 PAP socket on
    /// (`PIKKO_PAP_INTERIM=1`), so Plutos's own apps can send it their
    /// trees. Off by default; on in the rig, the benchmark runs and the
    /// reference laptop (F43).
    pub interim: bool,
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

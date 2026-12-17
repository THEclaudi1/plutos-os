//! `app.json`.

use serde::{Deserialize, Serialize};

/// What an app may ask the host for. v1 has no network capability: "no network
/// unless the user grants it" holds because there is no way to grant one yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Data,
    Notify,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// `^[a-z0-9-]{3,40}$`.
    pub id: String,
    pub name: String,
    pub version: u32,
    /// Always `index.html`.
    pub entry: String,
    pub capabilities: Vec<Capability>,
    pub icon_letter: char,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    #[error("An app's id is 3 to 40 lowercase letters, digits or dashes.")]
    BadId,
    #[error("An app's name is 1 to 60 characters with no line breaks.")]
    BadName,
    #[error("That app's settings file isn't one I understand.")]
    Unreadable,
    #[error("That app's settings aren't valid.")]
    Invalid,
}

/// True for `^[a-z0-9-]{3,40}$`. This is what keeps an id from ever being a path.
pub fn valid_id(id: &str) -> bool {
    (3..=40).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

impl Manifest {
    pub fn validate(&self) -> Result<(), ManifestError> {
        if !valid_id(&self.id) {
            return Err(ManifestError::BadId);
        }
        let n = self.name.chars().count();
        if n == 0
            || n > 60
            || self.name.chars().any(char::is_control)
            || self.name.trim().is_empty()
        {
            return Err(ManifestError::BadName);
        }
        if self.version == 0 || self.entry != "index.html" || self.icon_letter.is_control() {
            return Err(ManifestError::Invalid);
        }
        Ok(())
    }

    pub fn from_json(text: &str) -> Result<Manifest, ManifestError> {
        let m: Manifest = serde_json::from_str(text).map_err(|_| ManifestError::Unreadable)?;
        m.validate()?;
        Ok(m)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

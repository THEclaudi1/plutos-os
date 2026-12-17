//! Theme packs: a small JSON file that sets look-and-feel prefs. A pack can
//! only name a bundled wallpaper, never a path or photo.
use crate::prefs::{PrefError, PrefKey, PrefValue, validate};
use crate::schedule::SchemeMode;
use serde::{Deserialize, Serialize};
use std::fmt;

pub const MAX_PACK_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemePack {
    pub format: u32,
    pub name: String,
    pub scheme_mode: SchemeMode,
    pub accent: String,
    pub text_scale: f64,
    pub cursor_size: i64,
    pub wallpaper: String,
    pub event_sounds: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ThemeError {
    TooLarge,
    Json(String),
    BadFormat,
    BadName,
    Pref(PrefKey, PrefError),
}

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ThemeError::TooLarge => write!(f, "theme pack is over 16 KB"),
            ThemeError::Json(e) => write!(f, "theme pack is not valid: {e}"),
            ThemeError::BadFormat => write!(f, "unsupported theme pack format"),
            ThemeError::BadName => write!(f, "bad theme pack name"),
            ThemeError::Pref(k, e) => write!(f, "{k:?}: {e}"),
        }
    }
}

impl std::error::Error for ThemeError {}

pub fn parse(json: &str) -> Result<ThemePack, ThemeError> {
    if json.len() > MAX_PACK_BYTES {
        return Err(ThemeError::TooLarge);
    }
    let p: ThemePack = serde_json::from_str(json).map_err(|e| ThemeError::Json(e.to_string()))?;
    if p.format != 1 {
        return Err(ThemeError::BadFormat);
    }
    let n = p.name.chars().count();
    if !(1..=80).contains(&n) || p.name.contains('/') || p.name.chars().any(char::is_control) {
        return Err(ThemeError::BadName);
    }
    for (k, v) in p.to_prefs() {
        validate(k, &v).map_err(|e| ThemeError::Pref(k, e))?;
    }
    Ok(p)
}

impl ThemePack {
    pub fn to_prefs(&self) -> Vec<(PrefKey, PrefValue)> {
        vec![
            (
                PrefKey::SchemeMode,
                PrefValue::Str(self.scheme_mode.as_str().into()),
            ),
            (PrefKey::AccentColor, PrefValue::Str(self.accent.clone())),
            (PrefKey::TextScale, PrefValue::Double(self.text_scale)),
            (PrefKey::CursorSize, PrefValue::Int(self.cursor_size)),
            (PrefKey::EventSounds, PrefValue::Bool(self.event_sounds)),
            (
                PrefKey::BundledWallpaper,
                PrefValue::Str(self.wallpaper.clone()),
            ),
            (PrefKey::WallpaperMode, PrefValue::Str("bundled".into())),
        ]
    }
}

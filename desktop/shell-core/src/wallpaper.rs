//! The wallpaper choice (design 9.2.1), the parts that need no GTK: one
//! of the four bundled wallpapers for every screen (the GSettings key
//! `wallpaper`) or for one screen (its connector in
//! `wallpaper-per-output`), and what the wallpaper picker shows.

use std::collections::BTreeMap;

use pikko_bridge::WallpaperScreen;

use crate::outputs::NOT_CONNECTED;

/// The wallpapers shipped with Pikko (`desktop/session/data/wallpapers`),
/// in the picker's order.
pub const WALLPAPERS: [&str; 4] = ["sunrise", "dawn", "night", "monsoon"];
/// The wallpaper when nothing valid is chosen.
pub const DEFAULT_WALLPAPER: &str = "sunrise";
/// A `wallpaper_set` naming anything but a bundled wallpaper.
pub const UNKNOWN_WALLPAPER: &str = "That isn't one of Plutos's wallpapers.";

/// `name` as one of [`WALLPAPERS`], exactly (no other spelling).
pub fn bundled(name: &str) -> Option<&'static str> {
    WALLPAPERS.iter().find(|n| **n == name).copied()
}

/// The wallpaper `output` shows: its own choice, else the default, else
/// sunrise (a name that isn't bundled counts as no choice).
pub fn effective(
    default: &str,
    per_output: &BTreeMap<String, String>,
    output: &str,
) -> &'static str {
    per_output
        .get(output)
        .and_then(|n| bundled(n))
        .or_else(|| bundled(default))
        .unwrap_or(DEFAULT_WALLPAPER)
}

/// What to write after a choice: the new default (`None`: unchanged) and
/// the whole new `wallpaper-per-output`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WallpaperChoice {
    pub default: Option<&'static str>,
    pub per_output: BTreeMap<String, String>,
}

/// The picker's choice of `name` for `output` (a screen plugged in now,
/// one of `connected`), or, with no screen named, for every screen: the
/// default changes and the screens plugged in now drop a choice of their
/// own (screens not plugged in keep theirs).
pub fn choose(
    name: &str,
    output: Option<&str>,
    connected: &[String],
    per_output: &BTreeMap<String, String>,
) -> Result<WallpaperChoice, &'static str> {
    let name = bundled(name).ok_or(UNKNOWN_WALLPAPER)?;
    let mut per_output = per_output.clone();
    match output {
        Some(output) => {
            if !connected.iter().any(|c| c == output) {
                return Err(NOT_CONNECTED);
            }
            per_output.insert(output.to_owned(), name.to_owned());
            Ok(WallpaperChoice {
                default: None,
                per_output,
            })
        }
        None => {
            per_output.retain(|k, _| !connected.contains(k));
            Ok(WallpaperChoice {
                default: Some(name),
                per_output,
            })
        }
    }
}

/// The picker's screens: each `(connector, label)` with the wallpaper it
/// shows now.
pub fn picker_screens(
    screens: &[(String, String)],
    default: &str,
    per_output: &BTreeMap<String, String>,
) -> Vec<WallpaperScreen> {
    screens
        .iter()
        .map(|(output, label)| WallpaperScreen {
            output: output.clone(),
            label: label.clone(),
            current: effective(default, per_output, output).to_owned(),
        })
        .collect()
}

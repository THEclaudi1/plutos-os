//! The wallpaper choice (design 9.2.1): one of the four bundled
//! wallpapers, for every screen (`wallpaper`) or for one screen
//! (`wallpaper-per-output`), as the picker sets it.

use std::collections::BTreeMap;

use pikko_bridge::WallpaperScreen;
use pikko_shell_core::outputs::NOT_CONNECTED;
use pikko_shell_core::wallpaper::{
    DEFAULT_WALLPAPER, UNKNOWN_WALLPAPER, WALLPAPERS, WallpaperChoice, choose, effective,
    picker_screens,
};

fn own(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn four_bundled_wallpapers_sunrise_first() {
    assert_eq!(WALLPAPERS, ["sunrise", "dawn", "night", "monsoon"]);
    assert_eq!(DEFAULT_WALLPAPER, "sunrise");
}

#[test]
fn a_screen_shows_its_own_choice_else_the_default() {
    let per = own(&[("HDMI-A-1", "night"), ("DP-1", "neon")]);
    assert_eq!(effective("dawn", &per, "HDMI-A-1"), "night");
    assert_eq!(effective("dawn", &per, "eDP-1"), "dawn");
    // Not a bundled name: the default; not one either: sunrise.
    assert_eq!(effective("dawn", &per, "DP-1"), "dawn");
    assert_eq!(effective("neon", &per, "eDP-1"), "sunrise");
}

#[test]
fn choosing_for_one_screen_sets_only_that_screen() {
    let connected = vec!["HEADLESS-1".to_owned(), "HEADLESS-2".to_owned()];
    let per = own(&[("HEADLESS-1", "dawn")]);
    assert_eq!(
        choose("night", Some("HEADLESS-2"), &connected, &per),
        Ok(WallpaperChoice {
            default: None,
            per_output: own(&[("HEADLESS-1", "dawn"), ("HEADLESS-2", "night")]),
        })
    );
}

/// No screen named: the default for every screen; the screens plugged in
/// now drop a choice of their own, and screens not plugged in keep theirs.
#[test]
fn choosing_for_every_screen_sets_the_default() {
    let connected = vec!["eDP-1".to_owned()];
    let per = own(&[("eDP-1", "dawn"), ("DP-1", "night")]);
    assert_eq!(
        choose("monsoon", None, &connected, &per),
        Ok(WallpaperChoice {
            default: Some("monsoon"),
            per_output: own(&[("DP-1", "night")]),
        })
    );
}

#[test]
fn only_bundled_names_and_screens_plugged_in_now() {
    let connected = vec!["HEADLESS-1".to_owned()];
    let per = BTreeMap::new();
    for bad in ["neon", "", "../../etc/passwd", "Night", "/usr/share/x.png"] {
        assert_eq!(
            choose(bad, None, &connected, &per),
            Err(UNKNOWN_WALLPAPER),
            "{bad}"
        );
    }
    assert_eq!(
        choose("night", Some("HEADLESS-9"), &connected, &per),
        Err(NOT_CONNECTED)
    );
}

#[test]
fn the_picker_lists_each_screen_with_what_it_shows() {
    let screens = vec![
        ("HEADLESS-1".to_owned(), "HEADLESS-1".to_owned()),
        ("HEADLESS-2".to_owned(), "Monitor".to_owned()),
    ];
    assert_eq!(
        picker_screens(&screens, "dawn", &own(&[("HEADLESS-2", "night")])),
        vec![
            WallpaperScreen {
                output: "HEADLESS-1".into(),
                label: "HEADLESS-1".into(),
                current: "dawn".into(),
            },
            WallpaperScreen {
                output: "HEADLESS-2".into(),
                label: "Monitor".into(),
                current: "night".into(),
            },
        ]
    );
}

use pikko_syscore::prefs::*;
use pikko_syscore::schedule::SchemeMode;
use pikko_syscore::themepack::*;

const GOOD: &str = r#"{"format":1,"name":"Calm","scheme_mode":"dark","accent":"teal","text_scale":1.25,"cursor_size":32,"wallpaper":"night","event_sounds":false}"#;

#[test]
fn pack_roundtrip() {
    let p = parse(GOOD).unwrap();
    assert_eq!(p.name, "Calm");
    assert_eq!(p.scheme_mode, SchemeMode::Dark);
    assert_eq!(p.cursor_size, 32);
    let again = parse(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(p, again);
}

#[test]
fn pack_with_path_as_wallpaper_rejected() {
    let bad = GOOD.replace("night", "../x");
    assert!(parse(&bad).is_err());
}

#[test]
fn pack_unknown_field_rejected() {
    let bad = GOOD.replace("\"format\":1,", "\"format\":1,\"photo\":\"/etc/x\",");
    assert!(parse(&bad).is_err());
}

#[test]
fn pack_over_16kb_rejected() {
    let big = GOOD.replace("Calm", &"a".repeat(17 * 1024));
    assert_eq!(parse(&big), Err(ThemeError::TooLarge));
}

#[test]
fn pack_wallpaper_must_be_one_of_the_four_bundled_names() {
    for w in BUNDLED_WALLPAPERS {
        assert!(parse(&GOOD.replace("night", w)).is_ok(), "{w}");
    }
    assert!(parse(&GOOD.replace("night", "beach")).is_err());
}

#[test]
fn pack_rejects_bad_format_and_values() {
    assert!(parse(&GOOD.replace("\"format\":1", "\"format\":2")).is_err());
    assert!(parse(&GOOD.replace("teal", "mauve")).is_err());
    assert!(parse(&GOOD.replace("1.25", "9.0")).is_err());
    assert!(parse(&GOOD.replace("32", "999")).is_err());
    assert!(parse(&GOOD.replace("Calm", "a/b")).is_err());
    assert!(parse("not json").is_err());
}

#[test]
fn pack_to_prefs_validates_every_pair() {
    let prefs = parse(GOOD).unwrap().to_prefs();
    for (k, v) in &prefs {
        assert_eq!(validate(*k, v), Ok(()), "{k:?}");
    }
    let keys: Vec<_> = prefs.iter().map(|(k, _)| *k).collect();
    for k in [
        PrefKey::SchemeMode,
        PrefKey::AccentColor,
        PrefKey::TextScale,
        PrefKey::CursorSize,
        PrefKey::EventSounds,
        PrefKey::BundledWallpaper,
        PrefKey::WallpaperMode,
    ] {
        assert!(keys.contains(&k), "{k:?}");
    }
    assert!(prefs.contains(&(PrefKey::WallpaperMode, PrefValue::Str("bundled".into()))));
    assert!(prefs.contains(&(PrefKey::BundledWallpaper, PrefValue::Str("night".into()))));
    assert!(prefs.contains(&(PrefKey::SchemeMode, PrefValue::Str("dark".into()))));
}

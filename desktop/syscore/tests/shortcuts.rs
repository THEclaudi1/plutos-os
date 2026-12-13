use pikko_syscore::shortcuts::*;

#[test]
fn to_labwc_examples() {
    assert_eq!(to_labwc("Super+Space").unwrap(), "W-space");
    assert_eq!(to_labwc("Ctrl+Alt+T").unwrap(), "C-A-t");
    assert_eq!(to_labwc("Super+Shift+Left").unwrap(), "W-S-Left");
    assert_eq!(to_labwc("F5").unwrap(), "F5");
}

#[test]
fn to_labwc_rejects_bare_letter_and_unknown_modifier() {
    assert!(to_labwc("x").is_err());
    assert!(to_labwc("Shift+x").is_err());
    assert!(to_labwc("Hyper+x").is_err());
    assert!(to_labwc("").is_err());
    assert!(to_labwc("Super+").is_err());
    assert!(to_labwc("+x").is_err());
    assert!(to_labwc("Super+Shift").is_err());
    assert!(to_labwc("Super+Super+x").is_err());
    assert!(to_labwc("Super+Nonsense").is_err());
}

#[test]
fn to_labwc_normalises_order_and_case() {
    assert_eq!(to_labwc("alt+ctrl+t").unwrap(), "C-A-t");
    assert_eq!(to_labwc("Shift+Super+Left").unwrap(), "W-S-Left");
}

#[test]
fn conflict_detected() {
    let b = Bindings::default();
    assert_eq!(
        conflicts(&b, ShortcutId::ControlCentre, "W-space"),
        Some(ShortcutId::CommandBar)
    );
    assert_eq!(conflicts(&b, ShortcutId::CommandBar, "W-space"), None);
    assert_eq!(conflicts(&b, ShortcutId::Lock, "W-F1"), None);
}

#[test]
fn defaults_are_unique_and_match_the_brief() {
    let mut seen = std::collections::HashSet::new();
    for id in ShortcutId::ALL {
        assert!(seen.insert(id.default_key()), "{id:?} repeats a default");
        assert!(!id.label().is_empty());
    }
    assert_eq!(ShortcutId::ALL.len(), 23);
    assert_eq!(ShortcutId::Overview.default_key(), "W-Tab");
    assert_eq!(
        ShortcutId::Overview.action(),
        ShortcutAction::Shellctl("toggle-overview")
    );
    assert_eq!(ShortcutId::ScreenshotBar.default_key(), "S-Print");
    assert_eq!(
        ShortcutId::ScreenshotBar.action(),
        ShortcutAction::Shellctl("screenshot-bar")
    );
}

#[test]
fn overrides_json_round_trip() {
    let mut b = Bindings::default();
    assert_eq!(b.key(ShortcutId::Lock), "W-l");
    b.set(ShortcutId::Lock, "W-F1").unwrap();
    assert_eq!(b.key(ShortcutId::Lock), "W-F1");
    let back = Bindings::from_overrides(&b.to_json()).unwrap();
    assert_eq!(back.key(ShortcutId::Lock), "W-F1");
    assert_eq!(Bindings::default().to_json(), "{}");
}

#[test]
fn overrides_json_unknown_id_rejected() {
    assert!(Bindings::from_overrides(r#"{"Teleport":"W-t"}"#).is_err());
    assert!(Bindings::from_overrides("not json").is_err());
}

#[test]
fn overrides_json_bad_key_rejected() {
    assert!(Bindings::from_overrides(r#"{"Lock":"x"}"#).is_err());
    assert!(Bindings::from_overrides(r#"{"Lock":"W-l\"><evil/>"}"#).is_err());
    let mut b = Bindings::default();
    assert!(b.set(ShortcutId::Lock, "").is_err());
    assert_eq!(b.key(ShortcutId::Lock), "W-l");
}

#[test]
fn setting_the_default_key_drops_the_override() {
    let mut b = Bindings::default();
    b.set(ShortcutId::Lock, "W-F1").unwrap();
    b.set(ShortcutId::Lock, "W-l").unwrap();
    assert_eq!(b.to_json(), "{}");
}

#[test]
fn every_shortcut_id_is_live() {
    let live = ShortcutId::live();
    assert!(live.contains(&ShortcutId::Overview));
    assert_eq!(live.len(), ShortcutId::ALL.len());
    for id in ShortcutId::ALL {
        assert!(live.contains(&id), "{id:?} should be live");
    }
}

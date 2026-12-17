use pikko_appsrc::{AppEntry, AppRef, Source};

#[test]
fn ref_patterns_refuse_odd_ids() {
    assert!(AppRef::parse(Source::Flatpak, "org.x; rm -rf ~").is_err());
    assert!(AppRef::parse(Source::Flatpak, "../x").is_err());
    assert!(AppRef::parse(Source::Flatpak, "a b").is_err());
    assert!(AppRef::parse(Source::Apt, "Firefox").is_err());
    assert!(AppRef::parse(Source::Apt, "-oAPT::Get::Assume-Yes=true").is_err());
    assert!(AppRef::parse(Source::Apt, "-x").is_err());
    assert!(AppRef::parse(Source::Snap, "a/b").is_err());
    assert!(AppRef::parse(Source::Snap, "firefox\n").is_err());
    assert!(AppRef::parse(Source::Flatpak, "org.x\n").is_err());
    assert!(AppRef::parse(Source::Flatpak, "org.x").is_err()); // needs three parts
    let long = format!("org.x.{}", "a".repeat(200));
    assert!(AppRef::parse(Source::Flatpak, &long).is_err());
    // good ones
    assert!(AppRef::parse(Source::Flatpak, "org.mozilla.firefox").is_ok());
    assert!(AppRef::parse(Source::Flatpak, "org.gnome.Calculator").is_ok());
    assert!(AppRef::parse(Source::Apt, "libreoffice-writer").is_ok());
    assert!(AppRef::parse(Source::Apt, "g++").is_ok());
    assert!(AppRef::parse(Source::Apt, "a").is_err()); // 2..=100 chars
    assert!(AppRef::parse(Source::Snap, "firefox").is_ok());
    assert!(AppRef::parse(Source::Snap, "a").is_ok());
    assert!(AppRef::parse(Source::Snap, "-bad").is_err());
    assert!(AppRef::parse(Source::Snap, "bad-").is_err());
    assert!(AppRef::parse(Source::Snap, &"a".repeat(41)).is_err());
    assert!(AppRef::parse(Source::Snap, &"a".repeat(40)).is_ok());
}

#[test]
fn hostile_listing_text_stays_text() {
    let app = AppRef::parse(Source::Flatpak, "com.example.Hostile").unwrap();
    let e = AppEntry::new(
        app.clone(),
        "<img src=x onerror=alert(1)>",
        &format!("{}\u{7}\n\u{1b}[31m{}", "a".repeat(10), "b".repeat(5000)),
    );
    assert_eq!(e.name, "<img src=x onerror=alert(1)>");
    assert_eq!(e.summary.chars().count(), 300);
    assert!(e.summary.chars().all(|c| !c.is_control()));
    let long = AppEntry::new(app, &"n".repeat(500), "");
    assert_eq!(long.name.chars().count(), 100);
}

#[test]
fn source_labels_and_serde_names() {
    assert_eq!(Source::Apt.label(), "Ubuntu");
    assert_eq!(Source::Snap.label(), "Snap Store");
    assert_eq!(Source::Flatpak.label(), "Flathub");
    assert_eq!(
        serde_json::to_string(&Source::Flatpak).unwrap(),
        "\"flatpak\""
    );
}

#[test]
fn snap_fixture_is_valid_json_and_ids_pass_the_snap_pattern() {
    let raw = include_str!("fixtures/snap-find.json");
    let v: serde_json::Value = serde_json::from_str(raw).unwrap();
    for s in v["result"].as_array().unwrap() {
        let name = s["name"].as_str().unwrap();
        assert!(AppRef::parse(Source::Snap, name).is_ok(), "{name}");
    }
}

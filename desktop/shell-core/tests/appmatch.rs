use pikko_shell_core::appmatch::{AppEntry, match_app};

fn app(id: &str, wm_class: Option<&str>) -> AppEntry {
    AppEntry {
        id: id.into(),
        name: id.trim_end_matches(".desktop").into(),
        wm_class: wm_class.map(Into::into),
    }
}

#[test]
fn exact_id_wins() {
    // A StartupWMClass match comes earlier in the list, but the exact id wins.
    let apps = [
        app("other.desktop", Some("org.gnome.Nautilus")),
        app("org.gnome.Nautilus.desktop", None),
    ];
    assert_eq!(
        match_app("org.gnome.Nautilus", &apps).as_deref(),
        Some("org.gnome.Nautilus.desktop")
    );
}

#[test]
fn wm_class_matches_case_insensitive() {
    let apps = [app("code.desktop", Some("Code")), app("gimp.desktop", None)];
    assert_eq!(match_app("code", &apps).as_deref(), Some("code.desktop"));
    assert_eq!(match_app("CODE", &apps).as_deref(), Some("code.desktop"));
}

#[test]
fn wm_class_beats_the_last_segment() {
    let apps = [
        app("terminal.desktop", None),
        app("org.example.Console.desktop", Some("org.example.Terminal")),
    ];
    assert_eq!(
        match_app("org.example.Terminal", &apps).as_deref(),
        Some("org.example.Console.desktop")
    );
}

#[test]
fn last_dotted_segment_matches() {
    let apps = [app("gimp.desktop", None), app("inkscape.desktop", None)];
    assert_eq!(
        match_app("org.inkscape.Inkscape", &apps).as_deref(),
        Some("inkscape.desktop")
    );
}

#[test]
fn snap_firefox_matches() {
    let apps = [
        app("gimp.desktop", None),
        app("firefox_firefox.desktop", None),
    ];
    assert_eq!(
        match_app("firefox", &apps).as_deref(),
        Some("firefox_firefox.desktop")
    );
    // A capitalised or dotted app id finds the same snap.
    assert_eq!(
        match_app("Firefox", &apps).as_deref(),
        Some("firefox_firefox.desktop")
    );
    assert_eq!(
        match_app("org.mozilla.firefox", &apps).as_deref(),
        Some("firefox_firefox.desktop")
    );
}

#[test]
fn unknown_returns_none() {
    let apps = [
        app("firefox_firefox.desktop", Some("firefox")),
        app("org.gnome.Nautilus.desktop", None),
    ];
    assert_eq!(match_app("org.pikkoos.Unknown", &apps), None);
    assert_eq!(match_app("", &apps), None);
    assert_eq!(match_app("   ", &apps), None);
    assert_eq!(match_app(".", &apps), None);
    assert_eq!(match_app("firefox", &[]), None);
}

#[test]
fn an_empty_wm_class_matches_nothing() {
    let apps = [app("blank.desktop", Some(""))];
    assert_eq!(match_app("", &apps), None);
    assert_eq!(match_app("x", &apps), None);
}

/// The id returned is always one from the list: a hostile app id cannot
/// make up a path or a desktop id.
#[test]
fn only_listed_ids_come_back() {
    let apps = [app("gimp.desktop", None)];
    for hostile in [
        "../../etc/passwd",
        "gimp.desktop/..",
        "gimp\0",
        "gimp.desktop.desktop",
    ] {
        if let Some(id) = match_app(hostile, &apps) {
            assert!(apps.iter().any(|a| a.id == id), "{hostile:?} gave {id:?}");
        }
    }
}

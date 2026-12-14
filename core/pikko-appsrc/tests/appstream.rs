use pikko_appsrc::{Source, parse_appstream};
use std::path::Path;

const XML: &str = include_str!("fixtures/appstream.xml");

fn parsed() -> Vec<pikko_appsrc::AppEntry> {
    parse_appstream(XML, Path::new("/cache/icons"), Source::Flatpak)
}

#[test]
fn parses_twelve_apps_and_skips_the_broken_one() {
    let e = parsed();
    assert_eq!(e.len(), 12);
    assert!(e.iter().all(|x| x.app.source == Source::Flatpak));
    assert!(e.iter().all(|x| !x.app.id.contains(' ')));
    assert!(e.iter().all(|x| x.app.id != "org.freedesktop.Platform"));
    let ff = e
        .iter()
        .find(|x| x.app.id == "org.mozilla.firefox")
        .unwrap();
    assert_eq!(ff.name, "Firefox");
    assert_eq!(ff.version, "131.0");
    assert_eq!(ff.updated_unix, Some(1764000000));
    assert_eq!(ff.publisher.as_deref(), Some("Maker 1"));
    assert_eq!(ff.categories, vec!["Network", "WebBrowser"]);
    assert_eq!(ff.download_size, 2_000_000);
    assert_eq!(ff.installed_size, 6_000_000);
    assert_eq!(ff.appstream_id.as_deref(), Some("org.mozilla.firefox"));
    assert_eq!(
        ff.icon.as_deref(),
        Some(Path::new("/cache/icons/org.mozilla.firefox.png"))
    );
    // Tamil and Hindi names survive
    assert!(e.iter().any(|x| x.name == "\u{0ba4}\u{0bae}\u{0bbf}\u{0bb4}\u{0bcd} \u{0b8e}\u{0bb4}\u{0bc1}\u{0ba4}\u{0bcd}\u{0ba4}\u{0bbe}\u{0bb3}\u{0bb0}\u{0bcd}"));
    assert!(e.iter().any(|x| x.name.starts_with('\u{0939}')));
    // hostile name is text
    assert!(e.iter().any(|x| x.name == "<img src=x onerror=alert(1)>"));
}

#[test]
fn remote_urls_never_appear_in_results() {
    let e = parsed();
    let dump = format!("{e:?}");
    assert!(!dump.contains("http://"), "{dump}");
    assert!(!dump.contains("https://"), "{dump}");
    assert!(!dump.contains("example.invalid"));
    // icons are only ever local files under the icon dir
    for x in &e {
        if let Some(p) = &x.icon {
            assert!(p.starts_with("/cache/icons"));
        }
    }
}

#[test]
fn verified_flag_read() {
    let e = parsed();
    let v = |id: &str| e.iter().find(|x| x.app.id == id).unwrap().verified;
    assert!(v("org.mozilla.firefox"));
    assert!(v("org.kde.krita"));
    assert!(!v("org.videolan.VLC"));
    assert!(!v("org.gnome.Calculator"));
}

#[test]
fn garbage_and_empty_input_never_panic() {
    for s in [
        "",
        "<",
        "<components><component type=\"desktop-application\"><id>a",
        "\u{0}\u{1}",
        "<a><b></a>",
    ] {
        let _ = parse_appstream(s, Path::new("/i"), Source::Flatpak);
    }
}

#[test]
fn hostile_icon_names_are_dropped() {
    let xml = r#"<components><component type="desktop-application"><id>org.x.App</id><name>X</name>
      <icon type="cached">../../etc/passwd</icon></component></components>"#;
    let e = parse_appstream(xml, Path::new("/i"), Source::Flatpak);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].icon, None);
}

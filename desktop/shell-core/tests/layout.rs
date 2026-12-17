use pikko_shell_core::layout::{XkbLayout, xkb_from_gnome_sources};

#[test]
fn gnome_sources_to_xkb() {
    let got =
        xkb_from_gnome_sources("[('xkb', 'us'), ('xkb', 'in+tam'), ('ibus', 'm17n:ta:phonetic')]");
    assert_eq!(
        got,
        Some(XkbLayout {
            layouts: "us,in".into(),
            variants: ",tam".into()
        })
    );
}

#[test]
fn gnome_sources_empty_is_none() {
    assert_eq!(xkb_from_gnome_sources(""), None);
    assert_eq!(xkb_from_gnome_sources("[]"), None);
    // What `gsettings get` prints for an empty list.
    assert_eq!(xkb_from_gnome_sources("@a(ss) []"), None);
}

#[test]
fn gnome_sources_only_ibus_is_none() {
    assert_eq!(
        xkb_from_gnome_sources("[('ibus', 'm17n:ta:phonetic')]"),
        None
    );
}

#[test]
fn gnome_sources_single_layout_has_empty_variant() {
    assert_eq!(
        xkb_from_gnome_sources("[('xkb', 'de')]\n"),
        Some(XkbLayout {
            layouts: "de".into(),
            variants: "".into()
        })
    );
}

#[test]
fn gnome_sources_double_quotes_are_read() {
    // gsettings prints double quotes when a string holds a single quote.
    assert_eq!(
        xkb_from_gnome_sources(r#"[("xkb", "gb+extd"), ('xkb', 'fr')]"#),
        Some(XkbLayout {
            layouts: "gb,fr".into(),
            variants: "extd,".into()
        })
    );
}

#[test]
fn gnome_sources_garbage_is_none() {
    assert_eq!(
        xkb_from_gnome_sources("No such schema “org.gnome.desktop.input-sources”"),
        None
    );
    assert_eq!(xkb_from_gnome_sources("[('xkb', 'us;rm -rf')]"), None);
    assert_eq!(xkb_from_gnome_sources("[('xkb', '')]"), None);
}

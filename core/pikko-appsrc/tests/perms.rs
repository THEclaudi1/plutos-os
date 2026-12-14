use pikko_appsrc::{Level, Metadata, permissions_in_words};

fn words(m: &Metadata) -> Vec<(String, Level)> {
    permissions_in_words(m)
        .into_iter()
        .map(|l| (l.words, l.level))
        .collect()
}

#[test]
fn host_filesystem_is_strong() {
    for block in [
        "[Context]\nfilesystems=host;\n",
        "[Context]\nfilesystem=home\n",
        "[Context]\nfilesystems=home:rw;\n",
    ] {
        let w = words(&Metadata::Flatpak(block));
        assert_eq!(
            w,
            vec![(
                "Can see and change all your files".to_string(),
                Level::Strong
            )],
            "{block}"
        );
    }
}

#[test]
fn flatpak_permission_words_exact() {
    let block = "[Context]\nshared=network;ipc;\nsockets=x11;wayland;\ndevices=all;\nfilesystems=xdg-download;\n\n[Session Bus Policy]\norg.freedesktop.Flatpak=talk\n";
    let w = words(&Metadata::Flatpak(block));
    let has = |t: &str, l: Level| assert!(w.contains(&(t.to_string(), l)), "{t} in {w:?}");
    has("Can use the internet", Level::Info);
    has(
        "Can use your camera, microphone and other devices",
        Level::Notice,
    );
    has("Can see and change your Downloads folder", Level::Notice);
    has(
        "Uses an older display system that lets it see other windows",
        Level::Strong,
    );
    has("Can run programs outside its sandbox", Level::Strong);
    assert_eq!(w.len(), 5);
    // fallback-x11 is fine
    let w2 = words(&Metadata::Flatpak(
        "[Context]\nsockets=fallback-x11;wayland;\n",
    ));
    assert!(w2.is_empty(), "{w2:?}");
    // the finish-args spelling
    let w3 = words(&Metadata::Flatpak(
        "[Context]\ntalk-name=org.freedesktop.Flatpak\n",
    ));
    assert_eq!(
        w3,
        vec![(
            "Can run programs outside its sandbox".to_string(),
            Level::Strong
        )]
    );
}

#[test]
fn snap_classic_is_strong_and_strict_plugs_in_words() {
    let none: Vec<String> = vec![];
    assert_eq!(
        words(&Metadata::Snap {
            classic: true,
            plugs: &none
        }),
        vec![(
            "Not sandboxed: can see and change anything you can".to_string(),
            Level::Strong
        )]
    );
    let plugs: Vec<String> = [
        "network",
        "home",
        "camera",
        "audio-record",
        "removable-media",
        "desktop",
        "x11",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let w = words(&Metadata::Snap {
        classic: false,
        plugs: &plugs,
    });
    let has = |t: &str, l: Level| assert!(w.contains(&(t.to_string(), l)), "{t} in {w:?}");
    has(
        "Can see and change the files in your Home folder",
        Level::Notice,
    );
    has(
        "Can see and change files on USB drives and other disks",
        Level::Notice,
    );
    has("Can use the internet", Level::Info);
    has("Can use your camera", Level::Notice);
    has("Can use your microphone", Level::Notice);
    assert_eq!(w.len(), 5);
}

#[test]
fn apt_is_not_sandboxed_line() {
    assert_eq!(
        words(&Metadata::Apt),
        vec![(
            "Not sandboxed: can see and change anything you can".to_string(),
            Level::Strong
        )]
    );
}

#[test]
fn empty_metadata_has_no_lines() {
    assert!(words(&Metadata::Flatpak("")).is_empty());
    assert!(words(&Metadata::Flatpak("[Context]\nunknown=thing;\n")).is_empty());
    let none: Vec<String> = vec![];
    assert!(
        words(&Metadata::Snap {
            classic: false,
            plugs: &none
        })
        .is_empty()
    );
}

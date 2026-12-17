//! What the desktop package ships, checked against the tree. The session tests
//! load the settings files straight from the tree, so a file the package
//! leaves out works in every one of them and is missing on a real computer.

use std::path::Path;

/// Without its file a setting is greyed out as "Not available yet".
#[test]
fn the_desktop_package_ships_every_settings_file() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let package = std::fs::read_to_string(root.join("shell/Cargo.toml")).unwrap();
    let files: Vec<String> = std::fs::read_dir(root.join("session/data/schemas"))
        .unwrap()
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".gschema.xml"))
        .collect();
    assert!(!files.is_empty(), "no settings files in the tree");
    for name in files {
        let asset =
            format!(r#"["../session/data/schemas/{name}", "usr/share/glib-2.0/schemas/", "644"]"#);
        assert!(
            package.contains(&asset),
            "the desktop package does not ship {name}"
        );
    }
}

use std::fs;

use pikko_genapp::{Capability, Files, Manifest, Store, StoreError};

fn manifest(id: &str) -> Manifest {
    Manifest {
        id: id.into(),
        name: "Tip Calc".into(),
        version: 1,
        entry: "index.html".into(),
        capabilities: vec![Capability::Data],
        icon_letter: 'T',
    }
}

fn files(tag: &str) -> Files {
    Files {
        index_html: format!("<html><body>{tag}</body></html>"),
        app_css: "body { margin: 0 }".into(),
        app_js: format!("document.title = '{tag}';"),
    }
}

fn store() -> (tempfile::TempDir, Store) {
    let tmp = tempfile::tempdir().unwrap();
    let s = Store::new(tmp.path().join("apps")).with_launchers(tmp.path().join("applications"));
    (tmp, s)
}

#[test]
fn every_version_is_kept() {
    let (_t, s) = store();
    assert_eq!(s.create(&manifest("tip-calc"), &files("one")).unwrap(), 1);
    assert_eq!(s.add_version("tip-calc", &files("two")).unwrap(), 2);
    assert_eq!(s.add_version("tip-calc", &files("three")).unwrap(), 3);
    assert_eq!(s.versions("tip-calc").unwrap(), vec![1, 2, 3]);
    assert_eq!(s.current("tip-calc").unwrap(), 3);
    assert!(
        s.read_files("tip-calc", 1)
            .unwrap()
            .index_html
            .contains("one")
    );
    assert!(
        s.read_files("tip-calc", 2)
            .unwrap()
            .index_html
            .contains("two")
    );
    assert_eq!(s.manifest("tip-calc", 3).unwrap().version, 3);
    // Versions are read-only once written.
    let p = s.app_dir("tip-calc").unwrap().join("versions/1/index.html");
    assert!(fs::metadata(p).unwrap().permissions().readonly());
}

#[test]
fn revert_moves_current_only() {
    let (_t, s) = store();
    s.create(&manifest("tip-calc"), &files("one")).unwrap();
    s.add_version("tip-calc", &files("two")).unwrap();
    s.revert("tip-calc", 1).unwrap();
    assert_eq!(s.current("tip-calc").unwrap(), 1);
    assert_eq!(
        s.versions("tip-calc").unwrap(),
        vec![1, 2],
        "nothing deleted"
    );
    // The next version goes after the newest one that exists, not after current.
    assert_eq!(s.add_version("tip-calc", &files("three")).unwrap(), 3);
    assert!(matches!(
        s.revert("tip-calc", 9),
        Err(StoreError::NoSuchVersion(9))
    ));
    assert_eq!(s.current("tip-calc").unwrap(), 3);
    assert_eq!(s.list()[0].version, 3);
}

#[test]
fn data_dir_survives_new_version() {
    let (_t, s) = store();
    s.create(&manifest("tip-calc"), &files("one")).unwrap();
    let data = s.app_dir("tip-calc").unwrap().join("data");
    assert!(data.is_dir());
    fs::write(data.join("saved.json"), "{\"tips\":3}").unwrap();
    s.add_version("tip-calc", &files("two")).unwrap();
    s.revert("tip-calc", 1).unwrap();
    assert_eq!(
        fs::read_to_string(data.join("saved.json")).unwrap(),
        "{\"tips\":3}"
    );
}

#[test]
fn id_with_slash_refused() {
    let (t, s) = store();
    for id in ["../evil", "a/b", "abc/..", "ab", "ABC", "", "/etc"] {
        assert!(s.create(&manifest(id), &files("x")).is_err(), "{id:?}");
        assert!(
            matches!(s.add_version(id, &files("x")), Err(StoreError::BadId)),
            "{id:?}"
        );
        assert!(matches!(s.revert(id, 1), Err(StoreError::BadId)), "{id:?}");
        assert!(matches!(s.remove(id), Err(StoreError::BadId)), "{id:?}");
        assert!(s.app_dir(id).is_err(), "{id:?}");
    }
    assert!(!t.path().join("evil").exists());
}

#[test]
fn create_twice_refused_and_list_works() {
    let (_t, s) = store();
    s.create(&manifest("bbb-app"), &files("one")).unwrap();
    s.create(&manifest("aaa-app"), &files("one")).unwrap();
    assert!(matches!(
        s.create(&manifest("aaa-app"), &files("two")),
        Err(StoreError::Exists)
    ));
    let l = s.list();
    assert_eq!(
        l.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        ["aaa-app", "bbb-app"]
    );
    assert_eq!(l[0].name, "Tip Calc");
    // No temporary folders are left behind.
    let names: Vec<_> = fs::read_dir(s.root())
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert!(
        names
            .iter()
            .all(|n| !n.to_string_lossy().starts_with(".tmp")),
        "{names:?}"
    );
}

#[test]
fn hostile_files_are_not_saved() {
    let (_t, s) = store();
    let mut f = files("x");
    f.app_js = "fetch('https://evil.example')".into();
    assert!(matches!(
        s.create(&manifest("tip-calc"), &f),
        Err(StoreError::Scan(_))
    ));
    assert!(!s.app_dir("tip-calc").unwrap().exists());
    s.create(&manifest("tip-calc"), &files("ok")).unwrap();
    assert!(matches!(
        s.add_version("tip-calc", &f),
        Err(StoreError::Scan(_))
    ));
    assert_eq!(s.versions("tip-calc").unwrap(), vec![1]);
}

#[test]
fn remove_deletes_the_folder() {
    let (_t, s) = store();
    s.create(&manifest("tip-calc"), &files("one")).unwrap();
    s.remove("tip-calc").unwrap();
    assert!(s.list().is_empty());
    assert!(matches!(s.remove("tip-calc"), Err(StoreError::NotFound)));
}

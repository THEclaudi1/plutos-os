use std::fs;

use pikko_genapp::launcher::{self, desktop_entry};
use pikko_genapp::{Capability, Files, Manifest, ScanError, Store, StoreError, scan};

fn plain() -> Files {
    Files {
        index_html: "<!doctype html><html><head><link rel=\"stylesheet\" href=\"app.css\"></head><body><button id=\"b\">Add</button><img src=\"icon.png\"></body></html>".into(),
        app_css: "body { background: url(icon.png); }".into(),
        app_js: "const n = Number(localStorage.getItem('n') || 0); document.getElementById('b').onclick = () => { location.hash = '#x'; };".into(),
    }
}

#[test]
fn plain_app_passes() {
    assert_eq!(scan(&plain()), Ok(()));
}

#[test]
fn network_and_dynamic_code_refused() {
    // (which file, the text)
    let html = [
        "<script src=\"app.js\"></script>",
        "<SCRIPT  type=module SRC='x.js'></SCRIPT>",
        "<link rel=stylesheet href=\"https://x.test/a.css\">",
        "<link rel=stylesheet href=//x.test/a.css>",
        "<iframe src=\"app.html\"></iframe>",
        "<form action=\"https://x.test\"></form>",
        "<img src=\"https://x.test/a.png\">",
        "<img src=data:image/png;base64,AAAA>",
        "<a href=\"file:///etc/passwd\">x</a>",
        "<a href=\"http://x.test\">x</a>",
        "<a href=\"javascript:alert(1)\">x</a>",
    ];
    let css = [
        "a { background: url(https://x.test/a.png) }",
        "a { background: url( 'data:image/png;base64,AA' ) }",
        "a { background: url(\"file:///x\") }",
        "@import url(http://x.test/a.css);",
        "@import 'https://x.test/a.css';",
    ];
    let js = [
        "fetch('/x')",
        "fetch ( '/x' )",
        "new XMLHttpRequest()",
        "new WebSocket('ws://x')",
        "new EventSource('/e')",
        "navigator.sendBeacon('/b', 'd')",
        "navigator . sendBeacon('/b')",
        "import('./m.js')",
        "eval('1')",
        "new Function('return 1')",
        "window.open('x')",
        "location = 'x'",
        "location.href = 'x'",
        "window.location.href='x'",
        "location.assign('x')",
        "location.replace('x')",
    ];
    let mut cases: Vec<Files> = vec![];
    for h in html {
        cases.push(Files {
            index_html: h.into(),
            ..plain()
        });
    }
    for c in css {
        cases.push(Files {
            app_css: c.into(),
            ..plain()
        });
    }
    for j in js {
        cases.push(Files {
            app_js: j.into(),
            ..plain()
        });
    }
    for (i, f) in cases.iter().enumerate() {
        assert!(
            matches!(scan(f), Err(ScanError::Refused(_))),
            "case {i} passed: {f:?}"
        );
    }
    // Comparisons are not assignments.
    let ok = Files {
        app_js: "if (location == 1 || x.location === 2) {}".into(),
        ..plain()
    };
    assert_eq!(scan(&ok), Ok(()));
}

#[test]
fn files_total_at_most_one_megabyte() {
    let big = Files {
        app_js: "a".repeat(1024 * 1024 + 1),
        ..plain()
    };
    assert_eq!(scan(&big), Err(ScanError::TooBig));
    let edge = Files {
        index_html: String::new(),
        app_css: String::new(),
        app_js: "a".repeat(1024 * 1024),
    };
    assert_eq!(scan(&edge), Ok(()));
}

fn manifest(id: &str, name: &str) -> Manifest {
    Manifest {
        id: id.into(),
        name: name.into(),
        version: 1,
        entry: "index.html".into(),
        capabilities: vec![Capability::Data],
        icon_letter: 'T',
    }
}

#[test]
fn desktop_entry_has_made_app_key_and_fixed_exec() {
    let e = desktop_entry(&manifest("tip-calc", "Tip Calc"));
    for line in [
        "Type=Application",
        "Name=Tip Calc",
        "Exec=pikko-app made tip-calc",
        "Icon=pikko-made-app",
        "X-Pikko-MadeApp=true",
        "StartupWMClass=org.pikkoos.MadeApp",
    ] {
        assert!(e.lines().any(|l| l == line), "{line} in {e}");
    }
    // A name can't add lines to the entry.
    let mut m = manifest("tip-calc", "ok");
    m.name = "Evil\nExec=rm -rf /".into();
    let e = desktop_entry(&m);
    assert_eq!(e.lines().filter(|l| l.starts_with("Exec=")).count(), 1);
}

#[test]
fn launcher_written_on_create_and_removed_on_remove() {
    let tmp = tempfile::tempdir().unwrap();
    let apps = tmp.path().join("applications");
    let s = Store::new(tmp.path().join("apps")).with_launchers(apps.clone());
    s.create(&manifest("tip-calc", "Tip Calc"), &plain())
        .unwrap();
    let path = apps.join("pikko-made-tip-calc.desktop");
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("X-Pikko-MadeApp=true")
    );
    s.remove("tip-calc").unwrap();
    assert!(!path.exists());
}

#[test]
fn launcher_never_overwrites_a_foreign_file() {
    let tmp = tempfile::tempdir().unwrap();
    let apps = tmp.path().join("applications");
    fs::create_dir_all(&apps).unwrap();
    let path = apps.join("pikko-made-tip-calc.desktop");
    fs::write(&path, "[Desktop Entry]\nName=Mine\n").unwrap();
    let s = Store::new(tmp.path().join("apps")).with_launchers(apps.clone());
    assert!(matches!(
        s.create(&manifest("tip-calc", "Tip Calc"), &plain()),
        Err(StoreError::Launcher(_))
    ));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "[Desktop Entry]\nName=Mine\n"
    );
    assert!(
        !s.exists("tip-calc"),
        "the failed create leaves no app behind"
    );
    // Removing never touches a file without the key either.
    assert!(!launcher::remove(&apps, "tip-calc"));
    assert!(path.exists());
    // Nor a link, even to one of ours.
    #[cfg(unix)]
    {
        let ours = apps.join("real.desktop");
        fs::write(&ours, desktop_entry(&manifest("other-app", "O"))).unwrap();
        let link = apps.join("pikko-made-other-app.desktop");
        std::os::unix::fs::symlink(&ours, &link).unwrap();
        assert!(!launcher::remove(&apps, "other-app"));
        assert!(link.symlink_metadata().is_ok());
    }
}

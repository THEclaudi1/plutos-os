//! Snippets (design 9.2.8): create, search, paste. Saved to
//! `~/.config/pikko/snippets.json`, private to the user.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use pikko_shell_core::snippets::{MAX_SHORT, MAX_TEXT, SnippetError, Store};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pikko-snippets-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn shorts(v: &[&pikko_shell_core::snippets::Snippet]) -> Vec<String> {
    v.iter().map(|s| s.short.clone()).collect()
}

#[test]
fn snippet_search_by_short_and_text() {
    let dir = scratch("search");
    let mut s = Store::load(dir.join("pikko/snippets.json"));
    s.save(None, "addr", "12 Main Street, Erode").unwrap();
    s.save(None, "sig", "Thanks,\nAsha").unwrap();
    s.save(None, "home", "Our home address is in Erode")
        .unwrap();
    s.save(None, "Address-work", "4 Mill Road").unwrap();
    // Nothing typed: every snippet, by short name.
    assert_eq!(
        shorts(&s.search("")),
        ["addr", "Address-work", "home", "sig"]
    );
    // Short names first (exact, then starting with it, then containing it),
    // then text; case doesn't matter.
    assert_eq!(shorts(&s.search("ADDR")), ["addr", "Address-work", "home"]);
    assert_eq!(shorts(&s.search("erode")), ["addr", "home"]);
    assert_eq!(shorts(&s.search("asha")), ["sig"]);
    assert_eq!(shorts(&s.search("work")), ["Address-work"]);
    assert!(s.search("nothing here").is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn snippets_are_saved_privately_and_reload() {
    let dir = scratch("save");
    let path = dir.join("config/pikko/snippets.json");
    let mut s = Store::load(&path);
    assert!(s.all().is_empty());
    let addr = s.save(None, "  addr ", "12 Main St").unwrap();
    let sig = s.save(None, "sig", "Thanks,\r\nAsha\u{0}").unwrap();
    assert_eq!(s.get(addr).unwrap().short, "addr", "trimmed");
    // Control characters other than line breaks and tabs are dropped.
    assert_eq!(s.get(sig).unwrap().text, "Thanks,\nAsha");
    let mode = |p: &std::path::Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&path), 0o600);
    assert_eq!(mode(path.parent().unwrap()), 0o700);

    // Edited in place, by id.
    s.save(Some(addr), "addr", "4 Mill Road").unwrap();
    assert_eq!(s.get(addr).unwrap().text, "4 Mill Road");

    let again = Store::load(&path);
    let mut all: Vec<(String, String)> = again
        .all()
        .iter()
        .map(|x| (x.short.clone(), x.text.clone()))
        .collect();
    all.sort();
    assert_eq!(
        all,
        [
            ("addr".to_owned(), "4 Mill Road".to_owned()),
            ("sig".to_owned(), "Thanks,\nAsha".to_owned())
        ]
    );

    // Deleted: gone from the file too.
    let mut again = again;
    let id = again.search("sig")[0].id;
    again.delete(id).unwrap();
    assert_eq!(Store::load(&path).all().len(), 1);
    assert_eq!(again.delete(id), Err(SnippetError::Gone));

    // A damaged file counts as no snippets.
    fs::write(&path, "[[[").unwrap();
    assert!(Store::load(&path).all().is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn snippets_say_plainly_what_is_wrong() {
    let dir = scratch("errors");
    let mut s = Store::load(dir.join("snippets.json"));
    assert_eq!(s.save(None, "  ", "x"), Err(SnippetError::NoShort));
    assert_eq!(s.save(None, "x", " \n "), Err(SnippetError::NoText));
    assert_eq!(
        s.save(None, &"s".repeat(MAX_SHORT + 1), "x"),
        Err(SnippetError::TooLong)
    );
    assert_eq!(
        s.save(None, "big", &"t".repeat(MAX_TEXT + 1)),
        Err(SnippetError::TooLong)
    );
    let a = s.save(None, "addr", "1").unwrap();
    assert_eq!(s.save(None, "ADDR", "2"), Err(SnippetError::Taken));
    // Its own name is fine when editing it.
    assert_eq!(s.save(Some(a), "addr", "3"), Ok(a));
    assert_eq!(s.save(Some(999), "new", "4"), Err(SnippetError::Gone));
    // Every error has words for the page.
    for e in [
        SnippetError::NoShort,
        SnippetError::NoText,
        SnippetError::TooLong,
        SnippetError::Taken,
        SnippetError::Gone,
        SnippetError::NotSaved,
    ] {
        assert!(e.words().ends_with('.'), "{e:?}");
    }
    let _ = fs::remove_dir_all(&dir);
}

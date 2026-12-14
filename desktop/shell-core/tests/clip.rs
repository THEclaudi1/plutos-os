//! The clipboard history (design 9.2.8): 50 items in memory, pinned text
//! saved, and nothing a password manager marks secret is ever read.

use std::cell::Cell;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use pikko_bridge::ClipKind;
use pikko_shell_core::clip::{
    CAP, ClipError, Content, History, IMAGE_BUDGET, MAX_IMAGE, MAX_READS, MAX_TEXT, PASSWORD_HINT,
    PINS_FILE, Pastes, Reads, Selection, matching, read_cap, view, write_within,
};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pikko-clip-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn mimes(list: &[&str]) -> Vec<String> {
    list.iter().map(|m| (*m).to_owned()).collect()
}

const TEXT: [&str; 2] = ["text/plain;charset=utf-8", "text/plain"];

/// Offers `text` the way most apps do.
fn copy(h: &mut History, text: &str) -> bool {
    h.offer(&mimes(&TEXT), |_| Some(text.as_bytes().to_vec()))
}

fn texts(h: &History) -> Vec<String> {
    h.items()
        .iter()
        .map(|i| match &*i.content {
            Content::Text(t) => t.clone(),
            Content::Image { .. } => "<image>".to_owned(),
        })
        .collect()
}

/// A PNG header (signature and IHDR) for a `w` × `h` image, padded to `len`.
fn png(w: u32, h: u32, len: usize) -> Vec<u8> {
    let mut v = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13];
    v.extend_from_slice(b"IHDR");
    v.extend_from_slice(&w.to_be_bytes());
    v.extend_from_slice(&h.to_be_bytes());
    v.extend_from_slice(&[8, 6, 0, 0, 0]);
    v.resize(len.max(v.len()), 0);
    v
}

#[test]
fn password_manager_hint_never_stored() {
    let mut h = History::in_memory();
    let read = Cell::new(0);
    // KeePassXC and friends offer the text and the hint together.
    let offered = mimes(&["text/plain;charset=utf-8", "text/plain", PASSWORD_HINT]);
    let stored = h.offer(&offered, |_| {
        read.set(read.get() + 1);
        Some(b"hunter2".to_vec())
    });
    assert!(!stored);
    assert_eq!(read.get(), 0, "the secret was read");
    assert!(h.items().is_empty());
    // Wherever the hint is in the list, and alone.
    for offered in [
        mimes(&[PASSWORD_HINT, "text/plain"]),
        mimes(&["image/png", PASSWORD_HINT]),
        mimes(&[PASSWORD_HINT]),
    ] {
        assert!(!h.offer(&offered, |_| {
            read.set(read.get() + 1);
            Some(b"hunter2".to_vec())
        }));
    }
    assert_eq!(read.get(), 0, "the secret was read");
    assert!(h.items().is_empty());
    assert_eq!(PASSWORD_HINT, "x-kde-passwordManagerHint");
    // What the worker asks before it reads anything at all.
    assert_eq!(h.wants(&mimes(&["text/plain", PASSWORD_HINT])), None);
    assert_eq!(
        h.wants(&mimes(&["image/png", "text/plain"])),
        Some("text/plain")
    );
    assert_eq!(h.wants(&mimes(&["image/png"])), Some("image/png"));
    assert_eq!(h.wants(&mimes(&["text/html"])), None);
}

/// Ruling P20: images share a 16 MB budget (each still at most 2 MB). A
/// new image that would go over it drops the oldest unpinned images; if it
/// still doesn't fit (pinned images fill it), it isn't kept. Text is not
/// counted. Images are never written to disk.
#[test]
fn image_budget_16mb_drops_oldest_unpinned_images() {
    assert_eq!(IMAGE_BUDGET, 16 * 1024 * 1024);
    let dir = scratch("budget");
    let path = dir.join("pins.json");
    let mut h = History::load(&path);
    let image_bytes = |h: &History| -> usize {
        h.items()
            .iter()
            .map(|i| match &*i.content {
                Content::Image { png, .. } => png.len(),
                Content::Text(_) => 0,
            })
            .sum()
    };
    let sizes = |h: &History| -> Vec<u32> {
        h.items()
            .iter()
            .filter_map(|i| match &*i.content {
                Content::Image { width, .. } => Some(*width),
                Content::Text(_) => None,
            })
            .collect()
    };
    let image =
        |h: &mut History, n: u32| h.offer(&mimes(&["image/png"]), |_| Some(png(n, 1, MAX_IMAGE)));
    assert!(copy(&mut h, "some text"));
    // Eight 2 MB images fill the budget exactly.
    for n in 1..=8 {
        assert!(image(&mut h, n));
    }
    assert_eq!(image_bytes(&h), IMAGE_BUDGET);
    // The oldest image is pinned: the next one drops the oldest unpinned.
    let oldest = h
        .items()
        .iter()
        .find(|i| matches!(&*i.content, Content::Image { width: 1, .. }))
        .unwrap()
        .id;
    h.pin(oldest, true).unwrap();
    assert!(image(&mut h, 9));
    assert_eq!(sizes(&h), [9, 8, 7, 6, 5, 4, 3, 1]);
    assert!(image_bytes(&h) <= IMAGE_BUDGET);
    // A smaller image makes room by dropping just enough.
    assert!(h.offer(&mimes(&["image/png"]), |_| Some(png(10, 1, 1000))));
    assert_eq!(sizes(&h), [10, 9, 8, 7, 6, 5, 4, 1]);
    assert!(image_bytes(&h) <= IMAGE_BUDGET);
    // Text is untouched by all of it.
    assert!(texts(&h).contains(&"some text".to_owned()));
    // Every image pinned and the budget full: a new image isn't kept, and
    // nothing pinned goes; text still is.
    let ids: Vec<u32> = h
        .items()
        .iter()
        .filter(|i| matches!(&*i.content, Content::Image { .. }))
        .map(|i| i.id)
        .collect();
    for id in ids {
        h.pin(id, true).unwrap();
    }
    // An unpinned image is not dropped for one that can't fit anyway.
    assert!(h.offer(&mimes(&["image/png"]), |_| Some(png(20, 1, 500))));
    let before = sizes(&h);
    assert!(!image(&mut h, 11), "pinned images leave no room");
    assert_eq!(sizes(&h), before, "nothing goes for it");
    assert!(copy(&mut h, "text still fits"));
    assert_eq!(texts(&h)[0], "text still fits");
    // Images never reach the pins file.
    let saved = fs::read(&path).unwrap();
    assert!(!saved.windows(4).any(|w| w == b"IHDR"));
    assert!(saved.len() < 1024);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cap_50_drops_oldest_unpinned() {
    assert_eq!(CAP, 50);
    let mut h = History::in_memory();
    for n in 1..=50 {
        assert!(copy(&mut h, &format!("item {n}")));
    }
    assert_eq!(h.items().len(), 50);
    // The oldest is pinned: it stays; the oldest unpinned one goes instead.
    let oldest = h.items().last().unwrap().id;
    h.pin(oldest, true).unwrap();
    assert!(copy(&mut h, "item 51"));
    let t = texts(&h);
    assert_eq!(t.len(), 50);
    assert_eq!(t[0], "item 51", "newest first");
    assert!(t.contains(&"item 1".to_owned()), "the pinned one stays");
    assert!(
        !t.contains(&"item 2".to_owned()),
        "the oldest unpinned one goes"
    );
    assert!(t.contains(&"item 3".to_owned()));
    // And again: item 3 goes next.
    assert!(copy(&mut h, "item 52"));
    let t = texts(&h);
    assert_eq!(t.len(), 50);
    assert!(!t.contains(&"item 3".to_owned()));
    assert!(t.contains(&"item 1".to_owned()));
}

#[test]
fn pins_survive_reload_unpinned_do_not() {
    let dir = scratch("reload");
    // The folder doesn't exist yet: it is made private (0700).
    let path = dir.join("share").join(PINS_FILE);
    assert_eq!(PINS_FILE, "pikko/clipboard/pins.json");
    let mut h = History::load(&path);
    assert!(h.items().is_empty());
    assert!(copy(&mut h, "keep me\nsecond line"));
    assert!(copy(&mut h, "just this once"));
    let keep = h.items()[1].id;
    h.pin(keep, true).unwrap();
    assert!(h.get(keep).unwrap().pinned);
    let mode = |p: &std::path::Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&path), 0o600, "the pins file is private");
    assert_eq!(mode(path.parent().unwrap()), 0o700, "its folder is private");
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("keep me"));
    assert!(
        !saved.contains("just this once"),
        "unpinned items stay in memory"
    );

    let again = History::load(&path);
    assert_eq!(texts(&again), ["keep me\nsecond line"]);
    assert!(again.items()[0].pinned);

    // Unpinned: gone from the file (and so from the next session).
    let mut again = again;
    let id = again.items()[0].id;
    again.pin(id, false).unwrap();
    assert!(!fs::read_to_string(&path).unwrap().contains("keep me"));
    assert!(History::load(&path).items().is_empty());

    // A pinned image is kept for this session only (pins are text).
    let mut h = History::load(&path);
    assert!(h.offer(&mimes(&["image/png"]), |_| Some(png(640, 480, 2000))));
    let img = h.items()[0].id;
    h.pin(img, true).unwrap();
    assert!(History::load(&path).items().is_empty());

    // A damaged file counts as no pins.
    fs::write(&path, "{not json").unwrap();
    assert!(History::load(&path).items().is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn text_and_images_within_their_limits() {
    let mut h = History::in_memory();
    assert_eq!(MAX_TEXT, 64 * 1024);
    assert_eq!(MAX_IMAGE, 2 * 1024 * 1024);
    assert!(!copy(&mut h, &"x".repeat(MAX_TEXT + 1)), "over 64 KB");
    assert!(copy(&mut h, &"y".repeat(MAX_TEXT)), "64 KB exactly");
    // Blank text and invalid UTF-8 aren't kept.
    assert!(!copy(&mut h, "  \n\t "));
    assert!(!h.offer(&mimes(&TEXT), |_| Some(vec![0xff, 0xfe, b'a'])));
    // The reader is asked for a text type first, and asked to read no more
    // than one byte over the limit.
    let asked = std::cell::RefCell::new(Vec::new());
    assert!(h.offer(
        &mimes(&["image/png", "text/html", "text/plain;charset=utf-8"]),
        |m| {
            asked.borrow_mut().push(m.to_owned());
            Some(b"caption".to_vec())
        }
    ));
    assert_eq!(*asked.borrow(), ["text/plain;charset=utf-8"]);
    assert_eq!(read_cap("text/plain"), MAX_TEXT + 1);
    assert_eq!(read_cap("image/png"), MAX_IMAGE + 1);
    // Images: PNG only, at most 2 MB, with its size read from the header.
    assert!(h.offer(&mimes(&["image/png"]), |_| Some(png(640, 480, 5000))));
    match &*h.items()[0].content {
        Content::Image { width, height, png } => {
            assert_eq!((*width, *height, png.len()), (640, 480, 5000));
        }
        other => panic!("{other:?}"),
    }
    assert!(!h.offer(&mimes(&["image/png"]), |_| Some(png(10, 10, MAX_IMAGE + 1))));
    assert!(!h.offer(&mimes(&["image/png"]), |_| Some(b"GIF89a....".to_vec())));
    // Nothing it can keep (no text, no PNG): nothing is read.
    assert!(!h.offer(&mimes(&["text/html", "image/jpeg"]), |_| panic!("read")));
    // A reader that fails keeps nothing.
    assert!(!h.offer(&mimes(&TEXT), |_| None));
}

#[test]
fn the_same_text_again_moves_to_the_top() {
    let mut h = History::in_memory();
    copy(&mut h, "a");
    copy(&mut h, "b");
    let a = h.items()[1].id;
    h.pin(a, true).unwrap();
    copy(&mut h, "a");
    assert_eq!(texts(&h), ["a", "b"]);
    // Same item: its id and pin stay.
    assert_eq!(h.items()[0].id, a);
    assert!(h.items()[0].pinned);
    // Copied back from the bar: to the top as well.
    let b = h.items()[1].id;
    assert!(h.promote(b).is_some());
    assert_eq!(texts(&h), ["b", "a"]);
    assert!(h.promote(999).is_none());
    assert_eq!(h.pin(999, true), Err(ClipError::Gone));
}

#[test]
fn matching_puts_pins_first_and_views_are_plain() {
    let mut h = History::in_memory();
    copy(&mut h, "Meeting at 10");
    copy(&mut h, "<b>bold</b>\u{202e}evil\nline two");
    copy(&mut h, "grocery list");
    let meeting = h.items()[2].id;
    h.pin(meeting, true).unwrap();
    let all: Vec<_> = matching(h.items(), "").iter().map(|i| i.id).collect();
    assert_eq!(all[0], meeting, "pinned first");
    assert_eq!(all.len(), 3);
    let found: Vec<_> = matching(h.items(), "MEET").iter().map(|i| i.id).collect();
    assert_eq!(found, [meeting]);
    assert!(matching(h.items(), "nothing like it").is_empty());

    let hostile = h
        .items()
        .iter()
        .find(|i| i.id != meeting && view(i).title.contains("bold"))
        .unwrap();
    let v = view(hostile);
    assert_eq!(v.kind, ClipKind::Text);
    // Shown as text: markup stays as characters, control and bidi go.
    assert_eq!(v.title, "<b>bold</b>evil");
    assert_eq!(v.body, "<b>bold</b>evil\nline two");
    assert_eq!(v.detail, "2 lines");
    assert!(!v.pinned);
    let v = view(&h.items()[0]);
    assert_eq!(v.detail, "12 characters");

    let mut h = History::in_memory();
    h.offer(&mimes(&["image/png"]), |_| Some(png(640, 480, 100)));
    let v = view(&h.items()[0]);
    assert_eq!(v.kind, ClipKind::Image);
    assert_eq!(
        (v.title.as_str(), v.detail.as_str(), v.body.as_str()),
        ("Image", "640 × 480", "")
    );
    // Images match no text.
    assert!(matching(h.items(), "image").is_empty());
}

/// Task 22 review I3: agentd usually makes `~/.local/share/pikko` first, at
/// 0755. The pins live in a folder of their own, `pikko/clipboard/`, made
/// 0700, and put back to 0700 if it was made wider.
#[test]
fn pins_folder_is_private_even_under_a_shared_parent() {
    let dir = scratch("shared-parent");
    let share = dir.join("share");
    let pikko = share.join("pikko");
    fs::create_dir_all(&pikko).unwrap();
    fs::set_permissions(&pikko, fs::Permissions::from_mode(0o755)).unwrap();
    let path = share.join(PINS_FILE);
    let mode = |p: &std::path::Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let mut h = History::load(&path);
    copy(&mut h, "keep");
    let id = h.items()[0].id;
    h.pin(id, true).unwrap();
    assert_eq!(mode(&path), 0o600);
    assert_eq!(
        mode(&pikko.join("clipboard")),
        0o700,
        "its own folder, private"
    );
    assert_eq!(mode(&pikko), 0o755, "the shared parent is left alone");
    // Its own folder made wider since: put back.
    fs::set_permissions(pikko.join("clipboard"), fs::Permissions::from_mode(0o755)).unwrap();
    h.pin(id, false).unwrap();
    assert_eq!(mode(&pikko.join("clipboard")), 0o700);
    assert_eq!(mode(&path), 0o600);
    let _ = fs::remove_dir_all(&dir);
}

/// Task 22 review minor: with every item pinned, a new one isn't kept, and
/// `offer` says so.
#[test]
fn with_50_pinned_a_new_item_is_not_kept() {
    let mut h = History::in_memory();
    for n in 1..=CAP {
        assert!(copy(&mut h, &format!("pin {n}")));
        let id = h.items()[0].id;
        h.pin(id, true).unwrap();
    }
    assert!(!copy(&mut h, "one too many"));
    assert_eq!(h.items().len(), CAP);
    assert!(!texts(&h).contains(&"one too many".to_owned()));
}

/// Task 22 review I2: pasting the shell's selection writes within a
/// deadline (a reader that never reads gives up its thread and its pipe
/// then), and only a few writers run at once; more are refused (their pipe
/// is closed at once: the paste gets nothing).
#[test]
fn paste_writers_give_up_at_the_deadline_and_are_capped() {
    use std::io::Read;
    use std::time::{Duration, Instant};
    let big = std::sync::Arc::new(Content::Image {
        png: png(10, 10, MAX_IMAGE),
        width: 10,
        height: 10,
    });
    // One write, the reader never reading: it ends at the deadline.
    let (_reader, writer) = std::io::pipe().unwrap();
    let t0 = Instant::now();
    let r = write_within(
        writer.into(),
        big.bytes_for("image/png").unwrap(),
        Duration::from_millis(300),
    );
    let took = t0.elapsed();
    assert!(
        r.is_err(),
        "a reader that never reads isn't written to in full"
    );
    assert!(
        took >= Duration::from_millis(300) && took < Duration::from_secs(2),
        "{took:?}"
    );

    // A reader that reads gets everything.
    let (mut reader, writer) = std::io::pipe().unwrap();
    let content = big.clone();
    let w = std::thread::spawn(move || {
        write_within(
            writer.into(),
            content.bytes_for("image/png").unwrap(),
            Duration::from_secs(5),
        )
    });
    let mut got = Vec::new();
    reader.read_to_end(&mut got).unwrap();
    assert!(w.join().unwrap().is_ok());
    assert_eq!(got.len(), MAX_IMAGE);

    // At most `max` at once; more are refused while they run.
    let pastes = Pastes::default();
    let mut readers = Vec::new();
    let mut started = Vec::new();
    for _ in 0..3 {
        let (r, w) = std::io::pipe().unwrap();
        readers.push(r);
        started.push(pastes.start(
            w.into(),
            big.clone(),
            "image/png",
            Duration::from_millis(400),
            2,
        ));
    }
    assert_eq!(started.iter().filter(|s| s.is_some()).count(), 2);
    assert!(started[2].is_none(), "the third is refused");
    assert_eq!(pastes.in_flight(), 2);
    // The refused one's pipe is closed: its reader sees the end at once.
    let mut rest = Vec::new();
    readers[2].read_to_end(&mut rest).unwrap();
    assert!(rest.is_empty());
    for h in started.into_iter().flatten() {
        assert!(h.join().unwrap().is_err(), "nobody read: given up");
    }
    assert_eq!(pastes.in_flight(), 0);
    // A type it isn't offered as: refused.
    let (_r, w) = std::io::pipe().unwrap();
    assert!(
        pastes
            .start(w.into(), big, "text/plain", Duration::from_millis(100), 2)
            .is_none()
    );
}

/// Task 22 review minors: at most two selections are read at once; a newer
/// one waits (replacing the one waiting) and starts when a read ends; the
/// newest selection wins over an older read that ends late, and an item
/// copied from the bar counts as the newest of all.
#[test]
fn two_reads_at_once_newest_wins_and_a_copy_counts_as_newest() {
    assert_eq!(MAX_READS, 2);
    let mut r: Reads<&str> = Reads::default();
    assert_eq!(r.selection("a"), Selection::Start(1, "a"));
    assert_eq!(r.selection("b"), Selection::Start(2, "b"));
    assert_eq!(r.selection("c"), Selection::Wait { dropped: None });
    assert_eq!(r.selection("d"), Selection::Wait { dropped: Some("c") });
    assert_eq!(r.in_flight(), 2);
    // b ends first: used, and the newest waiting one starts.
    let f = r.finished(2);
    assert!(f.use_it);
    assert_eq!(f.next, Some((3, "d")));
    // a ends late: older than b, dropped.
    let f = r.finished(1);
    assert!(!f.use_it);
    assert_eq!(f.next, None);
    // Copied from the bar meanwhile: d's read, still running, is older.
    assert_eq!(r.copied(), None);
    assert!(!r.finished(3).use_it);
    assert_eq!(r.in_flight(), 0);
    // After the copy, a new selection is read and used.
    assert_eq!(r.selection("e"), Selection::Start(4, "e"));
    assert!(r.finished(4).use_it);
    // A copy while one waits: the waiting one is dropped (handed back).
    assert!(matches!(r.selection("f"), Selection::Start(5, "f")));
    assert!(matches!(r.selection("g"), Selection::Start(6, "g")));
    assert_eq!(r.selection("h"), Selection::Wait { dropped: None });
    assert_eq!(r.copied(), Some("h"));
    let f = r.finished(5);
    assert!(!f.use_it);
    assert_eq!(f.next, None);
}

/// Task 22 review round 2: nothing planted in the pins' place is followed.
/// A `clipboard/` that is a symlink is refused: pins stay in memory, the
/// target gets nothing and its mode is left alone.
#[test]
fn a_symlinked_pins_folder_is_refused() {
    use std::os::unix::fs::symlink;
    let dir = scratch("symlink-dir");
    let share = dir.join("share");
    fs::create_dir_all(share.join("pikko")).unwrap();
    let target = dir.join("elsewhere");
    fs::create_dir_all(&target).unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).unwrap();
    symlink(&target, share.join("pikko/clipboard")).unwrap();
    let path = share.join(PINS_FILE);
    let mut h = History::load(&path);
    copy(&mut h, "secret pin");
    let id = h.items()[0].id;
    // Kept in memory; the page is told nothing (the shell logs words only).
    let _ = h.pin(id, true);
    assert!(h.get(id).unwrap().pinned);
    assert_eq!(
        fs::read_dir(&target).unwrap().count(),
        0,
        "nothing written through the link"
    );
    assert_eq!(
        fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o755
    );
    // A file in the folder's place: refused too.
    let other = dir.join("share2");
    fs::create_dir_all(other.join("pikko")).unwrap();
    fs::write(other.join("pikko/clipboard"), "not a folder").unwrap();
    let mut h = History::load(other.join(PINS_FILE));
    copy(&mut h, "x");
    let id = h.items()[0].id;
    let _ = h.pin(id, true);
    assert_eq!(
        fs::read_to_string(other.join("pikko/clipboard")).unwrap(),
        "not a folder"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// A symlink planted as the temporary file is never written through: the
/// file it points to stays as it was, and the pins are saved.
#[test]
fn a_symlinked_temp_file_is_not_written_through() {
    use std::os::unix::fs::symlink;
    let dir = scratch("symlink-tmp");
    let path = dir.join("share").join(PINS_FILE);
    let folder = path.parent().unwrap().to_path_buf();
    fs::create_dir_all(&folder).unwrap();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    let victim = dir.join("victim.txt");
    fs::write(&victim, "precious").unwrap();
    symlink(&victim, folder.join(".pins.json.tmp")).unwrap();
    let mut h = History::load(&path);
    copy(&mut h, "keep");
    let id = h.items()[0].id;
    h.pin(id, true).unwrap();
    assert_eq!(fs::read_to_string(&victim).unwrap(), "precious");
    assert!(fs::symlink_metadata(&path).unwrap().file_type().is_file());
    assert!(fs::read_to_string(&path).unwrap().contains("keep"));
    let _ = fs::remove_dir_all(&dir);
}

/// A `pins.json` that is a symlink is neither read nor followed.
#[test]
fn a_symlinked_pins_file_is_not_read() {
    use std::os::unix::fs::symlink;
    let dir = scratch("symlink-pins");
    let path = dir.join("share").join(PINS_FILE);
    let folder = path.parent().unwrap().to_path_buf();
    fs::create_dir_all(&folder).unwrap();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    let planted = dir.join("planted.json");
    fs::write(&planted, r#"{"pins":["planted text"]}"#).unwrap();
    symlink(&planted, &path).unwrap();
    let mut h = History::load(&path);
    assert!(h.items().is_empty(), "not read through the link");
    copy(&mut h, "mine");
    let id = h.items()[0].id;
    h.pin(id, true).unwrap();
    assert_eq!(
        fs::read_to_string(&planted).unwrap(),
        r#"{"pins":["planted text"]}"#
    );
    assert!(
        fs::symlink_metadata(&path).unwrap().file_type().is_file(),
        "replaced, not followed"
    );
    let _ = fs::remove_dir_all(&dir);
}

//! Zip files, most of them made to do harm: each row of the table in
//! docs/superpowers/specs/2026-12-17-files-zip-design.md has a test here with
//! a zip made for it.

mod zipmaker;

use std::io::{Cursor, Seek, SeekFrom};

use pikko_apps_core::zips::*;
use zipmaker::{Item, Maker, Sparse, UTF8};

fn look_at(zip: &Maker, stem: &str) -> Result<Plan, ZipError> {
    look(&mut Cursor::new(zip.bytes()), stem, &|| true)
}

fn plan(items: impl IntoIterator<Item = Item>) -> Plan {
    look_at(&Maker::of(items), "x").unwrap()
}

fn names(p: &Plan) -> Vec<String> {
    p.first_names(1000)
}

/// The name a file gets, seen beside another one at the top.
fn name_of(file: Item) -> String {
    let p = plan([file, Item::stored("other", b"")]);
    names(&p).into_iter().find(|n| n != "other").unwrap()
}

/// What a person reads when this zip is looked at.
fn refused(zip: &Maker) -> String {
    look_at(zip, "x").err().expect("refused").words().unwrap()
}

const CLIMBS: &str =
    "This zip tries to put files outside its own folder, so Plutos won't extract it.";
const TOO_MANY: &str = "This zip has too many files for Plutos to open.";
const TOO_DEEP: &str = "The folders in this zip go too deep for Plutos to open.";
const PASSWORD: &str = "This zip has a password. Plutos can't open those yet.";
const DAMAGED: &str = "This zip is damaged, so nothing was extracted.";
const PACKING: &str = "This zip is packed in a way Plutos can't open yet.";

// ------------------------------------------------------------ what is inside

#[test]
fn plain_zip() {
    let zip = Maker::of([
        Item::file("b/two.txt", b"two two"),
        Item::file("a/one.txt", b"one!"),
    ]);
    let p = look_at(&zip, "Goa trip").unwrap();
    assert_eq!((p.files(), p.folders(), p.size()), (2, 2, 11));
    assert_eq!(p.folder_name(), "Goa trip");
    assert_eq!(p.first_names(7), ["a/one.txt", "b/two.txt"]);
    assert_eq!(p.first_names(1), ["a/one.txt"]);
    assert_eq!(p.left_out(), None);
}

#[test]
fn names_come_in_the_order_people_count() {
    let p = plan(["img10.jpg", "img2.jpg", "IMG1.jpg"].map(|n| Item::stored(n, b"")));
    assert_eq!(names(&p), ["IMG1.jpg", "img2.jpg", "img10.jpg"]);
}

#[test]
fn one_folder_is_used_as_it_is() {
    for with_entry in [true, false] {
        let mut items = vec![
            Item::file("Trip/a.txt", b"a"),
            Item::file("Trip/day 1/b.txt", b"b"),
        ];
        if with_entry {
            items.insert(0, Item::folder("Trip/"));
        }
        let p = look_at(&Maker::of(items), "Goa trip").unwrap();
        assert_eq!(p.folder_name(), "Trip");
        assert_eq!((p.files(), p.folders()), (2, 1));
        assert_eq!(names(&p), ["a.txt", "day 1/b.txt"]);
    }
    // A second thing at the top, and the folder is one of two.
    let p = plan([Item::file("Trip/a.txt", b"a"), Item::file("b.txt", b"b")]);
    assert_eq!((p.folder_name(), p.folders()), ("x", 1));
}

#[test]
fn a_single_file_and_a_dot_folder_get_a_folder() {
    let one = [Item::file("note.txt", b"hi")];
    assert_eq!(plan(one.clone()).folder_name(), "x");
    assert_eq!(
        plan([Item::file(".config/autostart/a.desktop", b"hi")]).folder_name(),
        "x"
    );
    for (stem, want) in [(".profile", "profile"), ("...", "Archive"), ("", "Archive")] {
        let p = look_at(&Maker::of(one.clone()), stem).unwrap();
        assert_eq!(p.folder_name(), want, "{stem:?}");
    }
}

#[test]
fn the_name_without_zip() {
    assert_eq!(stem("Goa trip.zip"), "Goa trip");
    assert_eq!(stem("Goa trip.ZIP"), "Goa trip");
    assert_eq!(stem("v1.2.zip"), "v1.2");
    assert_eq!(stem("no ending"), "no ending");
    assert_eq!(stem(".zip"), "");
    assert_eq!(stem("é.zip"), "é");
}

#[test]
fn a_path_that_climbs_out_is_refused() {
    for bad in [
        "../x",
        "a/../../x",
        "a\\..\\x",
        "..",
        "a/..",
        "__MACOSX/../x",
        "/../x",
        "C:\\..\\x",
    ] {
        let zip = Maker::of([Item::file("fine.txt", b"a"), Item::file(bad, b"b")]);
        assert_eq!(refused(&zip), CLIMBS, "{bad}");
        // A link or a folder with such a name is no better.
        assert_eq!(refused(&Maker::of([Item::link(bad, "/etc")])), CLIMBS);
        assert_eq!(refused(&Maker::of([Item::folder(bad)])), CLIMBS);
    }
    // Two dots inside a name are only a name.
    assert_eq!(names(&plan([Item::file("a..b/..c", b"")])), ["..c"]);
}

#[test]
fn paths_from_the_root_are_ordinary() {
    let p = plan(
        [
            "/etc/passwd",
            "C:\\Users\\a.txt",
            "\\\\server\\b.txt",
            "./c//d.txt",
            "dir\\",
        ]
        .map(|n| Item::file(n, b"")),
    );
    assert_eq!(
        names(&p),
        ["c/d.txt", "etc/passwd", "server/b.txt", "Users/a.txt"]
    );
    assert_eq!(p.folders(), 5);
}

#[test]
fn links_and_devices_are_left_out() {
    let keep = Item::file("a.txt", b"a");
    let device = Item::stored("null", b"").mode(0o020666);
    let one = plan([keep.clone(), Item::link("l", "/etc/passwd")]);
    assert_eq!(one.files(), 1);
    assert_eq!(one.left_out().unwrap(), "1 link was left out.");
    let two = plan([keep.clone(), Item::link("l", "/"), Item::link("m", "..")]);
    assert_eq!(two.left_out().unwrap(), "2 links were left out.");
    let all = plan([
        keep.clone(),
        Item::link("l", "/"),
        Item::link("m", ".."),
        device.clone(),
    ]);
    assert_eq!(
        all.left_out().unwrap(),
        "2 links and 1 special file were left out."
    );
    for mode in [0o020666, 0o060666, 0o010666, 0o140666] {
        let p = plan([keep.clone(), Item::stored("s", b"").mode(mode)]);
        assert_eq!(p.left_out().unwrap(), "1 special file was left out.");
    }
    // Whatever system the entry says it came from.
    let sly = Item {
        system: 0,
        ..Item::link("l", "/etc/passwd")
    };
    assert_eq!(plan([keep, sly]).files(), 1);
}

#[test]
fn mac_notes_are_dropped() {
    let p = look_at(
        &Maker::of([
            Item::file("Trip/a.jpg", b"a"),
            Item::file("Trip/.DS_Store", b"notes"),
            Item::folder("__MACOSX/"),
            Item::file("__MACOSX/Trip/._a.jpg", b"notes"),
        ]),
        "x",
    )
    .unwrap();
    assert_eq!((p.files(), p.folder_name()), (1, "Trip"));
    assert_eq!(p.left_out(), None);
    // Deeper down it is someone's own folder.
    let p = plan([Item::file("a/__MACOSX/b", b"")]);
    assert_eq!(names(&p), ["__MACOSX/b"]);
}

#[test]
fn sizes_that_wrap_around_do_not() {
    let half = 1u64 << 63;
    let p = plan([
        Item::file("a", b"a").says(half),
        Item::file("b", b"b").says(half),
        Item::file("c", b"c"),
    ]);
    assert_eq!(p.size(), u64::MAX);
}

#[test]
fn too_many_files_is_refused() {
    let many = |n: usize| Maker::of((0..n).map(|i| Item::stored(format!("{i}"), b"")));
    assert_eq!(look_at(&many(100_000), "x").unwrap().files(), 100_000);
    assert_eq!(refused(&many(100_001)), TOO_MANY);
    // Folders that only appear in paths count too: 1,700 names make 103,700.
    let deep = "/d".repeat(59);
    let sneaky = Maker::of((0..1_700).map(|i| Item::stored(format!("{i}{deep}/f"), b"")));
    assert_eq!(refused(&sneaky), TOO_MANY);
}

#[test]
fn a_list_over_64_mb_is_refused_before_it_is_read() {
    let zip = |list: u64| {
        let end = Maker::default().end(0, list, 1_000);
        let len = list + end.len() as u64;
        let first = Item::stored("a", b"").entry(0);
        Sparse::new(len, vec![(0, first), (list, end)])
    };
    let mut too_long = zip(64_000_001);
    let e = look(&mut too_long, "x", &|| true).err().unwrap();
    assert_eq!(e.words().unwrap(), TOO_MANY);
    assert!(too_long.read.get() < 100_000, "{}", too_long.read.get());
    // One byte less is read (and is nonsense after its first entry).
    let e = look(&mut zip(64_000_000), "x", &|| true).err().unwrap();
    assert_eq!(e.words().unwrap(), DAMAGED);
}

#[test]
fn too_deep_is_refused() {
    let file = |folders: usize| Item::stored(format!("{}f", "d/".repeat(folders)), b"");
    assert_eq!(plan([file(64)]).files(), 1);
    assert_eq!(refused(&Maker::of([file(65)])), TOO_DEEP);
    let folder = |n: usize| Item::folder("d/".repeat(n));
    assert_eq!(plan([folder(64)]).files(), 0);
    assert_eq!(refused(&Maker::of([folder(65)])), TOO_DEEP);
    // Few folders with very long names: no program could open that path.
    let long = format!("{}/", "n".repeat(250)).repeat(20);
    assert_eq!(refused(&Maker::of([Item::stored(long + "f", b"")])), TOO_DEEP);
}

#[test]
fn a_password_is_said() {
    let a = Item::file("a.txt", b"a");
    let aes = Item {
        method: 99,
        ..a.clone()
    };
    for locked in [a.clone().flags(UTF8 | 1), a.clone().flags(UTF8 | (1 << 13)), aes] {
        let zip = Maker::of([Item::file("b.txt", b"b"), locked]);
        assert_eq!(refused(&zip), PASSWORD);
    }
}

#[test]
fn other_packing_is_said() {
    let a = Item::file("a.txt", b"a");
    for method in [1, 12, 14, 93, 95, 98] {
        let zip = Maker::of([Item {
            method,
            ..a.clone()
        }]);
        assert_eq!(refused(&zip), PACKING, "{method}");
    }
    let part_of_a_split_zip = Maker {
        disk: 1,
        ..Maker::of([a])
    };
    assert_eq!(refused(&part_of_a_split_zip), PACKING);
}

#[test]
fn damage_is_said() {
    let good = Maker::of([Item::file("a.txt", b"aaaa"), Item::file("b.txt", b"bbbb")]);
    let bytes = good.bytes();
    let of = |b: Vec<u8>| {
        look(&mut Cursor::new(b), "x", &|| true)
            .err()
            .expect("refused")
            .words()
            .unwrap()
    };
    assert_eq!(of(b"This is a letter, not a zip.".to_vec()), DAMAGED);
    assert_eq!(of(Vec::new()), DAMAGED);
    assert_eq!(of(bytes[..bytes.len() / 2].to_vec()), DAMAGED);
    assert_eq!(of(bytes[..bytes.len() - 1].to_vec()), DAMAGED);
    for (entries, list) in [(Some(3), None), (Some(1), None), (None, Some(90)), (None, Some(5_000))]
    {
        let zip = Maker {
            says_entries: entries,
            says_list_len: list,
            ..good.clone()
        };
        assert_eq!(refused(&zip), DAMAGED, "{entries:?} {list:?}");
    }
    // A file that lies in the list itself, or after the end.
    for at in [bytes.len() as u64 - 60, 1 << 40, u64::MAX] {
        let zip = Maker::of([Item {
            says_at: Some(at),
            ..Item::file("a.txt", b"aaaa")
        }]);
        assert_eq!(refused(&zip), DAMAGED, "{at}");
    }
    let too_long = Item {
        says_packed: 1 << 50,
        ..Item::file("a.txt", b"aaaa")
    };
    assert_eq!(refused(&Maker::of([too_long])), DAMAGED);
    // Bytes kept as they are have one size, not two.
    assert_eq!(
        refused(&Maker::of([Item::stored("a", b"aaaa").says(5)])),
        DAMAGED
    );
}

#[test]
fn a_big_file_with_the_wrong_name_costs_nothing() {
    let mut film = Sparse::new(50_000_000_000, vec![]);
    let e = look(&mut film, "film", &|| true).err().unwrap();
    assert_eq!(e.words().unwrap(), DAMAGED);
    assert!(film.read.get() <= 70_000, "{}", film.read.get());
}

#[test]
fn names_in_other_alphabets() {
    let tamil = "படங்கள்/கடற்கரை 🏖.txt";
    let file = |name: &[u8], flags: u16| Item::file(name, b"").flags(flags);
    assert_eq!(name_of(file(tamil.as_bytes(), UTF8)), tamil);
    // No flag, but it can only be UTF-8 (zips made on a Mac).
    assert_eq!(name_of(file(tamil.as_bytes(), 0)), tamil);
    // The old letters of DOS: 0x81 is ü, 0x9B is ¢, 0xE1 is ß.
    assert_eq!(name_of(file(b"M\x81nchen \x9b \xe1", 0)), "München ¢ ß");
    // The Unicode name field, when it belongs to this name.
    let plain = file(b"a\x81.txt", 0);
    assert_eq!(name_of(plain.clone().unicode_name(tamil, b"a\x81.txt")), tamil);
    assert_eq!(name_of(plain.unicode_name(tamil, b"other")), "aü.txt");
    // Said to be UTF-8 and isn't: the bad bytes are cleaned, not refused.
    assert_eq!(name_of(file(b"a\xff.txt", UTF8)), "a_.txt");
}

#[test]
fn names_are_cleaned() {
    let one = |n: &str| name_of(Item::file(n, b""));
    assert_eq!(one("a\u{202e}gpj.exe"), "a_gpj.exe");
    assert_eq!(one("a\n.txt"), "a_.txt");
    assert_eq!(one("a\0b"), "a_b");
    assert_eq!(one("a/.../b"), "a/___/b");
    let long = one(&format!("{}.jpeg", "n".repeat(300)));
    assert_eq!((long.len(), long.ends_with("n.jpeg")), (255, true));
    // Cut between letters, not inside one.
    let long = one(&format!("{}.txt", "த".repeat(100)));
    assert_eq!(long, format!("{}.txt", "த".repeat(83)));
}

#[test]
fn zips_over_four_gigabytes() {
    // A file at 5 GB that says it is 6 GB long, in a zip that is mostly holes.
    let at = 5_000_000_000;
    let film = Item {
        says_packed: 6_000_000_000,
        ..Item::stored("film.mp4", b"").says(6_000_000_000)
    };
    let small = Item::stored("a.txt", b"a");
    let list = [small.entry(0), film.entry(at)].concat();
    let list_at = at + 7_000_000_000;
    let maker = Maker {
        big: true,
        ..Maker::default()
    };
    let end = maker.end(list_at, list.len() as u64, 2);
    let len = list_at + (list.len() + end.len()) as u64;
    let mut zip = Sparse::new(
        len,
        vec![
            (0, small.head()),
            (at, film.head()),
            (list_at, list.clone()),
            (list_at + list.len() as u64, end),
        ],
    );
    let p = look(&mut zip, "x", &|| true).unwrap();
    assert_eq!((p.files(), p.size()), (2, 6_000_000_001));

    // More entries than the old end record can count: with the larger record,
    // and as old programs wrote it (the count starts again at 65,536).
    let many = Maker::of((0..70_000).map(|i| Item::stored(format!("{i}"), b"")));
    assert_eq!(look_at(&many, "x").unwrap().files(), 70_000);
    let many = Maker { big: true, ..many };
    assert_eq!(look_at(&many, "x").unwrap().files(), 70_000);
}

#[test]
fn data_before_the_zip_and_a_comment() {
    let items = [Item::file("a.txt", b"a")];
    let mut comment = b"see PK\x05\x06".to_vec();
    comment.extend([0u8; 30]);
    for big in [false, true] {
        let zip = Maker {
            before: vec![7; 1000],
            comment: comment.clone(),
            big,
            ..Maker::of(items.clone())
        };
        assert_eq!(names(&look_at(&zip, "x").unwrap()), ["a.txt"], "{big}");
    }
    // Something after it (a download that went on too long).
    let zip = Maker {
        after: vec![0; 40],
        ..Maker::of(items)
    };
    assert_eq!(names(&look_at(&zip, "x").unwrap()), ["a.txt"]);
}

#[test]
fn a_zip_of_nothing_says_so() {
    assert_eq!(refused(&Maker::default()), "This zip is empty.");
    assert_eq!(
        refused(&Maker::of([Item::link("a", "b"), Item::link("c", "d")])),
        "There is nothing to extract in this zip. 2 links were left out."
    );
    // Only folders is something.
    let p = plan([Item::folder("a/"), Item::folder("b/")]);
    assert_eq!((p.files(), p.folders()), (0, 2));
    assert_eq!(names(&p), ["a", "b"]);
}

#[test]
fn a_look_can_be_stopped() {
    let zip = Maker::of((0..5_000).map(|i| Item::stored(format!("{i}"), b"")));
    let asked = std::cell::Cell::new(0);
    let go_on = || {
        asked.set(asked.get() + 1);
        asked.get() < 3
    };
    let e = look(&mut Cursor::new(zip.bytes()), "x", &go_on).err().unwrap();
    assert!(matches!(e, ZipError::Stopped));
}

#[test]
fn a_disk_that_fails_is_not_a_damaged_zip() {
    struct Pulled(Cursor<Vec<u8>>);
    impl std::io::Read for Pulled {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("pulled out"))
        }
    }
    impl Seek for Pulled {
        fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
            self.0.seek(to)
        }
    }
    let zip = Maker::of([Item::file("a", b"a")]).bytes();
    let e = look(&mut Pulled(Cursor::new(zip)), "x", &|| true).err().unwrap();
    assert!(matches!(e, ZipError::Io(_)));
    assert_eq!(e.words(), None);
}

#[test]
fn size_words_are_short() {
    for (n, want) in [
        (0, "0 B"),
        (999, "999 B"),
        (1_000, "1 KB"),
        (1_234_567, "1.2 MB"),
        (2_000_000, "2 MB"),
        (486_000_000, "486 MB"),
        (999_999_999, "1 GB"),
        (1_500_000_000, "1.5 GB"),
        (40_000_000_000, "40 GB"),
        (u64::MAX, "18 EB"),
    ] {
        assert_eq!(size_words(n), want);
    }
}

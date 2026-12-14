//! Desktop icons (design 9.2.1): Home, Downloads, pinned files, Wallpaper,
//! Bin, then up to 24 entries of `~/Desktop` in name order. File names are
//! outside text: plain, never markup, bidi and control characters gone.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use pikko_bridge::Rect;
use pikko_shell_core::icons::{
    CANT_BIN, CELL_HEIGHT, CELL_WIDTH, EntryKind, MARGIN, MAX_DESKTOP, MAX_PINNED, Move,
    bin_confirm, bin_label, cell_origin, desktop_folder, grid, icon_label, input_rects, may_bin,
    pinned_files, read_desktop, step, trash_count,
};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pikko-icons-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn names(dir: &Path) -> Vec<String> {
    read_desktop(dir)
        .into_iter()
        .map(|e| e.file_name.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn at_most_24_desktop_entries_in_name_order() {
    let dir = scratch("thirty");
    for i in (1..=30).rev() {
        fs::write(dir.join(format!("file{i:02}.txt")), b"x").unwrap();
    }
    let shown = names(&dir);
    assert_eq!(shown.len(), MAX_DESKTOP);
    let want: Vec<String> = (1..=24).map(|i| format!("file{i:02}.txt")).collect();
    assert_eq!(shown, want);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn name_order_ignores_case_and_hidden_files_are_skipped() {
    let dir = scratch("order");
    for n in ["beta.txt", "Alpha.txt", "alpha2.txt", ".hidden", "Zed"] {
        fs::write(dir.join(n), b"").unwrap();
    }
    fs::create_dir(dir.join("Notes")).unwrap();
    assert_eq!(
        names(&dir),
        ["Alpha.txt", "alpha2.txt", "beta.txt", "Notes", "Zed"]
    );
    let kinds: Vec<EntryKind> = read_desktop(&dir).into_iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        [
            EntryKind::File,
            EntryKind::File,
            EntryKind::File,
            EntryKind::Folder,
            EntryKind::File
        ]
    );
    let _ = fs::remove_dir_all(&dir);
}

/// A link in the Desktop is listed as itself: what it points at (here a
/// folder outside the Desktop) is never looked at.
#[test]
fn a_symlink_is_never_followed_when_listing() {
    let dir = scratch("links");
    let outside = scratch("links-outside");
    fs::create_dir(outside.join("secret-folder")).unwrap();
    symlink(outside.join("secret-folder"), dir.join("shortcut")).unwrap();
    symlink(outside.join("missing"), dir.join("dangling")).unwrap();
    let entries = read_desktop(&dir);
    let got: Vec<(String, EntryKind)> = entries
        .iter()
        .map(|e| (e.file_name.to_string_lossy().into_owned(), e.kind))
        .collect();
    assert_eq!(
        got,
        [
            ("dangling".to_owned(), EntryKind::Link),
            ("shortcut".to_owned(), EntryKind::Link)
        ]
    );
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&outside);
}

#[test]
fn a_missing_desktop_lists_nothing() {
    assert!(read_desktop(Path::new("/nonexistent/pikko/Desktop")).is_empty());
}

#[test]
fn hostile_names_are_plain_text() {
    // Markup stays literal; the right-to-left override goes.
    assert_eq!(icon_label("<b>x</b>\u{202e}.txt"), "<b>x</b>.txt");
    assert_eq!(icon_label("tab\there\nnew"), "tabherenew");
    let long = "a".repeat(500);
    let label = icon_label(&long);
    assert!(label.ends_with('…'));
    assert!(label.chars().count() <= 64, "{}", label.chars().count());
    assert_eq!(
        bin_confirm("<i>report</i>\u{2066}.pdf"),
        "Move <i>report</i>.pdf to the Bin?"
    );
}

#[test]
fn the_bin_says_how_many_items_it_holds() {
    assert_eq!(bin_label(0), "Bin");
    assert_eq!(bin_label(1), "Bin (1)");
    assert_eq!(bin_label(12), "Bin (12)");
    let dir = scratch("trash");
    assert_eq!(trash_count(&dir.join("files")), 0, "no trash yet");
    fs::create_dir(dir.join("files")).unwrap();
    fs::write(dir.join("files/a.txt"), b"").unwrap();
    fs::create_dir(dir.join("files/folder")).unwrap();
    fs::write(dir.join("files/folder/inside.txt"), b"").unwrap();
    assert_eq!(trash_count(&dir.join("files")), 2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pinned_files_are_absolute_paths_without_repeats() {
    let values: Vec<String> = [
        "/home/u/Documents/plan.odt",
        "relative/file.txt",
        "",
        "/home/u/Documents/plan.odt",
        "/home/u/../etc/passwd",
        "file:///home/u/x.txt",
        "/home/u/Pictures/cat.png",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(
        pinned_files(&values),
        [
            PathBuf::from("/home/u/Documents/plan.odt"),
            PathBuf::from("/home/u/Pictures/cat.png")
        ]
    );
    let many: Vec<String> = (0..20).map(|i| format!("/home/u/f{i}")).collect();
    assert_eq!(pinned_files(&many).len(), MAX_PINNED);
}

#[test]
fn home_its_parents_and_the_fixed_folders_never_go_in_the_bin() {
    let home = Path::new("/home/u");
    let kept = [
        PathBuf::from("/home/u/Desktop"),
        PathBuf::from("/home/u/Downloads"),
    ];
    let trash = Path::new("/home/u/.local/share/Trash");
    let may = |p: &str| may_bin(Path::new(p), home, &kept, trash);
    assert_eq!(may("/home/u/Desktop/a.txt"), Ok(()));
    assert_eq!(may("/home/u/Downloads/setup.deb"), Ok(()));
    assert_eq!(may("/media/u/stick/a.txt"), Ok(()));
    for refused in [
        "/home/u",
        "/home/u/",
        "/home",
        "/",
        "/home/u/Desktop",
        "/home/u/Downloads/",
        "/home/u/.local/share/Trash",
        "/home/u/.local/share/Trash/files/old.txt",
        "relative.txt",
        "/home/u/Desktop/../../u",
    ] {
        assert_eq!(may(refused), Err(CANT_BIN), "{refused}");
    }
}

/// Icons fill columns top to bottom, left to right, below the menu bar and
/// above the dock; the input region is exactly the cells in use.
#[test]
fn icons_are_laid_out_in_columns_and_take_clicks_only_there() {
    // 900 px tall, 32 px menu bar, 96 px dock.
    let g = grid(29, 900, 32, 96);
    assert_eq!(
        g.rows,
        ((900 - 32 - 96 - 2 * MARGIN) / CELL_HEIGHT) as usize
    );
    assert_eq!(g.cols, 29_usize.div_ceil(g.rows));
    assert_eq!(cell_origin(0, g.rows, 32), (MARGIN, 32 + MARGIN));
    assert_eq!(
        cell_origin(1, g.rows, 32),
        (MARGIN, 32 + MARGIN + CELL_HEIGHT)
    );
    assert_eq!(
        cell_origin(g.rows, g.rows, 32),
        (MARGIN + CELL_WIDTH, 32 + MARGIN)
    );
    // One rectangle per column in use, each as tall as its icons: the
    // last column's empty cells let clicks through.
    let last = 29 - (g.cols - 1) * g.rows;
    let mut want: Vec<Rect> = (0..g.cols - 1)
        .map(|c| Rect {
            x: MARGIN + c as i32 * CELL_WIDTH,
            y: 32 + MARGIN,
            width: CELL_WIDTH as u32,
            height: (g.rows as i32 * CELL_HEIGHT) as u32,
        })
        .collect();
    want.push(Rect {
        x: MARGIN + (g.cols as i32 - 1) * CELL_WIDTH,
        y: 32 + MARGIN,
        width: CELL_WIDTH as u32,
        height: (last as i32 * CELL_HEIGHT) as u32,
    });
    assert!(last < g.rows, "the last column is short in this layout");
    assert_eq!(input_rects(29, g.rows, 32), want);
    // Fewer than a column: only as tall as the icons.
    assert_eq!(
        input_rects(3, g.rows, 32),
        vec![Rect {
            x: MARGIN,
            y: 32 + MARGIN,
            width: CELL_WIDTH as u32,
            height: (3 * CELL_HEIGHT) as u32,
        }]
    );
    assert_eq!(input_rects(0, g.rows, 32), Vec::<Rect>::new());
    // A tiny screen still has one row.
    assert_eq!(grid(5, 100, 32, 96).rows, 1);
}

#[test]
fn arrow_keys_move_through_the_columns() {
    // 10 icons, 4 rows: columns [0..4) [4..8) [8..10).
    let rows = 4;
    assert_eq!(step(0, 10, rows, Move::Down), 1);
    assert_eq!(step(3, 10, rows, Move::Down), 3, "bottom of the column");
    assert_eq!(step(9, 10, rows, Move::Down), 9, "the last icon");
    assert_eq!(step(1, 10, rows, Move::Up), 0);
    assert_eq!(step(0, 10, rows, Move::Up), 0);
    assert_eq!(step(1, 10, rows, Move::Right), 5);
    assert_eq!(step(5, 10, rows, Move::Right), 9);
    assert_eq!(step(7, 10, rows, Move::Right), 9, "short last column");
    assert_eq!(step(9, 10, rows, Move::Right), 9);
    assert_eq!(step(9, 10, rows, Move::Left), 5);
    assert_eq!(step(2, 10, rows, Move::Left), 2);
    assert_eq!(step(0, 0, rows, Move::Down), 0, "no icons");
}

/// A Desktop folder that is home (`~/Desktop` a link to `~`) or above it
/// lists nothing, and what it holds is judged where it really is: the
/// Downloads folder reached through it never goes in the Bin.
#[test]
fn a_desktop_that_is_home_lists_nothing_and_bins_nothing_kept() {
    let home = scratch("desktop-is-home");
    fs::create_dir_all(home.join("Downloads")).unwrap();
    fs::create_dir_all(home.join(".local/share/Trash/files")).unwrap();
    fs::write(home.join("notes.txt"), b"x").unwrap();
    symlink(&home, home.join("Desktop")).unwrap();
    let real = home.canonicalize().unwrap();

    assert_eq!(desktop_folder(&home.join("Desktop"), &home), None);
    assert_eq!(desktop_folder(&home, &home), None);
    assert_eq!(desktop_folder(home.parent().unwrap(), &home), None);
    assert_eq!(desktop_folder(Path::new("/"), &home), None);
    fs::create_dir_all(home.join("Real Desktop")).unwrap();
    assert_eq!(
        desktop_folder(&home.join("Real Desktop"), &home),
        Some(real.join("Real Desktop"))
    );
    // Missing: nothing to list.
    assert_eq!(desktop_folder(&home.join("Gone"), &home), None);

    let kept = [home.join("Desktop"), home.join("Downloads")];
    let trash = home.join(".local/share/Trash");
    let may = |p: PathBuf| may_bin(&p, &home, &kept, &trash);
    assert_eq!(may(home.join("Desktop/Downloads")), Err(CANT_BIN));
    assert_eq!(may(home.join("Desktop/Desktop/Downloads")), Err(CANT_BIN));
    assert_eq!(may(home.join("Desktop")), Err(CANT_BIN));
    assert_eq!(
        may(home.join("Desktop/.local/share/Trash/files/x")),
        Err(CANT_BIN)
    );
    assert_eq!(may(home.join("Desktop/.local/share/Trash")), Err(CANT_BIN));
    assert_eq!(may(home.join("Downloads/setup.deb")), Ok(()));
    assert_eq!(may(home.join("Desktop/notes.txt")), Ok(()));
    let _ = fs::remove_dir_all(&home);
}

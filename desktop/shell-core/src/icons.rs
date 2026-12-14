//! Desktop icons (design 9.2.1), the parts that need no GTK: which
//! entries of `~/Desktop` show, their labels, where each icon sits, how
//! the arrow keys move between them, what may go in the Bin and how many
//! items the Bin holds.
//!
//! - The icons are, in order: Home, Downloads, the pinned files
//!   (`pinned-files`), Wallpaper, Bin, then at most [`MAX_DESKTOP`]
//!   entries of `~/Desktop` in name order (the rest aren't shown).
//! - Listing never follows a symbolic link: a link is shown as itself and
//!   what it points at is never looked at ([`read_desktop`]).
//! - File names are outside text: labels are plain text ([`icon_label`]),
//!   with bidi and control characters gone, cut with "…" when long.

use std::cmp::Ordering;
use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};

use pikko_bridge::Rect;

use crate::menubar::plain_text;

/// At most this many entries of `~/Desktop` show.
pub const MAX_DESKTOP: usize = 24;
/// At most this many pinned files show.
pub const MAX_PINNED: usize = 8;
/// A label's length in characters (the icon cuts it further on screen).
pub const MAX_LABEL: usize = 64;
/// A file name's length in the Bin question.
pub const MAX_CONFIRM_NAME: usize = 48;
/// One icon's cell, in logical pixels.
pub const CELL_WIDTH: i32 = 96;
pub const CELL_HEIGHT: i32 = 104;
/// The space between the icons and the screen's free area.
pub const MARGIN: i32 = 16;
/// Refused for home, anything above it, the folders the icons stand for,
/// and the Bin itself.
pub const CANT_BIN: &str = "That can't go in the Bin.";

/// What a `~/Desktop` entry is, as listed (a link is never followed).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryKind {
    File,
    Folder,
    Link,
}

/// One entry of `~/Desktop`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopEntry {
    pub file_name: OsString,
    pub kind: EntryKind,
}

impl DesktopEntry {
    /// The label under its icon.
    pub fn label(&self) -> String {
        icon_label(&self.file_name.to_string_lossy())
    }
}

/// The entries of `dir` that show: no hidden ones (a leading "."), only
/// files, folders and links (not sockets or devices), in name order, at
/// most [`MAX_DESKTOP`]. Each entry's kind comes from the directory
/// listing itself (`lstat` where the file system doesn't say): a link is
/// never followed. A folder that can't be read lists nothing.
pub fn read_desktop(dir: &Path) -> Vec<DesktopEntry> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<DesktopEntry> = Vec::new();
    for entry in read.flatten() {
        let file_name = entry.file_name();
        if file_name.as_encoded_bytes().first() == Some(&b'.') {
            continue;
        }
        // `DirEntry::file_type` does not follow links.
        let Ok(t) = entry.file_type() else { continue };
        let kind = if t.is_symlink() {
            EntryKind::Link
        } else if t.is_dir() {
            EntryKind::Folder
        } else if t.is_file() {
            EntryKind::File
        } else {
            continue;
        };
        out.push(DesktopEntry { file_name, kind });
        // Keep only the first MAX_DESKTOP so far: a huge folder costs
        // little memory.
        if out.len() > MAX_DESKTOP * 4 {
            out.sort_by(|a, b| name_order(&a.file_name, &b.file_name));
            out.truncate(MAX_DESKTOP);
        }
    }
    out.sort_by(|a, b| name_order(&a.file_name, &b.file_name));
    out.truncate(MAX_DESKTOP);
    out
}

/// The Desktop folder the icons list: `dir` with every link in it
/// followed, unless that is home or a folder above home (a `~/Desktop`
/// linked to `~` would show home's own folders as desktop entries, and
/// Delete would bin them). `None` then, and when `dir` can't be resolved
/// (missing): nothing is listed.
pub fn desktop_folder(dir: &Path, home: &Path) -> Option<PathBuf> {
    let real = dir.canonicalize().ok()?;
    let home = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    (!home.starts_with(&real)).then_some(real)
}

/// Name order: letters without regard to case, then the exact bytes.
pub fn name_order(a: &OsStr, b: &OsStr) -> Ordering {
    let (la, lb) = (
        a.to_string_lossy().to_lowercase(),
        b.to_string_lossy().to_lowercase(),
    );
    la.cmp(&lb)
        .then_with(|| a.as_encoded_bytes().cmp(b.as_encoded_bytes()))
}

/// A file name as its icon's label: plain text (see the module notes).
pub fn icon_label(name: &str) -> String {
    plain_text(name, MAX_LABEL)
}

/// The Bin's label: "Bin", or "Bin (n)" while it holds n items.
pub fn bin_label(count: u64) -> String {
    if count == 0 {
        "Bin".to_owned()
    } else {
        format!("Bin ({count})")
    }
}

/// The one question Delete asks.
pub fn bin_confirm(name: &str) -> String {
    format!("Move {} to the Bin?", plain_text(name, MAX_CONFIRM_NAME))
}

/// How many items the trash's `files` folder holds: its entries, counted
/// by name only (nothing is opened or read). None yet: 0.
pub fn trash_count(files_dir: &Path) -> u64 {
    std::fs::read_dir(files_dir)
        .map(|r| r.flatten().count() as u64)
        .unwrap_or(0)
}

/// The `pinned-files` setting as paths: absolute paths only (no `..`),
/// each once, at most [`MAX_PINNED`]. Anything else is skipped.
pub fn pinned_files(values: &[String]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for v in values {
        let p = Path::new(v);
        if !p.is_absolute() || !plain_path(p) || v.contains('\0') {
            continue;
        }
        let p = p.components().collect::<PathBuf>();
        if !out.contains(&p) {
            out.push(p);
        }
        if out.len() == MAX_PINNED {
            break;
        }
    }
    out
}

/// No `.` or `..` in it.
fn plain_path(p: &Path) -> bool {
    p.components()
        .all(|c| matches!(c, Component::RootDir | Component::Normal(_)))
}

/// Whether `path` may go in the Bin: an absolute, plain path that isn't
/// `home` or above it, nor one of `kept` (the folders the icons stand
/// for), nor the trash or anything in it. Each check is made on the path
/// as given and again on where it really is (the links in its folder,
/// and in `home`, `kept` and `trash`, followed; never its own last part,
/// since a link goes in the Bin as itself): `~/Desktop/Downloads` with
/// `~/Desktop` linked to `~` is the Downloads folder.
pub fn may_bin(
    path: &Path,
    home: &Path,
    kept: &[PathBuf],
    trash: &Path,
) -> Result<(), &'static str> {
    if !path.is_absolute() || !plain_path(path) {
        return Err(CANT_BIN);
    }
    let refused = |p: &Path, home: &Path, kept: &[PathBuf], trash: &Path| {
        home.starts_with(p) || kept.iter().any(|k| p == k.as_path()) || p.starts_with(trash)
    };
    if refused(path, home, kept, trash) {
        return Err(CANT_BIN);
    }
    let real_kept: Vec<PathBuf> = kept.iter().map(|k| resolved(k)).collect();
    let all_kept: Vec<PathBuf> = kept.iter().cloned().chain(real_kept).collect();
    let (real_home, real_trash) = (resolved(home), resolved(trash));
    let real = resolved_parent(path);
    for p in [path, real.as_path()] {
        for (h, t) in [(home, trash), (real_home.as_path(), real_trash.as_path())] {
            if refused(p, h, &all_kept, t) {
                return Err(CANT_BIN);
            }
        }
    }
    Ok(())
}

/// `p` with every link followed, else `p` as it is (missing).
fn resolved(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

/// `p`'s folder with every link followed, then its own last part as it is
/// (not followed). `p` as it is when its folder can't be resolved.
fn resolved_parent(p: &Path) -> PathBuf {
    match (p.parent(), p.file_name()) {
        (Some(dir), Some(name)) => dir
            .canonicalize()
            .map(|d| d.join(name))
            .unwrap_or_else(|_| p.to_path_buf()),
        _ => p.to_path_buf(),
    }
}

/// The icons' grid: `rows` icons a column, `cols` columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grid {
    pub rows: usize,
    pub cols: usize,
}

/// The grid for `n` icons on a screen `height` logical pixels tall, whose
/// top `top` pixels (the menu bar) and bottom `bottom` pixels (the dock)
/// are taken. At least one row.
pub fn grid(n: usize, height: i32, top: i32, bottom: i32) -> Grid {
    let free = height - top - bottom - 2 * MARGIN;
    let rows = usize::try_from(free / CELL_HEIGHT).unwrap_or(0).max(1);
    Grid {
        rows,
        cols: n.div_ceil(rows),
    }
}

/// Where icon `i` sits (its cell's top left corner), filling columns top
/// to bottom, left to right.
pub fn cell_origin(i: usize, rows: usize, top: i32) -> (i32, i32) {
    let rows = rows.max(1);
    let col = i32::try_from(i / rows).unwrap_or(i32::MAX / CELL_WIDTH);
    let row = i32::try_from(i % rows).unwrap_or(0);
    (MARGIN + col * CELL_WIDTH, top + MARGIN + row * CELL_HEIGHT)
}

/// The cells `n` icons use: one rectangle per column in use, each as tall
/// as its icons (the last column may be short). That is where the desktop
/// takes clicks; everywhere else they go through. Empty without icons.
pub fn input_rects(n: usize, rows: usize, top: i32) -> Vec<Rect> {
    let rows = rows.max(1);
    let (Ok(cell_w), Ok(cell_h)) = (u32::try_from(CELL_WIDTH), u32::try_from(CELL_HEIGHT)) else {
        return Vec::new();
    };
    (0..n.div_ceil(rows))
        .map_while(|col| {
            let in_col = u32::try_from((n - col * rows).min(rows)).ok()?;
            let x = MARGIN.checked_add(i32::try_from(col).ok()?.checked_mul(CELL_WIDTH)?)?;
            Some(Rect {
                x,
                y: top + MARGIN,
                width: cell_w,
                height: in_col * cell_h,
            })
        })
        .collect()
}

/// An arrow key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Up,
    Down,
    Left,
    Right,
}

/// The icon an arrow key moves to from icon `i` of `n`, `rows` a column.
/// At an edge it stays; Right from a column longer than the last one goes
/// to the last icon.
pub fn step(i: usize, n: usize, rows: usize, m: Move) -> usize {
    if n == 0 {
        return 0;
    }
    let rows = rows.max(1);
    let i = i.min(n - 1);
    let (col, row) = (i / rows, i % rows);
    match m {
        Move::Down if row + 1 < rows && i + 1 < n => i + 1,
        Move::Up if row > 0 => i - 1,
        Move::Right if i + rows < n => i + rows,
        Move::Right if (col + 1) * rows < n => n - 1,
        Move::Left if col > 0 => i - rows,
        _ => i,
    }
}

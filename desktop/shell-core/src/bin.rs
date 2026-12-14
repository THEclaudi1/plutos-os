//! The Bin (design 9.2.2), the parts that need no GTK: the user's trash
//! folders, their `.trashinfo` files, the 30-day rule, Restore, Empty and
//! "Moved by Pikko".
//!
//! This module deletes files for good, so it is strict:
//! - **Only the user's own trash folders** ([`trash_dirs`]): the home trash
//!   and mounted drives' `.Trash-$UID`, each a real folder (not a link)
//!   owned by this user. Every folder is opened again by descriptor with
//!   `O_NOFOLLOW` and its owner checked before anything in it is touched.
//! - **Nothing outside a trash `files` folder is deleted** (apart from the
//!   item's own `.trashinfo`), and no link is ever followed: a link is
//!   removed as itself, a folder is emptied by descriptor
//!   ([`remove`]).
//! - **Nothing on another drive or mount** is deleted: a folder holding a
//!   mount point (another device, or a bind mount of the same one: the
//!   mount ids differ) isn't removed at all.
//! - **An item and its `.trashinfo` go together, or not at all.** The item
//!   is checked first (depth, devices, folders it may empty), then a
//!   journal entry is written in Pikko's own state folder ([`Journal`],
//!   through the private-file writer), then the item is renamed aside
//!   inside `files` under a name with a random nonce, emptied, and only
//!   then its `.trashinfo` removed. A removal that fails puts the item
//!   back under its name, with its `.trashinfo`, and says so. A pass cut
//!   short is finished from the journal by the next one ([`purge`]).
//!   Pikko cleans up only names its journal lists: anything else in
//!   `files`, whatever its name, is a user's item.
//! - **The clock must be trusted** ([`clock_trusted`]) before Pikko's first
//!   start is written or a purge runs: systemd says it is synchronised, or
//!   it reads at least [`TIME_FLOOR_UNIX`].
//! - **The 30-day rule only for Pikko's era** ([`expired`]): an item goes
//!   when it was binned at or after Pikko first started
//!   ([`first_start`]) and more than [`KEEP_DAYS`] days ago. An item
//!   binned before, one whose `.trashinfo` can't be read, or whose date
//!   is missing or unreadable, never goes. Nothing goes while the clock
//!   says it is before Pikko first started, and an item dated in the
//!   future never goes: the clock may be wrong.
//! - **Restore** ([`restore`]) puts an item back at its `.trashinfo`
//!   path, never over something already there, never into a folder that
//!   is gone (it isn't made again), never through a link to somewhere
//!   outside home.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{Local, NaiveDateTime, TimeZone};
use pikko_bridge::{BinItem, MovedItem};
use pikko_ipc::{ChangeKind, HistoryItem};
use rustix::fs::{
    Access, AtFlags, Dir, FileType, Mode, OFlags, RenameFlags, Stat, accessat, fchmod, fstat,
    openat, renameat_with, statat, unlinkat,
};
use rustix::io::Errno;

use crate::clip::{my_uid, read_capped, write_private};
use crate::menubar::plain_text;

/// One day, in seconds.
pub const DAY: u64 = 86_400;
/// An item binned since Pikko first started goes this many days later.
pub const KEEP_DAYS: u64 = 30;
/// "Moved by Pikko" lists changes this many days old at most (agentd's
/// undo works for 7 days).
pub const MOVED_DAYS: u64 = 7;
/// When Pikko first started, under `$XDG_STATE_HOME`.
pub const FIRST_START_FILE: &str = "pikko/first-start";
/// An item being removed is renamed aside inside `files` to this prefix
/// and a random nonce (32 hex digits); only names in the [`Journal`] are
/// ever cleaned up as Pikko's own.
pub const STAGED_PREFIX: &str = ".pikko-rm-";
/// Pikko's journal of items being removed, under `$XDG_STATE_HOME`.
pub const JOURNAL_FILE: &str = "pikko/bin-journal";
/// The earliest time a Pikko clock can read (ruling P29): no Pikko build
/// is older (2026-10-01 00:00 UTC, set when the build is made). A clock
/// before it isn't trusted unless systemd says it is synchronised, and a
/// first start before it is corrupt.
pub const TIME_FLOOR_UNIX: u64 = 1_790_812_800;
/// systemd-timesyncd's mark that the clock is synchronised.
pub const TIME_SYNCED_FILE: &str = "/run/systemd/timesync/synchronized";
/// The longest journal read.
const MAX_JOURNAL: usize = 1024 * 1024;
/// The longest `.trashinfo` read.
pub const MAX_INFO: usize = 16 * 1024;
/// A file name's length in the Bin window.
pub const MAX_NAME: usize = 96;
/// A folder's length in the Bin window.
pub const MAX_PLACE: usize = 96;
/// A change's summary in "Moved by Pikko".
pub const MAX_SUMMARY: usize = 160;
/// Folders deeper than this inside one item aren't emptied (the item stays).
const MAX_DEPTH: usize = 128;

/// Restore found something at the item's old place.
pub const ALREADY_THERE: &str = "Something with that name is already there.";
/// Restore found the item's old folder gone (it isn't made again).
pub const FOLDER_GONE: &str = "The folder it came from isn't there any more.";
/// The item's `.trashinfo` is missing or can't be read.
pub const NO_ORIGIN: &str = "Plutos doesn't know where that came from.";
/// Anything else that keeps an item from going back (a link out of home,
/// another drive, a folder that can't be written).
pub const CANT_RESTORE: &str = "Plutos couldn't put that back.";
/// The item is no longer in the Bin.
pub const NOT_IN_BIN: &str = "That isn't in the Bin any more.";

// ------------------------------------------------------- first start

/// Whether the clock may be trusted: systemd says it is synchronised
/// (`synced`, from [`TIME_SYNCED_FILE`]), or it reads at least
/// [`TIME_FLOOR_UNIX`]. Until then nothing is written and nothing purged.
pub fn clock_trusted(now: SystemTime, synced: bool) -> bool {
    synced
        || now
            .duration_since(UNIX_EPOCH)
            .is_ok_and(|d| d.as_secs() >= TIME_FLOOR_UNIX)
}

/// When Pikko first started: read from `state_dir/`[`FIRST_START_FILE`].
/// A file that is missing or corrupt (not a number, before
/// [`TIME_FLOOR_UNIX`], or past what a time can hold) is written as
/// `now` through the private-file writer (fd-based, `O_NOFOLLOW`, a
/// temporary file renamed over), which is safe: items binned before then
/// never go. But only while the clock is trusted ([`clock_trusted`]):
/// otherwise `None`, nothing is written, and nothing is purged. If it
/// can't be written, `now` is still the answer (the next pass tries again).
pub fn first_start(state_dir: &Path, now: SystemTime, synced: bool) -> Option<SystemTime> {
    let path = state_dir.join(FIRST_START_FILE);
    let read = read_capped(&path, 64, false)
        .and_then(|b| String::from_utf8(b).ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|secs| *secs >= TIME_FLOOR_UNIX)
        .and_then(|secs| UNIX_EPOCH.checked_add(Duration::from_secs(secs)));
    if read.is_some() {
        return read;
    }
    if !clock_trusted(now, synced) {
        return None;
    }
    let secs = now.duration_since(UNIX_EPOCH).ok()?.as_secs();
    let _ = write_private(&path, format!("{secs}\n").as_bytes(), false);
    UNIX_EPOCH.checked_add(Duration::from_secs(secs))
}

// ------------------------------------------------------- .trashinfo

/// What an item's `.trashinfo` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashInfo {
    /// Where the item was (absolute; a drive's relative path is taken
    /// from the drive's top).
    pub path: PathBuf,
    /// When it was binned; `None` when the date is missing or unreadable
    /// (the item then never goes).
    pub deleted_at: Option<SystemTime>,
}

impl TrashInfo {
    /// Reads a `.trashinfo` strictly: a `[Trash Info]` group with a
    /// `Path` (percent-encoded) that is absolute, or relative to `topdir`
    /// for a drive's trash, with no `.` or `..` and no NUL. `None`
    /// otherwise. The date is the user's local time, `YYYY-MM-DDThh:mm:ss`.
    pub fn parse(text: &str, topdir: Option<&Path>) -> Option<TrashInfo> {
        let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
        if lines.next()? != "[Trash Info]" {
            return None;
        }
        let (mut path, mut date) = (None, None);
        for l in lines {
            if l.starts_with('[') {
                break;
            }
            if let Some(v) = l.strip_prefix("Path=") {
                path.get_or_insert(v);
            } else if let Some(v) = l.strip_prefix("DeletionDate=") {
                date.get_or_insert(v);
            }
        }
        let raw = percent_decode(path?)?;
        if raw.contains(&0) {
            return None;
        }
        let p = PathBuf::from(OsStr::from_bytes(&raw));
        let p = if p.is_absolute() { p } else { topdir?.join(p) };
        let plain = p
            .components()
            .all(|c| matches!(c, Component::RootDir | Component::Normal(_)));
        if !plain || p.file_name().is_none() {
            return None;
        }
        Some(TrashInfo {
            path: p,
            deleted_at: date.and_then(parse_date),
        })
    }
}

fn percent_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    Some(out)
}

/// A `DeletionDate` in local time. A time that doesn't exist locally (a
/// clock change skipped it) has no date; one that exists twice takes the
/// later, so an item never goes early.
fn parse_date(s: &str) -> Option<SystemTime> {
    let naive = NaiveDateTime::parse_from_str(s.trim(), "%Y-%m-%dT%H:%M:%S").ok()?;
    let local = Local.from_local_datetime(&naive).latest()?;
    let secs = u64::try_from(local.timestamp()).ok()?;
    Some(UNIX_EPOCH + Duration::from_secs(secs))
}

/// `t` as a `DeletionDate` (local time), as GIO writes it.
pub fn deletion_date(t: SystemTime) -> String {
    let secs = t
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Local
        .timestamp_opt(i64::try_from(secs).unwrap_or(0), 0)
        .single()
        .map(|d| d.format("%Y-%m-%dT%H:%M:%S").to_string())
        .unwrap_or_default()
}

// ------------------------------------------------------- the rule

/// Whether the item `info` describes goes now: binned at or after Pikko
/// first started, and more than [`KEEP_DAYS`] days ago. Never when the
/// date is missing, when `now` is before `first_start` or before the
/// item's date (the clock may be wrong).
pub fn expired(info: &TrashInfo, first_start: SystemTime, now: SystemTime) -> bool {
    let Some(deleted) = info.deleted_at else {
        return false;
    };
    if now < first_start || deleted < first_start {
        return false;
    }
    now.duration_since(deleted)
        .is_ok_and(|age| age > Duration::from_secs(KEEP_DAYS * DAY))
}

/// The days left before an item binned at `deleted` goes, at most
/// [`KEEP_DAYS`] (an item dated in the future reads 30). `None` for an
/// item that never goes (binned before Pikko first started, or no date)
/// and while purging is held (`first_start` unknown, or the clock reads
/// before it).
pub fn goes_in_days(
    deleted: Option<SystemTime>,
    first_start: Option<SystemTime>,
    now: SystemTime,
) -> Option<u32> {
    let (deleted, first_start) = (deleted?, first_start?);
    if deleted < first_start || now < first_start {
        return None;
    }
    let goes = deleted.checked_add(Duration::from_secs(KEEP_DAYS * DAY))?;
    let left = goes.duration_since(now).map(|d| d.as_secs()).unwrap_or(0);
    u32::try_from(left.div_ceil(DAY).min(KEEP_DAYS)).ok()
}

// ------------------------------------------------------- Moved by Pikko

/// "Moved by Pikko": agentd's changes to files that can still be undone
/// (Files kind, undoable, with an id), younger than [`MOVED_DAYS`] days,
/// newest first. The summary is agentd's text, made plain and short.
pub fn moved_by_pikko(history: &[HistoryItem], now_unix: u64) -> Vec<MovedItem> {
    let mut out: Vec<(u64, MovedItem)> = history
        .iter()
        .filter(|h| h.kind == Some(ChangeKind::Files) && h.undoable)
        .filter(|h| h.at_unix.saturating_add(MOVED_DAYS * DAY) > now_unix)
        .filter_map(|h| {
            Some((
                h.at_unix,
                MovedItem {
                    change_id: h.change_id?,
                    summary: plain_text(&h.summary, MAX_SUMMARY),
                    when: days_ago(now_unix.saturating_sub(h.at_unix) / DAY),
                },
            ))
        })
        .collect();
    out.sort_by_key(|a| std::cmp::Reverse(a.0));
    out.into_iter().map(|(_, m)| m).collect()
}

fn days_ago(days: u64) -> String {
    match days {
        0 => "Today".to_owned(),
        1 => "Yesterday".to_owned(),
        n => format!("{n} days ago"),
    }
}

// ------------------------------------------------------- trash folders

/// One of the user's trash folders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashDir {
    /// The trash folder (`~/.local/share/Trash`, `/media/u/stick/.Trash-1000`).
    pub root: PathBuf,
    /// The drive's top for a drive's trash (its `.trashinfo` paths may be
    /// relative to it); `None` for the home trash.
    pub topdir: Option<PathBuf>,
    /// Whose it is.
    uid: u32,
}

/// The user's trash folders: `home_trash`, then `.Trash-$uid` at the top
/// of each of `mounts`, each only when it is a real folder (not a link)
/// owned by `uid`. Each appears once.
pub fn trash_dirs(home_trash: &Path, mounts: &[PathBuf], uid: u32) -> Vec<TrashDir> {
    let own =
        |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_dir() && m.uid() == uid);
    let mut out = Vec::new();
    if own(home_trash) {
        out.push(TrashDir {
            root: home_trash.to_path_buf(),
            topdir: None,
            uid,
        });
    }
    for m in mounts {
        let root = m.join(format!(".Trash-{uid}"));
        if own(&root) && !out.iter().any(|d: &TrashDir| d.root == root) {
            out.push(TrashDir {
                root,
                topdir: Some(m.clone()),
                uid,
            });
        }
    }
    out
}

/// [`trash_dirs`] for this process's user.
pub fn user_trash_dirs(home_trash: &Path, mounts: &[PathBuf]) -> Vec<TrashDir> {
    trash_dirs(home_trash, mounts, my_uid())
}

/// A trash folder opened for work: its `files` and `info` folders, each
/// opened by descriptor without following a link, owned by the user.
struct Opened {
    files: OwnedFd,
    info: OwnedFd,
}

fn open_own(dir: &OwnedFd, name: &str, uid: u32) -> io::Result<OwnedFd> {
    let fd = openat(
        dir,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    if fstat(&fd)?.st_uid != uid {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(fd)
}

impl TrashDir {
    fn open(&self) -> io::Result<Opened> {
        let root = rustix::fs::open(
            &self.root,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        if fstat(&root)?.st_uid != self.uid {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(Opened {
            files: open_own(&root, "files", self.uid)?,
            info: open_own(&root, "info", self.uid)?,
        })
    }
}

/// An item's own name in `files`: one plain name (no `/`, not `.` or `..`).
fn item_name(name: &OsStr) -> io::Result<&OsStr> {
    let b = name.as_bytes();
    if b.is_empty() || b == b"." || b == b".." || b.contains(&b'/') || b.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(name)
}

fn info_name(name: &OsStr) -> OsString {
    let mut n = name.to_os_string();
    n.push(".trashinfo");
    n
}

fn exists_at(dir: &OwnedFd, name: &OsStr) -> bool {
    statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).is_ok()
}

/// The text of `info/<name>.trashinfo`: a regular file (never through a
/// link) of at most [`MAX_INFO`] bytes, as UTF-8.
fn read_info(o: &Opened, name: &OsStr) -> Option<String> {
    let fd = openat(
        &o.info,
        info_name(name).as_os_str(),
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .ok()?;
    let st = fstat(&fd).ok()?;
    if FileType::from_raw_mode(st.st_mode) != FileType::RegularFile
        || u64::try_from(st.st_size).ok()? > MAX_INFO as u64
    {
        return None;
    }
    let mut out = Vec::new();
    fs::File::from(fd)
        .take(MAX_INFO as u64 + 1)
        .read_to_end(&mut out)
        .ok()?;
    String::from_utf8(out).ok()
}

/// Which very item a name held when it was looked at: its device, inode,
/// change time (seconds and nanoseconds) and size. Linux hands a freed
/// inode number straight to the next file, so the number alone can name a
/// newer item; with the change time and size, anything changed or new
/// since doesn't match, and is skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pin {
    dev: u64,
    ino: u64,
    ctime: i64,
    ctime_ns: i64,
    size: i64,
}

impl Pin {
    #[allow(clippy::unnecessary_cast, clippy::useless_conversion)]
    fn of(st: &Stat) -> Pin {
        Pin {
            dev: dev_of(st),
            ino: ino(st),
            ctime: st.st_ctime as i64,
            ctime_ns: st.st_ctime_nsec as i64,
            size: st.st_size as i64,
        }
    }
}

/// An inode number as u64 (`ino_t`'s width differs between targets).
#[allow(clippy::unnecessary_cast)]
fn ino(st: &rustix::fs::Stat) -> u64 {
    st.st_ino as u64
}

/// The names in a folder opened by descriptor (no `.` or `..`).
fn names(dir: &OwnedFd) -> io::Result<Vec<OsString>> {
    let mut out = Vec::new();
    for e in Dir::read_from(dir)? {
        let e = e?;
        let n = e.file_name().to_bytes();
        if n != b"." && n != b".." {
            out.push(OsStr::from_bytes(n).to_os_string());
        }
    }
    Ok(out)
}

// ------------------------------------------------------- listing

/// One item in the Bin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Which of the trash folders given it is in.
    pub dir: usize,
    /// Its name in that trash's `files` folder.
    pub name: OsString,
    /// Its `.trashinfo`, when that can be read.
    pub info: Option<TrashInfo>,
    /// Its inode.
    pub ino: u64,
    /// The very item, so Empty Bin deletes only the items it asked about.
    pub pin: Pin,
}

/// Every item in `dirs`: the names in each `files` folder with their
/// `.trashinfo`.
pub fn list(dirs: &[TrashDir]) -> Vec<Entry> {
    let mut out = Vec::new();
    for (i, d) in dirs.iter().enumerate() {
        let Ok(o) = d.open() else { continue };
        let Ok(all) = names(&o.files) else { continue };
        for name in all {
            let Ok(st) = statat(&o.files, name.as_os_str(), AtFlags::SYMLINK_NOFOLLOW) else {
                continue;
            };
            let info = read_info(&o, &name).and_then(|t| TrashInfo::parse(&t, d.topdir.as_deref()));
            out.push(Entry {
                dir: i,
                name,
                info,
                ino: ino(&st),
                pin: Pin::of(&st),
            });
        }
    }
    out
}

// ------------------------------------------------------- removing

/// One lock for every change this module makes to a trash folder or the
/// journal: the purge pass and Empty Bin run on different threads.
static WORK: Mutex<()> = Mutex::new(());

fn work() -> std::sync::MutexGuard<'static, ()> {
    WORK.lock().unwrap_or_else(|e| e.into_inner())
}

/// One entry as removal sees it: its `stat` (never through a link) and the
/// id of the mount it is on (`None` where the system has no mount ids).
struct Node {
    st: Stat,
    mnt: Option<u64>,
}

/// Where an item lives: its device and its mount. Two mounts of one
/// device (a bind mount) share `dev` but not `mnt`, so both are compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    dev: u64,
    mnt: Option<u64>,
}

impl Place {
    fn of(n: &Node) -> Place {
        Place {
            dev: dev_of(&n.st),
            mnt: n.mnt,
        }
    }
}

/// What removal does to the file system, so tests can make it fail or
/// report another device or mount.
trait Fsys {
    fn stat(&self, dir: &OwnedFd, name: &OsStr) -> io::Result<Node>;
    /// Where the folder `dir` itself is.
    fn here(&self, dir: &OwnedFd) -> io::Result<Place>;
    fn unlink(&self, dir: &OwnedFd, name: &OsStr, folder: bool) -> io::Result<()>;
}

/// The real file system.
struct Real;

impl Fsys for Real {
    fn stat(&self, dir: &OwnedFd, name: &OsStr) -> io::Result<Node> {
        let st = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
        let mnt = mount_id(dir, Some(name))?;
        Ok(Node { st, mnt })
    }

    fn here(&self, dir: &OwnedFd) -> io::Result<Place> {
        Ok(Place {
            dev: dev_of(&fstat(dir)?),
            mnt: mount_id(dir, None)?,
        })
    }

    fn unlink(&self, dir: &OwnedFd, name: &OsStr, folder: bool) -> io::Result<()> {
        let flags = if folder {
            AtFlags::REMOVEDIR
        } else {
            AtFlags::empty()
        };
        unlinkat(dir, name, flags).map_err(Into::into)
    }
}

/// The id of the mount `name` in `dir` is on (`dir` itself without a
/// name), never following a link: `statx`'s `STATX_MNT_ID`, or, on a
/// kernel without it, the `mnt_id` in `/proc/self/fdinfo` (the same ids
/// as `/proc/self/mountinfo`). On Linux an id that can't be read is an
/// error (nothing is removed); other systems have no bind mounts (`None`).
#[cfg(target_os = "linux")]
fn mount_id(dir: &OwnedFd, name: Option<&OsStr>) -> io::Result<Option<u64>> {
    use rustix::fs::{StatxFlags, statx};
    use std::os::fd::AsRawFd;
    let (path, flags) = match name {
        Some(n) => (n, AtFlags::SYMLINK_NOFOLLOW),
        None => (
            OsStr::new(""),
            AtFlags::SYMLINK_NOFOLLOW | AtFlags::EMPTY_PATH,
        ),
    };
    match statx(dir, path, flags, StatxFlags::MNT_ID) {
        Ok(x) if x.stx_mask & StatxFlags::MNT_ID.bits() != 0 => return Ok(Some(x.stx_mnt_id)),
        Ok(_) | Err(Errno::NOSYS | Errno::INVAL | Errno::PERM) => {}
        Err(e) => return Err(e.into()),
    }
    let opened;
    let fd = match name {
        Some(n) => {
            opened = openat(
                dir,
                n,
                OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )?;
            &opened
        }
        None => dir,
    };
    let text = fs::read_to_string(format!("/proc/self/fdinfo/{}", fd.as_raw_fd()))?;
    text.lines()
        .find_map(|l| l.strip_prefix("mnt_id:"))
        .and_then(|v| v.trim().parse().ok())
        .map(Some)
        .ok_or_else(|| io::Error::other("no mount id"))
}

#[cfg(not(target_os = "linux"))]
fn mount_id(_dir: &OwnedFd, _name: Option<&OsStr>) -> io::Result<Option<u64>> {
    Ok(None)
}

fn is_dir(st: &Stat) -> bool {
    FileType::from_raw_mode(st.st_mode) == FileType::Directory
}

/// `name` in `dir` as a folder, opened by descriptor (a link refused).
fn open_sub(dir: &OwnedFd, name: &OsStr) -> io::Result<OwnedFd> {
    openat(
        dir,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(Into::into)
}

/// Checks, before anything changes, that `name` in `dir` can be removed
/// whole: everything in it is at `place`, the same device and the same
/// mount (no mount point inside, not even a bind mount of the same drive),
/// no deeper than [`MAX_DEPTH`], and every folder in it is the user's
/// (made writable when removed) or writable already.
fn check_tree(
    fs: &dyn Fsys,
    dir: &OwnedFd,
    name: &OsStr,
    place: Place,
    uid: u32,
    depth: usize,
) -> io::Result<()> {
    let node = fs.stat(dir, name)?;
    if Place::of(&node) != place {
        return Err(io::Error::other("on another drive or mount"));
    }
    let st = node.st;
    if !is_dir(&st) {
        return Ok(());
    }
    if depth >= MAX_DEPTH {
        return Err(io::Error::other("too deep"));
    }
    let sub = open_sub(dir, name)?;
    if st.st_uid != uid
        && accessat(
            dir,
            name,
            Access::WRITE_OK | Access::EXEC_OK,
            AtFlags::empty(),
        )
        .is_err()
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    for child in names(&sub)? {
        check_tree(fs, &sub, &child, place, uid, depth + 1)?;
    }
    Ok(())
}

/// Removes `name` from `dir` (a folder opened by descriptor): a folder is
/// emptied first, by descriptor, its links removed as themselves and
/// never followed, nothing on another device or mount touched; a folder of the
/// user's that can't be written to is made writable first.
fn remove_tree(
    fs: &dyn Fsys,
    dir: &OwnedFd,
    name: &OsStr,
    place: Place,
    uid: u32,
    depth: usize,
) -> io::Result<()> {
    let node = fs.stat(dir, name)?;
    if Place::of(&node) != place {
        return Err(io::Error::other("on another drive or mount"));
    }
    let st = node.st;
    if !is_dir(&st) {
        return fs.unlink(dir, name, false);
    }
    if depth >= MAX_DEPTH {
        return Err(io::Error::other("too deep"));
    }
    // Swapped for a link meanwhile: O_NOFOLLOW refuses it.
    let sub = open_sub(dir, name)?;
    let sst = fstat(&sub)?;
    let mode = Mode::from_raw_mode(sst.st_mode);
    if sst.st_uid == uid && !mode.contains(Mode::RWXU) {
        fchmod(&sub, mode | Mode::RWXU)?;
    }
    for child in names(&sub)? {
        remove_tree(fs, &sub, &child, place, uid, depth + 1)?;
    }
    fs.unlink(dir, name, true)
}

#[allow(clippy::unnecessary_cast)]
fn dev_of(st: &Stat) -> u64 {
    st.st_dev as u64
}

/// One item being removed: in which trash, the name Pikko gave it, its
/// own name, and the `.trashinfo` it had when it was staged (`None`: it
/// had none, so no `.trashinfo` is ever removed for it).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Staged {
    root: PathBuf,
    staged: OsString,
    original: OsString,
    info: Option<InfoId>,
}

/// Which `.trashinfo` file an item was staged with: its inode, its size and
/// a checksum (FNV-1a) of its bytes (0 for anything that isn't a regular
/// file of at most [`MAX_INFO`] bytes). Only that very file is removed with
/// the item: once the item has left `files`, something new may be binned
/// under the same name, and its `.trashinfo` comes first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct InfoId {
    ino: u64,
    size: u64,
    sum: u64,
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The `.trashinfo` of `name` as it is now (`None`: there is none).
fn info_id(o: &Opened, name: &OsStr) -> Option<InfoId> {
    let n = info_name(name);
    let st = statat(&o.info, n.as_os_str(), AtFlags::SYMLINK_NOFOLLOW).ok()?;
    let size = u64::try_from(st.st_size).unwrap_or(u64::MAX);
    let regular = FileType::from_raw_mode(st.st_mode) == FileType::RegularFile;
    let sum = if regular && size <= MAX_INFO as u64 {
        let fd = openat(
            &o.info,
            n.as_os_str(),
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .ok()?;
        if ino(&fstat(&fd).ok()?) != ino(&st) {
            return None;
        }
        let mut out = Vec::new();
        fs::File::from(fd)
            .take(MAX_INFO as u64 + 1)
            .read_to_end(&mut out)
            .ok()?;
        fnv1a(&out)
    } else {
        0
    };
    Some(InfoId {
        ino: ino(&st),
        size,
        sum,
    })
}

/// Removes the `.trashinfo` of `name` only while it is still `id`.
fn remove_info_if(o: &Opened, name: &OsStr, id: Option<InfoId>) -> io::Result<()> {
    let Some(id) = id else {
        return Ok(());
    };
    if info_id(o, name) != Some(id) {
        return Ok(());
    }
    match unlinkat(&o.info, info_name(name).as_os_str(), AtFlags::empty()) {
        Ok(()) | Err(Errno::NOENT) => Ok(()),
        Err(err) => Err(err.into()),
    }
}

impl InfoId {
    fn word(id: Option<InfoId>) -> String {
        id.map_or_else(
            || "-".to_owned(),
            |i| format!("{:x}.{:x}.{:x}", i.ino, i.size, i.sum),
        )
    }

    fn from_word(w: &str) -> Option<Option<InfoId>> {
        if w == "-" {
            return Some(None);
        }
        let mut f = w.split('.');
        let n = |x: Option<&str>| x.and_then(|x| u64::from_str_radix(x, 16).ok());
        let id = InfoId {
            ino: n(f.next())?,
            size: n(f.next())?,
            sum: n(f.next())?,
        };
        f.next().is_none().then_some(Some(id))
    }
}

/// Pikko's journal of items being removed (`$XDG_STATE_HOME/`
/// [`JOURNAL_FILE`], written through the private-file writer). An entry is
/// written before an item is renamed aside and dropped once it is gone;
/// only items it lists are ever cleaned up as Pikko's own.
#[derive(Debug, Clone)]
pub struct Journal {
    path: PathBuf,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

/// A name Pikko gives an item it removes: the prefix, then 32 hex digits.
fn is_staged_name(n: &OsStr) -> bool {
    n.as_bytes()
        .strip_prefix(STAGED_PREFIX.as_bytes())
        .is_some_and(|r| r.len() == 32 && r.iter().all(|c| c.is_ascii_hexdigit()))
}

impl Journal {
    /// The journal under `state_dir` (`$XDG_STATE_HOME`).
    pub fn in_state(state_dir: &Path) -> Journal {
        Journal {
            path: state_dir.join(JOURNAL_FILE),
        }
    }

    fn read(&self) -> Vec<Staged> {
        let Some(text) =
            read_capped(&self.path, MAX_JOURNAL, false).and_then(|b| String::from_utf8(b).ok())
        else {
            return Vec::new();
        };
        text.lines()
            .filter_map(|l| {
                let mut f = l.split(' ');
                let root = PathBuf::from(OsStr::from_bytes(&unhex(f.next()?)?));
                let staged = OsStr::from_bytes(&unhex(f.next()?)?).to_os_string();
                let original = OsStr::from_bytes(&unhex(f.next()?)?).to_os_string();
                // An entry from before the info was recorded: no info is
                // removed for it (a stray one is harmless; a new item's
                // info lost is not).
                let info = match f.next() {
                    Some(w) => InfoId::from_word(w)?,
                    None => None,
                };
                (f.next().is_none() && is_staged_name(&staged) && item_name(&original).is_ok())
                    .then_some(Staged {
                        root,
                        staged,
                        original,
                        info,
                    })
            })
            .collect()
    }

    fn write(&self, entries: &[Staged]) -> io::Result<()> {
        let text: String = entries
            .iter()
            .map(|e| {
                format!(
                    "{} {} {} {}\n",
                    hex(e.root.as_os_str().as_bytes()),
                    hex(e.staged.as_bytes()),
                    hex(e.original.as_bytes()),
                    InfoId::word(e.info)
                )
            })
            .collect();
        write_private(&self.path, text.as_bytes(), false)
    }

    fn add(&self, e: &Staged) -> io::Result<()> {
        let mut all = self.read();
        all.push(e.clone());
        self.write(&all)
    }

    fn drop_entry(&self, e: &Staged) {
        let mut all = self.read();
        let before = all.len();
        all.retain(|x| x != e);
        if all.len() != before {
            let _ = self.write(&all);
        }
    }

    /// The first step of removing `name` from `dir`, on its own: the
    /// journal entry, then the rename aside. Returns the name it was given.
    /// (Public for tests of a pass cut short.)
    pub fn stage(&self, dir: &TrashDir, name: &OsStr) -> io::Result<OsString> {
        let _w = work();
        let o = dir.open()?;
        self.stage_opened(&o, dir, item_name(name)?)
            .map(|e| e.staged)
    }

    fn stage_opened(&self, o: &Opened, dir: &TrashDir, name: &OsStr) -> io::Result<Staged> {
        let mut staged = OsString::from(STAGED_PREFIX);
        staged.push(uuid::Uuid::new_v4().simple().to_string());
        let e = Staged {
            root: dir.root.clone(),
            staged,
            original: name.to_os_string(),
            info: info_id(o, name),
        };
        self.add(&e)?;
        if let Err(err) = renameat_noreplace(&o.files, name, &o.files, &e.staged) {
            self.drop_entry(&e);
            return Err(err);
        }
        Ok(e)
    }

    /// Finishes the removals this journal lists in `dir` (a pass cut
    /// short): an item still aside is removed, then its `.trashinfo`
    /// (unless its own name is back in `files`); one that can't be removed
    /// goes back under its name. Entries for other trash folders (a drive
    /// not plugged in) are kept.
    fn finish(&self, fs: &dyn Fsys, o: &Opened, dir: &TrashDir) {
        let Ok(place) = fs.here(&o.files) else {
            return;
        };
        for e in self.read().into_iter().filter(|e| e.root == dir.root) {
            let aside = exists_at(&o.files, &e.staged);
            let back = exists_at(&o.files, &e.original);
            if aside {
                let gone = check_tree(fs, &o.files, &e.staged, place, dir.uid, 0)
                    .and_then(|()| remove_tree(fs, &o.files, &e.staged, place, dir.uid, 0));
                if gone.is_err() {
                    if !back {
                        let _ = renameat_noreplace(&o.files, &e.staged, &o.files, &e.original);
                    }
                    self.drop_entry(&e);
                    continue;
                }
            }
            // Gone (now, or before the pass was cut short): its info goes,
            // unless the name is in use again, and only while it is still
            // the info it was staged with (a new item binned under the
            // same name writes its info first). Never renamed aside:
            // nothing to do.
            if (aside || !back) && !exists_at(&o.files, &e.original) {
                let _ = remove_info_if(o, &e.original, e.info);
            }
            self.drop_entry(&e);
        }
    }
}

/// Removes the item `name` and its `.trashinfo` together, or neither:
/// only while it is still the very item `want` pinned ([`Pin`]); checked
/// whole first ([`check_tree`]); then the journal entry, the rename aside,
/// the removal and last its `.trashinfo`. A removal that fails puts the
/// item back under its name (with its `.trashinfo`, never touched) and
/// says so.
fn remove_opened(
    fs: &dyn Fsys,
    o: &Opened,
    dir: &TrashDir,
    name: &OsStr,
    want: Option<Pin>,
    journal: &Journal,
) -> io::Result<()> {
    let name = item_name(name)?;
    let st = fs.stat(&o.files, name)?.st;
    if want.is_some_and(|p| p != Pin::of(&st)) {
        return Err(io::ErrorKind::NotFound.into());
    }
    let place = fs.here(&o.files)?;
    check_tree(fs, &o.files, name, place, dir.uid, 0)?;
    let e = journal.stage_opened(o, dir, name)?;
    if let Err(err) = remove_tree(fs, &o.files, &e.staged, place, dir.uid, 0) {
        // Back under its own name, listed as before; the journal keeps the
        // entry only if it can't go back (the next pass finishes it).
        if renameat_noreplace(&o.files, &e.staged, &o.files, name).is_ok() {
            journal.drop_entry(&e);
        }
        return Err(err);
    }
    // Its own info only: once the item left `files`, something new may
    // have been binned under its name.
    remove_info_if(o, name, e.info)?;
    journal.drop_entry(&e);
    Ok(())
}

fn renameat_noreplace(
    from_dir: &OwnedFd,
    from: &OsStr,
    to_dir: &OwnedFd,
    to: &OsStr,
) -> io::Result<()> {
    renameat_with(from_dir, from, to_dir, to, RenameFlags::NOREPLACE).map_err(Into::into)
}

/// Removes the item `name` from `dir` for good, with its `.trashinfo`.
pub fn remove(dir: &TrashDir, name: &OsStr, journal: &Journal) -> io::Result<()> {
    let _w = work();
    let o = dir.open()?;
    journal.finish(&Real, &o, dir);
    remove_opened(&Real, &o, dir, name, None, journal)
}

/// The purge pass (at shell start and daily, once the clock is trusted):
/// in each of `dirs`, first finishes removals the journal lists (a pass
/// cut short), then removes every item that [`expired`] says goes, with
/// its `.trashinfo`, pinned ([`Pin`]) from reading its info to removing
/// it. Items whose `.trashinfo` can't be read stay. Returns how many went.
pub fn purge(
    dirs: &[TrashDir],
    first_start: SystemTime,
    now: SystemTime,
    journal: &Journal,
) -> usize {
    purge_with(&Real, dirs, first_start, now, journal)
}

fn purge_with(
    fs: &dyn Fsys,
    dirs: &[TrashDir],
    first_start: SystemTime,
    now: SystemTime,
    journal: &Journal,
) -> usize {
    let _w = work();
    let mut gone = 0;
    for d in dirs {
        let Ok(o) = d.open() else { continue };
        journal.finish(fs, &o, d);
        let Ok(all) = names(&o.files) else { continue };
        for name in all {
            let Ok(node) = fs.stat(&o.files, &name) else {
                continue;
            };
            let pinned = Pin::of(&node.st);
            let Some(info) =
                read_info(&o, &name).and_then(|t| TrashInfo::parse(&t, d.topdir.as_deref()))
            else {
                continue;
            };
            if expired(&info, first_start, now)
                && remove_opened(fs, &o, d, &name, Some(pinned), journal).is_ok()
            {
                gone += 1;
            }
        }
    }
    gone
}

// ------------------------------------------------------- restore

/// Puts the item `name` back where its `.trashinfo` says it was, and
/// removes the `.trashinfo`. Refused (nothing changes) when something is
/// already there ([`ALREADY_THERE`]), when that folder is gone
/// ([`FOLDER_GONE`]: it isn't made again), when the way there goes
/// through a link to somewhere outside `home`, or when the item's origin
/// can't be read ([`NO_ORIGIN`]). Never overwrites: the move itself
/// refuses to replace anything (`RENAME_NOREPLACE`).
pub fn restore(dir: &TrashDir, name: &OsStr, home: &Path) -> Result<PathBuf, &'static str> {
    let _w = work();
    let name = item_name(name).map_err(|_| NOT_IN_BIN)?;
    let o = dir.open().map_err(|_| CANT_RESTORE)?;
    if !exists_at(&o.files, name) {
        return Err(NOT_IN_BIN);
    }
    let info = read_info(&o, name)
        .and_then(|t| TrashInfo::parse(&t, dir.topdir.as_deref()))
        .ok_or(NO_ORIGIN)?;
    let (Some(parent), Some(file_name)) = (info.path.parent(), info.path.file_name()) else {
        return Err(NO_ORIGIN);
    };
    let real = match parent.canonicalize() {
        Ok(p) => p,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(FOLDER_GONE),
        Err(_) => return Err(CANT_RESTORE),
    };
    // A link on the way is followed only to somewhere inside home.
    let real_home = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    if real != parent && !real.starts_with(&real_home) {
        return Err(CANT_RESTORE);
    }
    let to = rustix::fs::open(
        &real,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|e| {
        if e == Errno::NOENT {
            FOLDER_GONE
        } else {
            CANT_RESTORE
        }
    })?;
    if exists_at(&to, file_name) {
        return Err(ALREADY_THERE);
    }
    match renameat_noreplace(&o.files, name, &to, file_name) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(ALREADY_THERE),
        Err(_) => return Err(CANT_RESTORE),
    }
    let _ = unlinkat(&o.info, info_name(name).as_os_str(), AtFlags::empty());
    Ok(info.path)
}

// ------------------------------------------------------- the window's list

/// The items the Bin window was given, by the tokens issued with them.
/// A token is valid for the latest list only.
#[derive(Debug, Default)]
pub struct BinTokens {
    dirs: Vec<TrashDir>,
    items: HashMap<String, (usize, OsString)>,
}

impl BinTokens {
    /// The Bin window's list of `entries` (from [`list`] over `dirs`),
    /// newest first (undated items last, by name), each with a fresh
    /// token; and those tokens. Names and folders are outside text, made
    /// plain and short; a folder in `home` is written from `~`. With
    /// `first_start` unknown (purging held: the clock isn't trusted), no
    /// item says when it goes.
    pub fn issue(
        dirs: Vec<TrashDir>,
        entries: Vec<Entry>,
        home: &Path,
        first_start: Option<SystemTime>,
        now: SystemTime,
    ) -> (Vec<BinItem>, BinTokens) {
        let mut entries = entries;
        entries.sort_by(|a, b| {
            let when = |e: &Entry| e.info.as_ref().and_then(|i| i.deleted_at);
            when(b).cmp(&when(a)).then_with(|| a.name.cmp(&b.name))
        });
        let mut tokens = BinTokens {
            dirs,
            items: HashMap::new(),
        };
        let items = entries
            .into_iter()
            .map(|e| {
                let token = uuid::Uuid::new_v4().simple().to_string();
                let deleted_at = e.info.as_ref().and_then(|i| i.deleted_at);
                let item = BinItem {
                    token: token.clone(),
                    name: plain_text(
                        &e.info
                            .as_ref()
                            .and_then(|i| i.path.file_name())
                            .unwrap_or(&e.name)
                            .to_string_lossy(),
                        MAX_NAME,
                    ),
                    place: e
                        .info
                        .as_ref()
                        .and_then(|i| i.path.parent())
                        .map(|p| place(p, home))
                        .unwrap_or_default(),
                    deleted: deleted_at.map(|d| binned_words(d, now)).unwrap_or_default(),
                    goes_in_days: goes_in_days(deleted_at, first_start, now),
                };
                tokens.items.insert(token, (e.dir, e.name));
                item
            })
            .collect();
        (items, tokens)
    }

    /// The trash folder and item name `token` names, when it is in the
    /// latest list.
    pub fn resolve(&self, token: &str) -> Option<(&TrashDir, &OsStr)> {
        let (dir, name) = self.items.get(token)?;
        Some((self.dirs.get(*dir)?, name.as_os_str()))
    }
}

/// A folder for people: from `~` inside home, plain and short.
fn place(p: &Path, home: &Path) -> String {
    let shown = match p.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.to_string_lossy()),
        Err(_) => p.to_string_lossy().into_owned(),
    };
    plain_text(&shown, MAX_PLACE)
}

fn binned_words(deleted: SystemTime, now: SystemTime) -> String {
    let days = now
        .duration_since(deleted)
        .map(|d| d.as_secs() / DAY)
        .unwrap_or(0);
    match days {
        0 => "Binned today".to_owned(),
        1 => "Binned yesterday".to_owned(),
        n => format!("Binned {n} days ago"),
    }
}

// ------------------------------------------------------- Empty Bin

/// Empty Bin's question: the items asked about, so the confirm deletes
/// exactly those (nothing binned after the question).
#[derive(Debug, Clone)]
pub struct EmptyAsk {
    items: Vec<(TrashDir, OsString, Pin)>,
}

impl EmptyAsk {
    /// Every item in `dirs` now.
    pub fn of(dirs: &[TrashDir]) -> EmptyAsk {
        EmptyAsk {
            items: list(dirs)
                .into_iter()
                .filter_map(|e| Some((dirs.get(e.dir)?.clone(), e.name, e.pin)))
                .collect(),
        }
    }

    /// How many items the question is about.
    pub fn count(&self) -> usize {
        self.items.len()
    }

    /// Deletes the items asked about that are still in the Bin (the very
    /// same items, not others binned since under their names), each with
    /// its `.trashinfo`. Returns how many went.
    pub fn delete(&self, journal: &Journal) -> usize {
        let _w = work();
        self.items
            .iter()
            .filter(|(d, n, pin)| {
                d.open().is_ok_and(|o| {
                    journal.finish(&Real, &o, d);
                    remove_opened(&Real, &o, d, n, Some(*pin), journal).is_ok()
                })
            })
            .count()
    }
}

#[cfg(test)]
mod tests {
    //! Removal with a file system that fails on purpose: another device
    //! inside an item, an unlink that fails half way, and an item swapped
    //! for another between reading its info and removing it.

    use std::cell::Cell;

    use super::*;

    /// The real file system, but `other_dev` reports another device,
    /// `other_mount` the same device on another mount,
    /// unlinking `fail` fails, and `swap` is replaced by a new file right
    /// after it is first looked at.
    #[derive(Default)]
    struct Fake {
        other_dev: Option<OsString>,
        /// Same device, another mount (a bind mount).
        other_mount: Option<OsString>,
        /// While a staged item is removed, a new item's info appears at
        /// this path (something new binned under the same name).
        plant_info: Option<PathBuf>,
        fail: Option<OsString>,
        swap: Option<OsString>,
        swapped: Cell<bool>,
        held: std::cell::RefCell<Option<OwnedFd>>,
        /// Changed in place (same inode, new change time) right after it
        /// is first looked at.
        retouch: Option<OsString>,
        retouched: Cell<bool>,
    }

    impl Fsys for Fake {
        fn stat(&self, dir: &OwnedFd, name: &OsStr) -> io::Result<Node> {
            let mut node = Real.stat(dir, name)?;
            if self.other_dev.as_deref() == Some(name) {
                node.st.st_dev = node.st.st_dev.wrapping_add(1);
            }
            if self.other_mount.as_deref() == Some(name) {
                node.mnt = Some(node.mnt.map_or(1, |m| m.wrapping_add(1)));
            }
            if self.swap.as_deref() == Some(name) && !self.swapped.replace(true) {
                // The old file stays open, so its inode isn't free for the
                // new one (Linux reuses a freed inode number at once).
                let old = openat(dir, name, OFlags::RDONLY | OFlags::CLOEXEC, Mode::empty())?;
                *self.held.borrow_mut() = Some(old);
                Real.unlink(dir, name, false)?;
                let fd = openat(
                    dir,
                    name,
                    OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC,
                    Mode::RUSR | Mode::WUSR,
                )?;
                drop(fd);
            }
            if self.retouch.as_deref() == Some(name) && !self.retouched.replace(true) {
                std::thread::sleep(Duration::from_millis(50));
                let fd = openat(dir, name, OFlags::RDONLY | OFlags::CLOEXEC, Mode::empty())?;
                fchmod(&fd, Mode::from_raw_mode(0o600))?;
                fchmod(&fd, Mode::from_raw_mode(0o644))?;
            }
            Ok(node)
        }

        fn here(&self, dir: &OwnedFd) -> io::Result<Place> {
            Real.here(dir)
        }

        fn unlink(&self, dir: &OwnedFd, name: &OsStr, folder: bool) -> io::Result<()> {
            if self.fail.as_deref() == Some(name) {
                return Err(io::Error::other("refused on purpose"));
            }
            if let Some(p) = &self.plant_info
                && is_staged_name(name)
            {
                fs::write(p, "[Trash Info]\nPath=/home/u/new\n").unwrap();
            }
            Real.unlink(dir, name, folder)
        }
    }

    fn setup(tag: &str) -> (PathBuf, TrashDir, Journal) {
        let home =
            std::env::temp_dir().join(format!("pikko-bin-unit-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let root = home.join("Trash");
        fs::create_dir_all(root.join("files")).unwrap();
        fs::create_dir_all(root.join("info")).unwrap();
        let t = trash_dirs(&root, &[], my_uid()).remove(0);
        let j = Journal::in_state(&home.join("state"));
        (home, t, j)
    }

    fn info_for(t: &TrashDir, name: &str, deleted_unix: u64) {
        let when = deletion_date(UNIX_EPOCH + Duration::from_secs(deleted_unix));
        fs::write(
            t.root.join("info").join(format!("{name}.trashinfo")),
            format!("[Trash Info]\nPath=/home/u/{name}\nDeletionDate={when}\n"),
        )
        .unwrap();
    }

    fn sorted(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    const FIRST: u64 = TIME_FLOOR_UNIX + 100 * DAY;

    fn first() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(FIRST)
    }

    fn later() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(FIRST + 100 * DAY)
    }

    #[test]
    fn nothing_on_another_device_is_removed() {
        let (home, t, j) = setup("dev");
        let item = t.root.join("files/folder");
        fs::create_dir_all(item.join("mnt")).unwrap();
        fs::write(item.join("mnt/data"), b"x").unwrap();
        fs::write(item.join("a.txt"), b"x").unwrap();
        info_for(&t, "folder", FIRST + DAY);
        let fake = Fake {
            other_dev: Some("mnt".into()),
            ..Fake::default()
        };
        assert_eq!(
            purge_with(&fake, std::slice::from_ref(&t), first(), later(), &j),
            0
        );
        assert_eq!(sorted(&item), ["a.txt", "mnt"], "nothing in it removed");
        assert!(item.join("mnt/data").exists());
        assert_eq!(sorted(&t.root.join("info")), ["folder.trashinfo"]);
        assert!(!j.path.exists(), "refused before anything was staged");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn nothing_on_another_mount_of_the_same_device_is_removed() {
        let (home, t, j) = setup("mnt");
        let item = t.root.join("files/folder");
        fs::create_dir_all(item.join("bind")).unwrap();
        fs::write(item.join("bind/data"), b"x").unwrap();
        fs::write(item.join("a.txt"), b"x").unwrap();
        info_for(&t, "folder", FIRST + DAY);
        let fake = Fake {
            other_mount: Some("bind".into()),
            ..Fake::default()
        };
        assert_eq!(
            purge_with(&fake, std::slice::from_ref(&t), first(), later(), &j),
            0
        );
        assert_eq!(sorted(&item), ["a.txt", "bind"], "nothing in it removed");
        assert!(item.join("bind/data").exists());
        assert_eq!(sorted(&t.root.join("info")), ["folder.trashinfo"]);
        assert!(!j.path.exists(), "refused before anything was staged");
        // Staged by an earlier pass and finished now: still refused, and
        // the item goes back under its name.
        let staged = j.stage(&t, OsStr::new("folder")).unwrap();
        let o = t.open().unwrap();
        j.finish(&fake, &o, &t);
        assert_eq!(
            sorted(&t.root.join("files")),
            ["folder"],
            "back, not {staged:?}"
        );
        assert!(item.join("bind/data").exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_removal_that_fails_puts_the_item_back_with_its_info() {
        let (home, t, j) = setup("fail");
        let item = t.root.join("files/folder");
        fs::create_dir_all(&item).unwrap();
        fs::write(item.join("b.txt"), b"x").unwrap();
        info_for(&t, "folder", FIRST + DAY);
        let fake = Fake {
            fail: Some("b.txt".into()),
            ..Fake::default()
        };
        assert_eq!(
            purge_with(&fake, std::slice::from_ref(&t), first(), later(), &j),
            0
        );
        assert_eq!(
            sorted(&t.root.join("files")),
            ["folder"],
            "back under its name"
        );
        assert_eq!(sorted(&t.root.join("info")), ["folder.trashinfo"]);
        assert!(item.join("b.txt").exists());
        assert!(j.read().is_empty(), "nothing left for a later pass");
        assert_eq!(list(std::slice::from_ref(&t)).len(), 1, "still listed");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn a_new_info_planted_during_removal_stays() {
        let (home, t, j) = setup("plant");
        fs::write(t.root.join("files/x"), b"x").unwrap();
        let fake = Fake {
            plant_info: Some(t.root.join("info/x.trashinfo")),
            ..Fake::default()
        };
        let o = t.open().unwrap();
        remove_opened(&fake, &o, &t, OsStr::new("x"), None, &j).unwrap();
        assert!(sorted(&t.root.join("files")).is_empty());
        assert_eq!(
            sorted(&t.root.join("info")),
            ["x.trashinfo"],
            "the new item's info stays"
        );
        assert!(j.read().is_empty());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn purge_skips_an_item_changed_in_place_after_its_info_was_read() {
        let (home, t, j) = setup("retouch");
        fs::write(t.root.join("files/victim"), b"old").unwrap();
        info_for(&t, "victim", FIRST + DAY);
        let fake = Fake {
            retouch: Some("victim".into()),
            ..Fake::default()
        };
        assert_eq!(
            purge_with(&fake, std::slice::from_ref(&t), first(), later(), &j),
            0
        );
        assert_eq!(sorted(&t.root.join("files")), ["victim"]);
        assert_eq!(sorted(&t.root.join("info")), ["victim.trashinfo"]);
        assert!(j.read().is_empty(), "nothing staged");
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn purge_removes_only_the_item_whose_info_it_read() {
        let (home, t, j) = setup("pin");
        fs::write(t.root.join("files/victim"), b"old").unwrap();
        info_for(&t, "victim", FIRST + DAY);
        let fake = Fake {
            swap: Some("victim".into()),
            ..Fake::default()
        };
        assert_eq!(
            purge_with(&fake, std::slice::from_ref(&t), first(), later(), &j),
            0
        );
        assert_eq!(
            sorted(&t.root.join("files")),
            ["victim"],
            "the new item stays"
        );
        assert_eq!(fs::read(t.root.join("files/victim")).unwrap(), b"");
        assert_eq!(sorted(&t.root.join("info")), ["victim.trashinfo"]);
        let _ = fs::remove_dir_all(&home);
    }
}

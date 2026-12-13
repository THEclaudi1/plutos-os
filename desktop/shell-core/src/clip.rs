//! The clipboard history behind the command bar's Clipboard mode (design
//! 9.2.8): the last [`CAP`] things copied, newest first, in memory only;
//! pinned text is also saved (`~/.local/share/pikko/clipboard-pins.json`,
//! readable by the user alone) so it comes back next session.
//!
//! Privacy:
//! - anything offered with the password managers' hint
//!   ([`PASSWORD_HINT`]) is never read, so it never enters the history;
//! - the contents never go to agentd, a log or the network: the shell shows
//!   them in the command bar as plain text ([`view`]), and puts them back
//!   on the clipboard when asked;
//! - images are kept as the PNG bytes copied, at most [`MAX_IMAGE`]; the
//!   page is told only their size, never given the image or a file.
//!
//! The shell's Wayland worker (`pikko-shell`'s `wl::clip`) watches the
//! selection and hands each new one to [`History::offer`] with the types
//! offered and a reader; the reader is called at most once, and only for a
//! type this history keeps.

use std::fs;
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{
    AtFlags, FileType, Mode, OFlags, fchmod, fcntl_getfl, fcntl_setfl, fstat, openat, renameat,
    unlinkat,
};
use rustix::io::Errno;

use pikko_bridge::{ClipKind, ClipView};
use serde::{Deserialize, Serialize};

use crate::dock::card_text;
use crate::menubar::plain_text;

/// How many items the history keeps (pinned ones included).
pub const CAP: usize = 50;
/// The most text kept from one copy, in bytes.
pub const MAX_TEXT: usize = 64 * 1024;
/// The largest image kept, in bytes of PNG.
pub const MAX_IMAGE: usize = 2 * 1024 * 1024;
/// All images kept together, in bytes (ruling P20): a new image that would
/// go over it drops the oldest unpinned images first, and isn't kept if it
/// still doesn't fit. Text isn't counted. Images are never written to disk.
pub const IMAGE_BUDGET: usize = 16 * 1024 * 1024;
/// Offered by password managers (KeePassXC, KDE's, and others) with a
/// secret: the selection is never read, so the secret is never kept.
pub const PASSWORD_HINT: &str = "x-kde-passwordManagerHint";
/// The image type kept.
pub const PNG: &str = "image/png";
/// The text types read, best first; the same ones are offered when an item
/// is put back on the clipboard.
pub const TEXT_MIMES: [&str; 5] = [
    "text/plain;charset=utf-8",
    "text/plain",
    "UTF8_STRING",
    "STRING",
    "TEXT",
];
/// The pins file, under `$XDG_DATA_HOME` (`~/.local/share`), in a folder
/// of its own made private (0700): `~/.local/share/pikko` itself is shared
/// with agentd, which makes it 0755.
pub const PINS_FILE: &str = "pikko/clipboard/pins.json";
/// How long writing a paste of the shell's selection may take before it is
/// given up (its pipe closed). A reading app takes milliseconds for even
/// [`MAX_IMAGE`] over a local pipe; two seconds covers an app busy for a
/// moment, and after that a thread (and a reference to up to 2 MB) held
/// for an app that isn't reading helps nobody.
pub const PASTE_DEADLINE: Duration = Duration::from_secs(2);
/// How many pastes may be written at once; more are refused (their pipe
/// closed at once). A paste is one per app action; four covers several apps
/// pasting together and bounds the threads a stuck app can hold.
pub const MAX_PASTES: usize = 4;
/// How much of an item's text the command bar shows: one line in the list,
/// the start of the text in the detail pane (graphemes).
pub const MAX_TITLE: usize = 120;
pub const MAX_BODY: usize = 1000;

/// An item's id: the history's own counter (a `u32`, ruling P19), valid
/// while the item is in the history. It never repeats an id in use.
pub type ClipId = u32;

/// What was copied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Text(String),
    Image {
        png: Vec<u8>,
        width: u32,
        height: u32,
    },
}

impl Content {
    /// The bytes to hand out for a request of `mime` (`None`: not offered).
    pub fn bytes_for(&self, mime: &str) -> Option<&[u8]> {
        match self {
            Content::Text(t) if TEXT_MIMES.contains(&mime) => Some(t.as_bytes()),
            Content::Image { png, .. } if mime == PNG => Some(png),
            _ => None,
        }
    }

    /// The types this content is offered as when put on the clipboard.
    pub fn mimes(&self) -> &'static [&'static str] {
        match self {
            Content::Text(_) => &TEXT_MIMES,
            Content::Image { .. } => &[PNG],
        }
    }
}

/// One item. `content` is shared (the shell hands the list to the main
/// loop without copying it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: ClipId,
    pub content: Arc<Content>,
    pub pinned: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipError {
    /// No item has that id (it was dropped, or never was).
    Gone,
    /// The pin is set, but the pins file couldn't be written.
    NotSaved,
}

impl ClipError {
    pub fn words(&self) -> &'static str {
        match self {
            ClipError::Gone => "That item is no longer in the clipboard history.",
            ClipError::NotSaved => "Plutos couldn't save your pinned items.",
        }
    }
}

/// The clipboard history: newest first.
#[derive(Debug, Default)]
pub struct History {
    items: Vec<Item>,
    last_id: ClipId,
    /// Where pins are saved; `None`: nowhere (memory only).
    pins: Option<PathBuf>,
}

/// The pins file: pinned text, newest first.
#[derive(Serialize, Deserialize)]
struct PinsFile {
    pins: Vec<String>,
}

impl History {
    /// An empty history that saves nothing.
    pub fn in_memory() -> History {
        History::default()
    }

    /// The history at the start of a session: the pins saved at `pins`
    /// (none if the file is missing or damaged), which later pins update.
    pub fn load(pins: impl AsRef<Path>) -> History {
        let path = pins.as_ref().to_path_buf();
        // A folder in the pins' place that isn't a private one of the
        // user's (a symlink, a file, someone else's): pins stay in memory.
        let usable = match path.parent() {
            Some(dir) if fs::symlink_metadata(dir).is_ok() => open_dir(dir, true, my_uid()).is_ok(),
            _ => true,
        };
        let saved: Vec<String> = read_capped(&path, CAP * (MAX_TEXT + 8) + 64, true)
            .and_then(|b| serde_json::from_slice::<PinsFile>(&b).ok())
            .map(|f| f.pins)
            .unwrap_or_default();
        let mut h = History {
            pins: usable.then_some(path),
            ..History::default()
        };
        for text in saved
            .into_iter()
            .filter(|t| t.len() <= MAX_TEXT && !t.trim().is_empty())
            .take(CAP)
        {
            if h.items
                .iter()
                .any(|i| *i.content == Content::Text(text.clone()))
            {
                continue;
            }
            let id = h.next_id();
            h.items.push(Item {
                id,
                content: Arc::new(Content::Text(text)),
                pinned: true,
            });
        }
        h
    }

    /// The one type to read from a selection offered as `mimes`, or `None`
    /// to read nothing: a password manager marked it secret, or it offers
    /// no type kept here. Text comes first ([`TEXT_MIMES`]), then PNG.
    pub fn wants(&self, mimes: &[String]) -> Option<&'static str> {
        if mimes.iter().any(|m| m == PASSWORD_HINT) {
            return None;
        }
        TEXT_MIMES
            .iter()
            .find(|t| mimes.iter().any(|m| m == *t))
            .copied()
            .or_else(|| mimes.iter().any(|m| m == PNG).then_some(PNG))
    }

    /// A new selection was offered as `mimes`. Returns whether the history
    /// changed. Nothing is read when a password manager marked it secret,
    /// nor when it offers no type kept here; otherwise `read` is called
    /// once, with the best type, and should return at most
    /// [`read_cap`]`(mime)` bytes (`None`: it couldn't be read).
    pub fn offer(&mut self, mimes: &[String], read: impl FnOnce(&str) -> Option<Vec<u8>>) -> bool {
        let Some(mime) = self.wants(mimes) else {
            return false;
        };
        let Some(bytes) = read(mime) else {
            return false;
        };
        let content = if mime == PNG {
            if bytes.len() > MAX_IMAGE {
                return false;
            }
            let Some((width, height)) = png_size(&bytes) else {
                return false;
            };
            Content::Image {
                png: bytes,
                width,
                height,
            }
        } else {
            if bytes.len() > MAX_TEXT {
                return false;
            }
            let Ok(text) = String::from_utf8(bytes) else {
                return false;
            };
            if text.trim().is_empty() {
                return false;
            }
            Content::Text(text)
        };
        self.add(content)
    }

    /// `content` goes to the top: the item already holding it moves there
    /// (its id and pin kept), else a new item; then the oldest unpinned
    /// items go until at most [`CAP`] are left. A new image first makes room
    /// within [`IMAGE_BUDGET`] (false: even with every unpinned image gone
    /// it wouldn't fit, and nothing changes).
    fn add(&mut self, content: Content) -> bool {
        if let Some(i) = self.items.iter().position(|i| *i.content == content) {
            let item = self.items.remove(i);
            self.items.insert(0, item);
            return true;
        }
        if let Content::Image { png, .. } = &content
            && !self.room_for_image(png.len())
        {
            return false;
        }
        let id = self.next_id();
        self.items.insert(
            0,
            Item {
                id,
                content: Arc::new(content),
                pinned: false,
            },
        );
        while self.items.len() > CAP {
            match self.items.iter().rposition(|i| !i.pinned) {
                Some(i) => {
                    self.items.remove(i);
                }
                None => break,
            }
        }
        // Every other item pinned: the new one was the one to go.
        self.items.iter().any(|i| i.id == id)
    }

    /// Drops the oldest unpinned images until `len` more bytes of image fit
    /// in [`IMAGE_BUDGET`]; false when they can't (pinned images fill it).
    fn room_for_image(&mut self, len: usize) -> bool {
        let image_len = |i: &Item| match &*i.content {
            Content::Image { png, .. } => png.len(),
            Content::Text(_) => 0,
        };
        // Pinned images alone leave no room: nothing is dropped for it.
        let pinned: usize = self.items.iter().filter(|i| i.pinned).map(image_len).sum();
        if pinned + len > IMAGE_BUDGET {
            return false;
        }
        let mut used: usize = self.items.iter().map(image_len).sum();
        while used + len > IMAGE_BUDGET {
            let oldest = self
                .items
                .iter()
                .rposition(|i| !i.pinned && image_len(i) > 0);
            match oldest {
                Some(i) => used -= image_len(&self.items.remove(i)),
                None => return false,
            }
        }
        true
    }

    fn next_id(&mut self) -> ClipId {
        loop {
            self.last_id = self.last_id.wrapping_add(1);
            if self.last_id != 0 && !self.items.iter().any(|i| i.id == self.last_id) {
                return self.last_id;
            }
        }
    }

    /// Pins or unpins item `id`, and saves the pinned text.
    pub fn pin(&mut self, id: ClipId, on: bool) -> Result<(), ClipError> {
        let item = self
            .items
            .iter_mut()
            .find(|i| i.id == id)
            .ok_or(ClipError::Gone)?;
        if item.pinned == on {
            return Ok(());
        }
        item.pinned = on;
        self.save_pins()
    }

    fn save_pins(&self) -> Result<(), ClipError> {
        let Some(path) = &self.pins else {
            return Ok(());
        };
        let pins = PinsFile {
            pins: self
                .items
                .iter()
                .filter(|i| i.pinned)
                .filter_map(|i| match &*i.content {
                    Content::Text(t) => Some(t.clone()),
                    Content::Image { .. } => None,
                })
                .collect(),
        };
        let json = serde_json::to_vec(&pins).map_err(|_| ClipError::NotSaved)?;
        write_private(path, &json, true).map_err(|_| ClipError::NotSaved)
    }

    /// Item `id` was put back on the clipboard: it moves to the top. Its
    /// content, or `None` when no item has that id.
    pub fn promote(&mut self, id: ClipId) -> Option<Arc<Content>> {
        let i = self.items.iter().position(|i| i.id == id)?;
        let item = self.items.remove(i);
        let content = item.content.clone();
        self.items.insert(0, item);
        Some(content)
    }

    pub fn get(&self, id: ClipId) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    /// Every item, newest first.
    pub fn items(&self) -> &[Item] {
        &self.items
    }
}

/// How many bytes to read at most for `mime`: one more than is kept, so an
/// over-long copy is seen as such without reading all of it.
pub fn read_cap(mime: &str) -> usize {
    if mime == PNG {
        MAX_IMAGE + 1
    } else {
        MAX_TEXT + 1
    }
}

/// A PNG's width and height, from its signature and IHDR chunk.
pub fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    if bytes.len() < 24 || bytes[..8] != SIGNATURE || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    (width > 0 && height > 0).then_some((width, height))
}

/// The items whose text contains `query` (any case), pinned ones first,
/// then newest first; every item when `query` is blank.
pub fn matching<'a>(items: &'a [Item], query: &str) -> Vec<&'a Item> {
    let q = query.trim().to_lowercase();
    let hit = |i: &Item| {
        q.is_empty()
            || match &*i.content {
                Content::Text(t) => t.to_lowercase().contains(&q),
                Content::Image { .. } => false,
            }
    };
    let pinned = items.iter().filter(|i| i.pinned && hit(i));
    let rest = items.iter().filter(|i| !i.pinned && hit(i));
    pinned.chain(rest).collect()
}

/// An item as the command bar shows it: plain text only.
pub fn view(item: &Item) -> ClipView {
    match &*item.content {
        Content::Text(t) => {
            let first = t.lines().find(|l| !l.trim().is_empty()).unwrap_or_default();
            let lines = t.trim_end().lines().count();
            let detail = if lines > 1 {
                format!("{lines} lines")
            } else {
                let n = t.trim().chars().count();
                format!("{n} character{}", if n == 1 { "" } else { "s" })
            };
            ClipView {
                id: item.id,
                kind: ClipKind::Text,
                title: plain_text(first, MAX_TITLE),
                body: card_text(t, MAX_BODY),
                detail,
                pinned: item.pinned,
            }
        }
        Content::Image { width, height, .. } => ClipView {
            id: item.id,
            kind: ClipKind::Image,
            title: "Image".to_owned(),
            body: String::new(),
            detail: format!("{width} × {height}"),
            pinned: item.pinned,
        },
    }
}

pub(crate) fn my_uid() -> u32 {
    rustix::process::getuid().as_raw()
}

/// Opens folder `dir` to keep private files in: a real folder owned by
/// `me`, else refused. `own`: the folder is these files' alone, so it is
/// never reached through a symlink (`O_NOFOLLOW`), and it is put back to
/// 0700 (`fchmod` on the folder opened, not on a path) when it was made
/// wider.
pub(crate) fn open_dir(dir: &Path, own: bool, me: u32) -> io::Result<OwnedFd> {
    let mut flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    if own {
        flags |= OFlags::NOFOLLOW;
    }
    let fd = rustix::fs::open(dir, flags, Mode::empty())?;
    let st = fstat(&fd)?;
    if st.st_uid != me {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    if own && Mode::from_raw_mode(st.st_mode).intersects(Mode::RWXG | Mode::RWXO) {
        fchmod(&fd, Mode::RWXU)?;
    }
    Ok(fd)
}

/// [`open_dir`], making the folder first (0700) when it is missing.
fn ensure_dir(dir: &Path, own: bool) -> io::Result<OwnedFd> {
    let me = my_uid();
    let mut created = false;
    if let Err(e) = fs::symlink_metadata(dir) {
        if e.kind() != io::ErrorKind::NotFound {
            return Err(e);
        }
        if let Some(parent) = dir.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent)?;
        }
        match fs::DirBuilder::new().mode(0o700).create(dir) {
            Ok(()) => created = true,
            // Made meanwhile: checked below like any other.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    let fd = open_dir(dir, own, me)?;
    if created {
        // Whatever the umask: private.
        fchmod(&fd, Mode::RWXU)?;
    }
    Ok(fd)
}

/// The file at `path` if it is a regular file of at most `max` bytes in a
/// folder [`open_dir`] accepts; with `own`, never through a symlink.
pub(crate) fn read_capped(path: &Path, max: usize, own: bool) -> Option<Vec<u8>> {
    let dir = open_dir(path.parent()?, own, my_uid()).ok()?;
    let mut flags = OFlags::RDONLY | OFlags::CLOEXEC;
    if own {
        flags |= OFlags::NOFOLLOW;
    }
    let fd = openat(&dir, path.file_name()?, flags, Mode::empty()).ok()?;
    let st = fstat(&fd).ok()?;
    if FileType::from_raw_mode(st.st_mode) != FileType::RegularFile
        || u64::try_from(st.st_size).ok()? > max as u64
    {
        return None;
    }
    let mut out = Vec::new();
    fs::File::from(fd)
        .take(max as u64 + 1)
        .read_to_end(&mut out)
        .ok()?;
    (out.len() <= max).then_some(out)
}

/// Writes `bytes` to `path` for the user alone. Its folder (made 0700 when
/// missing) must be a real folder of the user's (with `own_dir`: reached
/// without a symlink and put back to 0700 when wider). Everything after is
/// relative to that folder: a stale temporary file is removed, a new one is
/// made with `O_CREAT|O_EXCL|O_NOFOLLOW` at 0600 (nothing planted in its
/// place is written through), then renamed over the file.
pub(crate) fn write_private(path: &Path, bytes: &[u8], own_dir: bool) -> io::Result<()> {
    let dir_path = path.parent().unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let dir = ensure_dir(dir_path, own_dir)?;
    let tmp = format!(".{}.tmp", name.to_string_lossy());
    match unlinkat(&dir, tmp.as_str(), AtFlags::empty()) {
        Ok(()) | Err(Errno::NOENT) => {}
        Err(e) => return Err(e.into()),
    }
    let fd = openat(
        &dir,
        tmp.as_str(),
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::RUSR | Mode::WUSR,
    )?;
    // Whatever the umask: 0600.
    fchmod(&fd, Mode::RUSR | Mode::WUSR)?;
    let mut f = fs::File::from(fd);
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    renameat(&dir, tmp.as_str(), &dir, name)?;
    // The rename itself reaches the disk too: after a power cut the file
    // is the new one (the Bin's journal entry is there before the item it
    // lists is renamed aside).
    sync_dir(&dir)?;
    Ok(())
}

#[cfg(test)]
thread_local! {
    /// Folders synced by this thread (tests).
    static DIR_SYNCS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn sync_dir(dir: &OwnedFd) -> io::Result<()> {
    rustix::fs::fsync(dir)?;
    #[cfg(test)]
    DIR_SYNCS.with(|n| n.set(n.get() + 1));
    Ok(())
}

/// One paste writer's place among [`MAX_PASTES`], given back when dropped.
struct Permit(Arc<AtomicUsize>);

impl Drop for Permit {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The pastes of the shell's selection being written now.
#[derive(Debug, Default, Clone)]
pub struct Pastes {
    in_flight: Arc<AtomicUsize>,
}

impl Pastes {
    pub fn in_flight(&self) -> usize {
        self.in_flight.load(Ordering::SeqCst)
    }

    /// Writes `content` as `mime` to `fd` on a thread of its own, giving up
    /// after `deadline`. `None` (and `fd` closed at once: the paste gets
    /// nothing) when `max` are already being written, when the content
    /// isn't offered as `mime`, or when no thread starts.
    pub fn start(
        &self,
        fd: OwnedFd,
        content: Arc<Content>,
        mime: &str,
        deadline: Duration,
        max: usize,
    ) -> Option<JoinHandle<io::Result<()>>> {
        content.bytes_for(mime)?;
        // Take a slot unless `max` are taken. A plain compare-exchange loop:
        // `fetch_update` is deprecated on newer toolchains and its
        // replacement (`try_update`) is not in the pinned one.
        let mut n = self.in_flight.load(Ordering::SeqCst);
        loop {
            if n >= max {
                return None;
            }
            match self.in_flight.compare_exchange_weak(
                n,
                n + 1,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => break,
                Err(seen) => n = seen,
            }
        }
        // Given back however the writer ends (a panic included), or at
        // once if no thread starts (the closure holding it is dropped).
        let permit = Permit(self.in_flight.clone());
        let mime = mime.to_owned();
        std::thread::Builder::new()
            .name("pikko-paste".into())
            .spawn(move || {
                let _permit = permit;
                match content.bytes_for(&mime) {
                    Some(bytes) => write_within(fd, bytes, deadline),
                    None => Ok(()),
                }
            })
            .ok()
    }
}

/// Writes all of `bytes` to `fd` (made non-blocking) within `deadline`;
/// `fd` is closed either way. An error when the reader went away or didn't
/// read it all in time.
pub fn write_within(fd: OwnedFd, bytes: &[u8], deadline: Duration) -> io::Result<()> {
    let flags = fcntl_getfl(&fd)?;
    fcntl_setfl(&fd, flags | OFlags::NONBLOCK)?;
    let end = Instant::now() + deadline;
    let mut off = 0;
    while off < bytes.len() {
        match rustix::io::write(&fd, &bytes[off..]) {
            Ok(n) => off += n,
            Err(Errno::INTR) => {}
            Err(Errno::AGAIN) => {
                let left = end.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                let wait = Timespec::try_from(left)
                    .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?;
                let mut fds = [PollFd::new(&fd, PollFlags::OUT)];
                match poll(&mut fds, Some(&wait)) {
                    Ok(_) | Err(Errno::INTR) => {}
                    Err(e) => return Err(e.into()),
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// How many selections are read at once (each on a thread of its own, each
/// up to its timeout). A newer selection waits for a free slot.
pub const MAX_READS: usize = 2;

/// What happens to a new selection to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection<T> {
    /// Read it now, as read number `seq`.
    Start(u64, T),
    /// Two reads run: it waits, in place of the one waiting before
    /// (`dropped`, never read: a newer selection replaced it).
    Wait { dropped: Option<T> },
}

/// A read ended: whether its bytes go to the history (no newer selection's
/// read was used, nor an item copied, since it started) and the waiting
/// selection to read next, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished<T> {
    pub use_it: bool,
    pub next: Option<(u64, T)>,
}

/// The selection reads under way: at most [`MAX_READS`] at once, one more
/// waiting (the newest), and the newest wins: a read that ends after a
/// newer one's was used, or after an item was copied back from the
/// command bar, is dropped.
#[derive(Debug)]
pub struct Reads<T> {
    in_flight: usize,
    waiting: Option<T>,
    started: u64,
    used: u64,
}

impl<T> Default for Reads<T> {
    fn default() -> Self {
        Reads {
            in_flight: 0,
            waiting: None,
            started: 0,
            used: 0,
        }
    }
}

impl<T> Reads<T> {
    pub fn in_flight(&self) -> usize {
        self.in_flight
    }

    /// A new selection to read.
    pub fn selection(&mut self, item: T) -> Selection<T> {
        if self.in_flight >= MAX_READS {
            return Selection::Wait {
                dropped: self.waiting.replace(item),
            };
        }
        // Read now: anything waiting is older.
        let _ = self.waiting.take();
        let seq = self.start();
        Selection::Start(seq, item)
    }

    fn start(&mut self) -> u64 {
        self.in_flight += 1;
        self.started += 1;
        self.started
    }

    /// Read `seq` ended.
    pub fn finished(&mut self, seq: u64) -> Finished<T> {
        self.in_flight = self.in_flight.saturating_sub(1);
        let use_it = seq > self.used;
        if use_it {
            self.used = seq;
        }
        let next = match self.waiting.take() {
            Some(item) if self.in_flight < MAX_READS => Some((self.start(), item)),
            other => {
                self.waiting = other;
                None
            }
        };
        Finished { use_it, next }
    }

    /// An item was put on the clipboard from the bar: it is the newest, so
    /// every read started before it is dropped when it ends, and the one
    /// waiting (handed back) is never read.
    pub fn copied(&mut self) -> Option<T> {
        self.used = self.started;
        self.waiting.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder owned by another user is refused (as non-root the test
    /// can't make one: it asks as if it were someone else).
    #[test]
    fn a_private_write_syncs_its_folder() {
        let dir = std::env::temp_dir().join(format!("pikko-clip-sync-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let before = DIR_SYNCS.with(std::cell::Cell::get);
        write_private(&dir.join("state"), b"x", true).unwrap();
        assert_eq!(fs::read(dir.join("state")).unwrap(), b"x");
        assert_eq!(DIR_SYNCS.with(std::cell::Cell::get), before + 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_owned_by_another_user_is_refused() {
        let dir = std::env::temp_dir().join(format!("pikko-clip-owner-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let me = rustix::process::getuid().as_raw();
        assert!(open_dir(&dir, true, me).is_ok());
        let e = open_dir(&dir, true, me.wrapping_add(1)).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        let _ = fs::remove_dir_all(&dir);
    }
}

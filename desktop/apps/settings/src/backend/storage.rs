//! Settings' Storage & Bin page: how full the disk is, the drives plugged in,
//! the Bin (its size, and Empty Bin after an in-page question), "Free up
//! space" (a fixed ask to the assistant through the dock) and, on a converted
//! machine long after the conversion, the old desktop's row.
//!
//! Nothing here mounts anything. Disk numbers come through [`FsStat`], drives
//! through [`DrivePort`] and the Bin through [`BinStore`], so each has a fake
//! in tests. The Bin's words and the 30 days are SP1's (`pikko_shell_core::bin`).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use gio::prelude::*;
use pikko_app_bridge::{
    BinEmptyAsk, BinEmptyDone, BinInfoReply, OldDesktopView, StorageDriveView, StorageInfoReply,
};
use pikko_shell_core::bin as rules;
use pikko_syscore::canned::CannedAsk;
use pikko_syscore::lowres::DISK_COPY;
use serde_json::Value;

use crate::ports::ShellPort;

const FAILED: &str = "I couldn't read that.";
const BIN_GONE: &str = "The Bin isn't available.";
/// The Bin's own place for the items (what GIO names it).
const TRASH_ROOT: &str = "trash:///";
/// The most entries counted when sizing the Bin: a huge Bin is sized by what
/// was counted, never by walking forever.
const MAX_COUNTED: u32 = 50_000;
/// Folders deeper than this inside one item are not walked.
const MAX_DEPTH: u32 = 64;
/// The disk is "nearly full" when under one tenth is free.
const LOW_DIVISOR: u64 = 10;
/// The old-desktop row's text (the cost is the spec's own estimate).
pub const OLD_DESKTOP_LABEL: &str = "Remove the old Ubuntu desktop (frees ~1.5 GB)";
/// Where the conversion's journal is.
const JOURNAL: &str = "/var/lib/pikko/conversion.json";
/// The longest journal read.
const MAX_JOURNAL: u64 = 1024 * 1024;

/// How many bytes are free and in all on the filesystem holding `path`.
pub trait FsStat {
    /// `(free, total)`; `(0, 0)` when it can't be read.
    fn stat(&self, path: &Path) -> (u64, u64);
}

/// The real disk, through `statvfs`.
pub struct Statvfs;

impl FsStat for Statvfs {
    fn stat(&self, path: &Path) -> (u64, u64) {
        #[cfg(feature = "test-hooks")]
        if let Some(t) = env_bytes("PIKKO_TOTAL_BYTES") {
            let free = env_bytes("PIKKO_FREE_BYTES").unwrap_or(0).min(t);
            return (free, t);
        }
        match rustix::fs::statvfs(path) {
            Ok(s) => (
                s.f_bavail.saturating_mul(s.f_frsize),
                s.f_blocks.saturating_mul(s.f_frsize),
            ),
            Err(_) => (0, 0),
        }
    }
}

#[cfg(feature = "test-hooks")]
fn env_bytes(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.trim().parse().ok()
}

/// The drives that are mounted now.
pub trait DrivePort {
    fn drives(&self) -> Vec<StorageDriveView>;
}

/// The drives GIO's volume monitor knows (read only: nothing is mounted).
pub struct GioDrives;

impl DrivePort for GioDrives {
    fn drives(&self) -> Vec<StorageDriveView> {
        let monitor = gio::VolumeMonitor::get();
        monitor
            .mounts()
            .into_iter()
            .filter(|m| !m.is_shadowed())
            .map(|m| {
                let (total, free) = m
                    .root()
                    .query_filesystem_info(
                        "filesystem::size,filesystem::free",
                        gio::Cancellable::NONE,
                    )
                    .map(|i| {
                        (
                            i.attribute_uint64("filesystem::size"),
                            i.attribute_uint64("filesystem::free"),
                        )
                    })
                    .unwrap_or((0, 0));
                StorageDriveView {
                    label: m.name().to_string(),
                    used: total.saturating_sub(free),
                    total,
                    removable: m.can_eject(),
                }
            })
            .collect()
    }
}

/// One thing in the Bin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinEntry {
    pub id: String,
    pub size: u64,
}

/// The Bin, behind a small trait.
pub trait BinStore {
    fn list(&self) -> Result<Vec<BinEntry>, String>;
    /// Deletes one item for good (and everything in it, if it is a folder).
    fn delete(&self, id: &str) -> Result<(), String>;
}

/// The real Bin, through GIO's `trash:///`.
pub struct GioBin;

fn plain_name(id: &str) -> bool {
    !id.is_empty() && id != "." && id != ".." && !id.contains('/') && !id.contains('\0')
}

fn tree_size(f: &gio::File, depth: u32, budget: &mut u32) -> u64 {
    if *budget == 0 {
        return 0;
    }
    *budget -= 1;
    let Ok(info) = f.query_info(
        "standard::type,standard::size",
        gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
        gio::Cancellable::NONE,
    ) else {
        return 0;
    };
    if info.file_type() != gio::FileType::Directory {
        return u64::try_from(info.size()).unwrap_or(0);
    }
    if depth >= MAX_DEPTH {
        return 0;
    }
    let Ok(en) = f.enumerate_children(
        "standard::name",
        gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
        gio::Cancellable::NONE,
    ) else {
        return 0;
    };
    let mut sum = 0u64;
    while let Ok(Some(child)) = en.next_file(gio::Cancellable::NONE) {
        sum = sum.saturating_add(tree_size(&f.child(child.name()), depth + 1, budget));
    }
    sum
}

fn delete_tree(f: &gio::File, depth: u32) -> Result<(), String> {
    let info = f
        .query_info(
            "standard::type",
            gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
            gio::Cancellable::NONE,
        )
        .map_err(|_| FAILED.to_owned())?;
    if info.file_type() == gio::FileType::Directory {
        if depth >= MAX_DEPTH {
            return Err(FAILED.to_owned());
        }
        let en = f
            .enumerate_children(
                "standard::name",
                gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
                gio::Cancellable::NONE,
            )
            .map_err(|_| FAILED.to_owned())?;
        while let Ok(Some(child)) = en.next_file(gio::Cancellable::NONE) {
            delete_tree(&f.child(child.name()), depth + 1)?;
        }
    }
    f.delete(gio::Cancellable::NONE)
        .map_err(|_| FAILED.to_owned())
}

impl BinStore for GioBin {
    fn list(&self) -> Result<Vec<BinEntry>, String> {
        let root = gio::File::for_uri(TRASH_ROOT);
        let en = root
            .enumerate_children(
                "standard::name",
                gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
                gio::Cancellable::NONE,
            )
            .map_err(|_| BIN_GONE.to_owned())?;
        let mut budget = MAX_COUNTED;
        let mut out = Vec::new();
        while let Ok(Some(info)) = en.next_file(gio::Cancellable::NONE) {
            let name = info.name();
            let Some(id) = name.to_str().map(str::to_owned) else {
                continue;
            };
            let size = tree_size(&root.child(&name), 0, &mut budget);
            out.push(BinEntry { id, size });
        }
        Ok(out)
    }

    fn delete(&self, id: &str) -> Result<(), String> {
        if !plain_name(id) {
            return Err(rules::NOT_IN_BIN.to_owned());
        }
        delete_tree(&gio::File::for_uri(TRASH_ROOT).child(id), 0)
    }
}

/// Decimal gigabytes, as drive makers count (the same as About's).
fn gb(b: u64) -> u64 {
    (b as f64 / 1_000_000_000.0).round() as u64
}

/// "You are using 112 of 256 GB."; empty when the disk can't be read.
pub fn plain_words(used: u64, total: u64) -> String {
    if total == 0 {
        return String::new();
    }
    format!("You are using {} of {} GB.", gb(used.min(total)), gb(total))
}

/// A size in plain words: "340 KB", "12 MB", "1.2 GB".
fn size_text(b: u64) -> String {
    const KB: f64 = 1000.0;
    let f = b as f64;
    if f >= KB * KB * KB {
        format!("{:.1} GB", f / (KB * KB * KB))
    } else if f >= KB * KB {
        format!("{:.0} MB", f / (KB * KB))
    } else {
        format!("{:.0} KB", (f / KB).max(1.0))
    }
}

/// SP1's exact question for Empty Bin.
pub fn forever_words(n: usize) -> String {
    if n == 1 {
        "Delete 1 item forever? Snapshots don't cover the bin, so this can't be undone.".into()
    } else {
        format!("Delete {n} items forever? Snapshots don't cover the bin, so this can't be undone.")
    }
}

pub struct Storage {
    shell: Rc<dyn ShellPort>,
    fs: Rc<dyn FsStat>,
    drives: Rc<dyn DrivePort>,
    bin: Rc<dyn BinStore>,
    journal: PathBuf,
    synced_mark: PathBuf,
    /// The ids the last Empty Bin question counted.
    asked: RefCell<Option<Vec<String>>>,
}

impl Storage {
    pub fn new(
        shell: Rc<dyn ShellPort>,
        fs: Rc<dyn FsStat>,
        drives: Rc<dyn DrivePort>,
        bin: Rc<dyn BinStore>,
        journal: PathBuf,
    ) -> Storage {
        Storage {
            shell,
            fs,
            drives,
            bin,
            journal,
            synced_mark: PathBuf::from(rules::TIME_SYNCED_FILE),
            asked: RefCell::new(None),
        }
    }

    pub fn production(shell: Rc<dyn ShellPort>) -> Storage {
        #[allow(unused_mut)]
        let mut journal = PathBuf::from(JOURNAL);
        #[cfg(feature = "test-hooks")]
        if let Some(p) = std::env::var_os("PIKKO_CONVERSION_JOURNAL").filter(|p| !p.is_empty()) {
            journal = PathBuf::from(p);
        }
        Storage::new(
            shell,
            Rc::new(Statvfs),
            Rc::new(GioDrives),
            Rc::new(GioBin),
            journal,
        )
    }

    /// Whether the old desktop's row shows: the machine was converted, the
    /// removal is not done or undone, and 30 days have passed since the
    /// journal's first entry (`started_unix`) by a clock that can be trusted.
    pub fn old_desktop_due(&self, now: SystemTime) -> bool {
        use std::io::Read;
        let mut text = String::new();
        let read = std::fs::File::open(&self.journal)
            .and_then(|f| f.take(MAX_JOURNAL).read_to_string(&mut text));
        if read.is_err() {
            return false;
        }
        let Ok(j) = serde_json::from_str::<Value>(&text) else {
            return false;
        };
        let word = |k: &str| {
            j.get(k)
                .and_then(Value::as_str)
                .map(str::to_ascii_lowercase)
                .unwrap_or_default()
        };
        // An installed image has no old desktop; an undone or finished
        // conversion has nothing left to remove.
        if word("profile") != "converted" {
            return false;
        }
        if matches!(
            word("state").as_str(),
            "undone" | "undoing" | "gnomeremoved" | "gnome_removed"
        ) {
            return false;
        }
        let Some(started) = j.get("started_unix").and_then(Value::as_u64) else {
            return false;
        };
        if !rules::clock_trusted(now, self.synced_mark.exists()) {
            return false;
        }
        let Ok(now_s) = now.duration_since(UNIX_EPOCH).map(|d| d.as_secs()) else {
            return false;
        };
        started >= rules::TIME_FLOOR_UNIX
            && now_s >= started.saturating_add(rules::KEEP_DAYS * rules::DAY)
    }

    /// `StorageInfo`.
    pub fn info(&self) -> Result<Value, String> {
        self.info_at(SystemTime::now())
    }

    pub fn info_at(&self, now: SystemTime) -> Result<Value, String> {
        let (free, total) = self.fs.stat(Path::new("/"));
        let free = free.min(total);
        let used = total - free;
        let low = total > 0 && free < total / LOW_DIVISOR;
        let reply = StorageInfoReply {
            used,
            total,
            plain_words: plain_words(used, total),
            low,
            low_words: if low {
                DISK_COPY.to_owned()
            } else {
                String::new()
            },
            drives: self.drives.drives(),
            old_desktop: self.old_desktop_due(now).then(|| OldDesktopView {
                label: OLD_DESKTOP_LABEL.to_owned(),
                // The removal is SP6's (`ConversionPort`); no button until then.
                can_remove: false,
            }),
        };
        serde_json::to_value(reply).map_err(|_| FAILED.to_owned())
    }

    /// `StorageFreeUp`: the fixed ask, through the dock. The assistant asks
    /// first and can undo; nothing is deleted from here.
    pub fn free_up(&self) -> Result<Value, String> {
        self.shell.canned_ask(CannedAsk::FreeUpSpace)?;
        Ok(Value::Null)
    }

    fn bin_reply(entries: &[BinEntry]) -> BinInfoReply {
        let items = u32::try_from(entries.len()).unwrap_or(u32::MAX);
        let size = entries.iter().fold(0u64, |a, e| a.saturating_add(e.size));
        let size_words = match items {
            0 => "The Bin is empty.".to_owned(),
            1 => format!("1 item, {}", size_text(size)),
            n => format!("{n} items, {}", size_text(size)),
        };
        BinInfoReply {
            items,
            size,
            size_words,
            auto_delete_days: u32::try_from(rules::KEEP_DAYS).unwrap_or(30),
        }
    }

    /// `StorageBinInfo`.
    pub fn bin_info(&self) -> Result<Value, String> {
        let entries = self.bin.list()?;
        serde_json::to_value(Self::bin_reply(&entries)).map_err(|_| FAILED.to_owned())
    }

    /// `StorageBinEmptyRequest`: the question, and which items it counted.
    pub fn empty_request(&self) -> Result<Value, String> {
        let ids: Vec<String> = self.bin.list()?.into_iter().map(|e| e.id).collect();
        let count = u32::try_from(ids.len()).unwrap_or(u32::MAX);
        let ask = if ids.is_empty() {
            self.asked.borrow_mut().take();
            BinEmptyAsk {
                count: 0,
                message: "The Bin is empty.".into(),
                confirm: String::new(),
                cancel: "Keep them".into(),
            }
        } else {
            let message = forever_words(ids.len());
            *self.asked.borrow_mut() = Some(ids);
            BinEmptyAsk {
                count,
                message,
                confirm: "Delete forever".into(),
                cancel: "Keep them".into(),
            }
        };
        serde_json::to_value(ask).map_err(|_| FAILED.to_owned())
    }

    /// `StorageBinEmptyConfirm`: deletes exactly the counted items, and only
    /// after a question was asked; a second confirm finds nothing waiting.
    pub fn empty_confirm(&self) -> Result<Value, String> {
        let ids = self
            .asked
            .borrow_mut()
            .take()
            .ok_or_else(|| "Ask first: nothing is waiting to be emptied.".to_owned())?;
        let (mut ok, mut failed) = (0u32, 0u32);
        for id in ids {
            match self.bin.delete(&id) {
                Ok(()) => ok += 1,
                Err(_) => failed += 1,
            }
        }
        let message = match (ok, failed) {
            (1, 0) => "Deleted 1 item.".to_owned(),
            (n, 0) => format!("Deleted {n} items."),
            (0, f) => format!("Plutos couldn't delete {f} items."),
            (n, f) => format!("Deleted {n} items; {f} couldn't be deleted."),
        };
        serde_json::to_value(BinEmptyDone {
            message,
            deleted: ok,
            failed,
        })
        .map_err(|_| FAILED.to_owned())
    }
}

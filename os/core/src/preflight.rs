//! Checks before converting an Ubuntu desktop. Every refusal happens before
//! any change and says in plain words what to do next.

use crate::journal::{JOURNAL_PATH, Journal, JournalState};
use crate::power::{PowerFacts, power_facts_from, power_ok};
use crate::tools::Runner;
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

pub const NEED_FREE_MB: u64 = 2048;

pub const OTHER_DESKTOPS: &[&str] = &[
    "plasma-desktop",
    "xfce4-session",
    "cinnamon",
    "mate-session-manager",
    "lxqt-session",
    "budgie-desktop",
];

pub const OTHER_DISPLAY_MANAGERS: &[&str] = &["lightdm", "sddm", "lxdm"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemFacts {
    pub os_id: String,
    pub version_id: String,
    /// Target of `/etc/X11/default-display-manager`.
    pub display_manager: Option<String>,
    pub installed: BTreeSet<String>,
    pub free_mb_root: u64,
    pub power: PowerFacts,
    pub root_fstype: String,
    pub dpkg_locked: bool,
    pub apt_working: bool,
    pub existing_journal: Option<JournalState>,
    pub in_gnome_session: bool,
    /// Session files from `diverted-sessions.list` that exist in the root.
    pub session_files: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    NotUbuntu2604,
    OtherDisplayManager(String),
    OtherDesktopInstalled(String),
    NotEnoughSpace { need_mb: u64, have_mb: u64 },
    NeedPower,
    PackageManagerBusy,
    AlreadyConverted,
    UndoInProgress,
}

impl Refusal {
    /// Plain words for the person at the keyboard, ending with what to do.
    pub fn words(&self) -> String {
        match self {
            Refusal::NotUbuntu2604 => "This computer does not run Ubuntu 26.04, which is the only \
                version Plutos can switch on. Update Ubuntu to 26.04 and try again, or install \
                Plutos OS from a USB stick."
                .into(),
            Refusal::OtherDisplayManager(n) => format!(
                "This computer shows its sign-in screen with {n}, and Plutos only switches \
                 computers that use the standard Ubuntu sign-in screen. Nothing was changed. \
                 Install Plutos OS from a USB stick instead."
            ),
            Refusal::OtherDesktopInstalled(n) => format!(
                "Another desktop ({n}) is installed here, and Plutos only switches computers that \
                 have just the standard Ubuntu desktop. Nothing was changed. Remove the other \
                 desktop, or install Plutos OS from a USB stick."
            ),
            Refusal::NotEnoughSpace { need_mb, have_mb } => format!(
                "There is not enough free space. Plutos needs about {need_mb} MB and this \
                 computer has {have_mb} MB. Free some space (for example, empty the bin) and try \
                 again."
            ),
            Refusal::NeedPower => "Plug in the charger and try again. Switching to Plutos needs \
                the computer to stay on, so it waits for power or more than half a battery."
                .into(),
            Refusal::PackageManagerBusy => "Ubuntu is installing or updating something right \
                now. Wait until it finishes (a few minutes), then try again."
                .into(),
            Refusal::AlreadyConverted => "This computer already uses Plutos. To go back to the \
                Ubuntu desktop, open Settings and choose Updates and recovery."
                .into(),
            Refusal::UndoInProgress => "A switch to Plutos was interrupted. Run the switch again \
                to finish it, or choose to go back to the Ubuntu desktop from Settings."
                .into(),
        }
    }
}

/// Empty means go.
pub fn preflight(f: &SystemFacts) -> Vec<Refusal> {
    let mut out = Vec::new();
    match f.existing_journal {
        Some(JournalState::Applied) | Some(JournalState::GnomeRemoved) => {
            out.push(Refusal::AlreadyConverted)
        }
        Some(JournalState::Applying) | Some(JournalState::Undoing) => {
            out.push(Refusal::UndoInProgress)
        }
        Some(JournalState::Undone) | None => {}
    }
    if f.os_id != "ubuntu" || f.version_id != "26.04" {
        out.push(Refusal::NotUbuntu2604);
    }
    if let Some(dm) = &f.display_manager
        && dm != "gdm3"
    {
        out.push(Refusal::OtherDisplayManager(dm.clone()));
    }
    for d in OTHER_DESKTOPS {
        if f.installed.contains(*d) {
            out.push(Refusal::OtherDesktopInstalled((*d).to_string()));
        }
    }
    if f.free_mb_root < NEED_FREE_MB {
        out.push(Refusal::NotEnoughSpace {
            need_mb: NEED_FREE_MB,
            have_mb: f.free_mb_root,
        });
    }
    if !power_ok(&f.power) {
        out.push(Refusal::NeedPower);
    }
    if f.dpkg_locked || !f.apt_working {
        out.push(Refusal::PackageManagerBusy);
    }
    out
}

fn os_release_value(text: &str, key: &str) -> String {
    for line in text.lines() {
        if let Some(v) = line.strip_prefix(key).and_then(|r| r.strip_prefix('=')) {
            return v.trim().trim_matches('"').trim_matches('\'').to_string();
        }
    }
    String::new()
}

fn dm_name(root: &Path) -> Option<String> {
    let text = fs::read_to_string(root.join("etc/X11/default-display-manager")).ok()?;
    let line = text.lines().next()?.trim();
    Path::new(line).file_name()?.to_str().map(str::to_string)
}

#[cfg(unix)]
fn free_mb(root: &Path) -> io::Result<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let c = CString::new(root.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path has a NUL"))?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid C string and `s` a valid out-pointer.
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // f_bavail is u64 on 64-bit Linux and narrower elsewhere.
    #[allow(clippy::unnecessary_cast)]
    let free_blocks = s.f_bavail as u64;
    Ok(free_blocks.saturating_mul(s.f_frsize) / (1024 * 1024))
}

/// True when another process holds the lock file. A missing file is not locked.
///
/// dpkg and apt take POSIX record locks (`fcntl(F_SETLK)`), which on Linux do
/// not conflict with `flock(2)`. So ask with `F_GETLK` and a write-lock probe:
/// it reports a conflicting lock held by another process and takes nothing.
#[cfg(unix)]
fn lock_held(path: &Path) -> bool {
    use std::os::unix::io::AsRawFd;
    let Ok(f) = fs::OpenOptions::new().read(true).open(path) else {
        return false;
    };
    // SAFETY: zeroed `flock` is a valid initial value for the probe.
    let mut fl: libc::flock = unsafe { std::mem::zeroed() };
    fl.l_type = libc::F_WRLCK as _;
    fl.l_whence = libc::SEEK_SET as _;
    fl.l_start = 0;
    fl.l_len = 0; // whole file
    // SAFETY: valid descriptor owned by `f`; `fl` is a valid in/out pointer.
    let r = unsafe { libc::fcntl(f.as_raw_fd(), libc::F_GETLK, &mut fl) };
    r == 0 && fl.l_type != libc::F_UNLCK as libc::c_short
}

fn root_fstype(root: &Path) -> String {
    let text = fs::read_to_string(root.join("proc/self/mountinfo")).unwrap_or_default();
    for line in text.lines() {
        let Some((pre, post)) = line.split_once(" - ") else {
            continue;
        };
        let f: Vec<&str> = pre.split_whitespace().collect();
        if f.get(4) == Some(&"/") {
            return post
                .split_whitespace()
                .next()
                .unwrap_or("unknown")
                .to_string();
        }
    }
    "unknown".into()
}

pub fn facts_from_root(root: &Path, r: &dyn Runner) -> io::Result<SystemFacts> {
    let osr = fs::read_to_string(root.join("etc/os-release")).unwrap_or_default();
    let (installed, apt_working) = match r.run(&["dpkg-query", "-W", "-f=${Package}\\n"]) {
        Ok(o) if o.status.success() => (
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect(),
            true,
        ),
        _ => (BTreeSet::new(), false),
    };
    let dpkg_dir = root.join("var/lib/dpkg");
    let dpkg_locked =
        lock_held(&dpkg_dir.join("lock-frontend")) || lock_held(&dpkg_dir.join("lock"));
    let existing_journal =
        Journal::load(&root.join(JOURNAL_PATH.trim_start_matches('/')))?.map(|j| j.state);
    let in_gnome_session = ["XDG_CURRENT_DESKTOP", "XDG_SESSION_DESKTOP"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .any(|v| v.to_ascii_lowercase().contains("gnome"));
    Ok(SystemFacts {
        os_id: os_release_value(&osr, "ID"),
        version_id: os_release_value(&osr, "VERSION_ID"),
        display_manager: dm_name(root),
        installed,
        free_mb_root: free_mb(root)?,
        power: power_facts_from(root),
        root_fstype: root_fstype(root),
        dpkg_locked,
        apt_working,
        existing_journal,
        in_gnome_session,
        session_files: crate::steps::diverted_sessions()
            .into_iter()
            .filter(|p| root.join(p.trim_start_matches('/')).exists())
            .map(String::from)
            .collect(),
    })
}

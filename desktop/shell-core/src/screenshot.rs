//! Print (design 9.2.13): where a screenshot goes, what it is called, and
//! the notification that says so.
//!
//! The PNG is written only to the user's `Pictures/Screenshots` folder,
//! never anywhere else and never sent anywhere (not to agentd, not to the
//! network). `Pictures` itself may be a symlink (people move it to another
//! disk); the `Screenshots` folder is made when missing and opened with
//! `O_NOFOLLOW`, so a symlink planted in its place is refused, as is a
//! folder owned by someone else. The file is created new (`O_EXCL`, never
//! through a symlink), 0644 under the umask; a name already taken gets
//! " (2)", " (3)", … so nothing is overwritten.

use std::io::{self, Write};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;
use rustix::fs::{AtFlags, Mode, OFlags, fstat, mkdirat, openat, unlinkat};
use rustix::io::Errno;

use crate::clip::{my_uid, open_dir};
use crate::notify::Incoming;

/// The folder under Pictures.
pub const FOLDER: &str = "Screenshots";
/// The notification: fixed words, then the file name as its body.
pub const SAVED: &str = "Screenshot saved";
pub const NOT_SAVED: &str = "Screenshot not saved";
pub const NOT_SAVED_BODY: &str = "Plutos couldn't save the screenshot.";
/// Who the notification is from.
pub const FROM: &str = "Screenshots";
/// Its one action, which opens the file.
pub const OPEN_ACTION: &str = "open";
pub const OPEN_LABEL: &str = "Open";
/// Names tried for one second's screenshots.
const MAX_SAME_NAME: u32 = 99;

/// `Screenshot from 2026-12-02 09-05-07.png` (`n` = 1), or with ` (n)`.
pub fn file_name(at: NaiveDateTime, n: u32) -> String {
    let stamp = at.format("%Y-%m-%d %H-%M-%S");
    if n <= 1 {
        format!("Screenshot from {stamp}.png")
    } else {
        format!("Screenshot from {stamp} ({n}).png")
    }
}

/// The notification for a saved screenshot named `file_name`.
pub fn saved_notification(file_name: &str) -> Incoming {
    Incoming {
        app_name: FROM.to_owned(),
        summary: SAVED.to_owned(),
        body: file_name.to_owned(),
        actions: vec![(OPEN_ACTION.to_owned(), OPEN_LABEL.to_owned())],
        expire_timeout: -1,
        replaces_id: 0,
        desktop_entry: None,
        critical: false,
    }
}

/// The notification when nothing could be captured or saved.
pub fn failed_notification() -> Incoming {
    Incoming {
        app_name: FROM.to_owned(),
        summary: NOT_SAVED.to_owned(),
        body: NOT_SAVED_BODY.to_owned(),
        actions: Vec::new(),
        expire_timeout: -1,
        replaces_id: 0,
        desktop_entry: None,
        critical: false,
    }
}

/// Writes `png` to `pictures/Screenshots/<file_name(at)>` (see the module
/// notes) and returns its path.
pub fn save(pictures: &Path, png: &[u8], at: NaiveDateTime) -> io::Result<PathBuf> {
    let me = my_uid();
    if let Err(e) = std::fs::symlink_metadata(pictures) {
        if e.kind() != io::ErrorKind::NotFound {
            return Err(e);
        }
        match std::fs::create_dir(pictures) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    let pics = open_dir(pictures, false, me)?;
    let folder = screenshots_dir(&pics, me)?;
    for n in 1..=MAX_SAME_NAME {
        let name = file_name(at, n);
        let fd = match openat(
            &folder,
            name.as_str(),
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::from_raw_mode(0o644),
        ) {
            Ok(fd) => fd,
            Err(Errno::EXIST) => continue,
            Err(e) => return Err(e.into()),
        };
        let mut file = std::fs::File::from(fd);
        if let Err(e) = file.write_all(png).and_then(|()| file.flush()) {
            drop(file);
            let _ = unlinkat(&folder, name.as_str(), AtFlags::empty());
            return Err(e);
        }
        return Ok(pictures.join(FOLDER).join(name));
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// `Screenshots` in the opened Pictures folder: made (0755 under the
/// umask) when missing, then opened without following a symlink, and
/// refused unless it is the user's own folder.
fn screenshots_dir(pictures: &OwnedFd, me: u32) -> io::Result<OwnedFd> {
    match mkdirat(pictures, FOLDER, Mode::from_raw_mode(0o755)) {
        Ok(()) | Err(Errno::EXIST) => {}
        Err(e) => return Err(e.into()),
    }
    let fd = openat(
        pictures,
        FOLDER,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    if fstat(&fd)?.st_uid != me {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(fd)
}

/// Now, in local time: the screenshot's name.
pub fn now() -> NaiveDateTime {
    chrono::Local::now().naive_local()
}

/// The picture's pixels for a rectangle dragged in the screen's logical
/// pixels: `(x, y, width, height)` from the top-left corner, bounded to the
/// screen (`logical` is its size as the shell sees it, `pixels` the
/// picture's size; they differ on a scaled screen). `None` when nothing is
/// left (an empty drag, or one wholly off the screen), so nothing is saved.
pub fn picture_rect(
    rect: (u32, u32, u32, u32),
    logical: (u32, u32),
    pixels: (u32, u32),
) -> Option<(u32, u32, u32, u32)> {
    let (x, y, w, h) = rect;
    let (lw, lh) = logical;
    let (pw, ph) = pixels;
    if lw == 0 || lh == 0 || pw == 0 || ph == 0 || w == 0 || h == 0 || x >= lw || y >= lh {
        return None;
    }
    let x2 = x.saturating_add(w).min(lw);
    let y2 = y.saturating_add(h).min(lh);
    // Rounded outwards so the whole dragged area is kept; u64 so a 16K
    // screen can't overflow.
    let scale = |v: u32, l: u32, p: u32| (u64::from(v) * u64::from(p)).div_ceil(u64::from(l));
    let px1 = (u64::from(x) * u64::from(pw) / u64::from(lw)) as u32;
    let py1 = (u64::from(y) * u64::from(ph) / u64::from(lh)) as u32;
    let px2 = (scale(x2, lw, pw) as u32).min(pw);
    let py2 = (scale(y2, lh, ph) as u32).min(ph);
    (px2 > px1 && py2 > py1).then_some((px1, py1, px2 - px1, py2 - py1))
}

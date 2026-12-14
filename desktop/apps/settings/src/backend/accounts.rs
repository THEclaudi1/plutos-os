//! Settings' Accounts page: the people on this computer (from
//! AccountsService), the signed-in person's own name and picture, and their
//! own password.
//!
//! - **Who.** `org.freedesktop.Accounts` on the system bus lists the users.
//!   Names are cleaned (control and direction-override characters removed,
//!   spaces collapsed, at most 64 characters); a person without a full name
//!   shows their user name. The signed-in person is marked `you` and is the
//!   only one whose name or picture can change here.
//! - **Picture.** The host's own file chooser returns a path (the page never
//!   names one). The picture is decoded with gdk-pixbuf (refused above 40
//!   megapixels), cropped to a square, scaled to 256 px, saved as a JPEG copy
//!   under `~/.local/share/pikko/` and handed to AccountsService with
//!   `SetIconFile`. The original is never touched.
//! - **Password.** [`change_password`] checks the three typed fields (they
//!   arrive from the host's native dialog, never from the page) and then asks
//!   a [`PasswordChanger`] (PAM in the host, a fake in tests). Only the
//!   signed-in person's own password is ever changed. Every field is a
//!   `SecretString`, which is wiped when dropped, and nothing here logs any
//!   of them or the words PAM answers with.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use async_trait::async_trait;
use gdk_pixbuf::{InterpType, Pixbuf};
use gio::glib;
use pikko_app_bridge::{AccountView, AccountsListReply, PasswordChangeReply};
use pikko_ipc::SecretString;
use pikko_syscore::wallpaper::MAX_PHOTO_PIXELS;
use serde_json::Value;
use zbus::{Connection, Proxy};

const FAILED: &str = "I couldn't change that.";
const NO_ACCOUNTS: &str = "I can't reach the accounts service.";
const NOT_A_PICTURE: &str = "I couldn't read that picture. Try a JPEG or PNG.";
const TOO_BIG: &str = "That picture is too big. Try one under 40 megapixels.";
const NOT_SAVED: &str = "I couldn't keep that picture.";
const NO_NAME: &str = "Type a name first.";

/// The sign-in methods row: only a password for now.
pub const SIGN_IN: &str = "Password";

/// The side of the square picture, in pixels.
pub const PICTURE_SIDE: i32 = 256;
/// The longest name shown or set, in characters.
const MAX_NAME_CHARS: usize = 64;
/// The shortest new password, in characters.
pub const MIN_PASSWORD_CHARS: usize = 8;
/// The longest password accepted, in bytes (what PAM is willing to read).
const MAX_PASSWORD_BYTES: usize = 512;

const ACCOUNTS: &str = "org.freedesktop.Accounts";
const ACCOUNTS_PATH: &str = "/org/freedesktop/Accounts";
const USER: &str = "org.freedesktop.Accounts.User";

/// What the page is told when a new password is refused before PAM is asked.
pub const MISMATCH: &str = "The two new passwords don't match. Type the same one twice.";
pub const SAME: &str = "The new password is the same as the current one. Choose a different one.";
pub const TOO_SHORT: &str = "That password is too short. Use at least 8 characters.";
pub const TOO_LONG: &str = "That password is too long. Use fewer than 500 characters.";
pub const NO_CURRENT: &str = "Type your current password first.";
pub const CHANGED: &str = "Your password was changed.";
pub const WRONG_CURRENT: &str = "That isn't your current password.";
pub const TOO_MANY: &str = "Too many wrong tries. Wait a little and try again.";
pub const PAM_UNAVAILABLE: &str = "I couldn't change the password on this computer.";
pub const PAM_REFUSED: &str = "The computer didn't accept that new password. Try a longer one, with a mix of letters and numbers.";

/// Why PAM did not change the password. Carries no text of its own except
/// [`ChangeError::Refused`]'s hint, which only [`plain_refusal`] reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeError {
    /// The current password was wrong.
    WrongCurrent,
    /// Too many wrong tries.
    TooManyTries,
    /// The new password failed the computer's rules; the string is what the
    /// password-quality module said (never shown as it is).
    Refused(String),
    /// PAM could not do it at all.
    Unavailable,
}

/// Changes the signed-in person's own password. Blocking. The two secrets are
/// consumed: they are wiped when dropped.
pub trait PasswordChanger {
    fn change(&self, current: SecretString, new: SecretString) -> Result<(), ChangeError>;
}

/// PAM's words for a refused password, in plain words. PAM's own text is
/// never passed on.
pub fn plain_refusal(hint: &str) -> String {
    let h = hint.to_ascii_lowercase();
    let say = |s: &str| s.to_owned();
    if h.contains("too short") || h.contains("shorter than") {
        say("That password is too short for this computer. Try a longer one.")
    } else if h.contains("dictionary")
        || h.contains("simplistic")
        || h.contains("too simple")
        || h.contains("systematic")
    {
        say("That password is too easy to guess. Try mixing words, numbers and symbols.")
    } else if h.contains("palindrome")
        || h.contains("case changes")
        || h.contains("similar")
        || h.contains("rotated")
    {
        say("That password is too much like your old one or a common pattern. Try a different one.")
    } else if h.contains("username") || h.contains("user name") || h.contains("your name") {
        say("That password is too much like your name. Try a different one.")
    } else if h.contains("recently") || h.contains("history") || h.contains("used before") {
        say("You've used that password before. Choose a new one.")
    } else {
        PAM_REFUSED.to_owned()
    }
}

/// Checks the three typed fields and, if they pass, asks `changer`. The
/// refusals before PAM never call it. Fields are dropped (and wiped) when
/// this returns.
pub fn change_password(
    changer: &dyn PasswordChanger,
    current: SecretString,
    new: SecretString,
    repeat: SecretString,
) -> PasswordChangeReply {
    let no = |m: &str| PasswordChangeReply {
        changed: false,
        message: m.to_owned(),
    };
    if current.expose().is_empty() {
        return no(NO_CURRENT);
    }
    if new.expose() != repeat.expose() {
        return no(MISMATCH);
    }
    if new.expose() == current.expose() {
        return no(SAME);
    }
    if new.expose().chars().count() < MIN_PASSWORD_CHARS {
        return no(TOO_SHORT);
    }
    if new.expose().len() > MAX_PASSWORD_BYTES || current.expose().len() > MAX_PASSWORD_BYTES {
        return no(TOO_LONG);
    }
    // The repeat has done its job.
    drop(repeat);
    match changer.change(current, new) {
        Ok(()) => PasswordChangeReply {
            changed: true,
            message: CHANGED.to_owned(),
        },
        Err(ChangeError::WrongCurrent) => no(WRONG_CURRENT),
        Err(ChangeError::TooManyTries) => no(TOO_MANY),
        Err(ChangeError::Refused(hint)) => no(&plain_refusal(&hint)),
        Err(ChangeError::Unavailable) => no(PAM_UNAVAILABLE),
    }
}

/// A name as shown: control and direction-override characters removed, runs
/// of spaces made one, trimmed, at most 64 characters.
pub fn clean_name(raw: &str) -> String {
    let kept: String = raw
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| {
            !c.is_control()
                && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}')
        })
        .collect();
    let mut out = String::new();
    for word in kept.split(' ').filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out.chars()
        .take(MAX_NAME_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// One user as AccountsService says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawUser {
    pub user_name: String,
    pub real_name: String,
    pub admin: bool,
    pub you: bool,
    pub icon_file: String,
}

/// AccountsService, as Settings uses it.
#[async_trait(?Send)]
pub trait AccountsPort {
    /// The people with accounts (system accounts left out), the signed-in
    /// one marked.
    async fn users(&self) -> Result<Vec<RawUser>, String>;
    /// `SetRealName` on the signed-in person's own account.
    async fn set_real_name(&self, name: &str) -> Result<(), String>;
    /// `SetIconFile` on the signed-in person's own account.
    async fn set_icon_file(&self, path: &Path) -> Result<(), String>;
}

/// The real AccountsService.
pub struct ZbusAccounts;

impl ZbusAccounts {
    async fn proxy(
        conn: &Connection,
        path: &str,
        interface: &'static str,
    ) -> Result<Proxy<'static>, String> {
        zbus::proxy::Builder::new(conn)
            .destination(ACCOUNTS)
            .path(path.to_owned())
            .interface(interface)
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .map_err(|_| NO_ACCOUNTS.to_owned())
    }

    /// The signed-in person's own account object.
    async fn mine(conn: &Connection) -> Result<Proxy<'static>, String> {
        let manager = Self::proxy(conn, ACCOUNTS_PATH, ACCOUNTS).await?;
        let uid = i64::from(rustix::process::getuid().as_raw());
        let path: zbus::OwnedObjectPath = manager
            .call("FindUserById", &(uid,))
            .await
            .map_err(|_| NO_ACCOUNTS.to_owned())?;
        Self::proxy(conn, path.as_str(), USER).await
    }
}

#[async_trait(?Send)]
impl AccountsPort for ZbusAccounts {
    async fn users(&self) -> Result<Vec<RawUser>, String> {
        let conn = Connection::system()
            .await
            .map_err(|_| NO_ACCOUNTS.to_owned())?;
        let manager = Self::proxy(&conn, ACCOUNTS_PATH, ACCOUNTS).await?;
        let paths: Vec<zbus::OwnedObjectPath> = manager
            .call("ListCachedUsers", &())
            .await
            .map_err(|_| NO_ACCOUNTS.to_owned())?;
        let my_uid = u64::from(rustix::process::getuid().as_raw());
        let mut out = Vec::new();
        for path in paths.iter().take(64) {
            let p = Self::proxy(&conn, path.as_str(), USER).await?;
            let system: bool = p.get_property("SystemAccount").await.unwrap_or(false);
            let uid: u64 = p.get_property("Uid").await.unwrap_or(u64::MAX);
            if system && uid != my_uid {
                continue;
            }
            let user_name: String = p
                .get_property("UserName")
                .await
                .map_err(|_| NO_ACCOUNTS.to_owned())?;
            let real_name: String = p.get_property("RealName").await.unwrap_or_default();
            let kind: i32 = p.get_property("AccountType").await.unwrap_or(0);
            let icon_file: String = p.get_property("IconFile").await.unwrap_or_default();
            out.push(RawUser {
                user_name,
                real_name,
                admin: kind == 1,
                you: uid == my_uid,
                icon_file,
            });
        }
        Ok(out)
    }

    async fn set_real_name(&self, name: &str) -> Result<(), String> {
        let conn = Connection::system()
            .await
            .map_err(|_| NO_ACCOUNTS.to_owned())?;
        let p = Self::mine(&conn).await?;
        let r: Result<(), zbus::Error> = p.call("SetRealName", &(name,)).await;
        r.map_err(|e| {
            eprintln!("pikko-settings: SetRealName failed: {e}");
            FAILED.to_owned()
        })
    }

    async fn set_icon_file(&self, path: &Path) -> Result<(), String> {
        let Some(path) = path.to_str() else {
            return Err(NOT_SAVED.to_owned());
        };
        let conn = Connection::system()
            .await
            .map_err(|_| NO_ACCOUNTS.to_owned())?;
        let p = Self::mine(&conn).await?;
        let r: Result<(), zbus::Error> = p.call("SetIconFile", &(path,)).await;
        r.map_err(|e| {
            eprintln!("pikko-settings: SetIconFile failed: {e}");
            FAILED.to_owned()
        })
    }
}

/// Where the picture copies live: `~/.local/share/pikko/`.
pub fn picture_dir() -> PathBuf {
    glib::user_data_dir().join("pikko")
}

const PICTURE_PREFIX: &str = "account-picture-";

/// Whether `name` is a picture copy this module makes
/// (`account-picture-<16 hex>.jpg`).
pub fn is_picture_name(name: &str) -> bool {
    name.strip_prefix(PICTURE_PREFIX)
        .and_then(|r| r.strip_suffix(".jpg"))
        .is_some_and(|h| h.len() == 16 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

pub struct Accounts {
    port: Rc<dyn AccountsPort>,
    dir: PathBuf,
}

impl Accounts {
    pub fn new(port: Rc<dyn AccountsPort>, dir: PathBuf) -> Accounts {
        Accounts { port, dir }
    }

    pub fn production() -> Accounts {
        Accounts::new(Rc::new(ZbusAccounts), picture_dir())
    }

    /// The signed-in person's user name, for the password change.
    pub async fn my_user_name(&self) -> Result<String, String> {
        self.port
            .users()
            .await?
            .into_iter()
            .find(|u| u.you)
            .map(|u| u.user_name)
            .ok_or_else(|| NO_ACCOUNTS.to_owned())
    }

    fn view(&self, u: &RawUser) -> AccountView {
        let cleaned = clean_name(&u.real_name);
        let name = if cleaned.is_empty() {
            clean_name(&u.user_name)
        } else {
            cleaned
        };
        // Only the picture this module made, and only for the signed-in
        // person, is ever offered to the page.
        let picture = u
            .you
            .then(|| {
                Path::new(&u.icon_file)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .filter(|n| {
                        is_picture_name(n)
                            && Path::new(&u.icon_file).parent() == Some(self.dir.as_path())
                    })
                    .map(str::to_owned)
            })
            .flatten();
        AccountView {
            name,
            you: u.you,
            admin: u.admin,
            picture,
        }
    }

    /// `AccountsList`.
    pub async fn list(&self) -> Result<Value, String> {
        let mut users: Vec<AccountView> = self
            .port
            .users()
            .await?
            .iter()
            .map(|u| self.view(u))
            .collect();
        // You first, then the others by name.
        users.sort_by(|a, b| {
            b.you
                .cmp(&a.you)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        serde_json::to_value(AccountsListReply {
            users,
            sign_in: SIGN_IN.to_owned(),
        })
        .map_err(|_| FAILED.to_owned())
    }

    /// `AccountsSetName`: the signed-in person's own full name.
    pub async fn set_name(&self, name: &str) -> Result<Value, String> {
        let name = clean_name(name);
        if name.is_empty() {
            return Err(NO_NAME.to_owned());
        }
        self.port.set_real_name(&name).await?;
        self.list().await
    }

    /// The host's chooser returned `src`: keep a 256 px square copy and set
    /// it as the signed-in person's picture. The decoding runs off the main
    /// loop.
    pub async fn set_picture(&self, src: PathBuf) -> Result<Value, String> {
        let dir = self.dir.clone();
        let copy = gio::spawn_blocking(move || make_picture(&dir, &src))
            .await
            .map_err(|_| NOT_SAVED.to_owned())??;
        self.port.set_icon_file(&copy).await?;
        // Only the picture now in use is kept.
        if let Ok(rd) = std::fs::read_dir(&self.dir) {
            for e in rd.flatten() {
                let n = e.file_name();
                if let Some(n) = n.to_str()
                    && is_picture_name(n)
                    && e.path() != copy
                {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        self.list().await
    }

    /// The bytes of one of the signed-in person's own picture copies, for the
    /// page to show. `None` for any name that is not one.
    pub fn picture_bytes(&self, name: &str) -> Option<Vec<u8>> {
        use std::io::Read;
        if !is_picture_name(name) {
            return None;
        }
        let path = self.dir.join(name);
        if !std::fs::symlink_metadata(&path).ok()?.is_file() {
            return None;
        }
        let mut v = Vec::new();
        std::fs::File::open(path)
            .ok()?
            .take(1024 * 1024)
            .read_to_end(&mut v)
            .ok()?;
        Some(v)
    }
}

/// Decodes `src`, makes the 256 px square JPEG and writes it under `dir`
/// (beside, then renamed). Replies with the copy's path.
pub fn make_picture(dir: &Path, src: &Path) -> Result<PathBuf, String> {
    // The header says the size; nothing big is decoded.
    let (_, w, h) = Pixbuf::file_info(src).ok_or_else(|| NOT_A_PICTURE.to_string())?;
    let (w, h) = (u64::try_from(w).unwrap_or(0), u64::try_from(h).unwrap_or(0));
    if w == 0 || h == 0 {
        return Err(NOT_A_PICTURE.into());
    }
    if w * h > MAX_PHOTO_PIXELS {
        return Err(TOO_BIG.into());
    }
    // Decode no bigger than needed: the shorter side at 256 px.
    let loaded = if w < h {
        Pixbuf::from_file_at_scale(src, PICTURE_SIDE, -1, true)
    } else {
        Pixbuf::from_file_at_scale(src, -1, PICTURE_SIDE, true)
    }
    .map_err(|_| NOT_A_PICTURE.to_string())?;
    let upright = loaded.apply_embedded_orientation().unwrap_or(loaded);
    let flat = if upright.has_alpha() {
        upright
            .composite_color_simple(
                upright.width(),
                upright.height(),
                InterpType::Bilinear,
                255,
                16,
                0xffff_ffff,
                0xffff_ffff,
            )
            .unwrap_or(upright)
    } else {
        upright
    };
    let (fw, fh) = (flat.width(), flat.height());
    let shorter = fw.min(fh).max(1);
    let scaled = if shorter == PICTURE_SIDE {
        flat
    } else {
        let sw = ((i64::from(fw) * i64::from(PICTURE_SIDE) + i64::from(shorter) / 2)
            / i64::from(shorter)) as i32;
        let sh = ((i64::from(fh) * i64::from(PICTURE_SIDE) + i64::from(shorter) / 2)
            / i64::from(shorter)) as i32;
        flat.scale_simple(
            sw.max(PICTURE_SIDE),
            sh.max(PICTURE_SIDE),
            InterpType::Bilinear,
        )
        .ok_or_else(|| NOT_A_PICTURE.to_string())?
    };
    let x = (scaled.width() - PICTURE_SIDE) / 2;
    let y = (scaled.height() - PICTURE_SIDE) / 2;
    let square = scaled
        .new_subpixbuf(x, y, PICTURE_SIDE, PICTURE_SIDE)
        .copy()
        .ok_or_else(|| NOT_A_PICTURE.to_string())?;
    let jpeg = square
        .save_to_bufferv("jpeg", &[("quality", "90")])
        .map_err(|_| NOT_SAVED.to_string())?;
    let hash = glib::compute_checksum_for_data(glib::ChecksumType::Sha256, &jpeg)
        .ok_or_else(|| NOT_SAVED.to_string())?;
    let name = format!("{PICTURE_PREFIX}{}.jpg", &hash[..16]);
    if !is_picture_name(&name) {
        return Err(NOT_SAVED.into());
    }

    use std::io::Write;
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|_| NOT_SAVED.to_string())?;
    let target = dir.join(&name);
    let part = dir.join(format!(".{name}.part"));
    let written = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&part)?;
        f.write_all(&jpeg)?;
        f.sync_all()?;
        std::fs::rename(&part, &target)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
        return Err(NOT_SAVED.into());
    }
    Ok(target)
}

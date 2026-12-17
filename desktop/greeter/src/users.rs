//! The people on the greeter and their pictures.
//!
//! Avatars come from AccountsService's icon folder only. A picture is served
//! as `pikko://shell/greeter/avatar/<token>`; the token is issued here and
//! maps to a path that was checked when the list was made and is checked
//! again when the bytes are read (a symlink that now points elsewhere, a file
//! swapped for a folder, anything over 1 MiB or not a PNG or JPEG is refused).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use pikko_login::{accounts, sessions};
use pikko_signin_core::users::{LoginUser, merge_users};
use zbus::Connection;

pub const ICON_DIR: &str = "/var/lib/AccountsService/icons";
const MAX_AVATAR_BYTES: u64 = 1 << 20;

/// `path` resolved, when it is a plain file inside `base`.
pub fn avatar_allowed(path: &Path, base: &Path) -> Option<PathBuf> {
    let base = fs::canonicalize(base).ok()?;
    let real = fs::canonicalize(path).ok()?;
    (real.starts_with(&base) && real != base && fs::metadata(&real).ok()?.is_file()).then_some(real)
}

/// The picture's bytes and type, when `path` is allowed and is a small PNG or JPEG.
pub fn read_avatar(path: &Path, base: &Path) -> Option<(Vec<u8>, &'static str)> {
    let real = avatar_allowed(path, base)?;
    if fs::metadata(&real).ok()?.len() > MAX_AVATAR_BYTES {
        return None;
    }
    let bytes = fs::read(real).ok()?;
    let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"\xFF\xD8\xFF") {
        "image/jpeg"
    } else {
        return None;
    };
    Some((bytes, mime))
}

/// The address a page uses for `token`.
pub fn avatar_url(token: &str) -> String {
    format!("pikko://shell/greeter/avatar/{token}")
}

/// Hands out tokens for allowed pictures and answers for them later.
#[derive(Default)]
pub struct Avatars {
    paths: HashMap<String, PathBuf>,
    base: PathBuf,
}

impl Avatars {
    pub fn new(base: &Path) -> Avatars {
        Avatars {
            paths: HashMap::new(),
            base: base.to_path_buf(),
        }
    }

    /// The picture address for `user`, or `None` (the default avatar) when
    /// the icon is missing or outside the icon folder.
    pub fn url_for(&mut self, user: &LoginUser) -> Option<String> {
        let icon = user.avatar.as_ref()?;
        let real = avatar_allowed(icon, &self.base)?;
        let token = format!("u{}", user.uid);
        self.paths.insert(token.clone(), real);
        Some(avatar_url(&token))
    }

    /// The scheme handler's answer for an asset key (`greeter/avatar/<token>`).
    pub fn serve(&self, key: &str) -> Option<(Vec<u8>, &'static str)> {
        let token = key.strip_prefix("greeter/avatar/")?;
        read_avatar(self.paths.get(token)?, &self.base)
    }
}

/// Everyone who can sign in, and the uids that are signed in now. Without
/// AccountsService the list comes from `/etc/passwd`; without logind nobody
/// is signed in.
pub async fn load(conn: Option<&Connection>) -> (Vec<LoginUser>, Vec<sessions::LiveSession>) {
    let (accounts, live) = match conn {
        Some(c) => (
            accounts::list(c).await,
            sessions::live(c).await.unwrap_or_default(),
        ),
        None => (None, Vec::new()),
    };
    let passwd = fs::read_to_string("/etc/passwd").unwrap_or_default();
    let defs = fs::read_to_string("/etc/login.defs").unwrap_or_default();
    let users = merge_users(accounts, &passwd, &defs, &sessions::live_uids(&live));
    (users, live)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("pikko-greeter-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

    #[test]
    fn only_files_inside_the_icon_folder_are_served() {
        let root = temp("avatars");
        let icons = root.join("icons");
        fs::create_dir(&icons).unwrap();
        fs::write(icons.join("asha"), PNG).unwrap();
        fs::write(root.join("outside.png"), PNG).unwrap();
        std::os::unix::fs::symlink(root.join("outside.png"), icons.join("sneaky")).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", icons.join("passwd")).unwrap();

        let user = |uid: u32, icon: PathBuf| LoginUser {
            uid,
            name: format!("u{uid}"),
            display: format!("U{uid}"),
            avatar: Some(icon),
            signed_in: false,
        };
        let mut a = Avatars::new(&icons);
        let ok = a
            .url_for(&user(1, icons.join("asha")))
            .expect("inside is allowed");
        assert_eq!(ok, "pikko://shell/greeter/avatar/u1");
        assert_eq!(a.url_for(&user(2, root.join("outside.png"))), None);
        assert_eq!(
            a.url_for(&user(3, icons.join("sneaky"))),
            None,
            "a link out is refused"
        );
        assert_eq!(a.url_for(&user(4, icons.join("passwd"))), None);
        assert_eq!(a.url_for(&user(5, PathBuf::from("/etc/passwd"))), None);
        assert_eq!(a.url_for(&user(6, icons.join("../outside.png"))), None);
        assert_eq!(
            a.url_for(&user(7, icons.clone())),
            None,
            "the folder itself is not a picture"
        );

        let (bytes, mime) = a.serve("greeter/avatar/u1").unwrap();
        assert_eq!((bytes.as_slice(), mime), (PNG, "image/png"));
        assert!(a.serve("greeter/avatar/u3").is_none());
        assert!(a.serve("greeter/avatar/../u1").is_none());
        assert!(a.serve("greeter/other/u1").is_none());

        // The file is swapped for a link out after the list was made.
        fs::remove_file(icons.join("asha")).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", icons.join("asha")).unwrap();
        assert!(a.serve("greeter/avatar/u1").is_none());
    }

    #[test]
    fn not_a_picture_or_too_big_is_refused() {
        let root = temp("avatars2");
        fs::write(root.join("text"), "hello").unwrap();
        fs::write(root.join("big"), [0xFF, 0xD8, 0xFF, 0].repeat(400_000)).unwrap();
        fs::write(root.join("jpeg"), b"\xFF\xD8\xFF\xE0data").unwrap();
        assert!(read_avatar(&root.join("text"), &root).is_none());
        assert!(read_avatar(&root.join("big"), &root).is_none());
        assert_eq!(
            read_avatar(&root.join("jpeg"), &root).unwrap().1,
            "image/jpeg"
        );
    }
}

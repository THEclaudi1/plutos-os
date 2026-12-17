//! Settings' Keyboard, mouse & touchpad page, the shortcut half. The pointer
//! and touchpad rows are plain `PrefsSet` calls (the compositor hears of them
//! through [`super::access::needs_compositor`]); this module keeps the
//! shortcuts.
//!
//! The person's changes live in `~/.config/pikko/shortcuts.json`, an object
//! of shortcut id to labwc key holding only the ids that differ from their
//! default. After each write the labwc folder is composed again into
//! `$XDG_RUNTIME_DIR/pikko/labwc` (the one place that calls `compose_dir`,
//! which also lays the file over the package's `rc.xml`) and `labwc
//! --reconfigure` runs. A corrupt `shortcuts.json` is ignored (the defaults
//! stand, one log line) and the next change writes it afresh.
//!
//! Only [`ShortcutId::live`] ids are listed or accepted.

use std::path::{Path, PathBuf};

use pikko_app_bridge::{InputShortcutsReply, ShortcutRow};
use pikko_syscore::shortcuts::{Bindings, ShortcutId, conflicts, to_display, to_labwc};
use serde_json::Value;

use super::access::compose_and_reload;

const PACKAGE_DIR: &str = pikko_session::env::LABWC_CONFIG_DIR;
const FILE: &str = "shortcuts.json";
/// The most of `shortcuts.json` that is read.
const MAX_FILE: u64 = 64 * 1024;

const FAILED: &str = "I couldn't change that shortcut.";
const NOT_APPLIED: &str =
    "Saved, but the desktop hasn't picked it up yet. It will after you sign in again.";

/// The stored bindings; an unreadable or invalid file is the defaults.
fn load(user: &Path) -> Bindings {
    use std::io::Read;
    let mut text = String::new();
    let read = std::fs::File::open(user.join(FILE))
        .and_then(|f| f.take(MAX_FILE).read_to_string(&mut text));
    match read {
        Ok(_) => match Bindings::from_overrides(&text) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("pikko-settings: ignoring {FILE}: {e}");
                Bindings::default()
            }
        },
        // No file yet: nothing changed.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Bindings::default(),
        Err(e) => {
            eprintln!("pikko-settings: can't read {FILE}: {e}");
            Bindings::default()
        }
    }
}

/// A temporary file, then a rename; private to the person.
fn store(user: &Path, b: &Bindings) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::create_dir_all(user)?;
    let tmp = user.join(format!(".{FILE}.new-{}", std::process::id()));
    let result = (|| {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(b.to_json().as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, user.join(FILE))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// The page's list: live shortcuts only, each with its keys as shown.
pub fn rows(b: &Bindings) -> Vec<ShortcutRow> {
    ShortcutId::live()
        .iter()
        .map(|id| ShortcutRow {
            id: format!("{id:?}"),
            label: id.label().to_string(),
            key_display: to_display(&b.key(*id)),
            is_default: b.key(*id) == id.default_key(),
        })
        .collect()
}

fn reply(b: &Bindings) -> Result<Value, String> {
    serde_json::to_value(InputShortcutsReply { shortcuts: rows(b) }).map_err(|_| FAILED.to_string())
}

/// The new keys for `id` in `b` (not yet stored), or the plain-words refusal.
pub fn with_key(b: &Bindings, id: ShortcutId, display: &str) -> Result<Bindings, String> {
    if !ShortcutId::live().contains(&id) {
        return Err(FAILED.to_string());
    }
    let key = to_labwc(display).map_err(|e| e.to_string())?;
    if let Some(other) = conflicts(b, id, &key) {
        return Err(format!("That is already used by {}.", other.label()));
    }
    let mut next = b.clone();
    next.set(id, &key).map_err(|e| e.to_string())?;
    Ok(next)
}

enum Change {
    List,
    Set(ShortcutId, String),
    Reset(ShortcutId),
    ResetAll,
}

pub struct Input {
    package_dir: PathBuf,
    user_dir: Option<PathBuf>,
    runtime_dir: Option<PathBuf>,
}

impl Input {
    pub fn production() -> Input {
        Input {
            package_dir: PathBuf::from(PACKAGE_DIR),
            user_dir: pikko_session::compose::user_config_dir(),
            runtime_dir: std::env::var_os("XDG_RUNTIME_DIR")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute()),
        }
    }

    pub async fn shortcuts(&self) -> Result<Value, String> {
        self.run(Change::List).await
    }

    pub async fn set(&self, id: ShortcutId, key: String) -> Result<Value, String> {
        self.run(Change::Set(id, key)).await
    }

    pub async fn reset(&self, id: ShortcutId) -> Result<Value, String> {
        self.run(Change::Reset(id)).await
    }

    pub async fn reset_all(&self) -> Result<Value, String> {
        self.run(Change::ResetAll).await
    }

    async fn run(&self, change: Change) -> Result<Value, String> {
        let user = self.user_dir.clone().ok_or_else(|| FAILED.to_string())?;
        let runtime = self.runtime_dir.clone();
        let package = self.package_dir.clone();
        gio::spawn_blocking(move || -> Result<Value, String> {
            let current = load(&user);
            let next = match change {
                Change::List => return reply(&current),
                Change::Set(id, key) => with_key(&current, id, &key)?,
                Change::Reset(id) => {
                    let mut n = current.clone();
                    n.reset(id);
                    n
                }
                Change::ResetAll => Bindings::default(),
            };
            if next == current {
                return reply(&current);
            }
            store(&user, &next).map_err(|e| {
                eprintln!("pikko-settings: can't write {FILE}: {e}");
                FAILED.to_string()
            })?;
            // Saved either way; the desktop hears of it now or at sign-in.
            let applied = match runtime {
                Some(rt) => compose_and_reload(&package, &user, &rt).is_ok(),
                None => false,
            };
            if applied {
                reply(&next)
            } else {
                Err(NOT_APPLIED.to_string())
            }
        })
        .await
        .map_err(|_| FAILED.to_string())?
    }
}

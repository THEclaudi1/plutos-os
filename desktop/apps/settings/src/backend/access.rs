//! Settings' Accessibility page. The switches (screen reader, on-screen
//! keyboard, high contrast, bigger text, reduce motion, sticky keys) and the
//! sliders (pointer size, magnification step) are plain `PrefsSet` calls; the
//! shell follows `screen-reader-enabled` and `screen-keyboard-enabled` itself
//! (`services::orca`, `services::osk`) and SP1 follows high contrast, motion
//! and text size. This module does what the compositor needs after some of
//! them change (magnifier step, pointer size, sticky keys, reduce motion, which
//! turns the compositor's window animations off):
//!
//! 1. the magnifier step is written to `~/.config/pikko/rc.override.xml`
//!    (`<magnifier><initScale>`), keeping whatever else that file holds;
//! 2. the labwc folder is composed again into `$XDG_RUNTIME_DIR/pikko/labwc`
//!    ([`pikko_session::compose::compose_user_config`], the one place that
//!    calls `compose_dir`; it also writes the cursor lines of `environment`
//!    from the stored `cursor-size`); the package folder is never written;
//! 3. `labwc --reconfigure` runs once.
//!
//! The pointer's size is read by labwc from its environment, which only a new
//! session sets, so the page says the desktop pointer changes at the next
//! sign-in.
//!
//! Test hook: `PIKKO_TEST_LABWC_BIN` names a stand-in for `labwc`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use pikko_app_bridge::AccessReply;
use pikko_syscore::labwc_cfg::{apply_magnifier, is_well_formed};
use pikko_syscore::prefs::PrefKey;
use serde_json::Value;

const LABWC: &str = "/usr/bin/labwc";
const PACKAGE_DIR: &str = pikko_session::env::LABWC_CONFIG_DIR;
const OVERRIDE_FILE: &str = "rc.override.xml";
/// The most of an existing override file that is read.
const MAX_OVERRIDE: u64 = 256 * 1024;
const EMPTY_RC: &str = "<labwc_config>\n</labwc_config>\n";

const NOT_APPLIED: &str = "I couldn't apply that to the desktop.";

/// The settings whose change the compositor must hear about.
pub fn needs_compositor(k: PrefKey) -> bool {
    matches!(
        k,
        PrefKey::MagnifierScale
            | PrefKey::CursorSize
            | PrefKey::StickyKeys
            | PrefKey::ReduceMotion
            | PrefKey::MouseSpeed
            | PrefKey::TouchpadSpeed
            | PrefKey::MouseNaturalScroll
            | PrefKey::MouseLeftHanded
            | PrefKey::TouchpadNaturalScroll
            | PrefKey::TouchpadTapToClick
            | PrefKey::TouchpadTwoFinger
            | PrefKey::TouchpadDisableTyping
            | PrefKey::MouseAccel
    )
}

pub(crate) fn labwc_bin() -> PathBuf {
    #[cfg(feature = "test-hooks")]
    if let Some(p) = std::env::var_os("PIKKO_TEST_LABWC_BIN").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    PathBuf::from(LABWC)
}

/// `~/.config/pikko`.
fn user_dir() -> Option<PathBuf> {
    pikko_session::compose::user_config_dir()
}

/// The text of `rc.override.xml` with the magnifier step set to `scale`,
/// everything else in `existing` kept. `None` when `existing` is not
/// well-formed (it is left alone rather than overwritten).
pub fn magnifier_override(existing: Option<&str>, scale: f64) -> Option<String> {
    let base = match existing {
        Some(t) if !t.trim().is_empty() => {
            if !is_well_formed(t) {
                return None;
            }
            t
        }
        _ => EMPTY_RC,
    };
    Some(apply_magnifier(base, scale))
}

/// Writes the override file (a temporary file, then a rename; private to the
/// person).
fn write_override(dir: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".{OVERRIDE_FILE}.new-{}", std::process::id()));
    let result = (|| {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, dir.join(OVERRIDE_FILE))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn read_override(dir: &Path) -> Option<String> {
    use std::io::Read;
    let mut s = String::new();
    std::fs::File::open(dir.join(OVERRIDE_FILE))
        .ok()?
        .take(MAX_OVERRIDE)
        .read_to_string(&mut s)
        .ok()?;
    Some(s)
}

/// `labwc --version` says `+stickykeys` when the running build has them.
pub fn version_has_sticky(version: &str) -> bool {
    version.split_whitespace().any(|w| w == "+stickykeys")
}

/// Composes the labwc folder again and runs `labwc --reconfigure` (blocking).
pub(crate) fn compose_and_reload(
    package: &Path,
    user: &Path,
    runtime: &Path,
) -> Result<(), String> {
    pikko_session::compose::compose_user_config(package, user, runtime).map_err(|e| {
        eprintln!("pikko-settings: can't compose the labwc folder: {e}");
        NOT_APPLIED.to_string()
    })?;
    let ok = Command::new(labwc_bin())
        .arg("--reconfigure")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok {
        Ok(())
    } else {
        Err(NOT_APPLIED.to_string())
    }
}

pub struct Access {
    package_dir: PathBuf,
    user_dir: Option<PathBuf>,
    runtime_dir: Option<PathBuf>,
}

impl Access {
    pub fn production() -> Access {
        Access {
            package_dir: PathBuf::from(PACKAGE_DIR),
            user_dir: user_dir(),
            runtime_dir: std::env::var_os("XDG_RUNTIME_DIR")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute()),
        }
    }

    /// What this computer offers: sticky keys when the compositor says it
    /// has them.
    pub async fn info(&self) -> Result<Value, String> {
        let sticky_keys = gio::spawn_blocking(|| {
            Command::new(labwc_bin())
                .arg("--version")
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| version_has_sticky(&String::from_utf8_lossy(&o.stdout)))
                .unwrap_or(false)
        })
        .await
        .unwrap_or(false);
        serde_json::to_value(AccessReply { sticky_keys }).map_err(|_| NOT_APPLIED.to_string())
    }

    /// One of the settings in [`needs_compositor`] was just stored (`scale` is
    /// the new magnifier step when that is the one): writes the override,
    /// composes the folder again and reloads labwc. The setting itself is
    /// already saved, so a failure here only means the desktop did not hear
    /// of it yet; the next sign-in composes it all again.
    pub async fn apply(&self, key: PrefKey, scale: Option<f64>) -> Result<(), String> {
        let (Some(user), Some(runtime)) = (self.user_dir.clone(), self.runtime_dir.clone()) else {
            return Err(NOT_APPLIED.into());
        };
        let package = self.package_dir.clone();
        gio::spawn_blocking(move || -> Result<(), String> {
            if key == PrefKey::MagnifierScale
                && let Some(scale) = scale
            {
                let existing = read_override(&user);
                match magnifier_override(existing.as_deref(), scale) {
                    Some(text) => write_override(&user, &text).map_err(|e| {
                        eprintln!("pikko-settings: can't write {OVERRIDE_FILE}: {e}");
                        NOT_APPLIED.to_string()
                    })?,
                    None => {
                        eprintln!("pikko-settings: {OVERRIDE_FILE} is not well-formed; left alone")
                    }
                }
            }
            compose_and_reload(&package, &user, &runtime)
        })
        .await
        .map_err(|_| NOT_APPLIED.to_string())?
    }
}

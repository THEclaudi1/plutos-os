//! The screen's brightness for the control centre: read from
//! `/sys/class/backlight/*/{brightness,max_brightness}`, set through
//! logind's `Session.SetBrightness("backlight", name, value)` on this
//! session (`$XDG_SESSION_ID`), which lets the session's own user set it
//! without being root. No backlight means no brightness slider.
//!
//! Test hooks only: `PIKKO_SYSFS_ROOT` stands in for `/sys`.

use std::path::PathBuf;

use pikko_shell_core::control::{Backlight, read_backlight};
use zbus::{Connection, OwnedObjectPath};

pub const NOT_SET: &str = "Plutos couldn't change the brightness. Try again.";
pub const NO_BACKLIGHT: &str = "This screen's brightness can't be changed here.";

fn sysfs_root() -> PathBuf {
    #[cfg(feature = "test-hooks")]
    if let Some(root) = std::env::var_os("PIKKO_SYSFS_ROOT").filter(|r| !r.is_empty()) {
        return PathBuf::from(root);
    }
    PathBuf::from("/sys")
}

/// The backlight to drive, read now.
pub fn backlight() -> Option<Backlight> {
    read_backlight(&sysfs_root())
}

/// Sets the backlight to `percent` (never fully off).
pub async fn set(percent: u8) -> Result<u8, &'static str> {
    let b = backlight().ok_or(NO_BACKLIGHT)?;
    let value = b.value_for(percent);
    set_value(b, value).await
}

/// Sets backlight `b` to the device value `value` (at least 1, at most its
/// maximum); the percentage it now shows.
pub async fn set_value(b: Backlight, value: u32) -> Result<u8, &'static str> {
    let value = value.clamp(1, b.max.max(1));
    let id = std::env::var("XDG_SESSION_ID")
        .ok()
        .filter(|id| !id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric()))
        .ok_or(NOT_SET)?;
    let conn = Connection::system().await.map_err(|_| NOT_SET)?;
    let reply = conn
        .call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1",
            Some("org.freedesktop.login1.Manager"),
            "GetSession",
            &(id.as_str(),),
        )
        .await
        .map_err(|e| {
            eprintln!("pikko-shell: logind GetSession failed: {e}");
            NOT_SET
        })?;
    let session: OwnedObjectPath = reply.body().deserialize().map_err(|_| NOT_SET)?;
    conn.call_method(
        Some("org.freedesktop.login1"),
        session.as_str(),
        Some("org.freedesktop.login1.Session"),
        "SetBrightness",
        &("backlight", b.name.as_str(), value),
    )
    .await
    .map_err(|e| {
        eprintln!("pikko-shell: logind SetBrightness failed: {e}");
        NOT_SET
    })?;
    Ok(Backlight { value, ..b }.percent())
}

//! PackageKit's offline updates, for the shut-down dialog: whether an
//! update is downloaded and ready (`Offline.UpdatePrepared`), and "Update
//! and shut down" / "Update and restart" (`Offline.Trigger` with
//! `power-off` or `reboot`, the only two actions), and `Offline.Cancel`
//! when the restart that follows is refused. Nothing else.

use zbus::Connection;
use zbus::wire::OwnedVariant;

const PACKAGEKIT: &str = "org.freedesktop.PackageKit";
const PATH: &str = "/org/freedesktop/PackageKit";
const OFFLINE: &str = "org.freedesktop.PackageKit.Offline";

/// Whether an update is ready to install while the computer restarts.
/// False when PackageKit can't be asked.
pub async fn update_prepared() -> bool {
    let Ok(conn) = Connection::system().await else {
        return false;
    };
    let Ok(reply) = conn
        .call_method(
            Some(PACKAGEKIT),
            PATH,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &(OFFLINE, "UpdatePrepared"),
        )
        .await
    else {
        return false;
    };
    reply
        .body()
        .deserialize::<OwnedVariant>()
        .ok()
        .and_then(|v| bool::try_from(v).ok())
        .unwrap_or(false)
}

/// Asks PackageKit to install the prepared update on the next start, then
/// do `action` (`"power-off"` or `"reboot"`; anything else is refused
/// here). polkit may ask first.
pub async fn trigger(action: &'static str) -> Result<(), String> {
    if !matches!(action, "power-off" | "reboot") {
        return Err(format!("not an offline action: {action}"));
    }
    let conn = Connection::system().await.map_err(|e| e.to_string())?;
    conn.call_method(Some(PACKAGEKIT), PATH, Some(OFFLINE), "Trigger", &(action,))
        .await
        .map_err(|e| format!("PackageKit Offline.Trigger: {e}"))?;
    Ok(())
}

/// Undoes [`trigger`] (`Offline.Cancel`): the restart that should have
/// installed the update was refused or cancelled.
pub async fn cancel() -> Result<(), String> {
    let conn = Connection::system().await.map_err(|e| e.to_string())?;
    conn.call_method(Some(PACKAGEKIT), PATH, Some(OFFLINE), "Cancel", &())
        .await
        .map_err(|e| format!("PackageKit Offline.Cancel: {e}"))?;
    Ok(())
}

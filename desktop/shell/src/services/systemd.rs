//! The systemd user manager, on the session bus, for two fixed things:
//!
//! - **Start it** on the "assistant isn't running" card: `StartUnit` of
//!   `pikko-agentd.service` ([`AGENTD_UNIT`]);
//! - the lock screen: `pikko-lock.service` ([`LOCK_UNIT`]) started, reset
//!   after a failure and asked whether it runs, by the lock manager. These
//!   two are the only units the shell ever starts by name (every call goes
//!   through [`UNITS`]);
//! - each app the dock starts gets a transient scope of its own
//!   (`app-pikko-<id>-<rand>.scope`), so it survives a shell restart.
//!
//! It also reads which Wayland socket apps get (`WAYLAND_DISPLAY` in the
//! manager's environment, the apps' restricted socket the session set):
//! the shell's own is the real one, which apps must never inherit.

use std::collections::HashMap;

use zbus::Connection;
use zbus::{OwnedVariant, Variant};

/// The assistant's unit, the only one **Start it** may start.
pub const AGENTD_UNIT: &str = "pikko-agentd.service";

/// The lock screen's unit.
pub const LOCK_UNIT: &str = "pikko-lock.service";

/// The typing-by-sound unit (fcitx5), started and stopped by `services::ime`.
pub const FCITX_UNIT: &str = "pikko-fcitx5.service";

/// The unit-name allow-list: the only names this module starts.
const UNITS: [&str; 3] = [AGENTD_UNIT, LOCK_UNIT, FCITX_UNIT];

/// The words when the assistant could not be started.
pub const NOT_STARTED: &str = "Plutos couldn't start its assistant. Try again in a moment.";

const SYSTEMD: &str = "org.freedesktop.systemd1";
const SYSTEMD_PATH: &str = "/org/freedesktop/systemd1";
const MANAGER: &str = "org.freedesktop.systemd1.Manager";

/// Starts agentd (`StartUnit("pikko-agentd.service", "replace")`).
pub async fn start_agentd() -> Result<(), &'static str> {
    let conn = Connection::session().await.map_err(|_| NOT_STARTED)?;
    conn.call_method(
        Some(SYSTEMD),
        SYSTEMD_PATH,
        Some(MANAGER),
        "StartUnit",
        &(AGENTD_UNIT, "replace"),
    )
    .await
    .map_err(|e| {
        eprintln!("pikko-shell: StartUnit {AGENTD_UNIT} failed: {e}");
        NOT_STARTED
    })?;
    Ok(())
}

/// Puts process `pid` in the new transient scope `unit` (an
/// `app-pikko-….scope` name from `pikko_shell_core::dock::app_scope_name`).
pub async fn scope_app(unit: &str, pid: u32, desktop_id: &str) -> Result<(), String> {
    if !(unit.starts_with("app-pikko-") && unit.ends_with(".scope")) {
        return Err(format!("not an app scope: {unit}"));
    }
    let conn = Connection::session().await.map_err(|e| e.to_string())?;
    let props: Vec<(&str, Variant)> = vec![
        ("PIDs", Variant::from(vec![pid])),
        ("CollectMode", Variant::from("inactive-or-failed")),
        (
            "Description",
            Variant::from(format!("Plutos app: {desktop_id}")),
        ),
    ];
    let aux: Vec<(&str, Vec<(&str, Variant)>)> = Vec::new();
    conn.call_method(
        Some(SYSTEMD),
        SYSTEMD_PATH,
        Some(MANAGER),
        "StartTransientUnit",
        &(unit, "fail", props, aux),
    )
    .await
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// The transient scopes the shell names itself (not apps): the screen
/// reader's, whose exact name Task 20A's keyboard-monitor check relies on.
pub const ORCA_SCOPE: &str = "pikko-orca.scope";
const FIXED_SCOPES: [&str; 1] = [ORCA_SCOPE];

/// Puts process `pid` in the new transient scope `unit`, one of
/// [`FIXED_SCOPES`].
pub async fn scope_fixed(unit: &str, pid: u32, description: &str) -> Result<(), String> {
    if !FIXED_SCOPES.contains(&unit) {
        return Err(format!("not a scope the shell names: {unit}"));
    }
    let conn = Connection::session().await.map_err(|e| e.to_string())?;
    let props: Vec<(&str, Variant)> = vec![
        ("PIDs", Variant::from(vec![pid])),
        ("CollectMode", Variant::from("inactive-or-failed")),
        ("Description", Variant::from(description.to_owned())),
    ];
    let aux: Vec<(&str, Vec<(&str, Variant)>)> = Vec::new();
    conn.call_method(
        Some(SYSTEMD),
        SYSTEMD_PATH,
        Some(MANAGER),
        "StartTransientUnit",
        &(unit, "fail", props, aux),
    )
    .await
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// `StopUnit(unit, "replace")` for one of [`FIXED_SCOPES`].
pub async fn stop_scope(unit: &str) -> Result<(), String> {
    if !FIXED_SCOPES.contains(&unit) {
        return Err(format!("not a scope the shell names: {unit}"));
    }
    let conn = Connection::session().await.map_err(|e| e.to_string())?;
    conn.call_method(
        Some(SYSTEMD),
        SYSTEMD_PATH,
        Some(MANAGER),
        "StopUnit",
        &(unit, "replace"),
    )
    .await
    .map(|_| ())
    .map_err(|e| format!("StopUnit {unit}: {e}"))
}

/// `WAYLAND_DISPLAY` as the user manager gives it to apps, when it is set
/// and isn't the shell's own (real) display.
pub async fn apps_wayland_display() -> Option<String> {
    let conn = Connection::session().await.ok()?;
    let reply = conn
        .call_method(
            Some(SYSTEMD),
            SYSTEMD_PATH,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &(MANAGER, "Environment"),
        )
        .await
        .ok()?;
    let value: OwnedVariant = reply.body().deserialize().ok()?;
    let env: Vec<String> = value.try_into().ok()?;
    let own = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    apps_display(&env, &own)
}

/// The apps' display from an environment list (`NAME=value` strings): set,
/// a plain socket name, and not `own`.
fn apps_display(env: &[String], own: &str) -> Option<String> {
    let vars: HashMap<&str, &str> = env.iter().filter_map(|kv| kv.split_once('=')).collect();
    let d = *vars.get("WAYLAND_DISPLAY")?;
    let plain = !d.is_empty()
        && d.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    (plain && d != own).then(|| d.to_owned())
}

fn allowed(unit: &str) -> Result<(), String> {
    if UNITS.contains(&unit) {
        Ok(())
    } else {
        Err(format!("not a unit the shell starts: {unit}"))
    }
}

/// `StartUnit(unit, "replace")` for an allow-listed unit.
pub async fn start_unit(unit: &str) -> Result<(), String> {
    allowed(unit)?;
    let conn = Connection::session().await.map_err(|e| e.to_string())?;
    conn.call_method(
        Some(SYSTEMD),
        SYSTEMD_PATH,
        Some(MANAGER),
        "StartUnit",
        &(unit, "replace"),
    )
    .await
    .map(|_| ())
    .map_err(|e| format!("StartUnit {unit}: {e}"))
}

/// `StopUnit(unit, "replace")` for an allow-listed unit.
pub async fn stop_unit(unit: &str) -> Result<(), String> {
    allowed(unit)?;
    let conn = Connection::session().await.map_err(|e| e.to_string())?;
    conn.call_method(
        Some(SYSTEMD),
        SYSTEMD_PATH,
        Some(MANAGER),
        "StopUnit",
        &(unit, "replace"),
    )
    .await
    .map(|_| ())
    .map_err(|e| format!("StopUnit {unit}: {e}"))
}

/// `ResetFailedUnit(unit)` for an allow-listed unit (a failed unit that
/// hit its start limit won't start until it is reset).
pub async fn reset_failed_unit(unit: &str) -> Result<(), String> {
    allowed(unit)?;
    let conn = Connection::session().await.map_err(|e| e.to_string())?;
    conn.call_method(
        Some(SYSTEMD),
        SYSTEMD_PATH,
        Some(MANAGER),
        "ResetFailedUnit",
        &(unit,),
    )
    .await
    .map(|_| ())
    .map_err(|e| format!("ResetFailedUnit {unit}: {e}"))
}

/// Whether an allow-listed unit is active, activating or reloading now.
/// A unit that isn't loaded, or a manager that can't be asked, is not
/// active.
pub async fn unit_active(unit: &str) -> bool {
    if allowed(unit).is_err() {
        return false;
    }
    let Ok(conn) = Connection::session().await else {
        return false;
    };
    let Ok(reply) = conn
        .call_method(
            Some(SYSTEMD),
            SYSTEMD_PATH,
            Some(MANAGER),
            "GetUnit",
            &(unit,),
        )
        .await
    else {
        return false;
    };
    let Ok(path) = reply.body().deserialize::<zbus::OwnedObjectPath>() else {
        return false;
    };
    let Ok(reply) = conn
        .call_method(
            Some(SYSTEMD),
            path.as_str(),
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.freedesktop.systemd1.Unit", "ActiveState"),
        )
        .await
    else {
        return false;
    };
    let Ok(value) = reply.body().deserialize::<OwnedVariant>() else {
        return false;
    };
    let state: Result<String, _> = value.try_into();
    matches!(state.as_deref(), Ok("active" | "activating" | "reloading"))
}

/// The names of the app units running now (`app-pikko-*.service` and
/// `.scope` that are active or starting), as the user manager lists them.
/// Only names of that shape come back ([`pikko_shell_core::forcequit`]
/// decides which are apps).
pub async fn app_units() -> Result<Vec<String>, String> {
    let conn = Connection::session().await.map_err(|e| e.to_string())?;
    let states = vec!["active", "activating", "reloading"];
    let patterns = vec!["app-pikko-*.service", "app-pikko-*.scope"];
    let reply = conn
        .call_method(
            Some(SYSTEMD),
            SYSTEMD_PATH,
            Some(MANAGER),
            "ListUnitsByPatterns",
            &(states, patterns),
        )
        .await
        .map_err(|e| format!("ListUnitsByPatterns: {e}"))?;
    type Row = (
        String,
        String,
        String,
        String,
        String,
        String,
        zbus::OwnedObjectPath,
        u32,
        String,
        zbus::OwnedObjectPath,
    );
    let rows: Vec<Row> = reply.body().deserialize().map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|r| r.0)
        .filter(|n| pikko_shell_core::forcequit::unit_app_id(n).is_some())
        .collect())
}

/// Kills every process of the app unit `unit` at once (`KillUnit(unit,
/// "all", SIGKILL)`: the unit's own cgroup, so the app and everything it
/// forked, and nothing else; never a process id). Only a unit that
/// [`pikko_shell_core::forcequit::unit_app_id`] accepts, so never the
/// shell's, the session's, agentd's, the greeter's or the lock screen's.
pub async fn kill_app_unit(unit: &str) -> Result<(), String> {
    if pikko_shell_core::forcequit::unit_app_id(unit).is_none() {
        return Err(format!("not an app unit: {unit}"));
    }
    let conn = Connection::session().await.map_err(|e| e.to_string())?;
    conn.call_method(
        Some(SYSTEMD),
        SYSTEMD_PATH,
        Some(MANAGER),
        "KillUnit",
        &(unit, "all", libc::SIGKILL),
    )
    .await
    .map(|_| ())
    .map_err(|e| format!("KillUnit {unit}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::apps_display;

    #[test]
    fn apps_never_get_the_real_display() {
        let env = |v: &str| vec!["HOME=/home/u".to_owned(), format!("WAYLAND_DISPLAY={v}")];
        assert_eq!(
            apps_display(&env("wayland-1"), "wayland-0").as_deref(),
            Some("wayland-1")
        );
        assert_eq!(apps_display(&env("wayland-0"), "wayland-0"), None);
        assert_eq!(apps_display(&env("/run/x"), "wayland-0"), None);
        assert_eq!(apps_display(&env(""), "wayland-0"), None);
        assert_eq!(apps_display(&["HOME=/h".to_owned()], "wayland-0"), None);
    }
}

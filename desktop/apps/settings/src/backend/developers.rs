//! Settings' For developers page: "show me how" (an assistant preference, set
//! with `AiSetPref`), remote login (`ssh.service`), and the fixed ask "set up
//! developer tools".
//!
//! Remote login is turned on or off with systemd's `EnableUnitFiles` and
//! `StartUnit` (or `DisableUnitFiles` and `StopUnit`) on the system bus, with
//! interactive authorization so polkit asks through the session's agent. The
//! unit name is fixed; the row is hidden when the computer has no
//! `ssh.service`. The page asks the person before it sends `DevSetSsh`.

use pikko_app_bridge::{DevInfoReply, SshState};
use serde_json::Value;
use zbus::OwnedObjectPath;
use zbus::proxy::{CacheProperties, MethodFlags};
use zbus::{Connection, Proxy};

const FAILED: &str = "That didn't work. Try again.";
const NO_SSH: &str = "This computer has no remote login to change.";

const SSH_UNIT: &str = "ssh.service";
const SYSTEMD: &str = "org.freedesktop.systemd1";
const SYSTEMD_PATH: &str = "/org/freedesktop/systemd1";
const MANAGER: &str = "org.freedesktop.systemd1.Manager";
const UNIT: &str = "org.freedesktop.systemd1.Unit";

pub struct Developers;

/// `GetUnitFileState`'s answer as "turned on for every start".
pub fn enabled_state(state: &str) -> bool {
    matches!(state, "enabled" | "enabled-runtime")
}

async fn manager(conn: &Connection) -> Result<Proxy<'static>, String> {
    zbus::proxy::Builder::new(conn)
        .destination(SYSTEMD)
        .path(SYSTEMD_PATH)
        .interface(MANAGER)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .map_err(|_| NO_SSH.to_owned())
}

impl Developers {
    pub fn production() -> Developers {
        Developers
    }

    /// `ssh.service` as systemd has it; `None` when there is no such unit file.
    pub async fn ssh_state(&self) -> Option<SshState> {
        let conn = Connection::system().await.ok()?;
        let m = manager(&conn).await.ok()?;
        let file_state: String = m.call("GetUnitFileState", &(SSH_UNIT,)).await.ok()?;
        let path: OwnedObjectPath = m.call("LoadUnit", &(SSH_UNIT,)).await.ok()?;
        let unit = Proxy::new(&conn, SYSTEMD, path.into_inner(), UNIT)
            .await
            .ok()?;
        let active = unit
            .get_property::<String>("ActiveState")
            .await
            .map(|s| s == "active")
            .unwrap_or(false);
        Some(SshState {
            enabled: enabled_state(&file_state),
            active,
        })
    }

    /// `DevInfo`; `show_me_how` is what agentd says.
    pub async fn info(&self, show_me_how: bool) -> Result<Value, String> {
        let reply = DevInfoReply {
            show_me_how,
            ssh: self.ssh_state().await,
        };
        serde_json::to_value(reply).map_err(|_| FAILED.to_owned())
    }

    /// `DevSetSsh`: refused when the computer has no `ssh.service`.
    pub async fn set_ssh(&self, on: bool, show_me_how: bool) -> Result<Value, String> {
        if self.ssh_state().await.is_none() {
            return Err(NO_SSH.to_owned());
        }
        let conn = Connection::system().await.map_err(|_| FAILED.to_owned())?;
        let m = manager(&conn).await?;
        let flags = MethodFlags::ALLOW_INTERACTIVE_AUTH;
        let fail = |what: &str, e: zbus::Error| {
            eprintln!("pikko-settings: {what} failed: {e}");
            FAILED.to_owned()
        };
        if on {
            m.call_with_flags::<_, _, (bool, Vec<(String, String, String)>)>(
                "EnableUnitFiles",
                flags,
                &(vec![SSH_UNIT], false, false),
            )
            .await
            .map_err(|e| fail("EnableUnitFiles", e))?;
            m.call_with_flags::<_, _, OwnedObjectPath>("StartUnit", flags, &(SSH_UNIT, "replace"))
                .await
                .map_err(|e| fail("StartUnit", e))?;
        } else {
            m.call_with_flags::<_, _, Vec<(String, String, String)>>(
                "DisableUnitFiles",
                flags,
                &(vec![SSH_UNIT], false),
            )
            .await
            .map_err(|e| fail("DisableUnitFiles", e))?;
            m.call_with_flags::<_, _, OwnedObjectPath>("StopUnit", flags, &(SSH_UNIT, "replace"))
                .await
                .map_err(|e| fail("StopUnit", e))?;
        }
        self.info(show_me_how).await
    }
}

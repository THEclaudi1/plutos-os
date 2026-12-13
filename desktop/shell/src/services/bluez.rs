//! Bluetooth for the control centre: BlueZ's `Adapter1.Powered` on the
//! first adapter (by object path), read and set over the system bus. No
//! adapter means no Bluetooth tile to switch.

use std::collections::HashMap;

use zbus::proxy::CacheProperties;
use zbus::{Connection, OwnedObjectPath, OwnedVariant};

pub const NOT_SWITCHED: &str = "Plutos couldn't switch Bluetooth. Try again.";
pub const NO_ADAPTER: &str = "This computer has no Bluetooth.";
pub const HARD_BLOCKED: &str =
    "Bluetooth is switched off by a key or switch on this computer (often the airplane key).";

const ADAPTER: &str = "org.bluez.Adapter1";

type Managed = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedVariant>>>;

#[zbus::proxy(
    interface = "org.freedesktop.DBus.ObjectManager",
    default_service = "org.bluez",
    default_path = "/"
)]
trait Objects {
    fn get_managed_objects(&self) -> zbus::Result<Managed>;
}

#[zbus::proxy(interface = "org.bluez.Adapter1", default_service = "org.bluez")]
trait Adapter {
    #[zbus(property)]
    fn powered(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn set_powered(&self, on: bool) -> zbus::Result<()>;
}

/// The first adapter BlueZ lists, if any.
async fn adapter(conn: &Connection) -> Option<AdapterProxy<'static>> {
    let objects = ObjectsProxy::builder(conn)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()?;
    let managed = objects.get_managed_objects().await.ok()?;
    let mut paths: Vec<OwnedObjectPath> = managed
        .into_iter()
        .filter(|(_, ifaces)| ifaces.contains_key(ADAPTER))
        .map(|(p, _)| p)
        .collect();
    paths.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    let path = paths.into_iter().next()?;
    AdapterProxy::builder(conn)
        .path(path)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()
}

/// Whether Bluetooth is on; `None` without BlueZ or an adapter.
pub async fn powered() -> Option<bool> {
    let conn = Connection::system().await.ok()?;
    adapter(&conn).await?.powered().await.ok()
}

/// Turns Bluetooth on or off.
pub async fn set_powered(on: bool) -> Result<(), &'static str> {
    if on {
        // BlueZ won't power a soft-blocked radio (airplane mode, or a block kept across boots).
        let _ = gio::spawn_blocking(pikko_syscore::rfkill::unblock_bluetooth).await;
    }
    let conn = Connection::system().await.map_err(|_| NOT_SWITCHED)?;
    let adapter = adapter(&conn).await.ok_or(NO_ADAPTER)?;
    adapter.set_powered(on).await.map_err(|e| {
        eprintln!("pikko-shell: switching Bluetooth failed: {e}");
        if on && pikko_syscore::rfkill::bluetooth_hard_blocked() {
            HARD_BLOCKED
        } else {
            NOT_SWITCHED
        }
    })
}

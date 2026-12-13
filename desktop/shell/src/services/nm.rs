//! Wi-Fi through NetworkManager, for the control centre: the access points
//! in range, Wi-Fi on or off, and joining one.
//!
//! Joining never carries a password. A saved connection for the network is
//! activated; otherwise NetworkManager adds one, filled in from the access
//! point itself. When it then needs the password it asks its secret agent,
//! which is the shell ([`super::nm_agent`]): the native prompt hands the
//! password to NetworkManager without it ever entering web code.
//!
//! Access points are named to surfaces only by host-issued tokens
//! (`pikko_shell_core::wifi::WifiTokens`); network names are made plain
//! there before they leave the host.

use std::collections::HashMap;

use pikko_shell_core::wifi::{AccessPoint, ApTarget, ENTERPRISE, is_enterprise};
use zbus::proxy::CacheProperties;
use zbus::{Connection, ObjectPath, OwnedObjectPath, OwnedVariant, Variant};

/// Plain words for the page when something didn't work.
pub const NO_NM: &str = "Plutos can't reach the network service.";
pub const NOT_SWITCHED: &str = "Plutos couldn't switch Wi-Fi. Try again.";
pub const GONE: &str = "That network is out of range now.";
pub const NOT_JOINED: &str = "Plutos couldn't join that network. Try again.";

/// `NMDeviceType` for Wi-Fi.
const DEVICE_TYPE_WIFI: u32 = 2;

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager"
)]
trait NetworkManager {
    fn get_devices(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
    fn activate_connection(
        &self,
        connection: &ObjectPath<'_>,
        device: &ObjectPath<'_>,
        specific_object: &ObjectPath<'_>,
    ) -> zbus::Result<OwnedObjectPath>;
    fn add_and_activate_connection(
        &self,
        connection: HashMap<&str, HashMap<&str, Variant<'_>>>,
        device: &ObjectPath<'_>,
        specific_object: &ObjectPath<'_>,
    ) -> zbus::Result<(OwnedObjectPath, OwnedObjectPath)>;
    #[zbus(property)]
    fn wireless_enabled(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn set_wireless_enabled(&self, on: bool) -> zbus::Result<()>;
    /// False when a key or switch on the computer has the radio off.
    #[zbus(property)]
    fn wireless_hardware_enabled(&self) -> zbus::Result<bool>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Device",
    default_service = "org.freedesktop.NetworkManager"
)]
trait Device {
    #[zbus(property)]
    fn device_type(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn active_connection(&self) -> zbus::Result<OwnedObjectPath>;
    #[zbus(property)]
    fn available_connections(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Device.Wireless",
    default_service = "org.freedesktop.NetworkManager"
)]
trait Wireless {
    fn get_all_access_points(&self) -> zbus::Result<Vec<OwnedObjectPath>>;
    /// Asks for a fresh scan. NetworkManager answers at once and limits
    /// how often it scans, with an error that is of no use here.
    fn request_scan(&self, options: HashMap<&str, Variant<'_>>) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.AccessPoint",
    default_service = "org.freedesktop.NetworkManager"
)]
trait AccessPointInfo {
    #[zbus(property)]
    fn ssid(&self) -> zbus::Result<Vec<u8>>;
    #[zbus(property)]
    fn strength(&self) -> zbus::Result<u8>;
    #[zbus(property)]
    fn flags(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn wpa_flags(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn rsn_flags(&self) -> zbus::Result<u32>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Connection.Active",
    default_service = "org.freedesktop.NetworkManager"
)]
trait Active {
    #[zbus(property)]
    fn specific_object(&self) -> zbus::Result<OwnedObjectPath>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Settings.Connection",
    default_service = "org.freedesktop.NetworkManager"
)]
trait Saved {
    /// The connection's settings, never its secrets (those come only
    /// from `GetSecrets`, which the shell doesn't call).
    fn get_settings(&self) -> zbus::Result<HashMap<String, HashMap<String, OwnedVariant>>>;
}

async fn nm(conn: &Connection) -> zbus::Result<NetworkManagerProxy<'static>> {
    NetworkManagerProxy::builder(conn)
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

/// A proxy of type `$proxy` for the object at `$path`, uncached.
macro_rules! at {
    ($proxy:ident, $conn:expr, $path:expr) => {
        $proxy::builder($conn)
            .path($path)
            .cache_properties(CacheProperties::No)
            .build()
            .await
    };
}

/// What the control centre shows of Wi-Fi.
pub struct WifiNow {
    /// Wi-Fi is on in software.
    pub enabled: bool,
    /// This computer has a Wi-Fi adapter.
    pub available: bool,
    /// A key or switch on the computer has Wi-Fi off.
    pub switched_off: bool,
    /// Every access point every Wi-Fi device sees.
    pub aps: Vec<AccessPoint>,
}

/// Whether Wi-Fi is on, and every access point every Wi-Fi device sees.
pub async fn list() -> Result<WifiNow, &'static str> {
    let conn = Connection::system().await.map_err(|_| NO_NM)?;
    let nm = nm(&conn).await.map_err(|_| NO_NM)?;
    let enabled = nm.wireless_enabled().await.map_err(|_| NO_NM)?;
    // Older NetworkManagers don't say; then the switch is assumed on.
    let switched_off = !nm.wireless_hardware_enabled().await.unwrap_or(true);
    let devices = nm.get_devices().await.map_err(|_| NO_NM)?;
    let mut aps = Vec::new();
    let mut available = false;
    for dev in devices {
        // A device that can't be read is left out, not the whole list.
        if let Ok(Some(mut found)) = device_aps(&conn, dev).await {
            available = true;
            aps.append(&mut found);
        }
    }
    Ok(WifiNow {
        enabled,
        available,
        switched_off,
        aps,
    })
}

/// The access points `dev` sees, or `None` when it isn't a Wi-Fi device.
async fn device_aps(
    conn: &Connection,
    dev: OwnedObjectPath,
) -> zbus::Result<Option<Vec<AccessPoint>>> {
    let device = at!(DeviceProxy, conn, dev.clone())?;
    if device.device_type().await? != DEVICE_TYPE_WIFI {
        return Ok(None);
    }
    let active = active_ap(conn, &device).await;
    let wireless = at!(WirelessProxy, conn, dev.clone())?;
    // The list is NetworkManager's cache; ask for a newer one. Not waited
    // for, and refused when asked too often: the cache is shown then.
    let _ = wireless.request_scan(HashMap::new()).await;
    let mut out = Vec::new();
    for path in wireless.get_all_access_points().await? {
        let ap = at!(AccessPointInfoProxy, conn, path.clone())?;
        // An access point gone between the list and the read is skipped.
        let (Ok(ssid), Ok(strength)) = (ap.ssid().await, ap.strength().await) else {
            continue;
        };
        out.push(AccessPoint {
            device: dev.to_string(),
            path: path.to_string(),
            ssid,
            strength,
            flags: ap.flags().await.unwrap_or(0),
            wpa_flags: ap.wpa_flags().await.unwrap_or(0),
            rsn_flags: ap.rsn_flags().await.unwrap_or(0),
            active: active.as_ref() == Some(&path),
        });
    }
    Ok(Some(out))
}

/// The access point a device is connected through: its active
/// connection's specific object.
async fn active_ap(conn: &Connection, device: &DeviceProxy<'_>) -> Option<OwnedObjectPath> {
    let active = device.active_connection().await.ok()?;
    if active.as_str() == "/" {
        return None;
    }
    let active = ActiveProxy::builder(conn)
        .path(active)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()?;
    let ap = active.specific_object().await.ok()?;
    (ap.as_str() != "/").then_some(ap)
}

/// Turns Wi-Fi on or off.
pub async fn set_enabled(on: bool) -> Result<(), &'static str> {
    let conn = Connection::system().await.map_err(|_| NO_NM)?;
    let nm = nm(&conn).await.map_err(|_| NO_NM)?;
    nm.set_wireless_enabled(on).await.map_err(|e| {
        eprintln!("pikko-shell: switching Wi-Fi failed: {e}");
        NOT_SWITCHED
    })
}

/// Joins the access point `target` names: through a connection saved for
/// it on that device if there is one, else a new one NetworkManager fills
/// in from the access point. Returns once NetworkManager has started; a
/// password, if needed, is asked for by NetworkManager through the agent.
pub async fn connect(target: &ApTarget) -> Result<(), &'static str> {
    let conn = Connection::system().await.map_err(|_| NO_NM)?;
    let nm = nm(&conn).await.map_err(|_| NO_NM)?;
    let device = ObjectPath::try_from(target.device.as_str()).map_err(|_| GONE)?;
    let ap_path = ObjectPath::try_from(target.path.as_str()).map_err(|_| GONE)?;
    let (ssid, wpa_flags, rsn_flags) = async {
        let ap = at!(AccessPointInfoProxy, &conn, ap_path.clone())?;
        Ok::<_, zbus::Error>((
            ap.ssid().await?,
            ap.wpa_flags().await.unwrap_or(0),
            ap.rsn_flags().await.unwrap_or(0),
        ))
    }
    .await
    .map_err(|_| GONE)?;
    let started = match saved_for(&conn, &device, &ssid).await {
        Some(saved) => nm
            .activate_connection(&saved, &device, &ap_path)
            .await
            .map(drop),
        // A work or school network can't be joined from an empty
        // connection (a saved one, set up elsewhere, still can).
        None if is_enterprise(wpa_flags, rsn_flags) => return Err(ENTERPRISE),
        None => nm
            .add_and_activate_connection(HashMap::new(), &device, &ap_path)
            .await
            .map(drop),
    };
    started.map_err(|e| {
        eprintln!("pikko-shell: joining a Wi-Fi network failed: {e}");
        NOT_JOINED
    })
}

/// A connection saved for the network named `ssid` that `device` can use.
async fn saved_for(
    conn: &Connection,
    device: &ObjectPath<'_>,
    ssid: &[u8],
) -> Option<OwnedObjectPath> {
    let device = at_or_none(conn, device.clone()).await?;
    for path in device.available_connections().await.ok()? {
        let Ok(saved) = SavedProxy::builder(conn)
            .path(path.clone())
            .cache_properties(CacheProperties::No)
            .build()
            .await
        else {
            continue;
        };
        let Ok(settings) = saved.get_settings().await else {
            continue;
        };
        let same = settings
            .get("802-11-wireless")
            .and_then(|w| w.get("ssid"))
            .and_then(|v| v.try_clone().ok())
            .and_then(|v| Vec::<u8>::try_from(v).ok())
            .is_some_and(|s| s == ssid);
        if same {
            return Some(path);
        }
    }
    None
}

async fn at_or_none(conn: &Connection, path: ObjectPath<'_>) -> Option<DeviceProxy<'static>> {
    DeviceProxy::builder(conn)
        .path(path.into_owned())
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()
}

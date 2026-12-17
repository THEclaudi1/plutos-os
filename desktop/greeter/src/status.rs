//! Wi-Fi and battery for the greeter's status corner, read once from the
//! system bus (UPower's DisplayDevice, NetworkManager's primary connection)
//! and again every half minute. Read only; the SSID is made plain and short
//! by `pikko_shell_core::menubar::wifi_view` before it leaves here.

use pikko_bridge::{BatteryView, NetworkKind, WifiView};
use pikko_shell_core::menubar::{battery_view, network_kind, wifi_view};
use zbus::proxy::CacheProperties;
use zbus::{Connection, OwnedObjectPath, proxy};

#[proxy(
    interface = "org.freedesktop.UPower.Device",
    default_service = "org.freedesktop.UPower",
    default_path = "/org/freedesktop/UPower/devices/DisplayDevice"
)]
trait Device {
    #[zbus(property, name = "Type")]
    fn kind(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn is_present(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn percentage(&self) -> zbus::Result<f64>;
    #[zbus(property)]
    fn state(&self) -> zbus::Result<u32>;
}

#[proxy(
    interface = "org.freedesktop.NetworkManager",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager"
)]
trait NetworkManager {
    #[zbus(property)]
    fn primary_connection(&self) -> zbus::Result<OwnedObjectPath>;
}

#[proxy(
    interface = "org.freedesktop.NetworkManager.Connection.Active",
    default_service = "org.freedesktop.NetworkManager"
)]
trait ActiveConnection {
    #[zbus(property, name = "Type")]
    fn kind(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn specific_object(&self) -> zbus::Result<OwnedObjectPath>;
}

#[proxy(
    interface = "org.freedesktop.NetworkManager.AccessPoint",
    default_service = "org.freedesktop.NetworkManager"
)]
trait AccessPoint {
    #[zbus(property)]
    fn ssid(&self) -> zbus::Result<Vec<u8>>;
    #[zbus(property)]
    fn strength(&self) -> zbus::Result<u8>;
}

async fn battery(conn: &Connection) -> Option<BatteryView> {
    let d = DeviceProxy::builder(conn)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()?;
    battery_view(
        d.kind().await.ok()?,
        d.is_present().await.ok()?,
        d.percentage().await.ok()?,
        d.state().await.ok()?,
    )
}

async fn wifi(conn: &Connection) -> Option<WifiView> {
    let nm = NetworkManagerProxy::builder(conn)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()?;
    let primary = nm.primary_connection().await.ok()?;
    if primary.as_str() == "/" {
        return None;
    }
    let active = ActiveConnectionProxy::builder(conn)
        .path(primary)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()?;
    if network_kind(active.kind().await.ok().as_deref()) != NetworkKind::Wifi {
        return None;
    }
    let ap = active.specific_object().await.ok()?;
    if ap.as_str() == "/" {
        return None;
    }
    let ap = AccessPointProxy::builder(conn)
        .path(ap)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()?;
    Some(wifi_view(&ap.ssid().await.ok()?, ap.strength().await.ok()?))
}

/// The Wi-Fi network in use and the battery now; each `None` when the
/// service is absent or there is nothing to show.
pub async fn read(conn: &Connection) -> (Option<WifiView>, Option<BatteryView>) {
    (wifi(conn).await, battery(conn).await)
}

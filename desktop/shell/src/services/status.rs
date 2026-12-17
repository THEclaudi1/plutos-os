//! Battery and network for the menu bar, from the system bus: UPower's
//! DisplayDevice (`Type`, `IsPresent`, `Percentage`, `State`) and
//! NetworkManager's `PrimaryConnection` (its type, and for Wi-Fi the access
//! point's `Ssid` and `Strength`). Both are read when the shell starts and
//! again when the service says something changed, or comes back after a
//! restart. Without a system bus, or when its connection ends, it says so
//! once and tries again with a backoff ([`system_bus_loop`]).
//!
//! Read only: nothing here changes a setting. The SSID is outside text and
//! is made plain and short (`menubar::wifi_view`) before it leaves here.

use std::time::Duration;

use futures_util::{FutureExt, StreamExt};
use gtk4::glib;
use pikko_bridge::{BatteryView, NetworkKind, WifiView};
use pikko_shell_core::agent::Backoff;
use pikko_shell_core::menubar::{
    battery_view, network_kind, offline_or_connecting, wifi_view, with_connectivity,
};
use zbus::message::Type as MessageType;
use zbus::proxy::CacheProperties;
use zbus::{Connection, MatchRule, MessageStream, OwnedObjectPath};

const UPOWER: &str = "org.freedesktop.UPower";
const NM: &str = "org.freedesktop.NetworkManager";
/// How long to wait for more changes before reading again: NetworkManager
/// sends bursts (every access point's strength after a scan).
const SETTLE: Duration = Duration::from_millis(300);

#[zbus::proxy(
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

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager",
    default_service = "org.freedesktop.NetworkManager",
    default_path = "/org/freedesktop/NetworkManager"
)]
trait NetworkManager {
    #[zbus(property)]
    fn primary_connection(&self) -> zbus::Result<OwnedObjectPath>;
    /// The connection being joined now ("/" when none).
    #[zbus(property)]
    fn activating_connection(&self) -> zbus::Result<OwnedObjectPath>;
    /// `NMConnectivityState`: 1 none, 2 portal, 3 limited, 4 full.
    #[zbus(property)]
    fn connectivity(&self) -> zbus::Result<u32>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.Connection.Active",
    default_service = "org.freedesktop.NetworkManager"
)]
trait ActiveConnection {
    #[zbus(property, name = "Type")]
    fn kind(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn specific_object(&self) -> zbus::Result<OwnedObjectPath>;
}

#[zbus::proxy(
    interface = "org.freedesktop.NetworkManager.AccessPoint",
    default_service = "org.freedesktop.NetworkManager"
)]
trait AccessPoint {
    #[zbus(property)]
    fn ssid(&self) -> zbus::Result<Vec<u8>>;
    #[zbus(property)]
    fn strength(&self) -> zbus::Result<u8>;
}

/// What changed, for the menu bar.
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Battery(Option<BatteryView>),
    /// The connection in use, and its access point when it is Wi-Fi and
    /// the access point is known.
    Network {
        kind: NetworkKind,
        wifi: Option<WifiView>,
    },
}

/// How one run of a system-bus follower ended.
pub enum Follow {
    /// Its listener is gone (the shell is going away): stop for good.
    Stop,
    /// The connection or its signals ended: connect again. `started`: it
    /// got as far as sending its first value (only then does the backoff
    /// start again from its shortest wait).
    Ended { started: bool },
}

/// Runs `follow` on a system-bus connection, again and again: when there is
/// no system bus, or a run ends, it waits (0.5 s doubling to 5 s; only a
/// run that got as far as sending a value starts the backoff again, so one
/// that ends at once keeps backing off) and connects anew. Each kind of
/// trouble is logged once, not at every retry. `what` names the follower.
pub async fn system_bus_loop<F, Fut>(what: &str, mut follow: F)
where
    F: FnMut(Connection) -> Fut,
    Fut: Future<Output = Follow>,
{
    let mut backoff = Backoff::new();
    let (mut said_no_bus, mut said_ended) = (false, false);
    loop {
        match Connection::system().await {
            Ok(conn) => match follow(conn).await {
                Follow::Stop => return,
                Follow::Ended { started } => {
                    if started {
                        backoff.reset();
                    }
                    if !said_ended {
                        said_ended = true;
                        eprintln!("pikko-shell: lost the system bus for {what}; trying again");
                    }
                }
            },
            Err(e) if !said_no_bus => {
                said_no_bus = true;
                eprintln!("pikko-shell: no system bus ({e}) for {what}; trying again");
            }
            Err(_) => {}
        }
        glib::timeout_future(backoff.next_delay()).await;
    }
}

/// The battery now; `None` without UPower or without a battery.
pub async fn battery(conn: &Connection) -> Option<BatteryView> {
    let d = DeviceProxy::builder(conn)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()?;
    let kind = d.kind().await.ok()?;
    let present = d.is_present().await.ok()?;
    let percentage = d.percentage().await.ok()?;
    let state = d.state().await.ok()?;
    battery_view(kind, present, percentage, state)
}

/// The connection in use now: NetworkManager's primary connection, by
/// kind, with the access point when it is Wi-Fi. Offline without
/// NetworkManager or without a connection.
pub async fn network(conn: &Connection) -> Status {
    let Some(active) = primary(conn).await else {
        // Nothing in use: joining a network shows Connecting, with the Wi-Fi
        // network's name once its access point is known.
        let joining = activating(conn).await;
        let wifi = match &joining {
            Some(a) if a.kind().await.ok().as_deref() == Some("802-11-wireless") => {
                wifi(conn, a).await
            }
            _ => None,
        };
        return Status::Network {
            kind: offline_or_connecting(joining.is_some()),
            wifi,
        };
    };
    // A connection whose type can't be read is still a connection.
    let kind = match active.kind().await {
        Ok(t) => network_kind(Some(&t)),
        Err(_) => NetworkKind::Other,
    };
    let wifi = if kind == NetworkKind::Wifi {
        wifi(conn, &active).await
    } else {
        None
    };
    // A connectivity that can't be read changes nothing.
    let kind = match connectivity(conn).await {
        Some(c) => with_connectivity(kind, c),
        None => kind,
    };
    Status::Network { kind, wifi }
}

/// The access point of a Wi-Fi connection.
async fn wifi(conn: &Connection, active: &ActiveConnectionProxy<'_>) -> Option<WifiView> {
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
    let ssid = ap.ssid().await.ok()?;
    let strength = ap.strength().await.ok()?;
    Some(wifi_view(&ssid, strength))
}

/// NetworkManager's own check of whether the internet is reachable.
async fn connectivity(conn: &Connection) -> Option<u32> {
    NetworkManagerProxy::builder(conn)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()?
        .connectivity()
        .await
        .ok()
}

/// NetworkManager's primary connection, if there is one.
async fn primary(conn: &Connection) -> Option<ActiveConnectionProxy<'static>> {
    let nm = NetworkManagerProxy::builder(conn)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()?;
    active(conn, nm.primary_connection().await.ok()?).await
}

/// The connection NetworkManager is joining now, if any.
async fn activating(conn: &Connection) -> Option<ActiveConnectionProxy<'static>> {
    let nm = NetworkManagerProxy::builder(conn)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()?;
    active(conn, nm.activating_connection().await.ok()?).await
}

/// An active connection's proxy ("/" is none).
async fn active(
    conn: &Connection,
    path: OwnedObjectPath,
) -> Option<ActiveConnectionProxy<'static>> {
    if path.as_str() == "/" {
        return None;
    }
    ActiveConnectionProxy::builder(conn)
        .path(path)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .ok()
}

/// Signals that mean `service` may have changed what it shows: any of its
/// property changes (the standard signal and NetworkManager's own), and the
/// service starting or stopping.
pub(crate) async fn changes(
    conn: &Connection,
    service: &'static str,
) -> zbus::Result<impl futures_util::Stream<Item = ()> + use<>> {
    let props = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender(service)
        .member("PropertiesChanged")
        .build()?;
    let owner = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender("org.freedesktop.DBus")
        .interface("org.freedesktop.DBus")
        .member("NameOwnerChanged")
        .arg(0, service)
        .build()?;
    let props = MessageStream::for_match_rule(props, conn, None).await?;
    let owner = MessageStream::for_match_rule(owner, conn, None).await?;
    Ok(futures_util::stream::select(props, owner).map(|_| ()))
}

/// Calls `send` with the battery and the network now, then again whenever
/// UPower or NetworkManager reports a change, for as long as `send`
/// returns true.
pub async fn watch(send: impl Fn(Status) -> bool) {
    system_bus_loop("battery and network", |conn| follow(conn, &send)).await;
}

async fn follow(conn: Connection, send: &impl Fn(Status) -> bool) -> Follow {
    let (Ok(up), Ok(nm)) = (changes(&conn, UPOWER).await, changes(&conn, NM).await) else {
        return Follow::Ended { started: false };
    };
    if !send(Status::Battery(battery(&conn).await)) || !send(network(&conn).await) {
        return Follow::Stop;
    }
    enum Which {
        Up,
        Nm,
    }
    let mut both = futures_util::stream::select(up.map(|()| Which::Up), nm.map(|()| Which::Nm));
    while let Some(first) = both.next().await {
        // Wait for the burst to settle, then read each service once.
        glib::timeout_future(SETTLE).await;
        let (mut up, mut nm) = (false, false);
        let mut mark = |w: Which| match w {
            Which::Up => up = true,
            Which::Nm => nm = true,
        };
        mark(first);
        while let Some(Some(w)) = both.next().now_or_never() {
            mark(w);
        }
        if up && !send(Status::Battery(battery(&conn).await)) {
            return Follow::Stop;
        }
        if nm && !send(network(&conn).await) {
            return Follow::Stop;
        }
    }
    Follow::Ended { started: true }
}

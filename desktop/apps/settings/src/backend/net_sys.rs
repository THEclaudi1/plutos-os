//! The real NetworkManager ([`ZbusNm`], over zbus on the system bus) and the
//! real proxy setting ([`GProxy`], `org.gnome.system.proxy`).
//!
//! Every error becomes a plain sentence; what NetworkManager said goes to the
//! debug log, never to the person. No password is read, kept or logged here:
//! joining a secured network leaves the password to the shell's secret agent,
//! and the hotspot's password is passed once into the connection NetworkManager
//! is asked to create.

use std::cell::RefCell;
use std::collections::HashMap;

use async_trait::async_trait;
use gio::prelude::*;
use pikko_app_bridge::{HiddenSecurity, ProxyMode};
use pikko_shell_core::wifi::{AccessPoint, ApTarget, ENTERPRISE, is_enterprise};
use zbus::proxy::CacheProperties;
use zbus::{Connection, ObjectPath, OwnedObjectPath, OwnedVariant, Proxy, Variant};

use super::net::{ApRow, ConnRow, METERED_GUESS, NetChange, NmPort, ProxyStore};

const NM: &str = "org.freedesktop.NetworkManager";
const NM_PATH: &str = "/org/freedesktop/NetworkManager";
const NM_SETTINGS: &str = "/org/freedesktop/NetworkManager/Settings";
const I_NM: &str = "org.freedesktop.NetworkManager";
const I_SETTINGS: &str = "org.freedesktop.NetworkManager.Settings";
const I_CONN: &str = "org.freedesktop.NetworkManager.Settings.Connection";
const I_DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const I_WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const I_AP: &str = "org.freedesktop.NetworkManager.AccessPoint";
const I_ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";

/// `NMDeviceType`.
const DEVICE_ETHERNET: u32 = 1;
const DEVICE_WIFI: u32 = 2;

/// The name of the connection the hotspot makes.
pub const HOTSPOT_ID: &str = "Pikko hotspot";

const NO_NM: &str = "I can't reach the network service.";
const FAILED: &str = "That didn't work. Try again.";

type Settings = HashMap<String, HashMap<String, OwnedVariant>>;

fn blame(what: &str, e: impl std::fmt::Display) -> String {
    // For whoever debugs it; never shown. Holds no user text beyond NM's own.
    gio::glib::g_debug!("pikko-settings", "NetworkManager {what}: {e}");
    FAILED.to_owned()
}

fn no_nm(e: impl std::fmt::Display) -> String {
    gio::glib::g_debug!("pikko-settings", "NetworkManager: {e}");
    NO_NM.to_owned()
}

pub struct ZbusNm {
    conn: RefCell<Option<Connection>>,
    subs: RefCell<Vec<gio::SignalSubscription>>,
}

impl ZbusNm {
    pub fn new() -> ZbusNm {
        ZbusNm {
            conn: RefCell::new(None),
            subs: RefCell::new(Vec::new()),
        }
    }

    async fn conn(&self) -> Result<Connection, String> {
        if let Some(c) = self.conn.borrow().clone() {
            return Ok(c);
        }
        let c = Connection::system().await.map_err(no_nm)?;
        *self.conn.borrow_mut() = Some(c.clone());
        Ok(c)
    }
}

impl Default for ZbusNm {
    fn default() -> Self {
        Self::new()
    }
}

async fn at(conn: &Connection, path: &str, iface: &'static str) -> Result<Proxy<'static>, String> {
    zbus::proxy::Builder::new(conn)
        .destination(NM)
        .path(path.to_owned())
        .interface(iface)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .map_err(no_nm)
}

fn op(path: &str) -> Result<ObjectPath<'_>, String> {
    ObjectPath::try_from(path).map_err(|e| blame("path", e))
}

fn str_of(s: &Settings, setting: &str, key: &str) -> Option<String> {
    let v = s.get(setting)?.get(key)?.try_clone().ok()?;
    String::try_from(v).ok()
}

fn bytes_of(s: &Settings, setting: &str, key: &str) -> Option<Vec<u8>> {
    let v = s.get(setting)?.get(key)?.try_clone().ok()?;
    Vec::<u8>::try_from(v).ok()
}

fn metered_of(s: &Settings) -> i32 {
    s.get("connection")
        .and_then(|c| c.get("metered"))
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| i32::try_from(v).ok())
        .unwrap_or(METERED_GUESS)
}

struct Saved {
    path: String,
    settings: Settings,
}

impl ZbusNm {
    async fn nm(&self) -> Result<(Connection, Proxy<'static>), String> {
        let conn = self.conn().await?;
        let nm = at(&conn, NM_PATH, I_NM).await?;
        Ok((conn, nm))
    }

    /// Device paths with their `NMDeviceType`.
    async fn devices(
        &self,
        conn: &Connection,
        nm: &Proxy<'static>,
    ) -> Result<Vec<(String, u32)>, String> {
        let paths: Vec<OwnedObjectPath> = nm.call("GetDevices", &()).await.map_err(no_nm)?;
        let mut out = Vec::new();
        for p in paths {
            let Ok(dev) = at(conn, p.as_str(), I_DEVICE).await else {
                continue;
            };
            if let Ok(kind) = dev.get_property::<u32>("DeviceType").await {
                out.push((p.to_string(), kind));
            }
        }
        Ok(out)
    }

    /// Every saved connection with its settings (no secrets).
    async fn saved(&self, conn: &Connection) -> Result<Vec<Saved>, String> {
        let list = at(conn, NM_SETTINGS, I_SETTINGS).await?;
        let paths: Vec<OwnedObjectPath> = list.call("ListConnections", &()).await.map_err(no_nm)?;
        let mut out = Vec::new();
        for p in paths {
            let Ok(c) = at(conn, p.as_str(), I_CONN).await else {
                continue;
            };
            // One that can't be read is left out, not the whole list.
            if let Ok(settings) = c.call::<_, _, Settings>("GetSettings", &()).await {
                out.push(Saved {
                    path: p.to_string(),
                    settings,
                });
            }
        }
        Ok(out)
    }

    /// The saved connection each active connection uses, and its id.
    async fn actives(
        &self,
        conn: &Connection,
        nm: &Proxy<'static>,
    ) -> Vec<(String, String, String)> {
        let Ok(paths) = nm
            .get_property::<Vec<OwnedObjectPath>>("ActiveConnections")
            .await
        else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for p in paths {
            let Ok(a) = at(conn, p.as_str(), I_ACTIVE).await else {
                continue;
            };
            let (Ok(c), Ok(id)) = (
                a.get_property::<OwnedObjectPath>("Connection").await,
                a.get_property::<String>("Id").await,
            ) else {
                continue;
            };
            out.push((p.to_string(), c.to_string(), id));
        }
        out
    }

    async fn first_wifi(&self, conn: &Connection, nm: &Proxy<'static>) -> Result<String, String> {
        self.devices(conn, nm)
            .await?
            .into_iter()
            .find(|(_, k)| *k == DEVICE_WIFI)
            .map(|(p, _)| p)
            .ok_or_else(|| "I can't find a Wi-Fi adapter.".to_string())
    }

    async fn conn_rows(&self, types: &[&str]) -> Result<Vec<ConnRow>, String> {
        let (conn, nm) = self.nm().await?;
        let active = self.actives(&conn, &nm).await;
        let mut rows = Vec::new();
        for s in self.saved(&conn).await? {
            let Some(kind) = str_of(&s.settings, "connection", "type") else {
                continue;
            };
            if !types.contains(&kind.as_str()) {
                continue;
            }
            let name = str_of(&s.settings, "connection", "id").unwrap_or_default();
            rows.push(ConnRow {
                active: active.iter().any(|(_, c, _)| *c == s.path),
                metered: metered_of(&s.settings),
                id: s.path,
                name: name.into_bytes(),
            });
        }
        Ok(rows)
    }
}

#[async_trait(?Send)]
impl NmPort for ZbusNm {
    async fn wifi_present(&self) -> Result<bool, String> {
        let (conn, nm) = self.nm().await?;
        Ok(self
            .devices(&conn, &nm)
            .await?
            .iter()
            .any(|(_, k)| *k == DEVICE_WIFI))
    }

    async fn wifi_enabled(&self) -> Result<bool, String> {
        let (_, nm) = self.nm().await?;
        nm.get_property::<bool>("WirelessEnabled")
            .await
            .map_err(no_nm)
    }

    async fn wifi_switched_off(&self) -> Result<bool, String> {
        let (_, nm) = self.nm().await?;
        nm.get_property::<bool>("WirelessHardwareEnabled")
            .await
            .map(|on| !on)
            .map_err(no_nm)
    }

    async fn set_wifi_enabled(&self, on: bool) -> Result<(), String> {
        let (_, nm) = self.nm().await?;
        nm.set_property("WirelessEnabled", on)
            .await
            .map_err(|e| blame("WirelessEnabled", e))
    }

    async fn access_points(&self) -> Result<Vec<ApRow>, String> {
        let (conn, nm) = self.nm().await?;
        let saved = self.saved(&conn).await?;
        let mut out = Vec::new();
        for (dev_path, kind) in self.devices(&conn, &nm).await? {
            if kind != DEVICE_WIFI {
                continue;
            }
            let (Ok(dev), Ok(wireless)) = (
                at(&conn, &dev_path, I_DEVICE).await,
                at(&conn, &dev_path, I_WIRELESS).await,
            ) else {
                continue;
            };
            let active_ap = wireless
                .get_property::<OwnedObjectPath>("ActiveAccessPoint")
                .await
                .ok()
                .filter(|p| p.as_str() != "/");
            // The saved Wi-Fi connections this device can use.
            let usable: Vec<String> = dev
                .get_property::<Vec<OwnedObjectPath>>("AvailableConnections")
                .await
                .unwrap_or_default()
                .into_iter()
                .map(|p| p.to_string())
                .collect();
            // The list is NetworkManager's cache; ask for a newer one. Not
            // waited for, and refused when asked too often: ignored.
            let _ = wireless
                .call::<_, _, ()>("RequestScan", &(HashMap::<&str, Variant<'_>>::new(),))
                .await;
            let Ok(aps) = wireless
                .call::<_, _, Vec<OwnedObjectPath>>("GetAllAccessPoints", &())
                .await
            else {
                continue;
            };
            for path in aps {
                let Ok(ap) = at(&conn, path.as_str(), I_AP).await else {
                    continue;
                };
                // An access point gone between the list and the read is skipped.
                let (Ok(ssid), Ok(strength)) = (
                    ap.get_property::<Vec<u8>>("Ssid").await,
                    ap.get_property::<u8>("Strength").await,
                ) else {
                    continue;
                };
                let mine = saved.iter().find(|s| {
                    usable.contains(&s.path)
                        && bytes_of(&s.settings, "802-11-wireless", "ssid").as_deref()
                            == Some(ssid.as_slice())
                });
                out.push(ApRow {
                    ap: AccessPoint {
                        device: dev_path.clone(),
                        path: path.to_string(),
                        flags: ap.get_property::<u32>("Flags").await.unwrap_or(0),
                        wpa_flags: ap.get_property::<u32>("WpaFlags").await.unwrap_or(0),
                        rsn_flags: ap.get_property::<u32>("RsnFlags").await.unwrap_or(0),
                        active: active_ap.as_ref() == Some(&path),
                        ssid,
                        strength,
                    },
                    saved: mine.map(|s| s.path.clone()),
                    metered: mine.map_or(METERED_GUESS, |s| metered_of(&s.settings)),
                });
            }
        }
        Ok(out)
    }

    async fn connect(&self, target: &ApTarget, saved: Option<&str>) -> Result<(), String> {
        let (conn, nm) = self.nm().await?;
        let device = op(&target.device)?;
        let ap = op(&target.path)?;
        match saved {
            Some(s) => nm
                .call::<_, _, OwnedObjectPath>("ActivateConnection", &(op(s)?, device, ap))
                .await
                .map(drop),
            None => {
                // A work or school network can't be joined from an empty
                // connection (a saved one, set up elsewhere, still can).
                if let Ok(ap_proxy) = at(&conn, &target.path, I_AP).await {
                    let wpa = ap_proxy.get_property::<u32>("WpaFlags").await.unwrap_or(0);
                    let rsn = ap_proxy.get_property::<u32>("RsnFlags").await.unwrap_or(0);
                    if is_enterprise(wpa, rsn) {
                        return Err(ENTERPRISE.to_owned());
                    }
                }
                nm.call::<_, _, (OwnedObjectPath, OwnedObjectPath)>(
                    "AddAndActivateConnection",
                    &(
                        HashMap::<&str, HashMap<&str, Variant<'_>>>::new(),
                        device,
                        ap,
                    ),
                )
                .await
                .map(drop)
            }
        }
        .map_err(|e| blame("connect", e))
    }

    async fn forget(&self, connection: &str) -> Result<(), String> {
        let conn = self.conn().await?;
        let c = at(&conn, connection, I_CONN).await?;
        c.call::<_, _, ()>("Delete", &())
            .await
            .map_err(|e| blame("Delete", e))
    }

    async fn add_hidden(&self, ssid: &[u8], security: HiddenSecurity) -> Result<(), String> {
        let (conn, nm) = self.nm().await?;
        let device = self.first_wifi(&conn, &nm).await?;
        let name = String::from_utf8_lossy(ssid).into_owned();
        let mut connection: HashMap<&str, Variant<'_>> = HashMap::new();
        connection.insert("type", Variant::from("802-11-wireless"));
        connection.insert("id", Variant::from(name.as_str()));
        let mut wireless: HashMap<&str, Variant<'_>> = HashMap::new();
        wireless.insert("ssid", Variant::from(ssid.to_vec()));
        wireless.insert("hidden", Variant::from(true));
        let mut settings: HashMap<&str, HashMap<&str, Variant<'_>>> = HashMap::new();
        settings.insert("connection", connection);
        settings.insert("802-11-wireless", wireless);
        let key_mgmt = match security {
            HiddenSecurity::None => None,
            HiddenSecurity::Wpa => Some("wpa-psk"),
            HiddenSecurity::Wpa3 => Some("sae"),
        };
        if let Some(key_mgmt) = key_mgmt {
            // No password here: NetworkManager asks the secret agent.
            let mut sec: HashMap<&str, Variant<'_>> = HashMap::new();
            sec.insert("key-mgmt", Variant::from(key_mgmt));
            settings.insert("802-11-wireless-security", sec);
        }
        nm.call::<_, _, (OwnedObjectPath, OwnedObjectPath)>(
            "AddAndActivateConnection",
            &(settings, op(&device)?, op("/")?),
        )
        .await
        .map(drop)
        .map_err(|e| blame("add hidden", e))
    }

    async fn wired(&self) -> Result<Vec<ConnRow>, String> {
        let (conn, nm) = self.nm().await?;
        let any_wired = self
            .devices(&conn, &nm)
            .await?
            .iter()
            .any(|(_, k)| *k == DEVICE_ETHERNET);
        if !any_wired {
            return Ok(Vec::new());
        }
        self.conn_rows(&["802-3-ethernet"]).await
    }

    async fn vpns(&self) -> Result<Vec<ConnRow>, String> {
        self.conn_rows(&["vpn", "wireguard"]).await
    }

    async fn saved_wifi(&self) -> Result<Vec<ConnRow>, String> {
        let (conn, _) = self.nm().await?;
        let mut rows = Vec::new();
        for s in self.saved(&conn).await? {
            if str_of(&s.settings, "connection", "type").as_deref() != Some("802-11-wireless") {
                continue;
            }
            // The hotspot's own connection is this computer's network, not one it joins.
            if str_of(&s.settings, "802-11-wireless", "mode").as_deref() == Some("ap") {
                continue;
            }
            let name = bytes_of(&s.settings, "802-11-wireless", "ssid")
                .filter(|b| !b.is_empty())
                .or_else(|| str_of(&s.settings, "connection", "id").map(String::into_bytes))
                .unwrap_or_default();
            rows.push(ConnRow {
                active: false,
                metered: metered_of(&s.settings),
                id: s.path,
                name,
            });
        }
        Ok(rows)
    }

    async fn vpn_set(&self, connection: &str, on: bool) -> Result<(), String> {
        let (conn, nm) = self.nm().await?;
        if on {
            return nm
                .call::<_, _, OwnedObjectPath>(
                    "ActivateConnection",
                    &(op(connection)?, op("/")?, op("/")?),
                )
                .await
                .map(drop)
                .map_err(|e| blame("vpn on", e));
        }
        for (active, c, _) in self.actives(&conn, &nm).await {
            if c == connection {
                nm.call::<_, _, ()>("DeactivateConnection", &(op(&active)?,))
                    .await
                    .map_err(|e| blame("vpn off", e))?;
            }
        }
        Ok(())
    }

    async fn set_metered(&self, connection: &str, value: i32) -> Result<(), String> {
        let conn = self.conn().await?;
        let c = at(&conn, connection, I_CONN).await?;
        // The settings as stored, with the one value changed. NetworkManager
        // keeps the secrets it already has when an update leaves them out.
        let current: Settings = c
            .call("GetSettings", &())
            .await
            .map_err(|e| blame("GetSettings", e))?;
        let mut update: HashMap<String, HashMap<String, Variant<'static>>> = HashMap::new();
        for (setting, props) in current {
            let mut m = HashMap::new();
            for (k, v) in props {
                m.insert(k, Variant::from(v));
            }
            update.insert(setting, m);
        }
        update
            .entry("connection".to_owned())
            .or_default()
            .insert("metered".to_owned(), Variant::from(value));
        c.call::<_, _, ()>("Update", &(update,))
            .await
            .map_err(|e| blame("Update", e))
    }

    async fn hotspot_active(&self) -> Result<bool, String> {
        let (conn, nm) = self.nm().await?;
        Ok(self
            .actives(&conn, &nm)
            .await
            .iter()
            .any(|(_, _, id)| id == HOTSPOT_ID))
    }

    async fn hotspot_set(
        &self,
        on: bool,
        ssid: &[u8],
        password: Option<&str>,
    ) -> Result<(), String> {
        let (conn, nm) = self.nm().await?;
        // Stop and forget any earlier hotspot, so one never piles on another
        // and a password is not left behind.
        for (active, _, id) in self.actives(&conn, &nm).await {
            if id == HOTSPOT_ID {
                nm.call::<_, _, ()>("DeactivateConnection", &(op(&active)?,))
                    .await
                    .map_err(|e| blame("hotspot off", e))?;
            }
        }
        for s in self.saved(&conn).await? {
            if str_of(&s.settings, "connection", "id").as_deref() == Some(HOTSPOT_ID) {
                at(&conn, &s.path, I_CONN)
                    .await?
                    .call::<_, _, ()>("Delete", &())
                    .await
                    .map_err(|e| blame("hotspot delete", e))?;
            }
        }
        if !on {
            return Ok(());
        }
        let Some(password) = password else {
            return Err(FAILED.to_owned());
        };
        let device = self.first_wifi(&conn, &nm).await?;
        let mut connection: HashMap<&str, Variant<'_>> = HashMap::new();
        connection.insert("type", Variant::from("802-11-wireless"));
        connection.insert("id", Variant::from(HOTSPOT_ID));
        connection.insert("autoconnect", Variant::from(false));
        let mut wireless: HashMap<&str, Variant<'_>> = HashMap::new();
        wireless.insert("ssid", Variant::from(ssid.to_vec()));
        wireless.insert("mode", Variant::from("ap"));
        let mut sec: HashMap<&str, Variant<'_>> = HashMap::new();
        sec.insert("key-mgmt", Variant::from("wpa-psk"));
        sec.insert("psk", Variant::from(password));
        let mut ipv4: HashMap<&str, Variant<'_>> = HashMap::new();
        ipv4.insert("method", Variant::from("shared"));
        let mut ipv6: HashMap<&str, Variant<'_>> = HashMap::new();
        ipv6.insert("method", Variant::from("ignore"));
        let mut settings: HashMap<&str, HashMap<&str, Variant<'_>>> = HashMap::new();
        settings.insert("connection", connection);
        settings.insert("802-11-wireless", wireless);
        settings.insert("802-11-wireless-security", sec);
        settings.insert("ipv4", ipv4);
        settings.insert("ipv6", ipv6);
        nm.call::<_, _, (OwnedObjectPath, OwnedObjectPath)>(
            "AddAndActivateConnection",
            &(settings, op(&device)?, op("/")?),
        )
        .await
        .map(drop)
        .map_err(|e| blame("hotspot on", e))
    }

    fn watch(&self, cb: Box<dyn Fn(NetChange)>) {
        let Ok(bus) = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE) else {
            return;
        };
        let sub = bus.subscribe_to_signal(
            Some(NM),
            None,
            None,
            None,
            None,
            gio::DBusSignalFlags::NONE,
            move |sig| {
                let (iface, member, params) = (sig.interface_name, sig.signal_name, sig.parameters);
                let all = || {
                    cb(NetChange::Wifi);
                    cb(NetChange::Wired);
                    cb(NetChange::Vpn);
                };
                match (iface, member) {
                    (_, "AccessPointAdded" | "AccessPointRemoved") => cb(NetChange::Wifi),
                    (_, "NewConnection" | "ConnectionRemoved") => all(),
                    (_, "StateChanged") if iface == I_ACTIVE => all(),
                    ("org.freedesktop.DBus.Properties", "PropertiesChanged") => {
                        let changed = params.child_value(1);
                        let names: Vec<String> = (0..changed.n_children())
                            .filter_map(|i| {
                                changed
                                    .child_value(i)
                                    .child_value(0)
                                    .str()
                                    .map(str::to_owned)
                            })
                            .collect();
                        let has = |n: &str| names.iter().any(|x| x == n);
                        let from = params.child_value(0);
                        match from.str() {
                            Some(I_NM) if has("ActiveConnections") => all(),
                            Some(I_NM) if has("WirelessEnabled") => cb(NetChange::Wifi),
                            Some(I_WIRELESS) if has("ActiveAccessPoint") => cb(NetChange::Wifi),
                            _ => {}
                        }
                    }
                    _ => {}
                }
            },
        );
        self.subs.borrow_mut().push(sub);
    }
}

/// The proxy, in `org.gnome.system.proxy` and its children.
pub struct GProxy {
    watched: RefCell<Vec<gio::Settings>>,
}

const SCHEMA: &str = "org.gnome.system.proxy";
const NO_PROXY: &str = "I can't change the proxy on this system yet.";

impl GProxy {
    pub fn new() -> GProxy {
        GProxy {
            watched: RefCell::new(Vec::new()),
        }
    }

    fn installed() -> bool {
        let Some(src) = gio::SettingsSchemaSource::default() else {
            return false;
        };
        [
            SCHEMA,
            "org.gnome.system.proxy.http",
            "org.gnome.system.proxy.https",
            "org.gnome.system.proxy.socks",
        ]
        .iter()
        .all(|id| src.lookup(id, true).is_some())
    }
}

impl Default for GProxy {
    fn default() -> Self {
        Self::new()
    }
}

impl ProxyStore for GProxy {
    fn get(&self) -> Result<ProxyMode, String> {
        if !Self::installed() {
            return Err(NO_PROXY.into());
        }
        let root = gio::Settings::new(SCHEMA);
        let pair = |kind: &str| {
            let s = gio::Settings::new(&format!("{SCHEMA}.{kind}"));
            (s.string("host").to_string(), s.int("port").max(0) as u32)
        };
        Ok(match root.string("mode").as_str() {
            "manual" => {
                let (http_host, http_port) = pair("http");
                let (https_host, https_port) = pair("https");
                let (socks_host, socks_port) = pair("socks");
                ProxyMode::Manual {
                    http_host,
                    http_port,
                    https_host,
                    https_port,
                    socks_host,
                    socks_port,
                }
            }
            "auto" => ProxyMode::Auto {
                pac_config: root.string("autoconfig-url").to_string(),
            },
            _ => ProxyMode::None,
        })
    }

    fn set(&self, mode: &ProxyMode) -> Result<(), String> {
        if !Self::installed() {
            return Err(NO_PROXY.into());
        }
        let fail = |_| "I couldn't save the proxy setting.".to_string();
        let root = gio::Settings::new(SCHEMA);
        match mode {
            ProxyMode::None => root.set_string("mode", "none").map_err(fail)?,
            ProxyMode::Auto { pac_config } => {
                root.set_string("autoconfig-url", pac_config)
                    .map_err(fail)?;
                root.set_string("mode", "auto").map_err(fail)?;
            }
            ProxyMode::Manual {
                http_host,
                http_port,
                https_host,
                https_port,
                socks_host,
                socks_port,
            } => {
                for (kind, host, port) in [
                    ("http", http_host, http_port),
                    ("https", https_host, https_port),
                    ("socks", socks_host, socks_port),
                ] {
                    let s = gio::Settings::new(&format!("{SCHEMA}.{kind}"));
                    s.set_string("host", host).map_err(fail)?;
                    s.set_int("port", *port as i32).map_err(fail)?;
                }
                root.set_string("mode", "manual").map_err(fail)?;
            }
        }
        Ok(())
    }

    fn watch(&self, cb: Box<dyn Fn()>) {
        if !Self::installed() {
            return;
        }
        let cb: std::rc::Rc<dyn Fn()> = cb.into();
        for id in [
            SCHEMA.to_owned(),
            format!("{SCHEMA}.http"),
            format!("{SCHEMA}.https"),
            format!("{SCHEMA}.socks"),
        ] {
            let s = gio::Settings::new(&id);
            let cb = cb.clone();
            s.connect_changed(None, move |_, _| cb());
            self.watched.borrow_mut().push(s);
        }
    }
}

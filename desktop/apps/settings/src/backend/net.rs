//! The Wi-Fi and network page's backend: Wi-Fi, wired links, the hotspot,
//! VPNs, the proxy and the metered switch.
//!
//! NetworkManager is reached through [`NmPort`] (zbus in production, a fake in
//! unit tests); the proxy lives in `org.gnome.system.proxy`, behind
//! [`ProxyStore`]. Networks and links are named to the page only by tokens
//! that are valid for the list that issued them. Passwords never pass through
//! a call or a reply: joining a secured network is answered by the shell's
//! secret agent, and the hotspot's password comes from the host's own secret
//! window straight into [`Net::hotspot_on`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use async_trait::async_trait;
use pikko_app_bridge::token::TokenTable;
use pikko_app_bridge::{
    HiddenSecurity, LinkView, ProxyMode, SettingsEvent, WifiListReply, WifiNetView,
};
use pikko_shell_core::wifi::{AccessPoint, ApTarget, networks};
use pikko_syscore::text::clean_label_bytes;
use serde_json::Value;

use super::EventSink;

/// The longest Wi-Fi name there is (802.11 allows 32 bytes).
pub const SSID_MAX: usize = 32;
/// The fewest characters a hotspot password may have.
pub const HOTSPOT_PASSWORD_MIN: usize = 8;
/// The longest proxy config address kept.
pub const PAC_MAX: usize = 300;

/// What a token stands for. Only the latest list's are valid.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Target {
    /// A Wi-Fi network: the access point, and the connection saved for it
    /// (NetworkManager's object path), if there is one.
    Ap { ap: ApTarget, saved: Option<String> },
    /// A wired link: its saved connection.
    Wired(String),
    /// A VPN: its saved connection.
    Vpn(String),
    /// A saved Wi-Fi network that is not in range: its saved connection.
    SavedWifi(String),
}

/// `connection.metered` as NetworkManager stores it.
pub const METERED_YES: i32 = 1;
pub const METERED_NO: i32 = 2;
pub const METERED_GUESS: i32 = 0;

/// Whether a stored value counts as metered (yes, or guessed yes).
pub fn is_metered(v: i32) -> bool {
    v == METERED_YES || v == 3
}

/// An access point with what the page needs about its saved connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApRow {
    pub ap: AccessPoint,
    /// The connection saved for this network on this device.
    pub saved: Option<String>,
    pub metered: i32,
}

/// A wired link or a VPN as NetworkManager lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnRow {
    /// The saved connection (object path).
    pub id: String,
    pub name: Vec<u8>,
    pub active: bool,
    pub metered: i32,
}

/// Which list changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetChange {
    Wifi,
    Wired,
    Vpn,
}

/// NetworkManager, as Settings uses it. Errors are plain words.
#[async_trait(?Send)]
pub trait NmPort {
    /// This computer has a Wi-Fi adapter.
    async fn wifi_present(&self) -> Result<bool, String>;
    async fn wifi_enabled(&self) -> Result<bool, String>;
    /// A key or switch on the computer has Wi-Fi off.
    async fn wifi_switched_off(&self) -> Result<bool, String>;
    async fn set_wifi_enabled(&self, on: bool) -> Result<(), String>;
    async fn access_points(&self) -> Result<Vec<ApRow>, String>;
    /// Joins `target`: through `saved` when there is one, else a new
    /// connection. A password is asked by the secret agent, not here.
    async fn connect(&self, target: &ApTarget, saved: Option<&str>) -> Result<(), String>;
    /// Deletes the saved connection.
    async fn forget(&self, connection: &str) -> Result<(), String>;
    /// Joins a network by name. For `Wpa` no password is given: NetworkManager
    /// asks the secret agent.
    async fn add_hidden(&self, ssid: &[u8], security: HiddenSecurity) -> Result<(), String>;
    async fn wired(&self) -> Result<Vec<ConnRow>, String>;
    /// Every saved Wi-Fi network (not the hotspot's own connection).
    async fn saved_wifi(&self) -> Result<Vec<ConnRow>, String>;
    async fn vpns(&self) -> Result<Vec<ConnRow>, String>;
    async fn vpn_set(&self, connection: &str, on: bool) -> Result<(), String>;
    /// Writes `connection.metered` ([`METERED_YES`], [`METERED_NO`],
    /// [`METERED_GUESS`]).
    async fn set_metered(&self, connection: &str, value: i32) -> Result<(), String>;
    async fn hotspot_active(&self) -> Result<bool, String>;
    /// Starts (`password` given) or stops the hotspot.
    async fn hotspot_set(
        &self,
        on: bool,
        ssid: &[u8],
        password: Option<&str>,
    ) -> Result<(), String>;
    /// Calls `cb` when a list changes, whoever changed it.
    fn watch(&self, cb: Box<dyn Fn(NetChange)>);
}

/// Where the proxy setting lives.
pub trait ProxyStore {
    fn get(&self) -> Result<ProxyMode, String>;
    /// Writes a mode that [`check_proxy`] has accepted.
    fn set(&self, mode: &ProxyMode) -> Result<(), String>;
    fn watch(&self, cb: Box<dyn Fn()>);
}

const GONE: &str = "That network isn't in the list any more. Look again.";
const NOT_SAVED: &str = "I haven't saved that network yet.";
const NAME_BAD: &str = "Type a network name of 1 to 32 characters.";
const HOTSPOT_SHORT: &str = "Choose a password of 8 characters or more.";
const NEEDS_WINDOW: &str = "The hotspot password is asked in its own window.";

fn nonempty_ssid(raw: &str) -> Result<Vec<u8>, String> {
    let t = raw.trim();
    if t.is_empty() || t.len() > SSID_MAX || t.chars().any(|c| c.is_control()) {
        return Err(NAME_BAD.into());
    }
    Ok(t.as_bytes().to_vec())
}

/// A host name or address a proxy may use: letters, digits, `.`, `-`, `_`,
/// and `:`, `[`, `]` for IPv6; at most 253 characters.
fn host_ok(h: &str) -> bool {
    !h.is_empty()
        && h.len() <= 253
        && h.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '[' | ']'))
}

/// One host and port pair: both empty (not used) or both good.
fn pair_ok(what: &str, host: &str, port: u32) -> Result<bool, String> {
    if host.is_empty() {
        if port == 0 {
            return Ok(false);
        }
        return Err(format!(
            "Type the {what} proxy's address, or clear its port."
        ));
    }
    if !host_ok(host) {
        return Err(format!("The {what} proxy's address doesn't look right."));
    }
    if !(1..=65535).contains(&port) {
        return Err(format!("The {what} proxy's port must be from 1 to 65535."));
    }
    Ok(true)
}

/// A proxy config address: `http://` or `https://`, at most [`PAC_MAX`]
/// characters, no spaces or control characters. It is stored, never fetched.
pub fn check_pac(s: &str) -> Result<(), String> {
    let ok = (s.starts_with("http://") || s.starts_with("https://"))
        && s.chars().count() <= PAC_MAX
        && !s.chars().any(|c| c.is_control() || c.is_whitespace());
    if ok {
        Ok(())
    } else {
        Err("The proxy config address must start with http:// or https:// and be at most 300 characters.".into())
    }
}

/// Checks a proxy mode before anything is stored.
pub fn check_proxy(mode: &ProxyMode) -> Result<(), String> {
    match mode {
        ProxyMode::None => Ok(()),
        ProxyMode::Auto { pac_config } => check_pac(pac_config),
        ProxyMode::Manual {
            http_host,
            http_port,
            https_host,
            https_port,
            socks_host,
            socks_port,
        } => {
            let used = [
                pair_ok("HTTP", http_host, *http_port)?,
                pair_ok("HTTPS", https_host, *https_port)?,
                pair_ok("SOCKS", socks_host, *socks_port)?,
            ];
            if used.iter().any(|u| *u) {
                Ok(())
            } else {
                Err("Type at least one proxy address.".into())
            }
        }
    }
}

pub struct Net {
    nm: Rc<dyn NmPort>,
    proxy: Rc<dyn ProxyStore>,
    tokens: RefCell<TokenTable<Target>>,
    sink: Rc<RefCell<Option<Rc<dyn EventSink>>>>,
    watching: Cell<bool>,
}

fn emit(sink: &RefCell<Option<Rc<dyn EventSink>>>, tag: &str, e: &SettingsEvent) {
    if let (Ok(json), Some(s)) = (serde_json::to_string(e), sink.borrow().clone()) {
        s.emit(tag, &json);
    }
}

impl Net {
    pub fn new(nm: Rc<dyn NmPort>, proxy: Rc<dyn ProxyStore>) -> Net {
        Net {
            nm,
            proxy,
            tokens: RefCell::new(TokenTable::new()),
            sink: Rc::new(RefCell::new(None)),
            watching: Cell::new(false),
        }
    }

    pub fn set_sink(&self, sink: Rc<dyn EventSink>) {
        *self.sink.borrow_mut() = Some(sink);
    }

    /// Starts listening for changes the first time the page asks for anything.
    fn watch_once(&self) {
        if self.watching.replace(true) {
            return;
        }
        let sink = self.sink.clone();
        self.nm.watch(Box::new(move |c| match c {
            NetChange::Wifi => emit(&sink, "wifi", &SettingsEvent::Wifi),
            NetChange::Wired => emit(&sink, "wired", &SettingsEvent::Wired),
            NetChange::Vpn => emit(&sink, "vpn", &SettingsEvent::Vpn),
        }));
        let sink = self.sink.clone();
        self.proxy.watch(Box::new(move || {
            emit(&sink, "proxy", &SettingsEvent::Proxy)
        }));
    }

    fn target(&self, token: &str) -> Option<Target> {
        self.tokens.borrow().get(token).cloned()
    }

    fn value<T: serde::Serialize>(v: &T) -> Result<Value, String> {
        serde_json::to_value(v).map_err(|_| "I couldn't read the network list.".to_string())
    }

    pub async fn wifi_list(&self) -> Result<Value, String> {
        self.watch_once();
        let present = self.nm.wifi_present().await?;
        let hotspot_on = self.nm.hotspot_active().await.unwrap_or(false);
        if !present {
            self.tokens
                .borrow_mut()
                .retain(|t| !matches!(t, Target::Ap { .. }));
            return Self::value(&WifiListReply {
                has_wifi: false,
                enabled: false,
                switched_off: false,
                networks: Vec::new(),
                saved: Vec::new(),
                hotspot_on,
            });
        }
        let enabled = self.nm.wifi_enabled().await?;
        let switched_off = self.nm.wifi_switched_off().await.unwrap_or(false);
        if !enabled {
            self.tokens
                .borrow_mut()
                .retain(|t| !matches!(t, Target::Ap { .. }));
            let saved = self.saved_out_of_range(&[]).await;
            return Self::value(&WifiListReply {
                has_wifi: true,
                enabled: false,
                switched_off,
                networks: Vec::new(),
                saved,
                hotspot_on,
            });
        }
        let rows = self.nm.access_points().await?;
        let aps: Vec<AccessPoint> = rows.iter().map(|r| r.ap.clone()).collect();
        let mut views = Vec::new();
        let mut keep = Vec::new();
        {
            let mut tokens = self.tokens.borrow_mut();
            for l in networks(&aps) {
                let row = rows.iter().find(|r| r.ap.path == l.target.path);
                let saved = row.and_then(|r| r.saved.clone());
                let target = Target::Ap {
                    ap: l.target,
                    saved: saved.clone(),
                };
                let token = tokens.issue(target.clone());
                keep.push(target);
                views.push(WifiNetView {
                    token,
                    ssid: l.ssid,
                    strength: l.strength,
                    secure: l.secure,
                    active: l.active,
                    saved: saved.is_some(),
                    metered: row.is_some_and(|r| saved.is_some() && is_metered(r.metered)),
                });
            }
            // Only this list's networks stay valid.
            tokens.retain(|t| !matches!(t, Target::Ap { .. }) || keep.contains(t));
        }
        let in_range: Vec<String> = rows.iter().filter_map(|r| r.saved.clone()).collect();
        let saved = self.saved_out_of_range(&in_range).await;
        Self::value(&WifiListReply {
            has_wifi: true,
            enabled: true,
            switched_off,
            networks: views,
            saved,
            hotspot_on,
        })
    }

    /// The saved Wi-Fi networks whose connection is not one of `in_range`,
    /// by name, each with a fresh token (the last list's go). A list that
    /// can't be read is empty: the networks in range still show.
    async fn saved_out_of_range(&self, in_range: &[String]) -> Vec<LinkView> {
        let mut rows = self.nm.saved_wifi().await.unwrap_or_default();
        rows.retain(|r| !in_range.contains(&r.id));
        rows.sort_by_cached_key(|r| clean_label_bytes(&r.name, SSID_MAX).to_lowercase());
        let mut tokens = self.tokens.borrow_mut();
        let mut keep = Vec::new();
        let mut views = Vec::new();
        for r in rows {
            let target = Target::SavedWifi(r.id.clone());
            let token = tokens.issue(target.clone());
            keep.push(target);
            views.push(LinkView {
                token,
                name: clean_label_bytes(&r.name, SSID_MAX),
                on: false,
                metered: is_metered(r.metered),
            });
        }
        tokens.retain(|t| !matches!(t, Target::SavedWifi(_)) || keep.contains(t));
        views
    }

    pub async fn wifi_set_enabled(&self, on: bool) -> Result<Value, String> {
        self.nm.set_wifi_enabled(on).await?;
        Ok(Value::Null)
    }

    pub async fn wifi_connect(&self, token: &str) -> Result<Value, String> {
        let Some(Target::Ap { ap, saved }) = self.target(token) else {
            return Err(GONE.into());
        };
        self.nm.connect(&ap, saved.as_deref()).await?;
        Ok(Value::Null)
    }

    pub async fn wifi_forget(&self, token: &str) -> Result<Value, String> {
        let connection = match self.target(token) {
            Some(Target::Ap { saved: Some(c), .. }) | Some(Target::SavedWifi(c)) => c,
            Some(Target::Ap { saved: None, .. }) => return Err(NOT_SAVED.into()),
            _ => return Err(GONE.into()),
        };
        self.nm.forget(&connection).await?;
        // The token's saved connection is gone: the next list issues a new one.
        self.tokens.borrow_mut().forget(token);
        Ok(Value::Null)
    }

    pub async fn wifi_hidden(&self, ssid: &str, security: HiddenSecurity) -> Result<Value, String> {
        let bytes = nonempty_ssid(ssid)?;
        self.nm.add_hidden(&bytes, security).await?;
        Ok(Value::Null)
    }

    /// Lists wired links (`vpn` false) or VPNs, issuing tokens and dropping
    /// the earlier ones of that kind.
    fn links(&self, rows: Vec<ConnRow>, vpn: bool) -> Result<Value, String> {
        let mut tokens = self.tokens.borrow_mut();
        let mut keep = Vec::new();
        let mut views = Vec::new();
        for r in rows {
            let target = if vpn {
                Target::Vpn(r.id.clone())
            } else {
                Target::Wired(r.id.clone())
            };
            let token = tokens.issue(target.clone());
            keep.push(target);
            views.push(LinkView {
                token,
                name: clean_label_bytes(&r.name, SSID_MAX),
                on: r.active,
                metered: is_metered(r.metered),
            });
        }
        tokens.retain(|t| {
            let same_kind = if vpn {
                matches!(t, Target::Vpn(_))
            } else {
                matches!(t, Target::Wired(_))
            };
            !same_kind || keep.contains(t)
        });
        drop(tokens);
        Self::value(&views)
    }

    pub async fn wired_list(&self) -> Result<Value, String> {
        self.watch_once();
        let rows = self.nm.wired().await?;
        self.links(rows, false)
    }

    pub async fn vpn_list(&self) -> Result<Value, String> {
        self.watch_once();
        let rows = self.nm.vpns().await?;
        self.links(rows, true)
    }

    pub async fn vpn_set(&self, token: &str, on: bool) -> Result<Value, String> {
        let Some(Target::Vpn(c)) = self.target(token) else {
            return Err(GONE.into());
        };
        self.nm.vpn_set(&c, on).await?;
        Ok(Value::Null)
    }

    pub async fn metered_set(&self, token: &str, on: bool) -> Result<Value, String> {
        let connection = match self.target(token) {
            Some(Target::Ap { saved: Some(c), .. })
            | Some(Target::Wired(c))
            | Some(Target::Vpn(c))
            | Some(Target::SavedWifi(c)) => c,
            Some(Target::Ap { saved: None, .. }) => return Err(NOT_SAVED.into()),
            None => return Err(GONE.into()),
        };
        self.nm
            .set_metered(&connection, if on { METERED_YES } else { METERED_NO })
            .await?;
        Ok(Value::Null)
    }

    /// Checks a hotspot's name, before the host asks for its password.
    pub fn hotspot_check(&self, ssid: &str) -> Result<(), String> {
        nonempty_ssid(ssid).map(|_| ())
    }

    /// Turns the hotspot on. `password` comes from the host's own secret
    /// window and goes to NetworkManager and nowhere else.
    pub async fn hotspot_on(&self, ssid: &str, password: &str) -> Result<Value, String> {
        let bytes = nonempty_ssid(ssid)?;
        if password.chars().count() < HOTSPOT_PASSWORD_MIN {
            return Err(HOTSPOT_SHORT.into());
        }
        self.nm.hotspot_set(true, &bytes, Some(password)).await?;
        Ok(Value::Null)
    }

    pub async fn hotspot_off(&self) -> Result<Value, String> {
        self.nm.hotspot_set(false, &[], None).await?;
        Ok(Value::Null)
    }

    /// `NetHotspotSet` as the page sent it. Turning on needs the password
    /// from the host's window, so the host answers that one; reaching here
    /// with `on` means the host did not.
    pub async fn hotspot_call(&self, on: bool) -> Result<Value, String> {
        if on {
            Err(NEEDS_WINDOW.into())
        } else {
            self.hotspot_off().await
        }
    }

    pub fn proxy_get(&self) -> Result<Value, String> {
        self.watch_once();
        Self::value(&self.proxy.get()?)
    }

    pub fn proxy_set(&self, mode: &ProxyMode) -> Result<Value, String> {
        check_proxy(mode)?;
        self.proxy.set(mode)?;
        Ok(Value::Null)
    }
}

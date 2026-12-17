//! Settings' Wi-Fi and network page: the argument and reply types of the
//! `Net*` calls. Networks, wired links and VPNs are named by host-issued
//! tokens, valid for the list that issued them; no field carries a password
//! (NetworkManager's secret agent, or the host's own secret window, asks for
//! those) and no field names a path or a command.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// How a hidden network is secured. The password is never part of the call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub enum HiddenSecurity {
    None,
    Wpa,
    /// WPA3 only (key management `sae`).
    Wpa3,
}

/// The proxy setting. Hosts and ports are checked by the host; a PAC
/// address is only stored, never fetched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub enum ProxyMode {
    None,
    Manual {
        http_host: String,
        #[ts(type = "number")]
        http_port: u32,
        https_host: String,
        #[ts(type = "number")]
        https_port: u32,
        socks_host: String,
        #[ts(type = "number")]
        socks_port: u32,
    },
    Auto {
        pac_config: String,
    },
}

/// One Wi-Fi network in range. Names are cleaned and capped at 32
/// characters before they get here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct WifiNetView {
    pub token: String,
    pub ssid: String,
    /// 0 to 100.
    pub strength: u8,
    pub secure: bool,
    pub active: bool,
    /// Joined before, so "Forget" and the metered switch apply.
    pub saved: bool,
    pub metered: bool,
}

/// The reply to `NetWifiList`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct WifiListReply {
    /// This computer has a Wi-Fi adapter.
    pub has_wifi: bool,
    pub enabled: bool,
    /// A key or switch on the computer has Wi-Fi off.
    pub switched_off: bool,
    /// Empty when Wi-Fi is off or there is no adapter.
    pub networks: Vec<WifiNetView>,
    /// Networks this computer has saved that are not in `networks` (out of
    /// range, or Wi-Fi is off): each can be forgotten (`NetWifiForget`).
    pub saved: Vec<LinkView>,
    pub hotspot_on: bool,
}

/// A wired link or a VPN, as listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct LinkView {
    pub token: String,
    pub name: String,
    /// Connected now.
    pub on: bool,
    pub metered: bool,
}

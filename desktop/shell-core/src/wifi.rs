//! Wi-Fi's pure parts: the list of networks as the control centre shows it,
//! the tokens that stand for them, and the secret agent's decisions (which
//! requests get the native password prompt, and in what order).
//!
//! Network names (SSIDs) are outside text: any bytes a network calls itself.
//! They pass through [`plain_text`] before they reach a surface or the
//! prompt, and are never sent to agentd. Passwords never pass through here.

use std::collections::{HashMap, VecDeque};

use pikko_bridge::{Surface, WifiNet};

use crate::menubar::{MAX_SSID, plain_text};

/// The setting NetworkManager asks a secret agent for, for Wi-Fi passwords.
pub const WIFI_SECURITY: &str = "802-11-wireless-security";
/// `GetSecrets` flags (NetworkManager's `NMSecretAgentGetSecretsFlags`).
pub const ALLOW_INTERACTION: u32 = 0x1;
pub const REQUEST_NEW: u32 = 0x2;
/// An access point that needs some secret (`NM80211ApFlags.PRIVACY`).
const AP_PRIVACY: u32 = 0x1;

/// `NM80211ApSecurityFlags.KEY_MGMT_802_1X`: sign in with a work or school
/// account (RADIUS), not a shared password.
const AP_KEY_MGMT_802_1X: u32 = 0x200;
/// `KEY_MGMT_PSK` and `KEY_MGMT_SAE`: a shared password.
const AP_KEY_MGMT_PSK: u32 = 0x100;
const AP_KEY_MGMT_SAE: u32 = 0x400;

/// What joining says for a network that needs a work or school sign-in.
pub const ENTERPRISE: &str =
    "This network needs a work or school sign-in. Plutos can't join those yet.";

/// Whether an access point can only be joined with a work or school
/// sign-in (802.1X): it offers that and no shared password.
pub fn is_enterprise(wpa_flags: u32, rsn_flags: u32) -> bool {
    let all = wpa_flags | rsn_flags;
    all & AP_KEY_MGMT_802_1X != 0 && all & (AP_KEY_MGMT_PSK | AP_KEY_MGMT_SAE) == 0
}

/// What the password prompt says under a Wi-Fi password that is too short.
pub const PASSWORD_HINT: &str = "Wi-Fi passwords are 8 to 63 characters.";

/// Whether `text` can be a Wi-Fi password (WPA-PSK or SAE): 8 to 63
/// characters, or exactly 64 hex digits (the key itself).
pub fn password_ok(text: &str) -> bool {
    let n = text.chars().count();
    (8..=63).contains(&n) || (n == 64 && text.chars().all(|c| c.is_ascii_hexdigit()))
}

/// What the prompt calls a network whose name can't be shown.
pub const UNNAMED_NETWORK: &str = "this network";

/// An SSID as shown: decoded lossily (bytes that aren't UTF-8 become �),
/// control, bidi and invisible characters removed, at most 32 characters.
pub fn ssid_text(raw: &[u8]) -> String {
    plain_text(&String::from_utf8_lossy(raw), MAX_SSID)
}

/// Whether an access point needs a secret to join: privacy set, or any WPA
/// or RSN (WPA2/3) security flag.
pub fn is_secure(flags: u32, wpa_flags: u32, rsn_flags: u32) -> bool {
    flags & AP_PRIVACY != 0 || wpa_flags != 0 || rsn_flags != 0
}

/// One access point as NetworkManager reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessPoint {
    /// The Wi-Fi device's object path.
    pub device: String,
    /// The access point's object path.
    pub path: String,
    pub ssid: Vec<u8>,
    pub strength: u8,
    pub flags: u32,
    pub wpa_flags: u32,
    pub rsn_flags: u32,
    /// Its device is connected through it now.
    pub active: bool,
}

/// What a token stands for: one access point on one device.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ApTarget {
    pub device: String,
    pub path: String,
}

/// A network as listed, before it gets its token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub ssid: String,
    pub strength: u8,
    pub secure: bool,
    pub active: bool,
    pub target: ApTarget,
}

/// The networks to show: one per name and kind of security (the access
/// point in use, else the strongest), hidden networks (no name) left out;
/// the one in use first, then by strength, then by name.
pub fn networks(aps: &[AccessPoint]) -> Vec<Listed> {
    let mut best: Vec<(&AccessPoint, bool)> = Vec::new();
    for ap in aps {
        if ssid_text(&ap.ssid).is_empty() {
            continue;
        }
        let secure = is_secure(ap.flags, ap.wpa_flags, ap.rsn_flags);
        match best
            .iter_mut()
            .find(|(b, s)| b.ssid == ap.ssid && *s == secure)
        {
            Some(slot) => {
                let better = (ap.active, ap.strength) > (slot.0.active, slot.0.strength);
                if better {
                    slot.0 = ap;
                }
            }
            None => best.push((ap, secure)),
        }
    }
    let mut out: Vec<Listed> = best
        .into_iter()
        .map(|(ap, secure)| Listed {
            ssid: ssid_text(&ap.ssid),
            strength: ap.strength.min(100),
            secure,
            active: ap.active,
            target: ApTarget {
                device: ap.device.clone(),
                path: ap.path.clone(),
            },
        })
        .collect();
    out.sort_by(|a, b| {
        b.active
            .cmp(&a.active)
            .then(b.strength.cmp(&a.strength))
            .then_with(|| a.ssid.cmp(&b.ssid))
    });
    out
}

/// The tokens each surface was given for its latest list. A token is
/// valid only for the surface it was issued to, and only until that
/// surface lists again.
#[derive(Debug, Default)]
pub struct WifiTokens {
    lists: HashMap<Surface, HashMap<String, ApTarget>>,
}

impl WifiTokens {
    /// Gives `listed` to `surface` with fresh tokens (unguessable, never
    /// reused), replacing the tokens of its earlier list.
    pub fn issue(&mut self, surface: Surface, listed: Vec<Listed>) -> Vec<WifiNet> {
        let mut map = HashMap::with_capacity(listed.len());
        let nets = listed
            .into_iter()
            .map(|l| {
                let token = uuid::Uuid::new_v4().simple().to_string();
                map.insert(token.clone(), l.target);
                WifiNet {
                    token,
                    ssid: l.ssid,
                    strength: l.strength,
                    secure: l.secure,
                    active: l.active,
                }
            })
            .collect();
        self.lists.insert(surface, map);
        nets
    }

    /// The access point `token` stands for, if `surface`'s latest list
    /// issued it.
    pub fn resolve(&self, surface: Surface, token: &str) -> Option<&ApTarget> {
        self.lists.get(&surface)?.get(token)
    }
}

/// What the secret agent does with one `GetSecrets` request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretAsk {
    /// Show the native prompt for `network` (plain text). `retry`: the
    /// password given before didn't work.
    Prompt { network: String, retry: bool },
    /// Answer `NoSecrets`: not a Wi-Fi password, or the user may not be
    /// asked (NetworkManager didn't allow interaction).
    NoSecrets,
}

/// Decides a `GetSecrets` request from the parts of the connection that
/// matter: the setting asked for, the flags, the security's `key-mgmt`,
/// and the network's SSID (or, without one, the connection's id).
pub fn secret_ask(
    setting_name: &str,
    flags: u32,
    key_mgmt: Option<&str>,
    ssid: Option<&[u8]>,
    id: Option<&str>,
) -> SecretAsk {
    let psk = matches!(key_mgmt, Some("wpa-psk" | "sae"));
    if setting_name != WIFI_SECURITY || flags & ALLOW_INTERACTION == 0 || !psk {
        return SecretAsk::NoSecrets;
    }
    let mut network = ssid.map(ssid_text).unwrap_or_default();
    if network.is_empty() {
        network = id.map(|i| plain_text(i, MAX_SSID)).unwrap_or_default();
    }
    if network.is_empty() {
        network = UNNAMED_NETWORK.to_owned();
    }
    SecretAsk::Prompt {
        network,
        retry: flags & REQUEST_NEW != 0,
    }
}

/// The prompt's heading.
pub fn prompt_title(retry: bool) -> &'static str {
    if retry {
        "That password didn't work. Try again."
    } else {
        "Wi-Fi password"
    }
}

/// The password field's label (and its name for screen readers).
pub fn prompt_label(network: &str) -> String {
    format!("Password for {network}")
}

/// Which request a `CancelGetSecrets` names: NetworkManager's connection
/// path and the setting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretKey {
    pub connection_path: String,
    pub setting_name: String,
}

/// What a cancel found.
#[derive(Debug, PartialEq, Eq)]
pub enum Cancelled<T> {
    /// The request on screen: close its prompt.
    Showing,
    /// Requests still waiting their turn, taken out (answer each).
    Waiting(Vec<T>),
    Nothing,
}

/// One prompt at a time: requests wait their turn in order.
#[derive(Debug)]
pub struct SecretQueue<T> {
    showing: Option<SecretKey>,
    waiting: VecDeque<(SecretKey, T)>,
}

impl<T> Default for SecretQueue<T> {
    fn default() -> Self {
        SecretQueue {
            showing: None,
            waiting: VecDeque::new(),
        }
    }
}

impl<T> SecretQueue<T> {
    /// Adds a request; returns it back when it is to be shown now (nothing
    /// else is on screen).
    pub fn push(&mut self, key: SecretKey, item: T) -> Option<T> {
        if self.showing.is_none() {
            self.showing = Some(key);
            return Some(item);
        }
        self.waiting.push_back((key, item));
        None
    }

    pub fn cancel(&mut self, key: &SecretKey) -> Cancelled<T> {
        if self.showing.as_ref() == Some(key) {
            return Cancelled::Showing;
        }
        let mut taken = Vec::new();
        let mut kept = VecDeque::with_capacity(self.waiting.len());
        for (k, item) in self.waiting.drain(..) {
            if &k == key {
                taken.push(item);
            } else {
                kept.push_back((k, item));
            }
        }
        self.waiting = kept;
        if taken.is_empty() {
            Cancelled::Nothing
        } else {
            Cancelled::Waiting(taken)
        }
    }

    /// The request on screen was answered: the next one to show, if any.
    pub fn done(&mut self) -> Option<T> {
        self.showing = None;
        let (key, item) = self.waiting.pop_front()?;
        self.showing = Some(key);
        Some(item)
    }

    /// Whether a prompt is on screen.
    pub fn is_showing(&self) -> bool {
        self.showing.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ap(path: &str, ssid: &[u8], strength: u8, secure: bool, active: bool) -> AccessPoint {
        AccessPoint {
            device: "/org/freedesktop/NetworkManager/Devices/wlan0".into(),
            path: format!("/org/freedesktop/NetworkManager/AccessPoint/{path}"),
            ssid: ssid.to_vec(),
            strength,
            flags: if secure { 1 } else { 0 },
            wpa_flags: 0,
            rsn_flags: if secure { 0x188 } else { 0 },
            active,
        }
    }

    #[test]
    fn ssids_are_plain_short_text() {
        assert_eq!(ssid_text(b"Home\x07-5G"), "Home-5G");
        assert_eq!(ssid_text(b"\x1b[31mRed\x1b[0m"), "[31mRed[0m");
        // Bidi overrides can't reverse what the name seems to say.
        assert_eq!(ssid_text("Cafe\u{202e}gpj".as_bytes()), "Cafegpj");
        // Bytes that aren't UTF-8 show as the replacement character.
        assert_eq!(ssid_text(b"Caf\xe9"), "Caf\u{fffd}");
        // Tamil stays whole; a long name is cut by character with "…".
        let tamil = "வீட்டு வைஃபை";
        assert_eq!(ssid_text(tamil.as_bytes()), tamil);
        let long = "x".repeat(40);
        let shown = ssid_text(long.as_bytes());
        assert_eq!(shown.chars().count(), MAX_SSID);
        assert!(shown.ends_with('…'));
        assert_eq!(ssid_text(b"\x00\x00\x00"), "");
    }

    #[test]
    fn security_from_any_flag() {
        assert!(!is_secure(0, 0, 0));
        assert!(is_secure(1, 0, 0));
        assert!(is_secure(0, 0x100, 0));
        assert!(is_secure(0, 0, 0x188));
    }

    #[test]
    fn one_entry_per_network_in_use_first_then_strongest() {
        let list = networks(&[
            ap("1", b"Library", 40, false, false),
            ap("2", b"Home\x07-5G", 60, true, false),
            ap("3", b"Home\x07-5G", 80, true, false),
            ap("4", b"", 99, true, false),
            ap("5", b"Cafe", 70, true, true),
            ap("6", b"Cafe", 90, true, false),
            ap("7", b"Library", 40, true, false),
        ]);
        let shown: Vec<(&str, u8, bool, bool, &str)> = list
            .iter()
            .map(|l| {
                (
                    l.ssid.as_str(),
                    l.strength,
                    l.secure,
                    l.active,
                    l.target.path.rsplit('/').next().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                // In use, though another of its access points is stronger.
                ("Cafe", 70, true, true, "5"),
                ("Home-5G", 80, true, false, "3"),
                // Same name, different security: two networks.
                ("Library", 40, false, false, "1"),
                ("Library", 40, true, false, "7"),
            ]
        );
    }

    #[test]
    fn strength_is_capped_at_100() {
        let list = networks(&[ap("1", b"Odd", 250, false, false)]);
        assert_eq!(list[0].strength, 100);
    }

    #[test]
    fn tokens_are_per_surface_and_for_the_latest_list_only() {
        let mut tokens = WifiTokens::default();
        let listed = networks(&[ap("1", b"Home", 50, true, false)]);
        let first = tokens.issue(Surface::ControlCentre, listed.clone());
        let t1 = first[0].token.clone();
        assert_eq!(first[0].ssid, "Home");
        assert_eq!(
            tokens.resolve(Surface::ControlCentre, &t1),
            Some(&listed[0].target)
        );
        // Another surface can't use it.
        assert_eq!(tokens.resolve(Surface::CommandBar, &t1), None);
        // A new list: the old token is gone, the new one differs.
        let second = tokens.issue(Surface::ControlCentre, listed.clone());
        let t2 = second[0].token.clone();
        assert_ne!(t1, t2);
        assert_eq!(tokens.resolve(Surface::ControlCentre, &t1), None);
        assert_eq!(
            tokens.resolve(Surface::ControlCentre, &t2),
            Some(&listed[0].target)
        );
        // Tokens don't say what they stand for.
        assert!(!t2.contains("AccessPoint") && !t2.contains("Home"));
        assert!(tokens.resolve(Surface::ControlCentre, "").is_none());
    }

    #[test]
    fn only_wifi_passwords_with_interaction_get_the_prompt() {
        let home = Some(&b"Home\x07-5G"[..]);
        assert_eq!(
            secret_ask(
                WIFI_SECURITY,
                ALLOW_INTERACTION,
                Some("wpa-psk"),
                home,
                None
            ),
            SecretAsk::Prompt {
                network: "Home-5G".into(),
                retry: false
            }
        );
        assert_eq!(
            secret_ask(
                WIFI_SECURITY,
                ALLOW_INTERACTION | REQUEST_NEW,
                Some("sae"),
                home,
                None
            ),
            SecretAsk::Prompt {
                network: "Home-5G".into(),
                retry: true
            }
        );
        // No interaction allowed: the shell holds no secrets to give.
        assert_eq!(
            secret_ask(WIFI_SECURITY, 0, Some("wpa-psk"), home, None),
            SecretAsk::NoSecrets
        );
        // Not a Wi-Fi password: enterprise, WEP, VPNs, 802.1X.
        for (setting, mgmt) in [
            (WIFI_SECURITY, Some("wpa-eap")),
            (WIFI_SECURITY, Some("none")),
            (WIFI_SECURITY, None),
            ("vpn", Some("wpa-psk")),
            ("802-1x", Some("wpa-psk")),
        ] {
            assert_eq!(
                secret_ask(setting, ALLOW_INTERACTION, mgmt, home, None),
                SecretAsk::NoSecrets,
                "{setting} {mgmt:?}"
            );
        }
    }

    #[test]
    fn the_prompt_names_the_network_plainly() {
        let ask = |ssid: Option<&[u8]>, id: Option<&str>| match secret_ask(
            WIFI_SECURITY,
            ALLOW_INTERACTION,
            Some("wpa-psk"),
            ssid,
            id,
        ) {
            SecretAsk::Prompt { network, .. } => network,
            SecretAsk::NoSecrets => panic!("no prompt"),
        };
        assert_eq!(ask(None, Some("Office\u{202e}")), "Office");
        assert_eq!(ask(Some(b"\x07"), Some("Saved")), "Saved");
        assert_eq!(ask(None, None), UNNAMED_NETWORK);
        assert_eq!(prompt_label("Home-5G"), "Password for Home-5G");
        assert_ne!(prompt_title(true), prompt_title(false));
    }

    fn key(path: &str) -> SecretKey {
        SecretKey {
            connection_path: path.into(),
            setting_name: WIFI_SECURITY.into(),
        }
    }

    #[test]
    fn one_prompt_at_a_time_in_order() {
        let mut q = SecretQueue::default();
        assert!(!q.is_showing());
        assert_eq!(q.push(key("/c/1"), 1), Some(1));
        assert!(q.is_showing());
        assert_eq!(q.push(key("/c/2"), 2), None);
        assert_eq!(q.push(key("/c/3"), 3), None);
        assert_eq!(q.done(), Some(2));
        assert_eq!(q.done(), Some(3));
        assert_eq!(q.done(), None);
        assert!(!q.is_showing());
        assert_eq!(q.push(key("/c/4"), 4), Some(4));
    }

    #[test]
    fn cancel_closes_the_prompt_or_takes_out_waiting_ones() {
        let mut q = SecretQueue::default();
        q.push(key("/c/1"), 1);
        q.push(key("/c/2"), 2);
        q.push(key("/c/3"), 3);
        q.push(key("/c/2"), 22);
        assert_eq!(q.cancel(&key("/c/1")), Cancelled::Showing);
        assert_eq!(q.cancel(&key("/c/2")), Cancelled::Waiting(vec![2, 22]));
        assert_eq!(q.cancel(&key("/c/9")), Cancelled::Nothing);
        let other_setting = SecretKey {
            connection_path: "/c/3".into(),
            setting_name: "vpn".into(),
        };
        assert_eq!(q.cancel(&other_setting), Cancelled::Nothing);
        assert_eq!(q.done(), Some(3));
        assert_eq!(q.done(), None);
    }

    #[test]
    fn work_or_school_networks_are_spotted() {
        // 802.1X alone (RSN: pair/group CCMP + KEY_MGMT_802_1X).
        assert!(is_enterprise(0, 0x200 | 0x88));
        assert!(is_enterprise(0x200, 0));
        // A shared password too: it can be joined that way.
        assert!(!is_enterprise(0, 0x200 | 0x100));
        assert!(!is_enterprise(0, 0x200 | 0x400));
        // WPA2 or WPA3 home networks, open networks.
        assert!(!is_enterprise(0, 0x188));
        assert!(!is_enterprise(0, 0x400));
        assert!(!is_enterprise(0, 0));
    }

    #[test]
    fn wifi_passwords_are_8_to_63_characters_or_64_hex() {
        assert!(!password_ok(""));
        assert!(!password_ok("1234567"));
        assert!(password_ok("12345678"));
        assert!(password_ok(&"a".repeat(63)));
        assert!(!password_ok(&"a".repeat(64).replace('a', "z")));
        assert!(password_ok(&"aF09".repeat(16)));
        assert!(!password_ok(&"a".repeat(65)));
        // Counted in characters, not bytes.
        assert!(password_ok("வைஃபைவைஃபை"));
        assert!(!password_ok("é".repeat(7).as_str()));
    }
}

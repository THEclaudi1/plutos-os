//! Windows Wi-Fi profiles (`netsh wlan export` XML) to NetworkManager connections.
//! The connection is added by the user through the system bus, limited to that
//! user (`connection.permissions = ["user:<name>:"]`). A password is used only if
//! the bundle carries one (the user ticked it on Windows) and is never logged.

use std::collections::BTreeMap;
use std::fmt;

#[derive(Clone, PartialEq, Eq)]
pub enum Val {
    Str(String),
    Bytes(Vec<u8>),
    Bool(bool),
    StrList(Vec<String>),
}

// Never print a value: it may be a key.
impl fmt::Debug for Val {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Val(..)")
    }
}

pub type Settings = BTreeMap<String, BTreeMap<String, Val>>;

#[derive(Debug, PartialEq, Eq)]
pub enum Skip {
    /// Needs a sign-in on a company or school network, which a bundle cannot carry.
    Enterprise,
    /// An old or unsupported security type.
    Unsupported(String),
    /// Key material present although the password was not ticked.
    UnexpectedKey,
    Damaged,
}

impl Skip {
    pub fn plain(&self) -> String {
        match self {
            Skip::Enterprise => {
                "needs a work or school sign-in, so it was not brought across".into()
            }
            Skip::Unsupported(s) => {
                format!("uses an old kind of security ({s}), so it was not brought across")
            }
            Skip::UnexpectedKey => "held a password that was not ticked, so it was left out".into(),
            Skip::Damaged => "could not be read".into(),
        }
    }
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// Text of the first `<tag>` at or after `from`.
fn tag_from<'a>(xml: &'a str, tag: &str, from: usize) -> Option<(&'a str, usize)> {
    let open = format!("<{tag}>");
    let a = xml[from..].find(&open)? + from + open.len();
    let b = xml[a..].find(&format!("</{tag}>"))? + a;
    Some((&xml[a..b], b))
}

fn tag<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    tag_from(xml, name, 0).map(|t| t.0)
}

fn from_hex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if s.is_empty() || !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

/// The settings for NetworkManager's `AddConnection`, or why the profile is skipped.
pub fn to_settings(
    xml: &str,
    has_password: bool,
    user: &str,
    uuid: &str,
) -> Result<Settings, Skip> {
    let name = unescape(tag(xml, "name").ok_or(Skip::Damaged)?);
    let ssid = match tag(xml, "SSID")
        .and_then(|s| tag(s, "hex"))
        .and_then(from_hex)
    {
        Some(b) => b,
        None => {
            let ssid_block = tag(xml, "SSID").unwrap_or(xml);
            unescape(tag(ssid_block, "name").unwrap_or(&name)).into_bytes()
        }
    };
    if ssid.is_empty() || ssid.len() > 32 {
        return Err(Skip::Damaged);
    }
    let auth = tag(xml, "authentication").unwrap_or("").trim().to_string();
    if tag(xml, "useOneX").is_some_and(|v| v.trim().eq_ignore_ascii_case("true")) {
        return Err(Skip::Enterprise);
    }
    let key = tag(xml, "keyMaterial")
        .map(|k| unescape(k.trim()))
        .filter(|k| !k.is_empty());
    if !has_password && key.is_some() {
        return Err(Skip::UnexpectedKey);
    }

    let mut s = Settings::new();
    let mut conn = BTreeMap::new();
    conn.insert("id".into(), Val::Str(name));
    conn.insert("type".into(), Val::Str("802-11-wireless".into()));
    conn.insert("uuid".into(), Val::Str(uuid.into()));
    conn.insert(
        "permissions".into(),
        Val::StrList(vec![format!("user:{user}:")]),
    );
    let manual =
        tag(xml, "connectionMode").is_some_and(|m| m.trim().eq_ignore_ascii_case("manual"));
    conn.insert("autoconnect".into(), Val::Bool(!manual));
    s.insert("connection".into(), conn);

    let mut wifi = BTreeMap::new();
    wifi.insert("ssid".into(), Val::Bytes(ssid));
    wifi.insert("mode".into(), Val::Str("infrastructure".into()));
    if tag(xml, "nonBroadcast").is_some_and(|v| v.trim().eq_ignore_ascii_case("true")) {
        wifi.insert("hidden".into(), Val::Bool(true));
    }
    s.insert("802-11-wireless".into(), wifi);

    let key_mgmt = match auth.as_str() {
        "open" => None,
        "WPA2PSK" | "WPAPSK" => Some("wpa-psk"),
        "WPA3SAE" => Some("sae"),
        "WPA" | "WPA2" | "WPA3" | "WPA3ENT" | "WPA3ENT192" => return Err(Skip::Enterprise),
        other => return Err(Skip::Unsupported(other.to_string())),
    };
    if let Some(km) = key_mgmt {
        let mut sec = BTreeMap::new();
        sec.insert("key-mgmt".into(), Val::Str(km.into()));
        if let Some(k) = key {
            sec.insert("psk".into(), Val::Str(k));
        }
        // With no stored key NetworkManager asks for it when first connecting.
        s.insert("802-11-wireless-security".into(), sec);
        s.get_mut("802-11-wireless").expect("just inserted").insert(
            "security".into(),
            Val::Str("802-11-wireless-security".into()),
        );
    }
    Ok(s)
}

/// A random version-4 UUID from the kernel.
pub fn new_uuid() -> std::io::Result<String> {
    use std::io::Read;
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: Vec<String> = b.iter().map(|x| format!("{x:02x}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        h[..4].concat(),
        h[4..6].concat(),
        h[6..8].concat(),
        h[8..10].concat(),
        h[10..].concat()
    ))
}

/// Adds one connection through `org.freedesktop.NetworkManager.Settings.AddConnection`
/// on the system bus, as the calling user.
pub fn add_connection(settings: &Settings) -> Result<(), String> {
    use std::collections::HashMap;
    use zbus::zvariant::{Array, Value};
    let conn =
        zbus::blocking::Connection::system().map_err(|e| format!("no network service: {e}"))?;
    let mut all: HashMap<String, HashMap<String, Value<'static>>> = HashMap::new();
    for (sect, kv) in settings {
        let mut m = HashMap::new();
        for (k, v) in kv {
            let val: Value<'static> = match v {
                Val::Str(s) => Value::from(s.clone()),
                Val::Bool(b) => Value::from(*b),
                Val::Bytes(b) => Value::Array(Array::from(b.clone())),
                Val::StrList(l) => Value::Array(Array::from(l.clone())),
            };
            m.insert(k.clone(), val);
        }
        all.insert(sect.clone(), m);
    }
    let proxy = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.NetworkManager",
        "/org/freedesktop/NetworkManager/Settings",
        "org.freedesktop.NetworkManager.Settings",
    )
    .map_err(|e| e.to_string())?;
    let _: zbus::zvariant::OwnedObjectPath = proxy
        .call("AddConnection", &(all,))
        .map_err(|e| e.to_string())?;
    Ok(())
}

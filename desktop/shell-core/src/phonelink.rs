//! The phone link as the desktop sees it: its local control socket (one JSON
//! line in, one out), the three small files that configure it, and the
//! menu bar's watch on who is connected. No GTK and no D-Bus here.
//!
//! - The control socket is `link.sock`, beside agentd's socket, 0600, made by
//!   `pikko-linkd`. A phone can never reach it.
//! - Phone control is off unless `~/.config/pikko/phone-control-on` exists.
//!   Settings makes and removes that file; the service stops by itself when it
//!   goes.
//! - The relay's address is `link-relay` and the phone page's address is
//!   `link-pwa`, both beside the switch. Neither has a default: until both are
//!   set, Settings says phone control isn't available yet. They are read as
//!   configuration, never as text to show or run.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

use crate::menubar::plain_text;

/// What is said when the service can't be reached (or answers nonsense).
pub const NOT_RUNNING: &str = "Phone control isn't running.";

/// A phone's name is cut to this many characters.
pub const MAX_PHONE_NAME: usize = 40;
/// The most phones named in the menu bar.
pub const MAX_CONNECTED: usize = 6;
/// The longest reply line read.
const MAX_LINE: u64 = 64 * 1024;
/// Starting a pairing waits for the relay for up to ten seconds.
const CALL_TIMEOUT: Duration = Duration::from_secs(15);
/// The longest address read from a file.
const MAX_ADDRESS: u64 = 512;

/// The link service's control socket.
#[derive(Debug, Clone)]
pub struct LinkClient {
    socket: PathBuf,
}

impl LinkClient {
    pub fn new(socket: impl AsRef<Path>) -> Self {
        LinkClient {
            socket: socket.as_ref().to_path_buf(),
        }
    }

    /// The control socket that goes with this agentd socket.
    pub fn beside(agentd_socket: &Path) -> Self {
        LinkClient::new(agentd_socket.with_file_name("link.sock"))
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// Sends one command and reads its answer. `Ok` is an answer with
    /// `"ok": true`; `Err` is the service's own words for a refusal, or
    /// [`NOT_RUNNING`].
    pub async fn call(&self, cmd: Value) -> Result<Value, String> {
        match tokio::time::timeout(CALL_TIMEOUT, self.exchange(cmd)).await {
            Ok(Ok(v)) => {
                if v["ok"] == true {
                    Ok(v)
                } else {
                    let why = plain_text(v["error"].as_str().unwrap_or(""), 200);
                    Err(if why.is_empty() {
                        NOT_RUNNING.to_string()
                    } else {
                        why
                    })
                }
            }
            _ => Err(NOT_RUNNING.to_string()),
        }
    }

    async fn exchange(&self, cmd: Value) -> io::Result<Value> {
        let mut s = UnixStream::connect(&self.socket).await?;
        let mut line = cmd.to_string();
        line.push('\n');
        s.write_all(line.as_bytes()).await?;
        let mut r = BufReader::new(s.take(MAX_LINE));
        let mut out = String::new();
        r.read_line(&mut out).await?;
        serde_json::from_str(out.trim()).map_err(|_| io::Error::other("not json"))
    }
}

/// `~/.config/pikko`, the way the link service finds it.
pub fn config_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()) {
        return PathBuf::from(d).join("pikko");
    }
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".config")
        .join("pikko")
}

/// The switch and the two addresses.
#[derive(Debug, Clone)]
pub struct PhoneConfig {
    dir: PathBuf,
}

impl PhoneConfig {
    pub fn new(dir: impl AsRef<Path>) -> Self {
        PhoneConfig {
            dir: dir.as_ref().to_path_buf(),
        }
    }

    pub fn from_env() -> Self {
        PhoneConfig::new(config_dir())
    }

    pub fn switch_file(&self) -> PathBuf {
        self.dir.join("phone-control-on")
    }

    pub fn is_on(&self) -> bool {
        self.switch_file().exists()
    }

    /// Makes or removes the switch file. Doing either twice is fine.
    pub fn set_on(&self, on: bool) -> io::Result<()> {
        if on {
            std::fs::create_dir_all(&self.dir)?;
            std::fs::write(self.switch_file(), b"")
        } else {
            match std::fs::remove_file(self.switch_file()) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            }
        }
    }

    /// The relay's address (`wss://...`), if one is set and looks right.
    pub fn relay(&self) -> Option<String> {
        self.address(
            "link-relay",
            &["wss://"],
            &["ws://localhost", "ws://127.0.0.1"],
        )
    }

    /// The phone page's address (`https://...`), if one is set and looks right.
    pub fn pwa(&self) -> Option<String> {
        self.address(
            "link-pwa",
            &["https://"],
            &["http://localhost", "http://127.0.0.1"],
        )
    }

    /// Phone control can be offered only when both addresses are set.
    pub fn available(&self) -> bool {
        self.relay().is_some() && self.pwa().is_some()
    }

    fn address(&self, file: &str, schemes: &[&str], loopback: &[&str]) -> Option<String> {
        let f = std::fs::File::open(self.dir.join(file)).ok()?;
        let mut text = String::new();
        io::Read::read_to_string(&mut io::Read::take(f, MAX_ADDRESS), &mut text).ok()?;
        let a = text.trim();
        let ok_scheme = schemes.iter().any(|s| a.starts_with(s))
            || loopback.iter().any(|s| {
                a.strip_prefix(s)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/']))
            });
        let host_part = a.split_once("://").map_or("", |(_, h)| h);
        let clean = !host_part.is_empty()
            && !a.contains(['#', '?'])
            && !a.chars().any(|c| c.is_whitespace() || c.is_control());
        (ok_scheme && clean).then(|| a.to_string())
    }
}

/// The link the QR holds: the phone page, then `#` and the link service's
/// fragment (which holds the one-time secret and never reaches a server).
pub fn qr_link(pwa: &str, fragment: &str) -> String {
    format!("{}/#{fragment}", pwa.trim_end_matches('/'))
}

/// The phones connected now, from a `status` or `phones` answer: plain text,
/// not empty, at most [`MAX_CONNECTED`].
pub fn connected_from(reply: &Value) -> Vec<String> {
    reply["connected"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(|n| plain_text(n, MAX_PHONE_NAME))
                .filter(|n| !n.trim().is_empty())
                .take(MAX_CONNECTED)
                .collect()
        })
        .unwrap_or_default()
}

/// Remembers who was connected, so the menu bar hears only about changes.
#[derive(Debug, Default)]
pub struct PhoneWatch {
    last: Vec<String>,
}

impl PhoneWatch {
    pub fn new() -> Self {
        PhoneWatch::default()
    }

    /// `Some(now)` when who is connected is not what it was.
    pub fn update(&mut self, now: Vec<String>) -> Option<Vec<String>> {
        if now == self.last {
            return None;
        }
        self.last = now.clone();
        Some(now)
    }
}

/// The QR for `link` as rows of `0` (light) and `1` (dark), one character per
/// square and no quiet zone (the page adds that). `None` when it cannot fit.
pub fn qr_rows(link: &str) -> Option<Vec<String>> {
    use qrcode::{Color, EcLevel, QrCode};
    let code = QrCode::with_error_correction_level(link.as_bytes(), EcLevel::M).ok()?;
    let w = code.width();
    Some(
        code.to_colors()
            .chunks(w)
            .map(|row| {
                row.iter()
                    .map(|c| if *c == Color::Dark { '1' } else { '0' })
                    .collect()
            })
            .collect(),
    )
}

//! Settings' Printers & scanners page.
//!
//! Rules this module keeps:
//! - Only fixed programs with fixed argument lists run (`lpstat`, `lpadmin`,
//!   `ipptool`, `ippfind`, `scanimage`), unprivileged, as the signed-in user.
//!   `lpadmin` works through the user's `lpadmin` group. `lpinfo` is never
//!   used: CUPS lets only administrators list devices, so discovery is
//!   `ippfind`.
//! - A page names a printer only by a queue name from the latest list (a
//!   plain one: letters, digits, `_`, `-`), and a found printer or a scanner
//!   only by a host-issued token from the latest discovery or list. No call
//!   carries an address, a path or a device name.
//! - Only `ipp:` and `ipps:` addresses are added, with the fixed `everywhere`
//!   driver, under a queue name this module makes (never an existing one).
//! - A scan is one page, saved as a new file in Documents (never over
//!   another); a failure shows plain words, never the tool's output.
//! - Names the devices give are cleaned before they get to the page.

#![allow(deprecated)] // gio signal_subscribe: the replacement needs a newer gio than the rig pins

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::Write;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gio::glib;
use gio::prelude::*;
use pikko_app_bridge::token::TokenTable;
use pikko_app_bridge::{
    FoundPrinterView, InkView, PrintDiscoverReply, PrintListReply, PrinterStateView, PrinterView,
    ScanDoneReply, ScanListReply, ScannerView,
};
use pikko_syscore::printers::{
    FoundPrinter, PrinterState, is_low, lpadmin_args_default_a4, lpadmin_args_everywhere,
    parse_ink, parse_ippfind, parse_lpstat,
};
use pikko_syscore::scanpdf::jpeg_to_pdf;
use pikko_syscore::text::clean_label;
use serde_json::Value;

const FAILED: &str = "I couldn't do that. Try again.";
const ADD_REFUSED: &str = "This computer didn't let me add the printer. Ask Plutos to help.";
const CHANGE_REFUSED: &str = "This computer didn't let me change that printer. Ask Plutos to help.";
const NOT_LISTED: &str = "I don't see that printer any more. Look again.";
const NO_SCANNER: &str = "I don't see that scanner any more. Look again.";
const SCAN_FAILED: &str = "The scan didn't work. Check the scanner and try again.";
const SCAN_BAD: &str = "The scanner sent a picture I can't use.";
const SCAN_BUSY: &str = "A scan is already going.";
const NOT_SAVED: &str = "I couldn't save the scan.";

/// Names shown for devices and queues, in characters.
const NAME_MAX: usize = 60;
/// The most printers whose ink is looked up.
const MAX_INK_LOOKUPS: usize = 10;
/// The most a scan's picture may be, in bytes.
const MAX_SCAN_BYTES: usize = 200 * 1024 * 1024;
/// The most a scan's picture may measure, in pixels on a side.
const MAX_SCAN_SIDE: u32 = 20_000;
/// The scan's resolution in dots per inch (also the PDF's).
const SCAN_DPI: u32 = 300;

const QUICK: Duration = Duration::from_secs(5);
const DISCOVER: Duration = Duration::from_secs(10);
const SCANNERS: Duration = Duration::from_secs(20);
const ADDING: Duration = Duration::from_secs(60);
const SCANNING: Duration = Duration::from_secs(180);

/// How long the scan's "Open" button stays live.
const OPEN_LIVE_SECS: u32 = 900;

fn program(name: &str) -> PathBuf {
    #[cfg(feature = "test-hooks")]
    if let Some(dir) = std::env::var_os("PIKKO_TEST_PRINT_BIN").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir).join(name);
    }
    PathBuf::from("/usr/bin").join(name)
}

fn blame(name: &str, e: impl std::fmt::Display) {
    // For whoever debugs it; never shown, never the tool's output.
    glib::g_debug!("pikko-settings", "{name}: {e}");
}

struct Done {
    ok: bool,
    out: Vec<u8>,
}

/// Runs `name` with `args`. `None` when it could not start or took too long.
async fn run(name: &str, args: &[&str], limit: Duration) -> Option<Done> {
    let path = program(name);
    let mut argv: Vec<&OsStr> = vec![path.as_os_str()];
    argv.extend(args.iter().map(OsStr::new));
    let proc = gio::Subprocess::newv(
        &argv,
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
    )
    .map_err(|e| blame(name, e))
    .ok()?;
    match glib::future_with_timeout(limit, proc.communicate_future(None::<&glib::Bytes>)).await {
        Ok(Ok((out, _))) => Some(Done {
            ok: proc.is_successful(),
            out: out.map(|b| b.to_vec()).unwrap_or_default(),
        }),
        Ok(Err(e)) => {
            blame(name, e);
            None
        }
        Err(_) => {
            blame(name, "took too long");
            proc.force_exit();
            None
        }
    }
}

fn text(d: &Done) -> String {
    String::from_utf8_lossy(&d.out).into_owned()
}

/// Whether a queue name is one the page may act on: what CUPS makes of
/// ordinary names, short enough to survive cleaning untouched.
pub fn plain_queue_name(name: &str) -> bool {
    (1..=NAME_MAX).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && !name.starts_with('-')
}

/// The queue name for a printer found as `display`: its letters and digits,
/// other runs turned into one `_`, at most 40 long, and never one of
/// `existing` (CUPS ignores case, so neither does this).
pub fn generated_queue_name(display: &str, existing: &[String]) -> String {
    let mut base = String::new();
    for c in display.chars() {
        if c.is_ascii_alphanumeric() {
            base.push(c);
        } else if !base.ends_with('_') {
            base.push('_');
        }
    }
    let mut base: String = base.trim_matches('_').chars().take(40).collect();
    let base_t = base.trim_end_matches('_').len();
    base.truncate(base_t);
    if base.is_empty() {
        base = "Printer".to_owned();
    }
    let taken = |n: &str| existing.iter().any(|e| e.eq_ignore_ascii_case(n));
    if !taken(&base) {
        return base;
    }
    (2u32..)
        .map(|i| format!("{base}_{i}"))
        .find(|n| !taken(n))
        .unwrap_or_else(|| "Printer".to_owned())
}

/// `scanimage -L`: a line `device `name' is a Vendor Model ...` for each
/// scanner (older and newer SANE differ in the opening quote). The device
/// name is kept only when it could not be taken for an option.
pub fn parse_scan_list(out: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for line in out.lines() {
        let Some(rest) = line.trim().strip_prefix("device ") else {
            continue;
        };
        let Some(rest) = rest.strip_prefix('`').or_else(|| rest.strip_prefix('\'')) else {
            continue;
        };
        let Some((device, tail)) = rest.split_once('\'') else {
            continue;
        };
        if device.is_empty()
            || device.len() > 255
            || device.starts_with('-')
            || device.chars().any(char::is_control)
        {
            continue;
        }
        let label = tail.trim().strip_prefix("is a ").unwrap_or(tail.trim());
        let label = clean_label(label, NAME_MAX);
        let label = if label.trim().is_empty() {
            clean_label(device, NAME_MAX)
        } else {
            label
        };
        found.push((device.to_owned(), label));
        if found.len() == 20 {
            break;
        }
    }
    found
}

/// The picture's width, height and colour components, from its first frame
/// header. `None` for anything that isn't a JPEG with one.
pub fn jpeg_info(b: &[u8]) -> Option<(u32, u32, u8)> {
    if !b.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut i = 2;
    loop {
        while *b.get(i)? == 0xFF && *b.get(i + 1)? == 0xFF {
            i += 1;
        }
        if *b.get(i)? != 0xFF {
            return None;
        }
        let marker = *b.get(i + 1)?;
        i += 2;
        match marker {
            0x01 | 0xD0..=0xD8 => continue,
            0xD9 | 0xDA => return None,
            _ => {}
        }
        let len = u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]) as usize;
        if len < 2 {
            return None;
        }
        if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let h = u16::from_be_bytes([*b.get(i + 3)?, *b.get(i + 4)?]) as u32;
            let w = u16::from_be_bytes([*b.get(i + 5)?, *b.get(i + 6)?]) as u32;
            let comps = *b.get(i + 7)?;
            return Some((w, h, comps));
        }
        i += len;
    }
}

pub struct Print {
    /// The plain queue names of the latest list.
    queues: RefCell<Vec<String>>,
    /// Printers of the latest discovery: (address, name).
    found: RefCell<TokenTable<(String, String)>>,
    /// Scanners of the latest list: device name.
    scanners: RefCell<TokenTable<String>>,
    scanning: Cell<bool>,
}

impl Print {
    pub fn new() -> Print {
        Print {
            queues: RefCell::new(Vec::new()),
            found: RefCell::new(TokenTable::new()),
            scanners: RefCell::new(TokenTable::new()),
            scanning: Cell::new(false),
        }
    }

    fn reply(r: &PrintListReply) -> Result<Value, String> {
        serde_json::to_value(r).map_err(|_| FAILED.to_owned())
    }

    /// `PrintList`. The service not running (or not there) is an answer, not
    /// an error: the page says printing isn't set up.
    pub async fn list(&self) -> Result<Value, String> {
        self.queues.borrow_mut().clear();
        let up = match run("lpstat", &["-r"], QUICK).await {
            Some(d) => text(&d).contains("scheduler is running"),
            None => false,
        };
        if !up {
            return Self::reply(&PrintListReply {
                available: false,
                printers: Vec::new(),
            });
        }
        // With no printer at all `lpstat -p` exits non-zero and prints
        // nothing useful: that is an empty list, not a failure.
        let p = run("lpstat", &["-p"], QUICK).await.map(|d| text(&d));
        let d = run("lpstat", &["-d"], QUICK).await.map(|d| text(&d));
        let printers = parse_lpstat(
            p.as_deref().unwrap_or_default(),
            d.as_deref().unwrap_or_default(),
        );
        let mut views = Vec::new();
        let mut queues = Vec::new();
        for (n, pr) in printers.into_iter().enumerate() {
            let actionable = plain_queue_name(&pr.name);
            let ink = if actionable && n < MAX_INK_LOOKUPS {
                self.ink(&pr.name).await
            } else {
                Vec::new()
            };
            if actionable {
                queues.push(pr.name.clone());
            }
            views.push(PrinterView {
                name: pr.name,
                state: match pr.state {
                    PrinterState::Idle => PrinterStateView::Idle,
                    PrinterState::Printing => PrinterStateView::Printing,
                    PrinterState::Offline => PrinterStateView::Offline,
                    PrinterState::Disabled => PrinterStateView::Disabled,
                },
                is_default: pr.is_default,
                actionable,
                ink,
            });
        }
        *self.queues.borrow_mut() = queues;
        Self::reply(&PrintListReply {
            available: true,
            printers: views,
        })
    }

    async fn ink(&self, name: &str) -> Vec<InkView> {
        let uri = format!("ipp://localhost/printers/{name}");
        // `-v` makes ipptool print the attributes the parser reads.
        let Some(d) = run(
            "ipptool",
            &["-t", "-v", "-T", "5", &uri, "get-printer-attributes.test"],
            QUICK * 2,
        )
        .await
        else {
            return Vec::new();
        };
        parse_ink(&text(&d))
            .into_iter()
            .map(|i| InkView {
                low: is_low(&i),
                name: i.name,
                percent: i.percent,
            })
            .collect()
    }

    fn listed(&self, name: &str) -> Result<(), String> {
        if plain_queue_name(name) && self.queues.borrow().iter().any(|q| q == name) {
            Ok(())
        } else {
            Err(NOT_LISTED.to_owned())
        }
    }

    /// `PrintSetDefault`: `lpadmin -d <name>`.
    pub async fn set_default(&self, name: &str) -> Result<Value, String> {
        self.listed(name)?;
        self.lpadmin(&["-d", name], QUICK * 2, CHANGE_REFUSED)
            .await?;
        self.list().await
    }

    /// `PrintSetA4`.
    pub async fn set_a4(&self, name: &str) -> Result<Value, String> {
        self.listed(name)?;
        let args = lpadmin_args_default_a4(name).map_err(|_| NOT_LISTED.to_owned())?;
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        self.lpadmin(&args, QUICK * 2, CHANGE_REFUSED).await?;
        self.list().await
    }

    /// `PrintRemove`: `lpadmin -x <name>`.
    pub async fn remove(&self, name: &str) -> Result<Value, String> {
        self.listed(name)?;
        self.lpadmin(&["-x", name], QUICK * 2, CHANGE_REFUSED)
            .await?;
        self.list().await
    }

    async fn lpadmin(&self, args: &[&str], limit: Duration, refused: &str) -> Result<(), String> {
        match run("lpadmin", args, limit).await {
            Some(d) if d.ok => Ok(()),
            // Not in the `lpadmin` group, or CUPS said no: plain words only.
            _ => Err(refused.to_owned()),
        }
    }

    /// `PrintDiscover`: `ippfind`, which anyone may run.
    pub async fn discover(&self) -> Result<Value, String> {
        *self.found.borrow_mut() = TokenTable::new();
        let found = match run(
            "ippfind",
            &[
                "-T",
                "5",
                "_ipp._tcp",
                "_ipps._tcp",
                "--print-name",
                "--print",
            ],
            DISCOVER,
        )
        .await
        {
            Some(d) => parse_ippfind(&text(&d)),
            None => Vec::new(),
        };
        // One row per printer: it is advertised as both ipp and ipps, and
        // the encrypted address is the one kept.
        let mut by_name: Vec<FoundPrinter> = Vec::new();
        for f in found {
            match by_name.iter_mut().find(|e| e.name == f.name) {
                Some(e) => {
                    if f.uri.starts_with("ipps://") && !e.uri.starts_with("ipps://") {
                        *e = f;
                    }
                }
                None => by_name.push(f),
            }
        }
        let mut table = self.found.borrow_mut();
        let found = by_name
            .into_iter()
            .map(|f| FoundPrinterView {
                token: table.issue((f.uri, f.name.clone())),
                name: f.name,
            })
            .collect();
        serde_json::to_value(PrintDiscoverReply { found }).map_err(|_| FAILED.to_owned())
    }

    /// `PrintAdd`: `lpadmin -p <made name> -E -v <address> -m everywhere`.
    pub async fn add(&self, token: &str) -> Result<Value, String> {
        let (uri, name) = self
            .found
            .borrow()
            .get(token)
            .cloned()
            .ok_or_else(|| NOT_LISTED.to_owned())?;
        // Looked at again now, so a name made here never lands on a queue
        // that exists.
        let existing: Vec<String> = match run("lpstat", &["-p"], QUICK).await {
            Some(d) => parse_lpstat(&text(&d), "")
                .into_iter()
                .map(|p| p.name)
                .collect(),
            None => Vec::new(),
        };
        let queue = generated_queue_name(&name, &existing);
        let args = lpadmin_args_everywhere(&queue, &uri).map_err(|_| ADD_REFUSED.to_owned())?;
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        self.lpadmin(&args, ADDING, ADD_REFUSED).await?;
        self.list().await
    }

    /// `ScanList`: `scanimage -L`.
    pub async fn scan_list(&self) -> Result<Value, String> {
        *self.scanners.borrow_mut() = TokenTable::new();
        let found = match run("scanimage", &["-L"], SCANNERS).await {
            Some(d) => parse_scan_list(&text(&d)),
            None => Vec::new(),
        };
        let mut table = self.scanners.borrow_mut();
        let scanners = found
            .into_iter()
            .map(|(device, name)| ScannerView {
                token: table.issue(device),
                name,
            })
            .collect();
        serde_json::to_value(ScanListReply { scanners }).map_err(|_| FAILED.to_owned())
    }

    /// `ScanToPdf`: one page, `scanimage -d <device> --format=jpeg
    /// --resolution 300`, wrapped as a PDF in `~/Documents`.
    pub async fn scan_to_pdf(&self, token: &str) -> Result<Value, String> {
        let device = self
            .scanners
            .borrow()
            .get(token)
            .cloned()
            .ok_or_else(|| NO_SCANNER.to_owned())?;
        if self.scanning.replace(true) {
            return Err(SCAN_BUSY.to_owned());
        }
        let r = self.scan_inner(&device).await;
        self.scanning.set(false);
        r
    }

    async fn scan_inner(&self, device: &str) -> Result<Value, String> {
        let res = SCAN_DPI.to_string();
        let done = run(
            "scanimage",
            &["-d", device, "--format=jpeg", "--resolution", &res],
            SCANNING,
        )
        .await
        .filter(|d| d.ok && !d.out.is_empty() && d.out.len() <= MAX_SCAN_BYTES)
        .ok_or_else(|| SCAN_FAILED.to_owned())?;
        let (w, h, comps) = jpeg_info(&done.out).ok_or_else(|| SCAN_BAD.to_owned())?;
        // The PDF writer describes colour pictures.
        if comps != 3 || w == 0 || h == 0 || w > MAX_SCAN_SIDE || h > MAX_SCAN_SIDE {
            return Err(SCAN_BAD.to_owned());
        }
        let pdf = jpeg_to_pdf(&done.out, w, h, SCAN_DPI);
        drop(done);
        let (path, name) = save_new(&pdf)?;
        glib::spawn_future_local(notify_saved(path, name.clone()));
        serde_json::to_value(ScanDoneReply { name }).map_err(|_| FAILED.to_owned())
    }
}

impl Default for Print {
    fn default() -> Self {
        Self::new()
    }
}

fn documents_dir() -> Option<PathBuf> {
    glib::user_special_dir(glib::UserDirectory::Documents)
        .or_else(|| Some(glib::home_dir().join("Documents")))
}

/// Writes `pdf` as `Scan <date time>.pdf` in Documents, as a file that did
/// not exist (a second one gets ` (2)`), readable by its owner only.
fn save_new(pdf: &[u8]) -> Result<(PathBuf, String), String> {
    use std::os::unix::fs::OpenOptionsExt;
    let dir = documents_dir().ok_or_else(|| NOT_SAVED.to_owned())?;
    std::fs::create_dir_all(&dir).map_err(|_| NOT_SAVED.to_owned())?;
    let stamp = glib::DateTime::now_local()
        .ok()
        .and_then(|t| t.format("%Y-%m-%d %H.%M.%S").ok())
        .map(|s| s.to_string())
        .ok_or_else(|| NOT_SAVED.to_owned())?;
    for n in 1..=99u32 {
        let name = if n == 1 {
            format!("Scan {stamp}.pdf")
        } else {
            format!("Scan {stamp} ({n}).pdf")
        };
        let path = dir.join(&name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(mut f) => {
                return match f.write_all(pdf).and_then(|_| f.sync_all()) {
                    Ok(()) => Ok((path, name)),
                    Err(_) => {
                        let _ = std::fs::remove_file(&path);
                        Err(NOT_SAVED.to_owned())
                    }
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(NOT_SAVED.to_owned()),
        }
    }
    Err(NOT_SAVED.to_owned())
}

/// Tells the person the scan is saved, with an Open button that opens the
/// file in its usual app. Best effort: a missing notification service leaves
/// the page's own "Saved" line.
async fn notify_saved(path: PathBuf, name: String) {
    const DEST: &str = "org.freedesktop.Notifications";
    const OBJ: &str = "/org/freedesktop/Notifications";
    let Ok(conn) = gio::bus_get_future(gio::BusType::Session).await else {
        return;
    };
    let id = Rc::new(Cell::new(0u32));
    let subs: Rc<RefCell<Vec<gio::SignalSubscriptionId>>> = Rc::new(RefCell::new(Vec::new()));
    let uri = gio::File::for_path(&path).uri().to_string();
    {
        let (id, subs, uri) = (id.clone(), subs.clone(), uri.clone());
        let s = conn.signal_subscribe(
            None,
            Some(DEST),
            Some("ActionInvoked"),
            Some(OBJ),
            None,
            gio::DBusSignalFlags::NONE,
            move |_, _, _, _, _, params| {
                let Some((nid, key)) = params.get::<(u32, String)>() else {
                    return;
                };
                if nid == id.get() && nid != 0 && key == "open" {
                    let uri = uri.clone();
                    glib::spawn_future_local(async move {
                        let _ = gio::AppInfo::launch_default_for_uri_future(
                            &uri,
                            None::<&gio::AppLaunchContext>,
                        )
                        .await;
                    });
                }
            },
        );
        subs.borrow_mut().push(s);
    }
    {
        let (id, subs) = (id.clone(), subs.clone());
        let subs_cb = subs.clone();
        let s = conn.signal_subscribe(
            None,
            Some(DEST),
            Some("NotificationClosed"),
            Some(OBJ),
            None,
            gio::DBusSignalFlags::NONE,
            move |c, _, _, _, _, params| {
                if params
                    .get::<(u32, u32)>()
                    .is_some_and(|(nid, _)| nid == id.get() && nid != 0)
                {
                    for s in subs_cb.borrow_mut().drain(..) {
                        c.signal_unsubscribe(s);
                    }
                }
            },
        );
        subs.borrow_mut().push(s);
    }
    let params = (
        "Plutos Settings",
        0u32,
        "",
        "Scan saved",
        name.as_str(),
        vec!["open", "Open"],
        HashMap::<String, glib::Variant>::new(),
        -1i32,
    )
        .to_variant();
    let sent = conn
        .call_future(
            Some(DEST),
            OBJ,
            DEST,
            "Notify",
            Some(&params),
            None,
            gio::DBusCallFlags::NONE,
            5000,
        )
        .await;
    match sent.ok().and_then(|r| r.get::<(u32,)>()) {
        Some((n,)) => id.set(n),
        None => {
            for s in subs.borrow_mut().drain(..) {
                conn.signal_unsubscribe(s);
            }
            return;
        }
    }
    glib::timeout_future_seconds(OPEN_LIVE_SECS).await;
    for s in subs.borrow_mut().drain(..) {
        conn.signal_unsubscribe(s);
    }
}

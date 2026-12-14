//! The Bluetooth page's backend, over BlueZ on the system bus: the adapter's
//! power, discovery (30 seconds at most), nearby and paired devices, and
//! Pair, Trust, Connect, Disconnect and Remove.
//!
//! Pairing needs an agent. While the page is in use this backend exports
//! `org.bluez.Agent1` (capability `KeyboardDisplay`, the one that gives Secure
//! Simple Pairing its "does this code match?" check) and registers it as the
//! default agent. Only bluetoothd, the owner of `org.bluez`, may call it; the
//! other callers get `Rejected`. Each request becomes a prompt the page shows
//! as a `bt_prompt` event and answers with `BtAnswer`:
//!
//! - `RequestConfirmation` shows the 6 digit code and asks if it matches;
//! - `DisplayPasskey` and `DisplayPinCode` show the code or PIN to type on the
//!   device, until pairing ends;
//! - `RequestPinCode` and `RequestPasskey` ask for the PIN or code to be typed;
//! - `RequestAuthorization` and `AuthorizeService` ask yes or no.
//!
//! Without an answer the request is rejected. A prompt BlueZ withdraws
//! (`Cancel`, its own timeout) closes at once. Devices are named to the page by
//! tokens valid for the latest list only; no address crosses the bridge.
//! Errors are plain words; what BlueZ said goes to the log.
//!
//! The agent lives while Settings runs. A phone that starts pairing while
//! Settings is closed finds no agent here (the shell has none yet).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use async_channel::{Receiver, Sender};
use gio::glib;
use pikko_app_bridge::token::TokenTable;
use pikko_app_bridge::{
    BtDeviceView, BtKind, BtListReply, BtPromptKind, BtPromptView, SettingsEvent,
};
use pikko_syscore::text::clean_label;
use serde_json::Value;
use zbus::message::Header;
use zbus::names::BusName;
use zbus::proxy::CacheProperties;
use zbus::{Connection, DBusError, OwnedObjectPath, OwnedVariant, Proxy};

use super::EventSink;

const BLUEZ: &str = "org.bluez";
const I_ADAPTER: &str = "org.bluez.Adapter1";
const I_DEVICE: &str = "org.bluez.Device1";
const I_BATTERY: &str = "org.bluez.Battery1";
const I_AGENT_MANAGER: &str = "org.bluez.AgentManager1";
const AGENT_PATH: &str = "/org/pikkoos/settings/bluetooth/agent";
/// Discovery stops by itself after this many seconds.
pub const SCAN_SECONDS: u32 = 30;
/// A device name is cut to this many characters.
const NAME_MAX: usize = 40;

const NO_BLUEZ: &str = "I can't reach Bluetooth on this computer.";
const NO_ADAPTER: &str = "This computer has no Bluetooth.";
const FAILED: &str = "That didn't work. Try again.";
const GONE: &str = "That device isn't in the list any more. Look again.";
const BAD_CODE: &str = "That code isn't right. Check it on the device.";

type Props = HashMap<String, OwnedVariant>;
type Managed = HashMap<OwnedObjectPath, HashMap<String, Props>>;

fn blame(what: &str, e: impl std::fmt::Display) -> String {
    glib::g_debug!("pikko-settings", "BlueZ {what}: {e}");
    FAILED.to_owned()
}

fn no_bluez(e: impl std::fmt::Display) -> String {
    glib::g_debug!("pikko-settings", "BlueZ: {e}");
    NO_BLUEZ.to_owned()
}

/// A property of an interface, as `T`.
fn prop<T: TryFrom<OwnedVariant>>(props: &Props, key: &str) -> Option<T> {
    props
        .get(key)?
        .try_clone()
        .ok()
        .and_then(|v| T::try_from(v).ok())
}

/// What a device is, from BlueZ's `Icon` and its Bluetooth class of device.
pub fn kind_of(icon: &str, class: u32) -> BtKind {
    match icon {
        "audio-headset" | "audio-headphones" => return BtKind::Headphones,
        "audio-card" | "audio-speakers" => return BtKind::Speaker,
        "input-keyboard" => return BtKind::Keyboard,
        "input-mouse" | "input-tablet" => return BtKind::Mouse,
        "input-gaming" => return BtKind::Gamepad,
        "phone" => return BtKind::Phone,
        "computer" => return BtKind::Computer,
        "watch" => return BtKind::Watch,
        _ => {}
    }
    let major = (class >> 8) & 0x1f;
    let minor = (class >> 2) & 0x3f;
    match major {
        1 => BtKind::Computer,
        2 => BtKind::Phone,
        4 => match minor {
            1 | 2 | 6 => BtKind::Headphones,
            _ => BtKind::Speaker,
        },
        5 if class & 0x40 != 0 => BtKind::Keyboard,
        5 if class & 0x80 != 0 => BtKind::Mouse,
        5 if minor & 0x0f == 2 || minor & 0x0f == 1 => BtKind::Gamepad,
        7 => BtKind::Watch,
        _ => BtKind::Other,
    }
}

/// Plain words for how BlueZ said pairing or connecting failed.
fn words(e: &zbus::Error) -> String {
    let name = match e {
        zbus::Error::MethodError(name, _, _) => name.as_str().to_owned(),
        other => return blame("call", other),
    };
    glib::g_debug!("pikko-settings", "BlueZ error {name}");
    match name.as_str() {
        "org.bluez.Error.AuthenticationCanceled" => "Pairing was cancelled.".into(),
        "org.bluez.Error.AuthenticationRejected" => "The device turned pairing down.".into(),
        "org.bluez.Error.AuthenticationFailed" => {
            "Pairing failed. The code or PIN may not have matched.".into()
        }
        "org.bluez.Error.AuthenticationTimeout" => "Pairing took too long. Try again.".into(),
        "org.bluez.Error.ConnectionAttemptFailed" | "org.bluez.Error.Failed" => {
            "I couldn't reach that device. Is it on and close by?".into()
        }
        "org.bluez.Error.AlreadyExists" => "That device is already paired.".into(),
        "org.bluez.Error.InProgress" => "Something is already in progress. Wait a moment.".into(),
        "org.bluez.Error.NotReady" => "Bluetooth is not ready. Is it turned on?".into(),
        "org.bluez.Error.NotAvailable" | "org.bluez.Error.NotSupported" => {
            "That device can't do that.".into()
        }
        _ => FAILED.to_owned(),
    }
}

/// BlueZ's agent errors.
#[derive(DBusError, Debug)]
#[zbus(prefix = "org.bluez.Error")]
enum AgentError {
    #[zbus(error)]
    ZBus(zbus::Error),
    Rejected(String),
    Canceled(String),
}

/// The person's answer to a prompt. No `Debug`: a PIN may be in it.
enum Answer {
    Yes,
    No,
    Code(String),
}

/// A request from the agent (zbus's thread) to the page's side (GLib's loop).
enum ToUi {
    Ask {
        kind: BtPromptKind,
        device: String,
        code: Option<String>,
        /// `None` for a prompt that only shows a code.
        reply: Option<Sender<Answer>>,
    },
    /// BlueZ withdrew what it asked.
    Cancel,
}

struct Agent {
    asks: Sender<ToUi>,
}

impl Agent {
    async fn ask(
        &self,
        kind: BtPromptKind,
        device: &OwnedObjectPath,
        code: Option<String>,
        wait: bool,
    ) -> Result<Answer, AgentError> {
        let canceled = || AgentError::Canceled("Pairing was cancelled.".into());
        let (tx, rx) = async_channel::bounded(1);
        self.asks
            .send(ToUi::Ask {
                kind,
                device: device.as_str().to_owned(),
                code,
                reply: wait.then_some(tx),
            })
            .await
            .map_err(|_| canceled())?;
        if !wait {
            return Ok(Answer::Yes);
        }
        rx.recv().await.map_err(|_| canceled())
    }
}

/// Only bluetoothd, the owner of `org.bluez`, may ask.
async fn from_bluez(header: &Header<'_>, conn: &Connection) -> Result<(), AgentError> {
    let denied = || AgentError::Rejected("Only bluetoothd may ask.".into());
    let sender = header.sender().ok_or_else(denied)?;
    let bus = zbus::fdo::DBusProxy::new(conn).await?;
    let owner = bus
        .get_name_owner(BusName::try_from(BLUEZ)?)
        .await
        .map_err(|_| denied())?;
    if owner.as_str() == sender.as_str() {
        Ok(())
    } else {
        Err(denied())
    }
}

#[zbus::interface(name = "org.bluez.Agent1")]
impl Agent {
    async fn release(&self) {}

    async fn request_pin_code(
        &self,
        device: OwnedObjectPath,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<String, AgentError> {
        from_bluez(&header, conn).await?;
        match self.ask(BtPromptKind::AskPin, &device, None, true).await? {
            Answer::Code(pin) => Ok(pin),
            _ => Err(AgentError::Rejected("Rejected.".into())),
        }
    }

    async fn display_pin_code(
        &self,
        device: OwnedObjectPath,
        pincode: String,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<(), AgentError> {
        from_bluez(&header, conn).await?;
        self.ask(BtPromptKind::ShowPin, &device, Some(pincode), false)
            .await
            .map(drop)
    }

    async fn request_passkey(
        &self,
        device: OwnedObjectPath,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<u32, AgentError> {
        from_bluez(&header, conn).await?;
        match self.ask(BtPromptKind::AskCode, &device, None, true).await? {
            Answer::Code(c) => c
                .parse::<u32>()
                .ok()
                .filter(|n| *n <= 999_999)
                .ok_or_else(|| AgentError::Rejected("Rejected.".into())),
            _ => Err(AgentError::Rejected("Rejected.".into())),
        }
    }

    async fn display_passkey(
        &self,
        device: OwnedObjectPath,
        passkey: u32,
        entered: u16,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<(), AgentError> {
        from_bluez(&header, conn).await?;
        // BlueZ repeats this as digits are typed; the code is shown once.
        if entered > 0 {
            return Ok(());
        }
        self.ask(
            BtPromptKind::ShowCode,
            &device,
            Some(format!("{:06}", passkey % 1_000_000)),
            false,
        )
        .await
        .map(drop)
    }

    async fn request_confirmation(
        &self,
        device: OwnedObjectPath,
        passkey: u32,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<(), AgentError> {
        from_bluez(&header, conn).await?;
        let code = format!("{:06}", passkey % 1_000_000);
        match self
            .ask(BtPromptKind::ConfirmCode, &device, Some(code), true)
            .await?
        {
            Answer::Yes => Ok(()),
            _ => Err(AgentError::Rejected("Rejected.".into())),
        }
    }

    async fn request_authorization(
        &self,
        device: OwnedObjectPath,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<(), AgentError> {
        from_bluez(&header, conn).await?;
        match self
            .ask(BtPromptKind::Authorize, &device, None, true)
            .await?
        {
            Answer::Yes => Ok(()),
            _ => Err(AgentError::Rejected("Rejected.".into())),
        }
    }

    async fn authorize_service(
        &self,
        device: OwnedObjectPath,
        _uuid: String,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<(), AgentError> {
        from_bluez(&header, conn).await?;
        match self
            .ask(BtPromptKind::Authorize, &device, None, true)
            .await?
        {
            Answer::Yes => Ok(()),
            _ => Err(AgentError::Rejected("Rejected.".into())),
        }
    }

    async fn cancel(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<(), AgentError> {
        from_bluez(&header, conn).await?;
        let _ = self.asks.send(ToUi::Cancel).await;
        Ok(())
    }
}

type Sink = Rc<RefCell<Option<Rc<dyn EventSink>>>>;

fn emit(sink: &Sink, tag: &str, e: &SettingsEvent) {
    if let (Ok(json), Some(s)) = (serde_json::to_string(e), sink.borrow().clone()) {
        s.emit(tag, &json);
    }
}

/// The prompts on screen: each waits for its answer (or only shows a code).
#[derive(Default)]
struct Prompts {
    open: RefCell<HashMap<u32, Option<Sender<Answer>>>>,
    next: Cell<u32>,
}

pub struct Bluetooth {
    conn: RefCell<Option<Connection>>,
    tokens: RefCell<TokenTable<String>>,
    sink: Sink,
    watching: Cell<bool>,
    subs: RefCell<Vec<gio::SignalSubscription>>,
    agent_served: Cell<bool>,
    prompts: Rc<Prompts>,
    /// Bumped by every scan start and stop, so an old timer does nothing.
    scan_gen: Rc<Cell<u32>>,
}

impl Default for Bluetooth {
    fn default() -> Self {
        Self::new()
    }
}

impl Bluetooth {
    pub fn new() -> Bluetooth {
        Bluetooth {
            conn: RefCell::new(None),
            tokens: RefCell::new(TokenTable::new()),
            sink: Rc::new(RefCell::new(None)),
            watching: Cell::new(false),
            subs: RefCell::new(Vec::new()),
            agent_served: Cell::new(false),
            prompts: Rc::new(Prompts::default()),
            scan_gen: Rc::new(Cell::new(0)),
        }
    }

    pub fn set_sink(&self, sink: Rc<dyn EventSink>) {
        *self.sink.borrow_mut() = Some(sink);
    }

    async fn conn(&self) -> Result<Connection, String> {
        if let Some(c) = self.conn.borrow().clone() {
            return Ok(c);
        }
        let c = Connection::system().await.map_err(no_bluez)?;
        *self.conn.borrow_mut() = Some(c.clone());
        Ok(c)
    }

    async fn proxy(
        conn: &Connection,
        path: &str,
        iface: &'static str,
    ) -> Result<Proxy<'static>, String> {
        Proxy::new(conn, BLUEZ, path.to_owned(), iface)
            .await
            .map_err(|e| blame("proxy", e))
    }

    async fn managed(conn: &Connection) -> Result<Managed, String> {
        let p = Proxy::new(conn, BLUEZ, "/", "org.freedesktop.DBus.ObjectManager")
            .await
            .map_err(no_bluez)?;
        p.call("GetManagedObjects", &()).await.map_err(no_bluez)
    }

    /// The first adapter's path.
    fn adapter_of(objects: &Managed) -> Option<String> {
        let mut paths: Vec<&str> = objects
            .iter()
            .filter(|(_, i)| i.contains_key(I_ADAPTER))
            .map(|(p, _)| p.as_str())
            .collect();
        paths.sort_unstable();
        paths.first().map(|p| (*p).to_owned())
    }

    /// Starts listening for changes the first time the page asks.
    fn watch_once(&self) {
        if self.watching.replace(true) {
            return;
        }
        let Ok(bus) = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE) else {
            return;
        };
        let sink = self.sink.clone();
        let sub = bus.subscribe_to_signal(
            Some(BLUEZ),
            None,
            None,
            None,
            None,
            gio::DBusSignalFlags::NONE,
            move |sig| {
                let tell = || emit(&sink, "bt", &SettingsEvent::Bt);
                match (sig.interface_name, sig.signal_name) {
                    (_, "InterfacesAdded" | "InterfacesRemoved") => tell(),
                    ("org.freedesktop.DBus.Properties", "PropertiesChanged") => {
                        let changed = sig.parameters.child_value(1);
                        let interesting = (0..changed.n_children()).any(|i| {
                            matches!(
                                changed.child_value(i).child_value(0).str(),
                                Some(
                                    "Paired"
                                        | "Connected"
                                        | "Trusted"
                                        | "Name"
                                        | "Alias"
                                        | "Icon"
                                        | "Class"
                                        | "Powered"
                                        | "Discovering"
                                        | "Percentage"
                                )
                            )
                        });
                        if interesting {
                            tell();
                        }
                    }
                    _ => {}
                }
            },
        );
        self.subs.borrow_mut().push(sub);
    }

    pub async fn list(&self) -> Result<Value, String> {
        self.watch_once();
        let reply = self.list_now().await?;
        serde_json::to_value(reply).map_err(|_| FAILED.to_owned())
    }

    async fn list_now(&self) -> Result<BtListReply, String> {
        let conn = self.conn().await?;
        let objects = match Self::managed(&conn).await {
            Ok(o) => o,
            // No bluetoothd at all: the same as no adapter.
            Err(_) => {
                return Ok(BtListReply {
                    has_adapter: false,
                    powered: false,
                    scanning: false,
                    devices: Vec::new(),
                });
            }
        };
        let Some(adapter) = Self::adapter_of(&objects) else {
            self.tokens.borrow_mut().retain(|_| false);
            return Ok(BtListReply {
                has_adapter: false,
                powered: false,
                scanning: false,
                devices: Vec::new(),
            });
        };
        let a = &objects
            .iter()
            .find(|(p, _)| p.as_str() == adapter)
            .map(|(_, i)| i)
            .and_then(|i| i.get(I_ADAPTER))
            .cloned()
            .unwrap_or_default();
        let powered = prop::<bool>(a, "Powered").unwrap_or(false);
        let scanning = prop::<bool>(a, "Discovering").unwrap_or(false);
        let mut rows: Vec<(String, BtDeviceView)> = Vec::new();
        {
            let mut tokens = self.tokens.borrow_mut();
            let mut keep: Vec<String> = Vec::new();
            for (path, ifaces) in &objects {
                let Some(d) = ifaces.get(I_DEVICE) else {
                    continue;
                };
                let under = path
                    .as_str()
                    .strip_prefix(adapter.as_str())
                    .is_some_and(|rest| rest.starts_with('/'));
                if !under {
                    continue;
                }
                let paired = prop::<bool>(d, "Paired").unwrap_or(false);
                let name = prop::<String>(d, "Alias")
                    .or_else(|| prop::<String>(d, "Name"))
                    .map(|n| clean_label(&n, NAME_MAX))
                    .unwrap_or_default();
                // A nearby device that gives no name is only an address.
                if name.is_empty() && !paired {
                    continue;
                }
                let name = if name.is_empty() {
                    "Unknown device".to_owned()
                } else {
                    name
                };
                let battery = ifaces
                    .get(I_BATTERY)
                    .and_then(|b| prop::<u8>(b, "Percentage"))
                    .map(|p| p.min(100));
                let view = BtDeviceView {
                    token: tokens.issue(path.as_str().to_owned()),
                    name,
                    kind: kind_of(
                        &prop::<String>(d, "Icon").unwrap_or_default(),
                        prop::<u32>(d, "Class").unwrap_or(0),
                    ),
                    paired,
                    trusted: prop::<bool>(d, "Trusted").unwrap_or(false),
                    connected: prop::<bool>(d, "Connected").unwrap_or(false),
                    battery,
                };
                keep.push(path.as_str().to_owned());
                rows.push((path.as_str().to_owned(), view));
            }
            tokens.retain(|p| keep.contains(p));
        }
        // Connected first, then by name.
        rows.sort_by(|a, b| {
            b.1.connected
                .cmp(&a.1.connected)
                .then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()))
        });
        Ok(BtListReply {
            has_adapter: true,
            powered,
            scanning,
            devices: rows.into_iter().map(|(_, v)| v).collect(),
        })
    }

    async fn adapter_path(&self, conn: &Connection) -> Result<String, String> {
        let objects = Self::managed(conn).await?;
        Self::adapter_of(&objects).ok_or_else(|| NO_ADAPTER.to_owned())
    }

    fn device(&self, token: &str) -> Result<String, String> {
        self.tokens
            .borrow()
            .get(token)
            .cloned()
            .ok_or_else(|| GONE.to_owned())
    }

    pub async fn set_powered(&self, on: bool) -> Result<Value, String> {
        if on {
            // BlueZ won't power a soft-blocked radio (airplane mode, or a block kept across boots).
            let _ = gio::spawn_blocking(pikko_syscore::rfkill::unblock_bluetooth).await;
        }
        let conn = self.conn().await?;
        let path = self.adapter_path(&conn).await?;
        let a = Self::proxy(&conn, &path, I_ADAPTER).await?;
        a.set_property("Powered", on).await.map_err(|e| {
            glib::g_debug!("pikko-settings", "BlueZ Powered: {e}");
            if on && pikko_syscore::rfkill::bluetooth_hard_blocked() {
                "Bluetooth is switched off by a key or switch on this computer (often the airplane key).".to_owned()
            } else {
                "I couldn't switch Bluetooth. Try again.".to_owned()
            }
        })?;
        Ok(Value::Null)
    }

    /// Starts discovery (and a timer that stops it) or stops it.
    pub async fn scan(&self, on: bool) -> Result<Value, String> {
        self.watch_once();
        let conn = self.conn().await?;
        let path = self.adapter_path(&conn).await?;
        let a = Self::proxy(&conn, &path, I_ADAPTER).await?;
        let gen_now = self.scan_gen.get().wrapping_add(1);
        self.scan_gen.set(gen_now);
        if on {
            let started: zbus::Result<()> = a.call("StartDiscovery", &()).await;
            if let Err(e) = started
                && !matches!(&e, zbus::Error::MethodError(n, _, _) if n.as_str() == "org.bluez.Error.InProgress")
            {
                return Err(words(&e));
            }
            let gen_ref = self.scan_gen.clone();
            glib::timeout_add_seconds_local_once(SCAN_SECONDS, move || {
                if gen_ref.get() != gen_now {
                    return;
                }
                glib::MainContext::default().spawn_local(async move {
                    let _: zbus::Result<()> = a.call("StopDiscovery", &()).await;
                });
            });
        } else {
            let _: zbus::Result<()> = a.call("StopDiscovery", &()).await;
        }
        Ok(Value::Null)
    }

    /// The page is closing: discovery must not go on.
    pub fn stop_scan(&self) {
        self.scan_gen.set(self.scan_gen.get().wrapping_add(1));
        let Some(conn) = self.conn.borrow().clone() else {
            return;
        };
        glib::MainContext::default().spawn_local(async move {
            let Ok(objects) = Self::managed(&conn).await else {
                return;
            };
            let Some(path) = Self::adapter_of(&objects) else {
                return;
            };
            if let Ok(a) = Self::proxy(&conn, &path, I_ADAPTER).await {
                let _: zbus::Result<()> = a.call("StopDiscovery", &()).await;
            }
        });
    }

    /// Exports the agent (once) and registers it as the default (each time,
    /// since bluetoothd forgets agents when it restarts).
    async fn ensure_agent(&self, conn: &Connection) -> Result<(), String> {
        if !self.agent_served.replace(true) {
            let (tx, rx) = async_channel::unbounded();
            conn.object_server()
                .at(AGENT_PATH, Agent { asks: tx })
                .await
                .map_err(|e| blame("agent", e))?;
            let prompts = self.prompts.clone();
            let sink = self.sink.clone();
            let conn = conn.clone();
            glib::MainContext::default().spawn_local(serve_prompts(rx, prompts, sink, conn));
        }
        let manager = Self::proxy(conn, "/org/bluez", I_AGENT_MANAGER).await?;
        let path = zbus::ObjectPath::try_from(AGENT_PATH).map_err(|e| blame("path", e))?;
        let registered: zbus::Result<()> = manager
            .call("RegisterAgent", &(&path, "KeyboardDisplay"))
            .await;
        match registered {
            Ok(()) => {}
            Err(zbus::Error::MethodError(n, _, _))
                if n.as_str() == "org.bluez.Error.AlreadyExists" => {}
            Err(e) => return Err(blame("RegisterAgent", e)),
        }
        let default: zbus::Result<()> = manager.call("RequestDefaultAgent", &(&path,)).await;
        if let Err(e) = default {
            glib::g_debug!("pikko-settings", "BlueZ RequestDefaultAgent: {e}");
        }
        Ok(())
    }

    pub async fn pair(&self, token: &str) -> Result<Value, String> {
        let path = self.device(token)?;
        let conn = self.conn().await?;
        self.ensure_agent(&conn).await?;
        // Discovery slows pairing; stop it first, as GNOME does.
        let _ = self.scan(false).await;
        let dev = Self::proxy(&conn, &path, I_DEVICE).await?;
        let paired: zbus::Result<()> = dev.call("Pair", &()).await;
        // Whatever the outcome, no prompt of this pairing stays on screen.
        end_all(&self.prompts, &self.sink);
        paired.map_err(|e| words(&e))?;
        // A device the person just paired is trusted and connected, so it
        // works from now on without asking again.
        let _ = dev.set_property("Trusted", true).await;
        let connected: zbus::Result<()> = dev.call("Connect", &()).await;
        if let Err(e) = connected {
            glib::g_debug!("pikko-settings", "BlueZ Connect after Pair: {e}");
        }
        Ok(Value::Null)
    }

    pub async fn trust(&self, token: &str, on: bool) -> Result<Value, String> {
        let path = self.device(token)?;
        let conn = self.conn().await?;
        let dev = Self::proxy(&conn, &path, I_DEVICE).await?;
        dev.set_property("Trusted", on)
            .await
            .map_err(|e| blame("Trusted", e))?;
        Ok(Value::Null)
    }

    pub async fn connect(&self, token: &str) -> Result<Value, String> {
        let path = self.device(token)?;
        let conn = self.conn().await?;
        self.ensure_agent(&conn).await?;
        let dev = Self::proxy(&conn, &path, I_DEVICE).await?;
        let r: zbus::Result<()> = dev.call("Connect", &()).await;
        r.map_err(|e| words(&e))?;
        Ok(Value::Null)
    }

    pub async fn disconnect(&self, token: &str) -> Result<Value, String> {
        let path = self.device(token)?;
        let conn = self.conn().await?;
        let dev = Self::proxy(&conn, &path, I_DEVICE).await?;
        let r: zbus::Result<()> = dev.call("Disconnect", &()).await;
        r.map_err(|e| words(&e))?;
        Ok(Value::Null)
    }

    /// Forgets a device: BlueZ drops its keys, so it pairs afresh next time.
    pub async fn remove(&self, token: &str) -> Result<Value, String> {
        let path = self.device(token)?;
        let conn = self.conn().await?;
        let adapter = self.adapter_path(&conn).await?;
        let a = Self::proxy(&conn, &adapter, I_ADAPTER).await?;
        let device = zbus::ObjectPath::try_from(path.as_str()).map_err(|e| blame("path", e))?;
        let r: zbus::Result<()> = a.call("RemoveDevice", &(&device,)).await;
        r.map_err(|e| words(&e))?;
        self.tokens.borrow_mut().forget(token);
        Ok(Value::Null)
    }

    /// `BtAnswer`: the person's answer to the prompt `id`.
    pub fn answer(&self, id: u32, accept: bool, code: Option<String>) -> Result<Value, String> {
        let sender = self.prompts.open.borrow_mut().remove(&id);
        let Some(sender) = sender else {
            // Already over (answered, withdrawn, or timed out).
            return Ok(Value::Null);
        };
        if let Some(sender) = sender {
            let answer = if !accept {
                Answer::No
            } else if let Some(code) = code {
                match check_code(&code) {
                    Some(c) => Answer::Code(c),
                    None => {
                        // Typed wrong: keep the prompt, let them try again.
                        self.prompts.open.borrow_mut().insert(id, Some(sender));
                        return Err(BAD_CODE.to_owned());
                    }
                }
            } else {
                Answer::Yes
            };
            let _ = sender.try_send(answer);
        }
        emit(&self.sink, "bt", &SettingsEvent::BtPromptEnd { id });
        Ok(Value::Null)
    }
}

/// A PIN (1 to 16 letters or digits) or a code (digits) as typed.
fn check_code(raw: &str) -> Option<String> {
    let t = raw.trim();
    (!t.is_empty() && t.len() <= 16 && t.chars().all(|c| c.is_ascii_alphanumeric()))
        .then(|| t.to_owned())
}

/// Closes every prompt on screen; the ones waiting get no answer, which
/// BlueZ reads as cancelled.
fn end_all(prompts: &Prompts, sink: &Sink) {
    let ids: Vec<u32> = prompts
        .open
        .borrow_mut()
        .drain()
        .map(|(id, _)| id)
        .collect();
    for id in ids {
        emit(sink, "bt", &SettingsEvent::BtPromptEnd { id });
    }
}

/// The page's side of the agent: each request becomes a prompt event.
async fn serve_prompts(rx: Receiver<ToUi>, prompts: Rc<Prompts>, sink: Sink, conn: Connection) {
    while let Ok(msg) = rx.recv().await {
        match msg {
            ToUi::Cancel => end_all(&prompts, &sink),
            ToUi::Ask {
                kind,
                device,
                code,
                reply,
            } => {
                let name = device_name(&conn, &device).await;
                let id = prompts.next.get().wrapping_add(1);
                prompts.next.set(id);
                prompts.open.borrow_mut().insert(id, reply);
                emit(
                    &sink,
                    "bt",
                    &SettingsEvent::BtPrompt(BtPromptView {
                        id,
                        kind,
                        device: name,
                        code,
                    }),
                );
            }
        }
    }
}

async fn device_name(conn: &Connection, path: &str) -> String {
    let name = async {
        let p: Proxy<'_> = zbus::proxy::Builder::new(conn)
            .destination(BLUEZ)
            .path(path.to_owned())
            .interface(I_DEVICE)
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .ok()?;
        match p.get_property::<String>("Alias").await {
            Ok(a) => Some(a),
            Err(_) => p.get_property::<String>("Name").await.ok(),
        }
    }
    .await
    .map(|n| clean_label(&n, NAME_MAX))
    .filter(|n| !n.is_empty());
    name.unwrap_or_else(|| "this device".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(kind_of("audio-headset", 0), BtKind::Headphones);
        assert_eq!(kind_of("", 0x5a020c), BtKind::Phone);
        assert_eq!(kind_of("", 0x002540), BtKind::Keyboard);
        assert_eq!(kind_of("", 0), BtKind::Other);
    }

    #[test]
    fn codes() {
        assert_eq!(check_code(" 1234 "), Some("1234".into()));
        assert_eq!(check_code(""), None);
        assert_eq!(check_code("12 34"), None);
    }
}

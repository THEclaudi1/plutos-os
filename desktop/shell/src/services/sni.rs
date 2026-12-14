//! Tray icons from other apps, over StatusNotifierItem.
//!
//! The shell is the tray's host. It serves `org.kde.StatusNotifierWatcher`
//! when no other program does (or attaches to the one that does) and
//! follows the items that register with it: their `Id`, `Title`, `Status`,
//! icon (`IconName`, else `IconPixmap`), `ToolTip` and `Menu`. Each is read
//! again when the app says something changed. What the bar shows is made
//! by `pikko_shell_core::background::tray_item`; this module only reads
//! and acts.
//!
//! Everything an item says is outside data. At most [`MAX_TRAY_ITEMS`]
//! items are kept (the watcher refuses more registrations than twice that,
//! so one app can't fill it), each read has a deadline, and the pixmap is
//! read only when there is no icon name. Actions are the three the bar
//! offers: `Activate`, the item's dbusmenu (laid out by
//! [`super::dbusmenu`]; a click is sent only for a row the shell sent) and
//! `ContextMenu` for an item with no menu of its own.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use futures_util::future::join_all;
use futures_util::{FutureExt, StreamExt};
use gtk4::glib;
use pikko_bridge::TrayMenuRow;
use pikko_shell_core::background::{
    MAX_TRAY_ITEMS, RawTrayItem, clickable_ids, menu_rows, split_registration,
};
use zbus::fdo::RequestNameFlags;
use zbus::message::Header;
use zbus::message::Type as MessageType;
use zbus::object_server::SignalEmitter;
use zbus::{Connection, MatchRule, MessageStream, OwnedObjectPath};

use super::busutil::{ANSWER_WITHIN, Outcome, session_loop, timeout};
use super::dbusmenu;

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
/// How long to wait for more changes before reading again.
const SETTLE: std::time::Duration = std::time::Duration::from_millis(200);

type Pixmaps = Vec<(i32, i32, Vec<u8>)>;

#[zbus::proxy(
    interface = "org.kde.StatusNotifierItem",
    default_path = "/StatusNotifierItem"
)]
trait Item {
    fn activate(&self, x: i32, y: i32) -> zbus::Result<()>;
    fn context_menu(&self, x: i32, y: i32) -> zbus::Result<()>;
    #[zbus(property)]
    fn id(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn title(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn status(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn icon_name(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn attention_icon_name(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn icon_pixmap(&self) -> zbus::Result<Pixmaps>;
    #[zbus(property)]
    fn tool_tip(&self) -> zbus::Result<(String, Pixmaps, String, String)>;
    #[zbus(property)]
    fn menu(&self) -> zbus::Result<OwnedObjectPath>;
    #[zbus(property)]
    fn item_is_menu(&self) -> zbus::Result<bool>;
}

#[zbus::proxy(
    interface = "org.kde.StatusNotifierWatcher",
    default_service = "org.kde.StatusNotifierWatcher",
    default_path = "/StatusNotifierWatcher"
)]
trait WatcherClient {
    fn register_status_notifier_host(&self, service: &str) -> zbus::Result<()>;
    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> zbus::Result<Vec<String>>;
}

/// One tray item as read now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayEntry {
    /// `<bus name><object path>`: what the host keeps its own ids against.
    pub key: String,
    pub raw: RawTrayItem,
    /// The item's menu is the only thing a click on it does.
    pub item_is_menu: bool,
}

/// What the bar asked of an item. Each carries the channel its answer
/// goes back on.
pub enum Cmd {
    /// A click. Answers `true` when the bar should show the item's menu
    /// instead (it is a menu-only item, or `Activate` isn't supported).
    Activate {
        key: String,
        reply: async_channel::Sender<Result<bool, String>>,
    },
    /// The item's menu (empty when the app shows its own).
    Menu {
        key: String,
        reply: async_channel::Sender<Result<Vec<TrayMenuRow>, String>>,
    },
    /// A row of the menu last sent for `key`.
    Choose {
        key: String,
        row: i32,
        reply: async_channel::Sender<Result<(), String>>,
    },
}

/// Said when the app doesn't answer.
pub const NO_ANSWER: &str = "That app didn't answer.";
const GONE: &str = "That app isn't in the menu bar any more.";
const STALE: &str = "That menu isn't open any more.";

/// The watcher's state, shared with the bus thread that answers calls.
#[derive(Clone)]
struct Watcher {
    /// `<bus><path>` of each registered item, oldest first.
    items: Arc<Mutex<Vec<String>>>,
    poke: async_channel::Sender<()>,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    async fn register_status_notifier_item(
        &self,
        service: String,
        #[zbus(header)] hdr: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        let sender = hdr.sender().map(|s| s.to_string()).unwrap_or_default();
        let Some((bus, path)) = split_registration(&sender, &service) else {
            return Err(zbus::fdo::Error::InvalidArgs(
                "not a status notifier item".into(),
            ));
        };
        let key = format!("{bus}{path}");
        {
            let mut items = self.items.lock().unwrap_or_else(|e| e.into_inner());
            if items.contains(&key) {
                return Ok(());
            }
            if items.len() >= MAX_TRAY_ITEMS * 2 {
                return Err(zbus::fdo::Error::LimitsExceeded(
                    "too many status notifier items".into(),
                ));
            }
            items.push(key.clone());
        }
        let _ = self.poke.try_send(());
        let _ = Self::status_notifier_item_registered(&emitter, &key).await;
        Ok(())
    }

    async fn register_status_notifier_host(&self, _service: String) {}

    #[zbus(property)]
    async fn registered_status_notifier_items(&self) -> Vec<String> {
        self.items.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    #[zbus(property)]
    async fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    async fn protocol_version(&self) -> i32 {
        0
    }

    #[zbus(signal)]
    async fn status_notifier_item_registered(
        emitter: &SignalEmitter<'_>,
        service: &str,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn status_notifier_item_unregistered(
        emitter: &SignalEmitter<'_>,
        service: &str,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn status_notifier_host_registered(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

/// Follows the tray for as long as `send` returns true; calls it with the
/// items now, then on each change. `cmds` brings the bar's clicks.
pub async fn run(send: impl Fn(Vec<TrayEntry>) -> bool, cmds: async_channel::Receiver<Cmd>) {
    session_loop("tray icons", |conn| follow(conn, &send, &cmds)).await;
}

async fn follow(
    conn: Connection,
    send: &impl Fn(Vec<TrayEntry>) -> bool,
    cmds: &async_channel::Receiver<Cmd>,
) -> Outcome {
    let (poke_tx, poke_rx) = async_channel::unbounded::<()>();
    let watcher = Watcher {
        items: Arc::default(),
        poke: poke_tx,
    };
    // Serve the watcher, then try for its name: someone else may have it.
    let own = match serve_watcher(&conn, &watcher).await {
        Ok(own) => own,
        Err(e) => {
            eprintln!("pikko-shell: tray icons: {e}");
            return Outcome::Ended { started: false };
        }
    };
    if !own {
        // Another program is the watcher: be a host of it.
        let host = conn
            .unique_name()
            .map(|n| n.to_string())
            .unwrap_or_default();
        let registered = async {
            WatcherClientProxy::new(&conn)
                .await?
                .register_status_notifier_host(&host)
                .await
        };
        if timeout(ANSWER_WITHIN, registered)
            .await
            .is_none_or(|r| r.is_err())
        {
            return Outcome::Ended { started: false };
        }
    }
    let Ok(bus) = zbus::fdo::DBusProxy::new(&conn).await else {
        return Outcome::Ended { started: false };
    };
    let Ok(owners) = bus.receive_name_owner_changed().await else {
        return Outcome::Ended { started: false };
    };
    let rules = [
        MatchRule::builder()
            .msg_type(MessageType::Signal)
            .interface("org.kde.StatusNotifierItem")
            .build(),
        MatchRule::builder()
            .msg_type(MessageType::Signal)
            .interface("org.kde.StatusNotifierWatcher")
            .build(),
    ];
    let mut signals = Vec::new();
    for rule in rules {
        let Ok(rule) = rule else {
            return Outcome::Ended { started: false };
        };
        match MessageStream::for_match_rule(rule, &conn, None).await {
            Ok(s) => signals.push(s.map(|_| ()).boxed()),
            Err(_) => return Outcome::Ended { started: false },
        }
    }
    let signals = futures_util::stream::select_all(signals).map(|()| Wake::Signal);
    let owners = owners.map(|sig| match sig.args() {
        Ok(a) if a.new_owner().is_none() => Wake::Gone(a.name().to_string()),
        _ => Wake::Signal,
    });
    let pokes = poke_rx.map(|()| Wake::Signal);
    let buttons = cmds.clone().map(Wake::Button);
    let mut wakes = futures_util::stream::select_all([
        signals.boxed(),
        owners.boxed(),
        pokes.boxed(),
        buttons.boxed(),
    ]);

    let mut shown: Option<Vec<TrayEntry>> = None;
    // The rows last sent for each item: a click is taken only for these.
    let mut sent: HashMap<String, Vec<i32>> = HashMap::new();
    let mut waiting: Vec<Cmd> = Vec::new();
    loop {
        let entries = read_all(&conn, &watcher, own).await;
        if shown.as_ref() != Some(&entries) {
            shown = Some(entries.clone());
            if !send(entries) {
                return Outcome::Stop;
            }
        }
        sent.retain(|k, _| shown.iter().flatten().any(|e| &e.key == k));
        for cmd in waiting.drain(..) {
            act(&conn, shown.as_deref().unwrap_or_default(), &mut sent, cmd).await;
        }
        // Wait for a change or a click.
        let Some(first) = wakes.next().await else {
            return Outcome::Ended { started: true };
        };
        let mut batch = vec![first];
        match &batch[0] {
            Wake::Button(_) => {}
            _ => {
                // Let a burst settle, then read once.
                glib::timeout_future(SETTLE).await;
                while let Some(Some(w)) = wakes.next().now_or_never() {
                    batch.push(w);
                }
            }
        }
        for w in batch {
            match w {
                Wake::Signal => {}
                Wake::Gone(name) => {
                    // The watcher we are a host of went away: connect
                    // afresh (and perhaps become the watcher).
                    if !own && name == WATCHER {
                        return Outcome::Ended { started: true };
                    }
                    if own {
                        drop_items_of(&conn, &watcher, &name).await;
                    }
                }
                Wake::Button(cmd) => waiting.push(cmd),
            }
        }
    }
}

enum Wake {
    Signal,
    /// This name left the bus.
    Gone(String),
    Button(Cmd),
}

/// Serves the watcher object and asks for its name. `true`: this shell is
/// the watcher; `false`: another program already is.
async fn serve_watcher(conn: &Connection, watcher: &Watcher) -> zbus::Result<bool> {
    conn.object_server()
        .at(WATCHER_PATH, watcher.clone())
        .await?;
    match conn
        .request_name_with_flags(WATCHER, RequestNameFlags::DO_NOT_QUEUE)
        .await
    {
        Ok(_) => Ok(true),
        Err(zbus::Error::NameTaken) => Ok(false),
        Err(e) => Err(e),
    }
}

/// The program at `name` left the bus: its items go.
async fn drop_items_of(conn: &Connection, watcher: &Watcher, name: &str) {
    let gone: Vec<String> = {
        let mut items = watcher.items.lock().unwrap_or_else(|e| e.into_inner());
        let (gone, keep): (Vec<String>, Vec<String>) = items
            .drain(..)
            .partition(|k| split_registration("", k).is_some_and(|(bus, _)| bus == name));
        *items = keep;
        gone
    };
    if gone.is_empty() {
        return;
    }
    if let Ok(iface) = conn
        .object_server()
        .interface::<_, Watcher>(WATCHER_PATH)
        .await
    {
        for key in gone {
            let _ = Watcher::status_notifier_item_unregistered(iface.signal_emitter(), &key).await;
        }
    }
}

/// Every item now, oldest first, at most [`MAX_TRAY_ITEMS`]; one that
/// doesn't answer is left out.
async fn read_all(conn: &Connection, watcher: &Watcher, own: bool) -> Vec<TrayEntry> {
    let list: Vec<String> = if own {
        watcher
            .items
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    } else {
        let read = async {
            WatcherClientProxy::new(conn)
                .await?
                .registered_status_notifier_items()
                .await
        };
        timeout(ANSWER_WITHIN, read)
            .await
            .and_then(Result::ok)
            .unwrap_or_default()
    };
    let mut seen = Vec::new();
    let places: Vec<(String, String)> = list
        .iter()
        .filter_map(|s| split_registration("", s))
        .filter(|p| {
            let fresh = !seen.contains(p);
            seen.push(p.clone());
            fresh
        })
        .take(MAX_TRAY_ITEMS)
        .collect();
    let reads = join_all(places.iter().map(|(bus, path)| async move {
        timeout(ANSWER_WITHIN, read_item(conn, bus, path))
            .await
            .flatten()
    }))
    .await;
    reads.into_iter().flatten().collect()
}

async fn item_proxy(conn: &Connection, bus: &str, path: &str) -> Option<ItemProxy<'static>> {
    ItemProxy::builder(conn)
        .destination(bus.to_owned())
        .path(path.to_owned())
        .build()
        .await
        .ok()
}

/// One item's properties. An item with no `Status` isn't one.
async fn read_item(conn: &Connection, bus: &str, path: &str) -> Option<TrayEntry> {
    let p = item_proxy(conn, bus, path).await?;
    let status = p.status().await.ok()?;
    let icon_name = p.icon_name().await.unwrap_or_default();
    // The pixmap can be big; only an item with no icon name needs it.
    let pixmaps = if icon_name.is_empty() {
        p.icon_pixmap().await.unwrap_or_default()
    } else {
        Vec::new()
    };
    let (tooltip_title, tooltip_text) = p
        .tool_tip()
        .await
        .map(|(_, _, title, text)| (title, text))
        .unwrap_or_default();
    let has_menu = p
        .menu()
        .await
        .is_ok_and(|m| m.as_str() != "/" && !m.as_str().is_empty());
    Some(TrayEntry {
        key: format!("{bus}{path}"),
        raw: RawTrayItem {
            id: p.id().await.unwrap_or_default(),
            title: p.title().await.unwrap_or_default(),
            status,
            icon_name,
            attention_icon_name: p.attention_icon_name().await.unwrap_or_default(),
            pixmaps,
            tooltip_title,
            tooltip_text,
            has_menu,
        },
        item_is_menu: p.item_is_menu().await.unwrap_or(false),
    })
}

/// Does what the bar asked, and answers it.
async fn act(
    conn: &Connection,
    entries: &[TrayEntry],
    sent: &mut HashMap<String, Vec<i32>>,
    cmd: Cmd,
) {
    let split = |key: &str| split_registration("", key);
    match cmd {
        Cmd::Activate { key, reply } => {
            let result = async {
                let entry = entries.iter().find(|e| e.key == key).ok_or(GONE)?;
                if entry.item_is_menu && entry.raw.has_menu {
                    return Ok(true);
                }
                let (bus, path) = split(&key).ok_or(GONE)?;
                let p = item_proxy(conn, &bus, &path).await.ok_or(NO_ANSWER)?;
                match timeout(ANSWER_WITHIN, p.activate(0, 0)).await {
                    Some(Ok(())) => Ok(false),
                    // No Activate: the menu is what the app offers.
                    _ if entry.raw.has_menu => Ok(true),
                    _ => Err(NO_ANSWER),
                }
            }
            .await
            .map_err(|e: &str| e.to_owned());
            let _ = reply.send(result).await;
        }
        Cmd::Menu { key, reply } => {
            let result = async {
                let entry = entries.iter().find(|e| e.key == key).ok_or(GONE)?;
                let (bus, path) = split(&key).ok_or(GONE)?;
                if entry.raw.has_menu {
                    let p = item_proxy(conn, &bus, &path).await.ok_or(NO_ANSWER)?;
                    let menu = timeout(ANSWER_WITHIN, p.menu())
                        .await
                        .and_then(Result::ok)
                        .ok_or(NO_ANSWER)?;
                    let root = timeout(
                        ANSWER_WITHIN,
                        dbusmenu::read_layout(conn, &bus, menu.as_str()),
                    )
                    .await
                    .flatten()
                    .ok_or(NO_ANSWER)?;
                    let rows = menu_rows(&root);
                    sent.insert(key.clone(), clickable_ids(&rows));
                    Ok(rows)
                } else {
                    // The app draws its own menu.
                    let p = item_proxy(conn, &bus, &path).await.ok_or(NO_ANSWER)?;
                    match timeout(ANSWER_WITHIN, p.context_menu(0, 0)).await {
                        Some(Ok(())) => Ok(Vec::new()),
                        _ => Err(NO_ANSWER),
                    }
                }
            }
            .await
            .map_err(|e: &str| e.to_owned());
            let _ = reply.send(result).await;
        }
        Cmd::Choose { key, row, reply } => {
            let result = async {
                if !sent.get(&key).is_some_and(|ids| ids.contains(&row)) {
                    return Err(STALE);
                }
                let (bus, path) = split(&key).ok_or(GONE)?;
                let p = item_proxy(conn, &bus, &path).await.ok_or(NO_ANSWER)?;
                let menu = timeout(ANSWER_WITHIN, p.menu())
                    .await
                    .and_then(Result::ok)
                    .ok_or(NO_ANSWER)?;
                match timeout(
                    ANSWER_WITHIN,
                    dbusmenu::click(conn, &bus, menu.as_str(), row),
                )
                .await
                {
                    Some(Ok(())) => Ok(()),
                    _ => Err(NO_ANSWER),
                }
            }
            .await
            .map_err(|e: &str| e.to_owned());
            let _ = reply.send(result).await;
        }
    }
}

//! The shell's side: `org.pikkoos.AppMenu1`.
//!
//! One menu is held per app. It is dropped on `Withdraw`, or when the
//! connection that published it leaves the bus. `Activate` goes only to the
//! connection that published the menu, and only for an item that menu has.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use futures_util::StreamExt;
use pikko_apps_core::appmenu::{APP_IDS, MenuGroup, parse};
use zbus::message::Header;
use zbus::{Connection, fdo, interface};

use crate::{BUS_NAME, CLIENT_INTERFACE, CLIENT_PATH, SERVER_PATH};

/// Decides whether a bus connection may publish menus.
pub trait CallerCheck: Send + Sync + 'static {
    /// `sender` is the caller's unique bus name (empty on a peer-to-peer
    /// link, which has none).
    fn allow(&self, sender: &str) -> bool;
}

/// The built-in apps, by the executable behind the connection: the bus gives
/// the caller's pid (`GetConnectionCredentials`), and the resolved
/// `/proc/<pid>/exe` must equal an allowed path. Anything else, including a
/// caller that cannot be looked up, is refused.
pub struct ExeCheck {
    pub allowed: Vec<PathBuf>,
    bus: OnceLock<Option<Connection>>,
}

/// Where the packaged apps are.
const PRODUCTION: [&str; 2] = ["/usr/bin/pikko-app", "/usr/bin/pikko-terminal"];

impl ExeCheck {
    pub fn new(allowed: Vec<PathBuf>) -> Self {
        ExeCheck {
            allowed,
            bus: OnceLock::new(),
        }
    }

    /// Exactly `/usr/bin/pikko-app` and `/usr/bin/pikko-terminal`.
    pub fn production() -> Self {
        Self::new(PRODUCTION.iter().map(PathBuf::from).collect())
    }

    /// The rig's list: the production two, plus `pikko-app` and
    /// `pikko-terminal` under `$PIKKO_TEST_APPS_DIR`. The same comparison on
    /// the same code path, with a longer list (a rogue client, say
    /// `/usr/bin/python3`, is still refused by the real check).
    #[cfg(feature = "test-hooks")]
    pub fn for_rig() -> Self {
        let mut check = Self::production();
        if let Some(dir) = std::env::var_os("PIKKO_TEST_APPS_DIR").filter(|d| !d.is_empty()) {
            let dir = PathBuf::from(dir);
            check.allowed.push(dir.join("pikko-app"));
            check.allowed.push(dir.join("pikko-terminal"));
        }
        check
    }

    /// Is `exe` (as `/proc/<pid>/exe` resolved it) an allowed program? Both
    /// sides are resolved, so a link to an allowed binary is the binary;
    /// a copy elsewhere is not.
    pub fn exe_allowed(&self, exe: &Path) -> bool {
        let Ok(exe) = std::fs::canonicalize(exe) else {
            return false;
        };
        self.allowed
            .iter()
            .filter_map(|a| std::fs::canonicalize(a).ok())
            .any(|a| a == exe)
    }

    /// The same for a process.
    pub fn pid_allowed(&self, pid: u32) -> bool {
        // A deleted or replaced binary reads back as "... (deleted)" and
        // never resolves: refused.
        match std::fs::read_link(format!("/proc/{pid}/exe")) {
            Ok(exe) => self.exe_allowed(&exe),
            Err(_) => false,
        }
    }

    /// Our own connection for the question, made on first use. `allow` is
    /// called from a thread of its own (never a task of the bus), so waiting
    /// here is safe.
    fn bus(&self) -> Option<&Connection> {
        self.bus
            .get_or_init(|| zbus::block_on(Connection::session()).ok())
            .as_ref()
    }

    fn pid_of(&self, sender: &str) -> Option<u32> {
        let name = zbus::names::BusName::try_from(sender).ok()?;
        let bus = self.bus()?;
        zbus::block_on(async {
            let proxy = fdo::DBusProxy::new(bus).await.ok()?;
            proxy
                .get_connection_credentials(name)
                .await
                .ok()?
                .process_id()
        })
    }
}

impl CallerCheck for ExeCheck {
    fn allow(&self, sender: &str) -> bool {
        match self.pid_of(sender) {
            Some(pid) => self.pid_allowed(pid),
            None => false,
        }
    }
}

/// What the shell hears about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuEvent {
    /// `app_id` now has this menu (it passed validation).
    Published {
        app_id: String,
        groups: Vec<MenuGroup>,
    },
    /// `app_id` has no menu now.
    Withdrawn { app_id: String },
}

/// Why `activate` did nothing.
#[derive(Debug)]
pub enum ActivateError {
    /// No menu for that app, or it has no such item (or it is a separator or
    /// disabled).
    NoSuchItem,
    Bus(zbus::Error),
}

impl fmt::Display for ActivateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ActivateError::NoSuchItem => f.write_str("that menu item isn't there"),
            ActivateError::Bus(e) => write!(f, "the app wasn't reached: {e}"),
        }
    }
}

struct Stored {
    sender: String,
    groups: Vec<MenuGroup>,
}

struct Inner<C> {
    check: C,
    menus: Mutex<HashMap<String, Stored>>,
    on_event: Box<dyn Fn(MenuEvent) + Send + Sync>,
}

/// The object at [`SERVER_PATH`]. Clones share one set of menus.
pub struct AppMenuServer<C: CallerCheck> {
    inner: Arc<Inner<C>>,
}

impl<C: CallerCheck> Clone for AppMenuServer<C> {
    fn clone(&self) -> Self {
        AppMenuServer {
            inner: self.inner.clone(),
        }
    }
}

impl<C: CallerCheck> AppMenuServer<C> {
    /// `on_event` is called (from the bus's thread) whenever a menu appears,
    /// changes or goes.
    pub fn new(check: C, on_event: impl Fn(MenuEvent) + Send + Sync + 'static) -> Self {
        AppMenuServer {
            inner: Arc::new(Inner {
                check,
                menus: Mutex::new(HashMap::new()),
                on_event: Box::new(on_event),
            }),
        }
    }

    fn menus(&self) -> MutexGuard<'_, HashMap<String, Stored>> {
        // A panic elsewhere never leaves a half-written entry (each change
        // is one insert or remove), so the data is still good.
        self.inner.menus.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The menu held for `app_id`.
    pub fn menu_of(&self, app_id: &str) -> Option<Vec<MenuGroup>> {
        self.menus().get(app_id).map(|s| s.groups.clone())
    }

    /// The handling of `Publish`, apart from the bus.
    pub fn publish_from(
        &self,
        sender: &str,
        app_id: &str,
        groups_json: &str,
    ) -> Result<(), fdo::Error> {
        if !APP_IDS.contains(&app_id) {
            return Err(fdo::Error::InvalidArgs("that app has no menu here".into()));
        }
        if !self.inner.check.allow(sender) {
            return Err(fdo::Error::AccessDenied(
                "only the built-in apps may publish a menu".into(),
            ));
        }
        let groups = parse(groups_json).map_err(|e| fdo::Error::InvalidArgs(e.words().into()))?;
        self.menus().insert(
            app_id.to_owned(),
            Stored {
                sender: sender.to_owned(),
                groups: groups.clone(),
            },
        );
        (self.inner.on_event)(MenuEvent::Published {
            app_id: app_id.to_owned(),
            groups,
        });
        Ok(())
    }

    /// The handling of `Withdraw`: only the connection that published it.
    pub fn withdraw_from(&self, sender: &str, app_id: &str) -> Result<(), fdo::Error> {
        {
            let mut menus = self.menus();
            match menus.get(app_id) {
                Some(s) if s.sender == sender => {
                    menus.remove(app_id);
                }
                Some(_) => {
                    return Err(fdo::Error::AccessDenied(
                        "that menu belongs to another connection".into(),
                    ));
                }
                // Nothing held: nothing to do.
                None => return Ok(()),
            }
        }
        (self.inner.on_event)(MenuEvent::Withdrawn {
            app_id: app_id.to_owned(),
        });
        Ok(())
    }

    /// A connection left the bus: its menus go.
    pub fn drop_sender(&self, sender: &str) {
        let gone: Vec<String> = {
            let mut menus = self.menus();
            let ids: Vec<String> = menus
                .iter()
                .filter(|(_, s)| s.sender == sender)
                .map(|(id, _)| id.clone())
                .collect();
            for id in &ids {
                menus.remove(id);
            }
            ids
        };
        for app_id in gone {
            (self.inner.on_event)(MenuEvent::Withdrawn { app_id });
        }
    }

    /// Calls `Activate(item_id)` on the connection that published `app_id`'s
    /// menu, and on no other. An item the menu doesn't have, a separator or a
    /// disabled item is not sent.
    pub async fn activate(
        &self,
        conn: &Connection,
        app_id: &str,
        item_id: &str,
    ) -> Result<(), ActivateError> {
        let sender = {
            let menus = self.menus();
            let stored = menus.get(app_id).ok_or(ActivateError::NoSuchItem)?;
            let ok = stored
                .groups
                .iter()
                .flat_map(|g| &g.items)
                .any(|i| i.id == item_id && i.enabled && !i.separator);
            if !ok {
                return Err(ActivateError::NoSuchItem);
            }
            stored.sender.clone()
        };
        conn.call_method(
            Some(sender.as_str()),
            CLIENT_PATH,
            Some(CLIENT_INTERFACE),
            "Activate",
            &(item_id,),
        )
        .await
        .map(|_| ())
        .map_err(ActivateError::Bus)
    }

    /// Takes the name and serves the object on the session bus, and drops the
    /// menus of connections that leave it. Keep the connection alive.
    pub async fn serve(&self) -> zbus::Result<Connection> {
        let conn = zbus::connection::Builder::session()
            .name(BUS_NAME)
            .serve_at(SERVER_PATH, self.clone())
            .build()
            .await?;
        let dbus = fdo::DBusProxy::new(&conn).await?;
        let mut leavers = dbus.receive_name_owner_changed().await?;
        let me = self.clone();
        // A thread of its own that waits on the stream, for as long as the
        // connection lasts.
        std::thread::Builder::new()
            .name("pikko-appmenu-leavers".into())
            .spawn(move || {
                zbus::block_on(async move {
                    while let Some(sig) = leavers.next().await {
                        if let Ok(args) = sig.args()
                            && args.new_owner().is_none()
                            && let Some(old) = args.old_owner().as_ref()
                        {
                            me.drop_sender(old.as_str());
                        }
                    }
                });
            })
            .map_err(|e| zbus::Error::Failure(e.to_string()))?;
        Ok(conn)
    }
}

#[interface(name = "org.pikkoos.AppMenu1")]
impl<C: CallerCheck> AppMenuServer<C> {
    async fn publish(
        &self,
        #[zbus(header)] header: Header<'_>,
        app_id: String,
        groups_json: String,
    ) -> fdo::Result<()> {
        let sender = header.sender().map(|s| s.as_str()).unwrap_or("").to_owned();
        // The caller check looks the sender up on the bus and in /proc: not
        // on this task.
        let me = self.clone();
        let (tx, rx) = futures_channel::oneshot::channel();
        std::thread::spawn(move || {
            let _ = tx.send(me.publish_from(&sender, &app_id, &groups_json));
        });
        rx.await
            .unwrap_or_else(|_| Err(fdo::Error::Failed("the check didn't finish".into())))
    }

    async fn withdraw(
        &self,
        #[zbus(header)] header: Header<'_>,
        app_id: String,
    ) -> fdo::Result<()> {
        let sender = header.sender().map(|s| s.as_str()).unwrap_or("");
        self.withdraw_from(sender, &app_id)
    }
}

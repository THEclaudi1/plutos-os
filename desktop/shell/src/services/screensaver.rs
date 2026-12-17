//! `org.freedesktop.ScreenSaver` on the session bus, at
//! `/org/freedesktop/ScreenSaver` and `/ScreenSaver` (what video players
//! and browsers call to keep the screen on):
//!
//! - `Inhibit(app, reason) -> cookie`: the screens stay on and the idle
//!   lock waits, until `UnInhibit(cookie)`;
//! - `UnInhibit(cookie)`: only the caller that got the cookie can end it;
//! - `GetActive() -> bool`: whether the lock screen covers the session;
//! - `Lock()`: locks the screen, as Super+L does.
//!
//! A caller that leaves the bus drops its cookies. The application name and
//! the reason are outside text and are never shown or stored.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use futures_util::StreamExt;
use gtk4::glib;
use zbus::message::Header;

use crate::services::{idle, lockmgr};

const NAME: &str = "org.freedesktop.ScreenSaver";
const PATHS: [&str; 2] = ["/org/freedesktop/ScreenSaver", "/ScreenSaver"];
/// Cookies at most, so a caller can't grow the table without end.
const MAX_COOKIES: usize = 256;

/// What the bus thread tells the main loop.
enum Msg {
    /// Whether any cookie is held now.
    Inhibited(bool),
    Lock,
}

#[derive(Default)]
struct Cookies {
    next: u32,
    /// Cookie to the unique name that holds it.
    held: HashMap<u32, String>,
}

#[derive(Clone)]
struct ScreenSaver {
    cookies: Arc<Mutex<Cookies>>,
    active: Arc<AtomicBool>,
    tx: async_channel::Sender<Msg>,
}

impl ScreenSaver {
    fn changed(&self, c: &Cookies) {
        let _ = self.tx.try_send(Msg::Inhibited(!c.held.is_empty()));
    }
}

fn caller(hdr: &Header<'_>) -> String {
    hdr.sender().map(|s| s.to_string()).unwrap_or_default()
}

#[zbus::interface(name = "org.freedesktop.ScreenSaver")]
impl ScreenSaver {
    async fn inhibit(
        &self,
        #[zbus(header)] hdr: Header<'_>,
        _application_name: String,
        _reason_for_inhibit: String,
    ) -> zbus::fdo::Result<u32> {
        let who = caller(&hdr);
        let mut c = self.cookies.lock().unwrap_or_else(|e| e.into_inner());
        if c.held.len() >= MAX_COOKIES {
            return Err(zbus::fdo::Error::LimitsExceeded(
                "too many inhibitors".into(),
            ));
        }
        let cookie = loop {
            c.next = c.next.wrapping_add(1).max(1);
            if !c.held.contains_key(&c.next) {
                break c.next;
            }
        };
        c.held.insert(cookie, who);
        self.changed(&c);
        Ok(cookie)
    }

    async fn un_inhibit(&self, #[zbus(header)] hdr: Header<'_>, cookie: u32) {
        let who = caller(&hdr);
        let mut c = self.cookies.lock().unwrap_or_else(|e| e.into_inner());
        if c.held.get(&cookie) == Some(&who) {
            c.held.remove(&cookie);
            self.changed(&c);
        }
    }

    async fn get_active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }

    async fn lock(&self) {
        let _ = self.tx.try_send(Msg::Lock);
    }
}

/// Serves the interface, and passes what it hears to the idle policy and
/// the lock manager. Call once, at start. Logged and skipped when another
/// program already owns the name.
pub fn start() {
    let (tx, rx) = async_channel::unbounded::<Msg>();
    let service = ScreenSaver {
        cookies: Arc::default(),
        active: Arc::new(AtomicBool::new(lockmgr::covered())),
        tx,
    };
    // GetActive follows Covered.
    let (_, covered) = lockmgr::subscribe_covered();
    let active = service.active.clone();
    glib::MainContext::default().spawn_local(async move {
        while let Ok(c) = covered.recv().await {
            active.store(c, Ordering::Relaxed);
        }
    });
    glib::MainContext::default().spawn_local(async move {
        while let Ok(msg) = rx.recv().await {
            match msg {
                Msg::Inhibited(on) => idle::set_screensaver_inhibited(on),
                Msg::Lock => lockmgr::request_lock(),
            }
        }
    });
    glib::MainContext::default().spawn_local(async move {
        if let Err(e) = serve(service).await {
            eprintln!("pikko-shell: {NAME} not served: {e}");
        }
    });
}

async fn serve(service: ScreenSaver) -> zbus::Result<()> {
    let mut builder = zbus::connection::Builder::session().name(NAME);
    for path in PATHS {
        builder = builder.serve_at(path, service.clone());
    }
    let conn = builder.build().await?;
    // A caller that vanished drops its cookies.
    let bus = zbus::fdo::DBusProxy::new(&conn).await?;
    let owners = bus.receive_name_owner_changed().await?;
    futures_util::pin_mut!(owners);
    while let Some(sig) = owners.next().await {
        let Ok(args) = sig.args() else { continue };
        let gone = args.new_owner().is_none();
        let Some(old) = args.old_owner().as_ref().map(|o| o.to_string()) else {
            continue;
        };
        if !gone || args.name().as_str() != old {
            continue;
        }
        let mut c = service.cookies.lock().unwrap_or_else(|e| e.into_inner());
        let before = c.held.len();
        c.held.retain(|_, who| *who != old);
        if c.held.len() != before {
            service.changed(&c);
        }
    }
    Ok(())
}

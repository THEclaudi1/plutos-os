//! What apps keep running in the background, for the menu bar: the player
//! (MPRIS, [`super::mpris`]) and the tray icons (StatusNotifierItem,
//! [`super::sni`]) joined into the one `background` event, and the bar's
//! clicks on them taken back to the right app.
//!
//! The pages never see a bus name or a path: each tray item has an id this
//! module makes (`t1`, `t2`…) for as long as it lives, and the player is
//! the one the host chose. Pictures go out by address: an item's icon is
//! looked up in the icon theme (or drawn from its pixmap, bounded) and
//! served to the menu bar page at `pikko://shell/menubar/bgicon/<hash>.<ext>`
//! ([`serve_icon`]), because the page may not load anything else.
//!
//! This is the seam later phases join: a new kind of item (the privacy
//! dots, a connected phone) is one more field of `BackgroundView`, one more
//! service feeding this module, and one more branch of [`handle`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::{Rc, Weak};

use gtk4::prelude::*;
use gtk4::{gdk, gio, glib};
use pikko_bridge::{BackgroundView, Call, MediaAction, MediaState, MediaView, TrayView};
use pikko_shell_core::background::{MAX_ICON_FILE, TrayParsed, desktop_id, media_view, tray_item};
use serde_json::{Value, json};

use super::busutil::timeout;
use super::{apps, mpris, sni};

/// Said for any call that doesn't fit the item it names any more.
const GONE: &str = "That isn't in the menu bar any more.";
const NOT_PLAYING: &str = "Nothing is playing now.";
const NOT_ALLOWED: &str = "That player doesn't allow that.";
const BUSY: &str = "Plutos is busy with that app. Try again.";
/// A picture the host serves: its bytes and mime type.
type Picture = (glib::Bytes, &'static str);

thread_local! {
    static HUB: RefCell<Option<Rc<Hub>>> = const { RefCell::new(None) };
}

struct Hub {
    state: RefCell<State>,
    media_cmds: async_channel::Sender<mpris::Cmd>,
    tray_cmds: async_channel::Sender<sni::Cmd>,
    changed: Box<dyn Fn(BackgroundView)>,
}

#[derive(Default)]
struct State {
    found: Option<mpris::Found>,
    entries: Vec<sni::TrayEntry>,
    /// Tray item key to its id, while it lives.
    ids: HashMap<String, String>,
    next_id: u32,
    view: BackgroundView,
    /// Served pictures by asset key (`menubar/bgicon/<hash>.<ext>`): only
    /// the ones the current view names.
    icons: HashMap<String, Picture>,
    /// Theme lookups already done (a name that isn't there is `None`).
    theme: HashMap<String, Option<Picture>>,
}

/// Starts following the player and the tray. `changed` gets the whole
/// view whenever it changes.
pub fn start(changed: impl Fn(BackgroundView) + 'static) {
    let (media_cmds, media_rx) = async_channel::bounded(8);
    let (tray_cmds, tray_rx) = async_channel::bounded(8);
    let hub = Rc::new(Hub {
        state: RefCell::default(),
        media_cmds,
        tray_cmds,
        changed: Box::new(changed),
    });
    HUB.with(|h| *h.borrow_mut() = Some(hub.clone()));
    let weak: Weak<Hub> = Rc::downgrade(&hub);
    glib::MainContext::default().spawn_local(async move {
        mpris::run(
            move |found| {
                let Some(hub) = weak.upgrade() else {
                    return false;
                };
                hub.media_found(found);
                true
            },
            media_rx,
        )
        .await;
    });
    let weak: Weak<Hub> = Rc::downgrade(&hub);
    glib::MainContext::default().spawn_local(async move {
        sni::run(
            move |entries| {
                let Some(hub) = weak.upgrade() else {
                    return false;
                };
                hub.tray_found(entries);
                true
            },
            tray_rx,
        )
        .await;
    });
}

fn hub() -> Option<Rc<Hub>> {
    HUB.with(|h| h.borrow().clone())
}

/// What the menu bar shows now (what a page that just became ready is given).
pub fn view() -> BackgroundView {
    hub()
        .map(|h| h.state.borrow().view.clone())
        .unwrap_or_default()
}

/// A picture for `pikko://shell/<key>`: an item's icon, while the view
/// names it.
pub fn serve_icon(key: &str) -> Option<(glib::Bytes, String)> {
    let hub = hub()?;
    let st = hub.state.borrow();
    let (bytes, mime) = st.icons.get(key)?;
    Some((bytes.clone(), (*mime).to_owned()))
}

impl Hub {
    fn media_found(&self, found: Option<mpris::Found>) {
        self.state.borrow_mut().found = found;
        self.rebuild();
    }

    fn tray_found(&self, entries: Vec<sni::TrayEntry>) {
        self.state.borrow_mut().entries = entries;
        self.rebuild();
    }

    /// Makes the view from what the two services last said; sends it when
    /// it differs from the one sent.
    fn rebuild(&self) {
        let view = {
            let mut st = self.state.borrow_mut();
            let mut pictures: HashMap<String, Picture> = HashMap::new();

            let media = st.found.clone().and_then(|f| {
                let (name, icon_name) = app_of(&f.desktop_entry);
                let icon = icon_name
                    .and_then(|n| st.theme_picture(&n))
                    .map(|p| keep(&mut pictures, p));
                media_view(
                    &f.player,
                    &name.unwrap_or_else(|| f.player.identity.clone()),
                    icon,
                )
            });

            let entries = st.entries.clone();
            let mut live = Vec::new();
            let mut tray = Vec::new();
            for e in &entries {
                let Some(p) = tray_item(&e.raw) else { continue };
                live.push(e.key.clone());
                let id = st.id_for(&e.key);
                let icon = st.icon_of(&p).map(|pic| keep(&mut pictures, pic));
                tray.push(TrayView {
                    id,
                    title: p.title,
                    tooltip: p.tooltip,
                    icon,
                    attention: p.attention,
                    has_menu: p.has_menu,
                });
            }
            st.ids.retain(|k, _| live.contains(k));
            st.icons = pictures;
            if st.theme.len() > 64 {
                st.theme.clear();
            }
            let view = BackgroundView { media, tray };
            if st.view == view {
                return;
            }
            st.view = view.clone();
            view
        };
        (self.changed)(view);
    }
}

impl State {
    fn id_for(&mut self, key: &str) -> String {
        if let Some(id) = self.ids.get(key) {
            return id.clone();
        }
        self.next_id += 1;
        let id = format!("t{}", self.next_id);
        self.ids.insert(key.to_owned(), id.clone());
        id
    }

    fn key_of(&self, id: &str) -> Option<String> {
        self.ids
            .iter()
            .find(|(_, v)| *v == id)
            .map(|(k, _)| k.clone())
    }

    /// A theme icon's picture (looked up once per name).
    fn theme_picture(&mut self, name: &str) -> Option<Picture> {
        if let Some(p) = self.theme.get(name) {
            return p.clone();
        }
        let p = theme_icon(name);
        self.theme.insert(name.to_owned(), p.clone());
        p
    }

    /// An item's icon: its theme icon, else its pixmap drawn as PNG.
    fn icon_of(&mut self, p: &TrayParsed) -> Option<Picture> {
        if let Some(name) = &p.icon_name
            && let Some(pic) = self.theme_picture(name)
        {
            return Some(pic);
        }
        p.icon_png
            .as_ref()
            .map(|png| (glib::Bytes::from(png.as_slice()), "image/png"))
    }
}

/// Stores `p` to be served and returns the address the page uses (relative
/// to its own).
fn keep(pictures: &mut HashMap<String, Picture>, p: Picture) -> String {
    let mut h = DefaultHasher::new();
    p.0.as_ref().hash(&mut h);
    let ext = if p.1 == "image/svg+xml" { "svg" } else { "png" };
    let rel = format!("bgicon/{:016x}.{ext}", h.finish());
    pictures.insert(format!("menubar/{rel}"), p);
    rel
}

/// The icon theme's file for `name`, when it is a PNG or SVG of a sane
/// size. The name was checked (`clean_icon_name`) before it got here.
fn theme_icon(name: &str) -> Option<Picture> {
    let display = gdk::Display::default()?;
    let theme = gtk4::IconTheme::for_display(&display);
    if !theme.has_icon(name) {
        return None;
    }
    let icon = theme.lookup_icon(
        name,
        &[],
        32,
        1,
        gtk4::TextDirection::None,
        gtk4::IconLookupFlags::empty(),
    );
    let path = icon.file()?.path()?;
    let (mime, ok) = match path.extension()?.to_str()? {
        "png" => ("image/png", true),
        "svg" => ("image/svg+xml", true),
        _ => ("", false),
    };
    let meta = std::fs::metadata(&path).ok()?;
    if !ok || !meta.is_file() || meta.len() > MAX_ICON_FILE {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    Some((glib::Bytes::from_owned(bytes), mime))
}

/// An app's display name and icon name from its desktop entry, when it is
/// installed.
fn app_of(entry: &str) -> (Option<String>, Option<String>) {
    let Some(id) = desktop_id(entry) else {
        return (None, None);
    };
    let Some(app) = gio::AppInfo::all()
        .into_iter()
        .find(|a| a.id().is_some_and(|i| i == id.as_str()))
    else {
        return (None, None);
    };
    let icon = app.icon().and_then(|i| {
        i.downcast_ref::<gio::ThemedIcon>()
            .and_then(|t| t.names().first().map(|n| n.to_string()))
    });
    (Some(app.name().to_string()), icon)
}

/// A call from the menu bar (the host has checked the surface).
pub async fn handle(call: Call) -> Result<Value, String> {
    let hub = hub().ok_or(GONE)?;
    match call {
        Call::BackgroundMedia { action } => media(&hub, action).await,
        Call::BackgroundTrayActivate { id } => {
            let key = hub.state.borrow().key_of(&id).ok_or(GONE)?;
            let (reply, rx) = async_channel::bounded(1);
            send_tray(&hub, sni::Cmd::Activate { key, reply })?;
            let menu = answer(rx).await??;
            Ok(json!({ "menu": menu }))
        }
        Call::BackgroundTrayMenu { id } => {
            let key = hub.state.borrow().key_of(&id).ok_or(GONE)?;
            let (reply, rx) = async_channel::bounded(1);
            send_tray(&hub, sni::Cmd::Menu { key, reply })?;
            let rows = answer(rx).await??;
            Ok(json!({ "rows": rows }))
        }
        Call::BackgroundTrayChoose { id, row } => {
            let key = hub.state.borrow().key_of(&id).ok_or(GONE)?;
            let (reply, rx) = async_channel::bounded(1);
            send_tray(&hub, sni::Cmd::Choose { key, row, reply })?;
            answer(rx).await??;
            Ok(json!(true))
        }
        _ => Err(GONE.to_owned()),
    }
}

fn send_tray(hub: &Hub, cmd: sni::Cmd) -> Result<(), String> {
    hub.tray_cmds.try_send(cmd).map_err(|_| BUSY.to_owned())
}

/// The reply to a command, within a deadline.
async fn answer<T>(
    rx: async_channel::Receiver<Result<T, String>>,
) -> Result<Result<T, String>, String> {
    match timeout(std::time::Duration::from_secs(8), rx.recv()).await {
        Some(Ok(r)) => Ok(r),
        _ => Err(sni::NO_ANSWER.to_owned()),
    }
}

/// A button of the player's popover: only what the player allows.
async fn media(hub: &Hub, action: MediaAction) -> Result<Value, String> {
    let (found, view) = {
        let st = hub.state.borrow();
        (st.found.clone(), st.view.media.clone())
    };
    let (Some(found), Some(view)) = (found, view) else {
        return Err(NOT_PLAYING.to_owned());
    };
    let send = |cmd: mpris::Cmd| hub.media_cmds.try_send(cmd).map_err(|_| BUSY.to_owned());
    match action {
        MediaAction::Previous if view.can_previous => send(mpris::Cmd::Previous)?,
        MediaAction::Next if view.can_next => send(mpris::Cmd::Next)?,
        MediaAction::PlayPause if play_pause_allowed(&view) => send(mpris::Cmd::PlayPause)?,
        MediaAction::Open if found.player.can_raise => send(mpris::Cmd::Raise)?,
        MediaAction::Open if view.can_open => {
            let id = desktop_id(&found.desktop_entry).ok_or(NOT_ALLOWED)?;
            apps::launch(&id).await.map_err(|e| e.words().to_owned())?;
        }
        _ => return Err(NOT_ALLOWED.to_owned()),
    }
    Ok(json!(true))
}

/// Play when paused needs `CanPlay`; pause when playing needs `CanPause`.
fn play_pause_allowed(v: &MediaView) -> bool {
    match v.state {
        MediaState::Playing => v.can_pause,
        MediaState::Paused => v.can_play,
    }
}

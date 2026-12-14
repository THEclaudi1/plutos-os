//! The shell's `org.freedesktop.Notifications` server (spec 1.2) at
//! `/org/freedesktop/Notifications`, on the session bus, served by GIO on
//! the main loop. Apps' notifications go into the in-memory
//! [`NotificationStore`] (never saved, never sent to agentd); its closings
//! go back out as `NotificationClosed(id, reason)`, and actions the user
//! picks as `ActionInvoked(id, key)`.
//!
//! - `GetCapabilities` is exactly `actions`, `body`, `persistence`: no
//!   `body-markup`, `body-hyperlinks` or `body-images`, so apps send plain
//!   text, and anything that looks like markup is shown as those
//!   characters. `app_icon` and every hint but `desktop-entry` are ignored
//!   (no image is ever read or loaded).
//! - Outside text is made plain and short by the store; here it is only
//!   bounded before it is copied ([`MAX_TEXT_BYTES`], [`MAX_ACTION_PAIRS`]).
//! - Holds: Focus (GSettings `focus`, followed by the host) and the lock,
//!   which follows logind's `LockedHint` on this session
//!   ([`logind::watch_locked`], [`LockedHold`]).
//!
//! - Rules (Settings, Notifications & Focus): the per-app rules in
//!   `rules-json` and quiet hours (`quiet-hours`, `quiet-from`, `quiet-to`)
//!   of `org.pikkoos.notifications` are followed ([`Server::follow_rules`]);
//!   quiet hours are the store's `QuietHours` hold, checked again every
//!   [`QUIET_CHECK_SECONDS`]. Each banner shown for an app whose rule has
//!   sound on plays the chosen alert (`alert-sound`) once with `pw-play`
//!   and a fixed file, never through a shell. An app is known by the
//!   `desktop-entry` hint, or, without one, by an installed app of exactly
//!   its name; the ids of the apps that posted are left for Settings in
//!   [`notify_rules::seen_file`].
//!
//! Every change is reported to the host ([`Server::on_change`]), which
//! draws the banners and the history panel from [`Server::banners`] and
//! [`Server::history`] (plain text only) and sends the user's dismissals
//! and actions back through [`Server::dismiss`] and [`Server::invoke`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use gtk4::prelude::*;
use gtk4::{gio, glib};
use pikko_bridge::Event;
use pikko_shell_core::lock::LockedHold;
use pikko_shell_core::notify::{
    CloseReason, HoldReason, Incoming, NotificationStore, banners_event, history_event,
};
use pikko_syscore::notify_rules::{
    self, MAX_APPS, Rules, bare_id, in_quiet_hours, is_plain_id, parse_hhmm,
};

use crate::services::logind;

pub const NAME: &str = "org.freedesktop.Notifications";
pub const PATH: &str = "/org/freedesktop/Notifications";
pub const INTERFACE: &str = "org.freedesktop.Notifications";
/// What Pikko supports, exactly.
pub const CAPABILITIES: [&str; 3] = ["actions", "body", "persistence"];
/// `GetServerInformation`: name, vendor, version, spec version.
pub const SERVER_NAME: &str = "Plutos";
pub const VENDOR: &str = "Plutos OS";
pub const SPEC_VERSION: &str = "1.2";
/// Each string is cut to this many bytes (on a character boundary) before
/// it is copied: far more than the store keeps, so its "…" still shows.
pub const MAX_TEXT_BYTES: usize = 64 * 1024;
/// Action pairs read from `Notify`; the store keeps fewer.
pub const MAX_ACTION_PAIRS: usize = 16;
/// How often quiet hours are checked against the clock.
pub const QUIET_CHECK_SECONDS: u32 = 30;
/// The settings schema the rules and quiet hours live in.
const SCHEMA: &str = "org.pikkoos.notifications";
/// The alert sounds, by the value of `alert-sound` (`off` plays nothing).
const ALERT_FILES: [(&str, &str); 3] = [
    (
        "message",
        "/usr/share/sounds/freedesktop/stereo/message.oga",
    ),
    ("bell", "/usr/share/sounds/freedesktop/stereo/bell.oga"),
    (
        "complete",
        "/usr/share/sounds/freedesktop/stereo/complete.oga",
    ),
];
/// The most apps whose name is looked up (and remembered) for a desktop id.
const MAX_NAMES: usize = 256;
/// An alert's player is stopped after this long.
const ALERT_SECONDS: u32 = 5;

const XML: &str = r#"<node>
  <interface name="org.freedesktop.Notifications">
    <method name="GetCapabilities">
      <arg name="capabilities" type="as" direction="out"/>
    </method>
    <method name="Notify">
      <arg name="app_name" type="s" direction="in"/>
      <arg name="replaces_id" type="u" direction="in"/>
      <arg name="app_icon" type="s" direction="in"/>
      <arg name="summary" type="s" direction="in"/>
      <arg name="body" type="s" direction="in"/>
      <arg name="actions" type="as" direction="in"/>
      <arg name="hints" type="a{sv}" direction="in"/>
      <arg name="expire_timeout" type="i" direction="in"/>
      <arg name="id" type="u" direction="out"/>
    </method>
    <method name="CloseNotification">
      <arg name="id" type="u" direction="in"/>
    </method>
    <method name="GetServerInformation">
      <arg name="name" type="s" direction="out"/>
      <arg name="vendor" type="s" direction="out"/>
      <arg name="version" type="s" direction="out"/>
      <arg name="spec_version" type="s" direction="out"/>
    </method>
    <signal name="NotificationClosed">
      <arg name="id" type="u"/>
      <arg name="reason" type="u"/>
    </signal>
    <signal name="ActionInvoked">
      <arg name="id" type="u"/>
      <arg name="action_key" type="s"/>
    </signal>
  </interface>
</node>"#;

/// What the host does after each change (draws banners and history).
type OnChange = Box<dyn Fn()>;
/// What the shell does when the user picks an action on one of its own
/// notifications (the action's key).
type OnAction = Rc<dyn Fn(&str)>;

/// The server: the store, the bus connection its signals go out on, the
/// timer for the store's next deadline, and who to tell about changes.
#[derive(Default)]
pub struct Server {
    store: RefCell<NotificationStore>,
    conn: RefCell<Option<gio::DBusConnection>>,
    timer: RefCell<Option<glib::SourceId>>,
    on_change: RefCell<Option<OnChange>>,
    /// The shell's own notifications (a saved screenshot) and what their
    /// actions do; forgotten when they close.
    own: RefCell<std::collections::HashMap<u32, OnAction>>,
    /// Who holds notifications for the lock.
    locked: RefCell<LockedHold>,
    /// The rules and quiet hours' settings, once followed.
    settings: RefCell<Option<gio::Settings>>,
    /// An app's name, and the desktop id of the installed app of exactly
    /// that name (if any).
    names: RefCell<HashMap<String, Option<String>>>,
    /// Desktop ids of the apps that posted this session.
    seen: RefCell<Vec<String>>,
}

impl Server {
    pub fn new() -> Rc<Server> {
        Rc::new(Server::default())
    }

    /// Serves the interface on `conn` and takes the name (replacing a
    /// server that allows it), then follows logind's lock state.
    pub fn start(self: &Rc<Self>, conn: &gio::DBusConnection) -> Result<(), glib::Error> {
        let node = gio::DBusNodeInfo::for_xml(XML)?;
        let iface = node
            .lookup_interface(INTERFACE)
            .expect("the interface is in XML");
        let server = Rc::downgrade(self);
        // GDBus checks each call's arguments against the XML first.
        conn.register_object(PATH, &iface)
            .method_call(move |_, _, _, _, method, params, invocation| {
                let Some(server) = server.upgrade() else {
                    invocation.return_dbus_error(
                        "org.freedesktop.DBus.Error.Failed",
                        "the shell is stopping",
                    );
                    return;
                };
                match method {
                    "GetCapabilities" => {
                        invocation.return_value(Some(&(CAPABILITIES.to_vec(),).to_variant()));
                    }
                    "GetServerInformation" => invocation.return_value(Some(
                        &(SERVER_NAME, VENDOR, env!("CARGO_PKG_VERSION"), SPEC_VERSION)
                            .to_variant(),
                    )),
                    "Notify" => {
                        let id = server.notify(incoming(&params));
                        invocation.return_value(Some(&(id,).to_variant()));
                    }
                    "CloseNotification" => {
                        let id = params.child_value(0).get::<u32>().unwrap_or(0);
                        server.close(id, CloseReason::ClosedByCall);
                        invocation.return_value(None);
                    }
                    _ => invocation.return_dbus_error(
                        "org.freedesktop.DBus.Error.UnknownMethod",
                        &format!("no method {method}"),
                    ),
                }
            })
            .build()?;
        *self.conn.borrow_mut() = Some(conn.clone());
        gio::bus_own_name_on_connection(
            conn,
            NAME,
            gio::BusNameOwnerFlags::REPLACE,
            |_, _| {},
            |_, name| eprintln!("pikko-shell: another notification server has {name}"),
        );

        let server = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            logind::watch_locked(|locked| {
                let Some(server) = server.upgrade() else {
                    return false;
                };
                let held = server.locked.borrow_mut().hint(locked);
                server.set_hold(HoldReason::Locked, held);
                true
            })
            .await;
        });
        self.follow_rules();
        Ok(())
    }

    /// Follows the per-app rules and quiet hours in Pikko's settings (when
    /// the installed schema has them) from now on.
    fn follow_rules(self: &Rc<Self>) {
        let Some(settings) = rules_settings() else {
            return;
        };
        self.apply_rules(&settings);
        let server = Rc::downgrade(self);
        settings.connect_changed(None, move |s, key| {
            if matches!(
                key,
                "rules-json" | "quiet-hours" | "quiet-from" | "quiet-to"
            ) && let Some(server) = server.upgrade()
            {
                server.apply_rules(s);
            }
        });
        *self.settings.borrow_mut() = Some(settings);
        let server = Rc::downgrade(self);
        glib::timeout_add_seconds_local(QUIET_CHECK_SECONDS, move || {
            let Some(server) = server.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let settings = server.settings.borrow().clone();
            if let Some(s) = settings {
                server.update_quiet_hours(&s);
            }
            glib::ControlFlow::Continue
        });
    }

    /// Reads the rules (the defaults when they can't be trusted) and quiet
    /// hours again.
    fn apply_rules(self: &Rc<Self>, s: &gio::Settings) {
        let rules = Rules::parse(s.string("rules-json").as_str());
        self.store.borrow_mut().set_rules(rules);
        self.update_quiet_hours(s);
    }

    /// Turns the quiet-hours hold on or off to match the setting and the
    /// time now (nothing changes when it already does).
    fn update_quiet_hours(self: &Rc<Self>, s: &gio::Settings) {
        let times = (
            parse_hhmm(s.string("quiet-from").as_str()),
            parse_hhmm(s.string("quiet-to").as_str()),
        );
        let on = s.boolean("quiet-hours")
            && match times {
                (Some(from), Some(to)) => in_quiet_hours(from, to, chrono::Local::now().time()),
                _ => false,
            };
        if self.holding(HoldReason::QuietHours) != on {
            self.set_hold(HoldReason::QuietHours, on);
        }
    }

    /// The installed app's desktop id for an app that gave no
    /// `desktop-entry`: the one whose name is exactly `app_name` (not
    /// caring about capitals).
    fn desktop_id_for(&self, app_name: &str) -> Option<String> {
        let key = app_name.trim().to_lowercase();
        if key.is_empty() {
            return None;
        }
        if let Some(found) = self.names.borrow().get(&key) {
            return found.clone();
        }
        use gio::prelude::AppInfoExt;
        let found = gio::AppInfo::all()
            .into_iter()
            .filter(|a| a.should_show())
            .find(|a| a.name().to_lowercase() == key)
            .and_then(|a| a.id().map(|id| bare_id(id.as_str()).to_owned()))
            .filter(|id| is_plain_id(id));
        let mut names = self.names.borrow_mut();
        if names.len() < MAX_NAMES {
            names.insert(key, found.clone());
        }
        found
    }

    /// Remembers that the app `desktop_id` posted, for Settings' list.
    fn note_seen(&self, desktop_id: &str) {
        let id = bare_id(desktop_id);
        if !is_plain_id(id) {
            return;
        }
        let mut seen = self.seen.borrow_mut();
        if seen.len() >= MAX_APPS || seen.iter().any(|s| s == id) {
            return;
        }
        seen.push(id.to_owned());
        if let Some(file) = notify_rules::seen_file()
            && let Ok(json) = serde_json::to_string(&*seen)
        {
            // Only a list of ids; the folder is the person's own runtime
            // folder. A failure only leaves the page's list shorter.
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let tmp = file.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, &file);
            }
        }
    }

    /// Plays the chosen alert once, with `pw-play` and a fixed file. Nothing
    /// for `off`, or when the setting is not there.
    fn play_alert(&self) {
        let choice = self
            .settings
            .borrow()
            .as_ref()
            .map(|s| s.string("alert-sound").to_string());
        let Some(file) = choice.and_then(|c| {
            ALERT_FILES
                .iter()
                .find(|(name, _)| *name == c)
                .map(|(_, file)| *file)
        }) else {
            return;
        };
        let program = pw_play();
        let argv: [&OsStr; 2] = [program.as_os_str(), OsStr::new(file)];
        let Ok(proc) = gio::Subprocess::newv(
            &argv,
            gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE,
        ) else {
            return;
        };
        // A player that hangs is stopped.
        glib::timeout_add_seconds_local_once(ALERT_SECONDS, move || proc.force_exit());
    }

    /// A notification arrived: stored, and its id returned.
    pub fn notify(self: &Rc<Self>, mut n: Incoming) -> u32 {
        if n.desktop_entry.is_none() {
            n.desktop_entry = self.desktop_id_for(&n.app_name);
        }
        if let Some(id) = n.desktop_entry.as_deref() {
            self.note_seen(id);
        }
        let id = self.store.borrow_mut().notify(n, Instant::now());
        self.changed();
        id
    }

    /// One of the shell's own notifications: its actions run `on_action`
    /// in the shell (no `ActionInvoked` goes out for it).
    pub fn notify_own(self: &Rc<Self>, n: Incoming, on_action: impl Fn(&str) + 'static) -> u32 {
        let id = self.store.borrow_mut().notify(n, Instant::now());
        self.own.borrow_mut().insert(id, Rc::new(on_action));
        self.changed();
        id
    }

    /// Closes `id` (nothing if it isn't open).
    pub fn close(self: &Rc<Self>, id: u32, reason: CloseReason) {
        self.store.borrow_mut().close(id, reason);
        self.changed();
    }

    /// `f` runs after every change (a notification arrives, closes, leaves
    /// the screen or is held). It must not call back into the server's
    /// changing methods; reading ([`banners`](Self::banners),
    /// [`history`](Self::history)) is fine.
    pub fn on_change(&self, f: impl Fn() + 'static) {
        *self.on_change.borrow_mut() = Some(Box::new(f));
    }

    /// The banners on screen, as the `banners` event.
    pub fn banners(&self) -> Event {
        banners_event(&self.store.borrow())
    }

    /// Every notification in memory, as the `history` event.
    pub fn history(&self) -> Event {
        history_event(&self.store.borrow())
    }

    /// Whether any banner is on screen.
    pub fn has_banners(&self) -> bool {
        !self.store.borrow().banners().is_empty()
    }

    /// The user dismissed `id`.
    pub fn dismiss(self: &Rc<Self>, id: u32) {
        self.close(id, CloseReason::Dismissed);
    }

    /// The history panel's Clear all: every notification is dismissed.
    pub fn clear_all(self: &Rc<Self>) {
        self.store.borrow_mut().clear_all();
        self.changed();
    }

    /// The user picked the action `key` of `id`: `ActionInvoked(id, key)`
    /// (or, for the shell's own, what it does), then it is dismissed. False
    /// (nothing sent or done) unless `id` is open and has that action.
    pub fn invoke(self: &Rc<Self>, id: u32, key: &str) -> bool {
        if !self.store.borrow().has_action(id, key) {
            return false;
        }
        let own = self.own.borrow().get(&id).cloned();
        match own {
            Some(f) => f(key),
            None => self.emit("ActionInvoked", &(id, key).to_variant()),
        }
        self.dismiss(id);
        true
    }

    /// Turns a hold on or off.
    pub fn set_hold(self: &Rc<Self>, reason: HoldReason, on: bool) {
        self.store.borrow_mut().set_hold(reason, on);
        self.changed();
    }

    /// Whether the hold `reason` is on.
    pub fn holding(&self, reason: HoldReason) -> bool {
        self.store.borrow().holding(reason)
    }

    /// Banners on screen, notifications held, and notifications in
    /// memory (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn counts(&self) -> (u32, u32, u32) {
        let store = self.store.borrow();
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        let all = store.history().iter().map(|(_, items)| items.len()).sum();
        (count(store.banners().len()), store.held(), count(all))
    }

    /// Brings the store up to now, sends its closings, and sets the timer
    /// for its next deadline.
    fn changed(self: &Rc<Self>) {
        let now = Instant::now();
        let (closed, next, sounds) = {
            let mut store = self.store.borrow_mut();
            let closed = store.tick(now);
            (closed, store.next_deadline(), store.take_sounds())
        };
        for _ in 0..sounds.min(pikko_shell_core::notify::MAX_BANNERS) {
            self.play_alert();
        }
        for (id, reason) in closed {
            self.own.borrow_mut().remove(&id);
            self.emit("NotificationClosed", &(id, reason.code()).to_variant());
        }
        if let Some(source) = self.timer.borrow_mut().take() {
            source.remove();
        }
        if let Some(at) = next {
            let server = Rc::downgrade(self);
            let source =
                glib::timeout_add_local_once(at.saturating_duration_since(now), move || {
                    if let Some(server) = server.upgrade() {
                        // This source is done; don't remove it again.
                        server.timer.borrow_mut().take();
                        server.changed();
                    }
                });
            *self.timer.borrow_mut() = Some(source);
        }
        // Last: the host may take a while (opening the banners' view).
        if let Some(f) = self.on_change.borrow().as_ref() {
            f();
        }
    }

    fn emit(&self, signal: &str, args: &glib::Variant) {
        if let Some(conn) = self.conn.borrow().as_ref()
            && let Err(e) = conn.emit_signal(None, PATH, INTERFACE, signal, Some(args))
        {
            eprintln!("pikko-shell: {signal} not sent: {e}");
        }
    }
}

/// `org.pikkoos.notifications`, when the installed schema has every key
/// read here (an older one would abort the process on an unknown key).
fn rules_settings() -> Option<gio::Settings> {
    let source = gio::SettingsSchemaSource::default()?;
    let schema = source.lookup(SCHEMA, true)?;
    [
        "rules-json",
        "quiet-hours",
        "quiet-from",
        "quiet-to",
        "alert-sound",
    ]
    .iter()
    .all(|k| schema.has_key(k))
    .then(|| gio::Settings::new(SCHEMA))
}

/// `pw-play`: from `/usr/bin`, or (test hooks only) the folder
/// `PIKKO_TEST_AUDIO_BIN` names.
fn pw_play() -> PathBuf {
    #[cfg(feature = "test-hooks")]
    if let Some(dir) = std::env::var_os("PIKKO_TEST_AUDIO_BIN").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir).join("pw-play");
    }
    PathBuf::from("/usr/bin/pw-play")
}

/// `Notify`'s arguments (GDBus has checked them against the XML).
fn incoming(params: &glib::Variant) -> Incoming {
    let text = |i: usize| {
        params
            .try_child_value(i)
            .and_then(|v| v.str().map(|s| bounded(s).to_owned()))
            .unwrap_or_default()
    };
    let mut strings = params
        .try_child_value(5)
        .map(|v| {
            v.array_iter_str()
                .map(|it| {
                    it.take(MAX_ACTION_PAIRS * 2)
                        .map(|s| bounded(s).to_owned())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
        .unwrap_or_default()
        .into_iter();
    let mut actions = Vec::new();
    while let (Some(key), Some(label)) = (strings.next(), strings.next()) {
        actions.push((key, label));
    }
    let desktop_entry = params.try_child_value(6).and_then(|hints| {
        glib::VariantDict::new(Some(&hints))
            .lookup_value("desktop-entry", Some(glib::VariantTy::STRING))
            .and_then(|v| v.str().map(|s| bounded(s).to_owned()))
    });
    // The `urgency` hint is a byte: 2 is critical.
    let critical = params
        .try_child_value(6)
        .and_then(|hints| {
            glib::VariantDict::new(Some(&hints))
                .lookup_value("urgency", Some(glib::VariantTy::BYTE))
                .and_then(|v| v.get::<u8>())
        })
        .is_some_and(|u| u == 2);
    Incoming {
        app_name: text(0),
        replaces_id: params
            .try_child_value(1)
            .and_then(|v| v.get::<u32>())
            .unwrap_or(0),
        summary: text(3),
        body: text(4),
        actions,
        expire_timeout: params
            .try_child_value(7)
            .and_then(|v| v.get::<i32>())
            .unwrap_or(-1),
        desktop_entry,
        critical,
    }
}

/// At most [`MAX_TEXT_BYTES`] of `s`, cut on a character boundary.
fn bounded(s: &str) -> &str {
    if s.len() <= MAX_TEXT_BYTES {
        return s;
    }
    let mut end = MAX_TEXT_BYTES;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

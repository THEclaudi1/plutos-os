//! The screen reader (Settings, Accessibility): while
//! `org.gnome.desktop.a11y.applications screen-reader-enabled` is true the
//! shell runs `orca`, in a transient scope of its own named exactly
//! `pikko-orca.scope` (Task 20A's keyboard-monitor check looks for that
//! name); false stops it.
//!
//! The command is fixed (no arguments, no shell). Orca gets the apps'
//! restricted Wayland socket, never the shell's real one, and none at all
//! when the session has not set one.
//!
//! Starting and stopping take turns: while one is under way a change only
//! sets a flag, and the setting is looked at again when it is done, so an old
//! stop can never stop a newer start. A screen reader that exits by itself is
//! not started again until the setting is switched off and on.
//!
//! Test hook: `PIKKO_TEST_ORCA_BIN` names a stand-in for `orca`.

use std::cell::{Cell, RefCell};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::time::Duration;

use gtk4::gio::{self, prelude::*};
use gtk4::glib;

use crate::services::systemd;

pub const SCHEMA: &str = "org.gnome.desktop.a11y.applications";
pub const KEY: &str = "screen-reader-enabled";
const ORCA: &str = "/usr/bin/orca";
/// How often a screen reader that exited by itself is noticed.
const REAP: Duration = Duration::from_secs(3);

fn orca_bin() -> String {
    #[cfg(feature = "test-hooks")]
    if let Some(p) = std::env::var("PIKKO_TEST_ORCA_BIN")
        .ok()
        .filter(|p| !p.is_empty())
    {
        return p;
    }
    ORCA.to_string()
}

/// `settings` for `SCHEMA`, when the installed schema has the key (an
/// unknown schema or key would abort the process).
pub fn open(schema: &str, key: &str) -> Option<gio::Settings> {
    let found = gio::SettingsSchemaSource::default()?.lookup(schema, true)?;
    found.has_key(key).then(|| gio::Settings::new(schema))
}

pub struct Driver {
    settings: gio::Settings,
    child: RefCell<Option<Child>>,
    /// A start or a stop is under way.
    busy: Cell<bool>,
    /// The program exited on its own; wait for the setting to go false.
    gave_up: Cell<bool>,
}

impl Driver {
    pub fn new() -> Option<Rc<Driver>> {
        Some(Rc::new(Driver {
            settings: open(SCHEMA, KEY)?,
            child: RefCell::new(None),
            busy: Cell::new(false),
            gave_up: Cell::new(false),
        }))
    }

    fn running(&self) -> bool {
        let mut c = self.child.borrow_mut();
        match c.as_mut().map(|ch| ch.try_wait()) {
            Some(Ok(None)) => true,
            Some(_) => {
                // Gone by itself.
                *c = None;
                self.gave_up.set(true);
                false
            }
            None => false,
        }
    }

    /// Makes what runs match the setting.
    pub fn sync(self: &Rc<Self>) {
        if self.busy.get() {
            return;
        }
        let want = self.settings.boolean(KEY);
        if !want {
            self.gave_up.set(false);
        }
        let running = self.running();
        if want && !running && !self.gave_up.get() {
            self.start();
        } else if !want && running {
            self.stop();
        }
    }

    fn start(self: &Rc<Self>) {
        self.busy.set(true);
        let me = self.clone();
        glib::MainContext::default().spawn_local(async move {
            let socket = systemd::apps_wayland_display().await;
            let mut cmd = Command::new(orca_bin());
            cmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            match socket {
                Some(s) => {
                    cmd.env("WAYLAND_DISPLAY", s);
                }
                None => {
                    cmd.env_remove("WAYLAND_DISPLAY");
                }
            }
            match cmd.spawn() {
                Ok(child) => {
                    let pid = child.id();
                    *me.child.borrow_mut() = Some(child);
                    if let Err(e) =
                        systemd::scope_fixed(systemd::ORCA_SCOPE, pid, "Plutos screen reader").await
                    {
                        // It runs; it just shares the shell's cgroup.
                        eprintln!("pikko-shell: no scope for the screen reader: {e}");
                    }
                }
                Err(e) => {
                    eprintln!("pikko-shell: the screen reader did not start: {e}");
                    me.gave_up.set(true);
                }
            }
            me.busy.set(false);
            me.sync();
        });
    }

    fn stop(self: &Rc<Self>) {
        let Some(mut child) = self.child.borrow_mut().take() else {
            return;
        };
        self.busy.set(true);
        let me = self.clone();
        glib::MainContext::default().spawn_local(async move {
            if let Err(e) = systemd::stop_scope(systemd::ORCA_SCOPE).await {
                eprintln!("pikko-shell: {e}");
            }
            // The scope's stop ends it; this is for a start with no scope.
            let _ = child.kill();
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            me.busy.set(false);
            me.sync();
        });
    }
}

/// Follows the setting for the shell's life.
pub fn start() {
    let Some(driver) = Driver::new() else {
        return;
    };
    let changed = driver.clone();
    driver
        .settings
        .connect_changed(Some(KEY), move |_, _| changed.sync());
    driver.sync();
    glib::timeout_add_local(REAP, move || {
        driver.sync();
        glib::ControlFlow::Continue
    });
}

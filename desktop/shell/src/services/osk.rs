//! The on-screen keyboard (Settings, Accessibility): while
//! `org.gnome.desktop.a11y.applications screen-keyboard-enabled` is true and
//! no computer-control session runs, the shell runs
//! `wvkbd-mobintl -L 300` on its own (trusted) Wayland socket, which the
//! program needs for the virtual keyboard and layer-shell protocols the apps'
//! restricted socket never offers. False, or a computer-control session
//! starting, stops it; it comes back when the session is over.
//!
//! "No session runs" is [`CcActive`]. Production is [`NeverActive`] until the
//! computer-control guard's bar state is wired in (a small follow-up listed
//! under Cross-plan edits). With test hooks [`FileCcActive`] is true while the
//! file named by `PIKKO_CC_ACTIVE_FILE` exists.
//!
//! A keyboard that exits by itself is not started again until the setting is
//! switched off and on, so a broken program cannot loop.
//!
//! Test hook: `PIKKO_TEST_OSK_BIN` names a stand-in for `wvkbd-mobintl`.

use std::cell::{Cell, RefCell};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::time::Duration;

use gtk4::gio::prelude::*;
use gtk4::glib;

use crate::services::orca::open;

const SCHEMA: &str = "org.gnome.desktop.a11y.applications";
const KEY: &str = "screen-keyboard-enabled";
const WVKBD: &str = "/usr/bin/wvkbd-mobintl";
/// The keyboard's height in pixels (`-L`).
const HEIGHT: &str = "300";
/// How often the child and the computer-control state are looked at.
const LOOK: Duration = Duration::from_secs(2);

/// Whether a computer-control session runs now.
pub trait CcActive {
    fn active(&self) -> bool;
}

/// Production until the guard's bar state is wired in.
pub struct NeverActive;

impl CcActive for NeverActive {
    fn active(&self) -> bool {
        false
    }
}

/// Test hooks: a session runs while the named file exists.
#[cfg(feature = "test-hooks")]
pub struct FileCcActive(pub std::path::PathBuf);

#[cfg(feature = "test-hooks")]
impl CcActive for FileCcActive {
    fn active(&self) -> bool {
        self.0.exists()
    }
}

fn wvkbd_bin() -> String {
    #[cfg(feature = "test-hooks")]
    if let Some(p) = std::env::var("PIKKO_TEST_OSK_BIN")
        .ok()
        .filter(|p| !p.is_empty())
    {
        return p;
    }
    WVKBD.to_string()
}

pub struct Driver {
    settings: gtk4::gio::Settings,
    cc: Rc<dyn CcActive>,
    child: RefCell<Option<Child>>,
    /// The program exited on its own; wait for the setting to go false.
    gave_up: Cell<bool>,
}

impl Driver {
    pub fn new(cc: Rc<dyn CcActive>) -> Option<Rc<Driver>> {
        Some(Rc::new(Driver {
            settings: open(SCHEMA, KEY)?,
            cc,
            child: RefCell::new(None),
            gave_up: Cell::new(false),
        }))
    }

    fn running(&self) -> bool {
        let mut c = self.child.borrow_mut();
        match c.as_mut().map(|ch| ch.try_wait()) {
            Some(Ok(None)) => true,
            Some(_) => {
                *c = None;
                self.gave_up.set(true);
                false
            }
            None => false,
        }
    }

    fn stop(&self) {
        if let Some(mut child) = self.child.borrow_mut().take() {
            let _ = child.kill();
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }

    /// Makes what runs match the setting and the computer-control state.
    pub fn sync(&self) {
        let enabled = self.settings.boolean(KEY);
        if !enabled {
            self.gave_up.set(false);
        }
        let want = enabled && !self.cc.active();
        let running = self.running();
        if want && !running && !self.gave_up.get() {
            self.start();
        } else if !want && running {
            self.stop();
        }
    }

    fn start(&self) {
        // The shell's own socket is the trusted one.
        let Some(display) = std::env::var("WAYLAND_DISPLAY")
            .ok()
            .filter(|d| !d.is_empty())
        else {
            eprintln!("pikko-shell: no Wayland socket for the on-screen keyboard");
            self.gave_up.set(true);
            return;
        };
        match Command::new(wvkbd_bin())
            .args(["-L", HEIGHT])
            .env("WAYLAND_DISPLAY", display)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => *self.child.borrow_mut() = Some(child),
            Err(e) => {
                eprintln!("pikko-shell: the on-screen keyboard did not start: {e}");
                self.gave_up.set(true);
            }
        }
    }
}

fn cc_state() -> Rc<dyn CcActive> {
    #[cfg(feature = "test-hooks")]
    if let Some(f) = std::env::var_os("PIKKO_CC_ACTIVE_FILE").filter(|f| !f.is_empty()) {
        return Rc::new(FileCcActive(f.into()));
    }
    Rc::new(NeverActive)
}

/// Follows the setting (and the computer-control state) for the shell's life.
pub fn start() {
    let Some(driver) = Driver::new(cc_state()) else {
        return;
    };
    let changed = driver.clone();
    driver
        .settings
        .connect_changed(Some(KEY), move |_, _| changed.sync());
    driver.sync();
    glib::timeout_add_local(LOOK, move || {
        driver.sync();
        glib::ControlFlow::Continue
    });
}

//! The colour scheme driver (Settings, Appearance). `org.pikkoos.appearance
//! scheme-mode` is `follow`, `light`, `dark` or `auto`; this writes
//! `org.gnome.desktop.interface color-scheme` (`prefer-dark` or `default`)
//! from `schedule::scheme_for` at start, every minute and whenever the mode
//! changes.
//!
//! - `follow` writes nothing: whatever the person's own tools last set
//!   (`prefer-light`, say, after converting from another desktop) stays.
//! - `auto` is dark from sunset to sunrise in the computer's zone (7 pm to
//!   7 am without a known position), from the same clock as the wallpaper
//!   ([`crate::services::clock::Clock`]).
//! - A value is written only when it differs from what is stored, so a quiet
//!   minute changes nothing and wakes nobody.

use std::rc::Rc;
use std::time::Duration;

use gtk4::gio::{self, prelude::*};
use gtk4::glib;
use pikko_syscore::schedule::{ColorScheme, SchemeMode, scheme_for};

use crate::services::clock::{Clock, zone_view};

const APPEARANCE: &str = "org.pikkoos.appearance";
const INTERFACE: &str = "org.gnome.desktop.interface";

/// How often the scheme is looked at: a minute (under test hooks,
/// `PIKKO_SCHEME_TICK_S` seconds, so a rig doesn't wait).
pub fn tick_period() -> Duration {
    #[cfg(feature = "test-hooks")]
    if let Some(s) = std::env::var("PIKKO_SCHEME_TICK_S")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|s| (1..=60).contains(s))
    {
        return Duration::from_secs(s);
    }
    Duration::from_secs(60)
}

pub struct Driver {
    appearance: gio::Settings,
    interface: gio::Settings,
    clock: Rc<dyn Clock>,
}

/// The settings object for `schema` when it and `key` are installed (a
/// missing schema or key would abort the process).
fn settings_with(schema: &str, key: &str) -> Option<gio::Settings> {
    let source = gio::SettingsSchemaSource::default()?;
    let found = source.lookup(schema, true)?;
    found.has_key(key).then(|| gio::Settings::new(schema))
}

impl Driver {
    /// `None` when either schema is missing the key (nothing to drive).
    pub fn new(clock: Rc<dyn Clock>) -> Option<Driver> {
        Some(Driver {
            appearance: settings_with(APPEARANCE, "scheme-mode")?,
            interface: settings_with(INTERFACE, "color-scheme")?,
            clock,
        })
    }

    fn mode(&self) -> SchemeMode {
        match self.appearance.string("scheme-mode").as_str() {
            "light" => SchemeMode::Light,
            "dark" => SchemeMode::Dark,
            "auto" => SchemeMode::Auto,
            _ => SchemeMode::Follow,
        }
    }

    /// One look: writes `color-scheme` when the mode says what it should be
    /// and it is not that already. `follow` writes nothing.
    pub fn apply(&self) {
        let mode = self.mode();
        // The sun is only worked out for the mode that uses it.
        let (now, sun) = if mode == SchemeMode::Auto {
            zone_view(self.clock.as_ref())
        } else {
            (self.clock.now().time(), None)
        };
        let Some(want) = scheme_for(mode, sun, now) else {
            return;
        };
        let value = match want {
            ColorScheme::Dark => "prefer-dark",
            ColorScheme::Light => "default",
        };
        if self.interface.string("color-scheme") == value {
            return;
        }
        if self.interface.set_string("color-scheme", value).is_err() {
            eprintln!("pikko-shell: could not set the colour scheme");
        }
    }

    /// Looks now, then every minute and whenever the mode changes. The
    /// driver lives as long as the shell.
    pub fn start(self: Rc<Self>) {
        self.apply();
        let timer = self.clone();
        glib::timeout_add_local(tick_period(), move || {
            timer.apply();
            glib::ControlFlow::Continue
        });
        let changed = self.clone();
        self.appearance
            .connect_changed(Some("scheme-mode"), move |_, _| changed.apply());
    }
}

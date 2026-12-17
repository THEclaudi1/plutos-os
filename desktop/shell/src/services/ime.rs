//! Typing by sound (Settings, Language & region). `org.pikkoos.input fcitx5`
//! says whether the person has chosen an input method; this starts and stops
//! the user unit `pikko-fcitx5.service` (the fixed name in
//! [`systemd::FCITX_UNIT`]) to match, at start and whenever the setting
//! changes. With no input method chosen the unit is not running and uses no
//! memory. The unit has `ConditionFileIsExecutable=/usr/bin/fcitx5`, so
//! without fcitx5 installed a start is a quiet no-op.
//!
//! Only the setting is read. The profile fcitx5 uses is written by Settings.

use std::cell::Cell;
use std::rc::Rc;

use gtk4::gio::{self, prelude::*};
use gtk4::glib;

use super::systemd;

pub const SCHEMA: &str = "org.pikkoos.input";
const KEY: &str = "fcitx5";

pub struct Driver {
    settings: gio::Settings,
    /// What the unit was last asked to be, so a repeat changes nothing.
    wanted: Cell<Option<bool>>,
}

impl Driver {
    /// `None` when the installed schema doesn't have the key (an older one
    /// would abort the process on an unknown key).
    pub fn new() -> Option<Driver> {
        let source = gio::SettingsSchemaSource::default()?;
        let schema = source.lookup(SCHEMA, true)?;
        schema.has_key(KEY).then(|| Driver {
            settings: gio::Settings::new(SCHEMA),
            wanted: Cell::new(None),
        })
    }

    /// Makes the unit follow the setting.
    fn apply(&self) {
        let on = self.settings.boolean(KEY);
        let before = self.wanted.replace(Some(on));
        if before == Some(on) {
            return;
        }
        // At start with nothing chosen there is nothing to stop.
        if before.is_none() && !on {
            return;
        }
        glib::MainContext::default().spawn_local(async move {
            let result = if on {
                // A unit that failed too often won't start until it is reset.
                let _ = systemd::reset_failed_unit(systemd::FCITX_UNIT).await;
                systemd::start_unit(systemd::FCITX_UNIT).await
            } else {
                systemd::stop_unit(systemd::FCITX_UNIT).await
            };
            if let Err(e) = result {
                eprintln!("pikko-shell: typing by sound: {e}");
            }
        });
    }

    /// Looks now and whenever the setting changes. The driver lives as long
    /// as the shell.
    pub fn start(self: Rc<Self>) {
        self.apply();
        let changed = self.clone();
        self.settings
            .connect_changed(Some(KEY), move |_, _| changed.apply());
    }
}

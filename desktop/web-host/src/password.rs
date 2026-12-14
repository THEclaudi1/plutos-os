//! The native password field: a `gtk::PasswordEntry` drawn over a web view.
//! Whatever is typed goes straight to the caller as a [`SecretString`]; the
//! entry is cleared right after it is read; nothing is logged or emitted.

use gtk4::prelude::*;
use gtk4::{gdk, glib};
use secrecy::SecretString;

/// The password (or key) entry. Cheap to clone; clones are the same field.
#[derive(Clone)]
pub struct PasswordField {
    entry: gtk4::PasswordEntry,
}

fn keyboard() -> Option<gdk::Device> {
    gdk::Display::default()?.default_seat()?.keyboard()
}

impl Default for PasswordField {
    fn default() -> Self {
        Self::new()
    }
}

impl PasswordField {
    /// A field whose accessible name is "Password".
    pub fn new() -> PasswordField {
        Self::labelled("Password")
    }

    /// A field with another accessible name (the first-run "Key" field).
    pub fn labelled(label: &str) -> PasswordField {
        let entry = gtk4::PasswordEntry::new();
        // The show-text toggle.
        entry.set_show_peek_icon(true);
        entry.update_property(&[gtk4::accessible::Property::Label(label)]);
        PasswordField { entry }
    }

    /// The entry, to place over a web view (`NativeSlots::place`) or focus.
    pub fn entry(&self) -> &gtk4::PasswordEntry {
        &self.entry
    }

    pub fn widget(&self) -> gtk4::Widget {
        self.entry.clone().upcast()
    }

    /// Calls `f` with the text when Enter is pressed on a non-empty field.
    /// The entry is cleared right after the text is read; an empty field
    /// does not call `f`.
    pub fn connect_submit(&self, f: impl Fn(SecretString) + 'static) {
        self.entry.connect_activate(move |entry| {
            let text = entry.text();
            if text.is_empty() {
                return;
            }
            let secret = SecretString::from(text.to_string());
            drop(text);
            entry.set_text("");
            f(secret);
        });
    }

    /// Like [`PasswordField::connect_submit`], but an empty field is submitted
    /// too: the lock screen lets PAM decide (a user with no password unlocks).
    pub fn connect_submit_even_empty(&self, f: impl Fn(SecretString) + 'static) {
        self.entry.connect_activate(move |entry| {
            let secret = SecretString::from(entry.text().to_string());
            entry.set_text("");
            f(secret);
        });
    }

    /// Insensitive while PAM (or the key check) runs.
    pub fn set_busy(&self, on: bool) {
        self.entry.set_sensitive(!on);
    }

    /// Whether Caps Lock is on now (false when there is no keyboard).
    pub fn caps_lock_on(&self) -> bool {
        keyboard().is_some_and(|k| k.is_caps_locked())
    }

    /// Calls `f(on)` whenever Caps Lock changes (the plain warning's cue).
    /// Returns the keyboard and the handler to pass to
    /// [`PasswordField::stop_caps_watch`] when the field goes away; `None`
    /// when there is no keyboard to watch.
    pub fn connect_caps_changed(
        &self,
        f: impl Fn(bool) + 'static,
    ) -> Option<(gdk::Device, glib::SignalHandlerId)> {
        let kb = keyboard()?;
        let id = kb.connect_caps_lock_state_notify(move |k| f(k.is_caps_locked()));
        Some((kb, id))
    }

    pub fn stop_caps_watch(watch: (gdk::Device, glib::SignalHandlerId)) {
        watch.0.disconnect(watch.1);
    }
}

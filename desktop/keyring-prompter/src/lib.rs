//! Pikko's keyring prompter: owns `org.gnome.keyring.SystemPrompter` (one
//! prompt at a time) and `org.gnome.keyring.PrivatePrompter` (several) on
//! the session bus, so gnome-keyring's "unlock the login keyring" and
//! "confirm" questions are asked in the shell's own card instead of by
//! `gcr-prompter`. The stock prompter stays installed and is never started
//! while Pikko owns the names, so going back to GNOME works unchanged.
//!
//! No Rust crate binds gcr 3, so this is hand-written FFI ([`ffi`]) plus a
//! `GcrPrompt` implemented with glib's subclass support ([`prompt`]).
//! libgcr's `GcrSystemPrompter` speaks gnome-keyring's D-Bus protocol and
//! its secret exchange; this crate only implements the prompt interface.
//!
//! Linux only. Everything here runs on the GLib main loop of the thread
//! that calls [`register`].

#![cfg(target_os = "linux")]

mod ffi;
mod prompt;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use async_trait::async_trait;
use glib::translate::*;
use secrecy::SecretString;

const SYSTEM_NAME: &str = "org.gnome.keyring.SystemPrompter";
const PRIVATE_NAME: &str = "org.gnome.keyring.PrivatePrompter";
/// A taken name is tried again this often.
const RETRY: Duration = Duration::from_secs(30);

/// One question from gnome-keyring, as gcr hands it over. The texts are
/// outside text: show them as plain text, never as markup.
#[derive(Debug, Clone)]
pub struct KeyringRequest {
    pub title: String,
    pub message: String,
    pub description: String,
    pub warning: String,
    pub choice_label: String,
    pub password_new: bool,
    pub continue_label: String,
    pub cancel_label: String,
    /// Where the UI records the state of the choice box when the person
    /// answers (gcr reads it back as `choice-chosen`). Only meaningful when
    /// `choice_label` is not empty.
    pub choice_chosen: Arc<AtomicBool>,
}

/// What shows the questions. Called on the main loop; an implementation may
/// answer from anywhere. Dropping the returned future must take the card
/// away.
#[async_trait]
pub trait KeyringUi: Send + Sync {
    /// Asks for a password (twice for `password_new`, which returns the one
    /// both fields hold). `None` is a cancel.
    async fn password(&self, r: &KeyringRequest) -> Option<SecretString>;
    /// Asks for a yes or no. `true` is the continue button.
    async fn confirm(&self, r: &KeyringRequest) -> bool;
    /// The request was closed by gcr (its client went away, or it is done).
    fn close(&self);
}

#[derive(Debug)]
pub enum KeyringError {
    /// No session bus connection.
    Bus(String),
}

impl std::fmt::Display for KeyringError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeyringError::Bus(e) => write!(f, "no session bus for the keyring prompter: {e}"),
        }
    }
}

impl std::error::Error for KeyringError {}

/// One prompter and the bus name it should own.
struct Service {
    name: &'static str,
    conn: gio::DBusConnection,
    prompter: *mut ffi::GcrSystemPrompter,
    owner: RefCell<Option<gio::OwnerId>>,
    /// The "name taken" line is logged once.
    logged: Cell<bool>,
    stopped: Cell<bool>,
}

impl Service {
    fn new(
        name: &'static str,
        mode: std::os::raw::c_int,
        conn: gio::DBusConnection,
    ) -> Rc<Service> {
        // The prompter exports its object on the connection before the name
        // is owned, so a request that arrives the moment the name is ours
        // has somewhere to go.
        let prompter = unsafe {
            let p = ffi::gcr_system_prompter_new(mode, prompt::prompt_type().into_glib());
            ffi::gcr_system_prompter_register(p, conn.to_glib_none().0);
            p
        };
        Rc::new(Service {
            name,
            conn,
            prompter,
            owner: RefCell::new(None),
            logged: Cell::new(false),
            stopped: Cell::new(false),
        })
    }

    /// Asks for the name without queueing: if the stock prompter has it, the
    /// loss is logged once and the ask is repeated every 30 s.
    fn own(self: &Rc<Self>) {
        if self.stopped.get() {
            return;
        }
        if let Some(old) = self.owner.borrow_mut().take() {
            gio::bus_unown_name(old);
        }
        let me = Rc::downgrade(self);
        let id = gio::bus_own_name_on_connection(
            &self.conn,
            self.name,
            gio::BusNameOwnerFlags::DO_NOT_QUEUE,
            |_, _| {},
            move |_, _| {
                let Some(me) = me.upgrade() else { return };
                if me.stopped.get() {
                    return;
                }
                if !me.logged.replace(true) {
                    eprintln!(
                        "pikko-keyring-prompter: {} is taken (the stock prompter is running?); trying again every {} s",
                        me.name,
                        RETRY.as_secs()
                    );
                }
                let again = Rc::downgrade(&me);
                glib::timeout_add_local_once(RETRY, move || {
                    if let Some(s) = again.upgrade() {
                        s.own();
                    }
                });
            },
        );
        *self.owner.borrow_mut() = Some(id);
    }

    fn stop(&self) {
        self.stopped.set(true);
        if let Some(id) = self.owner.borrow_mut().take() {
            gio::bus_unown_name(id);
        }
        unsafe {
            ffi::gcr_system_prompter_unregister(self.prompter, 0);
            glib::gobject_ffi::g_object_unref(self.prompter as *mut _);
        }
    }
}

/// Keeps the prompter names registered; dropping it unregisters them and
/// lets the stock `gcr-prompter` be started again.
pub struct KeyringHandle {
    services: Vec<Rc<Service>>,
}

impl Drop for KeyringHandle {
    fn drop(&mut self) {
        for s in &self.services {
            s.stop();
        }
        prompt::set_ui(None);
    }
}

/// Owns the two prompter names on the session bus and routes every question
/// to `ui`. Main loop only. A name that is taken is logged once and tried
/// again every 30 s.
pub fn register(ui: Arc<dyn KeyringUi>) -> Result<KeyringHandle, KeyringError> {
    let address = gio::dbus_address_get_for_bus_sync(gio::BusType::Session, gio::Cancellable::NONE)
        .map_err(|e| KeyringError::Bus(e.to_string()))?;
    // Each prompter exports its object at gcr's one fixed path, so the two
    // names live on two connections.
    let connect = || {
        gio::DBusConnection::for_address_sync(
            &address,
            gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
                | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
            None,
            gio::Cancellable::NONE,
        )
        .map_err(|e| KeyringError::Bus(e.to_string()))
    };
    let (system_conn, private_conn) = (connect()?, connect()?);
    prompt::set_ui(Some(ui));
    let services = vec![
        Service::new(SYSTEM_NAME, ffi::GCR_SYSTEM_PROMPTER_SINGLE, system_conn),
        Service::new(
            PRIVATE_NAME,
            ffi::GCR_SYSTEM_PROMPTER_MULTIPLE,
            private_conn,
        ),
    ];
    for s in &services {
        s.own();
    }
    Ok(KeyringHandle { services })
}

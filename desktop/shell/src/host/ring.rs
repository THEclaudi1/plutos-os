//! What rings, the host's side (docs/superpowers/specs/2026-12-17-clock-design.md). The ringer
//! decides what rings and makes the sound; this shows it, on one card at the top of the main
//! screen (`surfaces::ringing`).
//!
//! - **The card is there** while something rings or was missed, whatever else is on the screen.
//!   Focus and quiet hours don't hold it back: the person set it for that moment. Only a locked
//!   screen does, which shows what rings itself (`pikko-lock`).
//! - **Names** come from the ringer one by one, and stay off the card while others look at the
//!   screen (presenting, a slideshow).
//! - **It never takes the keyboard.** Super+P puts it on the card, and Super+P or Esc (seen here
//!   first, in case the page is stuck) gives it back.
//! - **Dark screens come on** when something begins to ring (`services::idle`).
//! - **Its answers** are taken from its own window only.

use std::collections::HashMap;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{gdk, glib};
use gtk4_layer_shell::{KeyboardMode, LayerShell};
use pikko_bridge::{Call, Event, RingingView, Surface};
use pikko_ringer::client::{self, Told};
use pikko_shell_core::notify::HoldReason;
use serde_json::{Value, json};

use super::{Host, release_keyboard};
use crate::services::idle;
use crate::services::ringer::{self, Machine};
use crate::surfaces::{menubar, ringing};

/// An answer from anywhere but the card.
const NOT_THE_CARD: &str = "Nothing rings there.";
/// The ringer didn't take an answer.
const NOT_ANSWERED: &str = "That didn't work. Try again.";

#[derive(Default)]
pub struct RingState {
    /// What the ringer said last, which is without names.
    view: RingingView,
    /// The name of each one that rings, if it has one.
    names: HashMap<u32, Option<String>>,
    /// The card, and what its page was sent last.
    window: Option<gtk4::Window>,
    shown: Option<RingingView>,
    /// Where [`Machine`] goes, and what went there last.
    teller: Option<async_channel::Sender<Machine>>,
    told: Option<Machine>,
}

impl Host {
    /// Follows the ringer, and tells it about this computer.
    pub fn start_ring(self: &Rc<Self>) {
        self.ring.borrow_mut().teller = Some(ringer::teller());
        let news = ringer::follow();
        let host = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            while let Ok(told) = news.recv().await {
                let Some(host) = host.upgrade() else { return };
                match told {
                    Told::Here => {
                        host.ring.borrow_mut().told = None;
                        host.ring_machine();
                    }
                    Told::Ringing(view) => host.ring_changed(view).await,
                    Told::Gone => host.ring_changed(RingingView::default()).await,
                }
            }
        });
    }

    /// Tells the ringer about this computer, if it doesn't know yet. Called whenever the clock's
    /// format, the battery, the lid or a setting about them changes.
    pub(super) fn ring_machine(&self) {
        let (battery_sleeps, lid_sleeps) = self
            .lid_policy
            .borrow()
            .as_ref()
            .map_or((false, false), |lid| {
                (lid.battery_sleeps(), lid.lid_sleeps())
            });
        let machine = Machine {
            h12: menubar::clock_format(self.clock_settings.borrow().as_ref())
                == pikko_shell_core::menubar::ClockFormat::H12,
            battery_sleeps,
            lid_sleeps,
        };
        let mut ring = self.ring.borrow_mut();
        if ring.told == Some(machine) {
            return;
        }
        if let Some(teller) = &ring.teller
            && teller.try_send(machine).is_ok()
        {
            ring.told = Some(machine);
        }
    }

    async fn ring_changed(self: &Rc<Self>, view: RingingView) {
        let new = {
            let ring = self.ring.borrow();
            let known = |id| ring.view.rings.iter().any(|r| r.id == id);
            view.rings.iter().any(|r| !known(r.id))
        };
        if new {
            idle::ring();
        }
        for id in view.rings.iter().map(|r| r.id) {
            if !self.ring.borrow().names.contains_key(&id) {
                let name = client::name(id).await;
                self.ring.borrow_mut().names.insert(id, name);
            }
        }
        {
            let mut ring = self.ring.borrow_mut();
            let rings = &view.rings;
            ring.names.retain(|id, _| rings.iter().any(|r| r.id == *id));
            ring.view = view;
        }
        self.ring_sync();
    }

    /// Opens the card, changes it or closes it. Called when what rings changed, when a hold did
    /// (locked, presenting), and when there is another main screen.
    pub(super) fn ring_sync(self: &Rc<Self>) {
        let held = |why| self.notifications.holding(why);
        let nothing = {
            let ring = self.ring.borrow();
            ring.view.rings.is_empty() && ring.view.missed.is_empty()
        };
        let window = self.ring.borrow().window.clone();
        match window {
            Some(w) if nothing || held(HoldReason::Locked) => {
                // Forgotten first: what rings while this one goes gets a card of its own.
                self.ring.borrow_mut().window = None;
                release_keyboard(&w);
                self.close_with_exit(&w);
            }
            Some(w) => self.ring_show(&w, false),
            None if nothing || held(HoldReason::Locked) => {}
            None => self.ring_open(),
        }
    }

    fn ring_open(self: &Rc<Self>) {
        let Some(monitor) = self.main_monitor() else {
            return;
        };
        let window = self.open_web(
            Surface::Ringing,
            &ringing::spec(&monitor),
            ringing::SIZE,
            "",
        );
        self.ring.borrow_mut().window = Some(window.clone());
        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let host = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape
                && let Some(host) = host.upgrade()
            {
                host.release_ring_keyboard();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(keys);
        let host = Rc::downgrade(self);
        window.connect_close_request(move |w| {
            if let Some(host) = host.upgrade() {
                let mut ring = host.ring.borrow_mut();
                if ring.window.as_ref() == Some(w) {
                    ring.window = None;
                }
            }
            glib::Propagation::Proceed
        });
    }

    /// The card's page is ready (again).
    pub(super) fn ring_ready(&self, w: &gtk4::Window) {
        self.ring_show(w, true);
    }

    /// Sends the card what it shows now, if that is new to it (or it asks).
    fn ring_show(&self, w: &gtk4::Window, asked: bool) {
        let watched = self.notifications.holding(HoldReason::Presenting)
            || self.notifications.holding(HoldReason::SlideShow);
        let mut ring = self.ring.borrow_mut();
        if ring.window.as_ref() != Some(w) {
            return;
        }
        let mut view = ring.view.clone();
        if !watched {
            for r in &mut view.rings {
                r.name = ring.names.get(&r.id).cloned().flatten();
            }
        }
        if !asked && ring.shown.as_ref() == Some(&view) {
            return;
        }
        ring.shown = Some(view.clone());
        drop(ring);
        self.emit_to_window(w, &Event::Ringing(view));
    }

    /// Super+P: the keyboard goes to the card, or, while the card has it, comes back. False when
    /// there is no card.
    pub(super) fn focus_ring(&self) -> bool {
        let window = self.ring.borrow().window.clone();
        let Some(w) = window.filter(|w| w.is_visible()) else {
            return false;
        };
        if w.keyboard_mode() == KeyboardMode::Exclusive {
            self.release_ring_keyboard();
            return true;
        }
        self.release_dock_keyboard();
        self.release_menubar_keyboard();
        self.release_desktop_keyboard();
        let plugged = self.card_window.borrow().clone();
        if let Some(card) = plugged {
            release_keyboard(&card);
        }
        w.set_keyboard_mode(KeyboardMode::Exclusive);
        if let Some(child) = w.child() {
            child.grab_focus();
        }
        self.emit_to_window(&w, &Event::KeyboardFocus);
        true
    }

    /// Takes back the keyboard Super+P gave the card, telling the page.
    pub(super) fn release_ring_keyboard(&self) {
        let window = self.ring.borrow().window.clone();
        if let Some(w) = window
            && w.keyboard_mode() != KeyboardMode::None
        {
            release_keyboard(&w);
            self.emit_to_window(&w, &Event::KeyboardReleased);
        }
    }

    /// Stop, Snooze, Add a minute and OK.
    pub(super) async fn ring_call(
        &self,
        call: Call,
        window: Option<&gtk4::Window>,
    ) -> Result<Value, String> {
        let card = self.ring.borrow().window.clone();
        if card.is_none() || card.as_ref() != window {
            return Err(NOT_THE_CARD.to_owned());
        }
        let taken = match call {
            Call::RingerAnswer { id, answer } => client::answer(id, answer).await,
            Call::RingerDismiss { ids } => client::dismiss(&ids).await,
            _ => return Err(NOT_THE_CARD.to_owned()),
        };
        taken.map(|()| json!(true)).map_err(|e| {
            eprintln!("pikko-shell: the ringer didn't take an answer: {e}");
            NOT_ANSWERED.to_owned()
        })
    }
}

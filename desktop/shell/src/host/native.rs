//! Native fields on a web surface: the password and key entries the lock
//! screen, greeter and first-run draw above their page (SP3). The page only
//! says where (`surface_set_native_slot`); the entry is a GTK widget the page
//! cannot read, so what is typed never enters web code.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4::glib;
use gtk4::prelude::*;
use gtk4_layer_shell::{KeyboardMode, LayerShell};
use pikko_bridge::{NativeSlot, Rect, Surface};
use pikko_web_host::password::PasswordField;
use pikko_web_host::slots::NativeSlots;

/// Surfaces whose pages may ask for native fields. The test page is one so
/// the rig can drive the machinery before the real surfaces exist.
pub fn has_native_slots(surface: Surface) -> bool {
    matches!(
        surface,
        Surface::Lock | Surface::Greeter | Surface::FirstRun | Surface::TestPage
    )
}

/// What the test hooks may count (never the text itself).
#[derive(Default)]
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub struct Counts {
    pub submits: Cell<u32>,
    pub last_submit_len: Cell<usize>,
}

/// The native fields of one open surface.
pub struct NativeSurface {
    slots: NativeSlots,
    password: RefCell<Option<PasswordField>>,
    key: RefCell<Option<PasswordField>>,
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub counts: Rc<Counts>,
}

/// The accessible name of each slot's entry.
pub fn label(slot: NativeSlot) -> &'static str {
    match slot {
        NativeSlot::Password => "Password",
        NativeSlot::Key => "Key",
    }
}

impl NativeSurface {
    pub fn new(overlay: &gtk4::Overlay) -> NativeSurface {
        NativeSurface {
            slots: NativeSlots::new(overlay),
            password: RefCell::default(),
            key: RefCell::default(),
            counts: Rc::default(),
        }
    }

    fn cell(&self, slot: NativeSlot) -> &RefCell<Option<PasswordField>> {
        match slot {
            NativeSlot::Password => &self.password,
            NativeSlot::Key => &self.key,
        }
    }

    /// The field for `slot`, if the page has asked for one.
    pub fn field(&self, slot: NativeSlot) -> Option<PasswordField> {
        self.cell(slot).borrow().clone()
    }

    pub fn slots(&self) -> &NativeSlots {
        &self.slots
    }

    /// Draws (or moves) the entry for `slot` at `rect`. The first time, the
    /// entry takes the keyboard: a password field that can't be typed into
    /// is no use, and the sign-in surfaces want exclusive keys anyway.
    pub fn set_slot(&self, window: &gtk4::Window, slot: NativeSlot, rect: Rect) {
        let (field, fresh) = {
            let mut cell = self.cell(slot).borrow_mut();
            match &*cell {
                Some(f) => (f.clone(), false),
                None => {
                    let f = PasswordField::labelled(label(slot));
                    *cell = Some(f.clone());
                    (f, true)
                }
            }
        };
        // A field taken off the page (first-run's key field, once its screen
        // is left) and drawn again takes the keyboard again too.
        let was_placed = self.slots.widget(slot).is_some();
        self.slots.place(slot, &field.widget(), rect);
        if fresh {
            // Task 10 (lock), 11 (greeter) and 19 (first-run) connect the
            // real submit; the rig counts submits and keeps no text.
            #[cfg(feature = "test-hooks")]
            {
                let counts = self.counts.clone();
                field.connect_submit(move |secret| {
                    use secrecy::ExposeSecret;
                    counts.submits.set(counts.submits.get() + 1);
                    counts.last_submit_len.set(secret.expose_secret().len());
                });
            }
        }
        if fresh || !was_placed {
            window.set_keyboard_mode(KeyboardMode::Exclusive);
            let entry = field.entry().clone();
            glib::idle_add_local_once(move || {
                entry.grab_focus();
            });
        }
    }
}

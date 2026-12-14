//! High contrast for the native GTK windows (Task 31): while GNOME's
//! high-contrast is on, every window of this process has the class
//! [`CLASS`], and the native surfaces' CSS gives their text full contrast
//! on a solid ink backing under it (the desktop icons' labels, the Wi-Fi
//! password prompt, the safe desktop's card). It follows the setting live
//! and reaches windows made later too. pikko-shell and pikko-safe include
//! this file.

use std::cell::Cell;

use gtk4::prelude::*;

/// The class every window has while high contrast is on.
pub const CLASS: &str = "pikko-hc";

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static WATCHING: Cell<bool> = const { Cell::new(false) };
}

/// High contrast on or off, for every window now and every one made later.
pub fn set(on: bool) {
    ON.set(on);
    let list = gtk4::Window::toplevels();
    if !WATCHING.replace(true) {
        list.connect_items_changed(|l, pos, _, added| {
            for i in pos..pos + added {
                if let Some(w) = l.item(i).and_downcast::<gtk4::Window>() {
                    apply(&w);
                }
            }
        });
    }
    for i in 0..list.n_items() {
        if let Some(w) = list.item(i).and_downcast::<gtk4::Window>() {
            apply(&w);
        }
    }
}

fn apply(w: &gtk4::Window) {
    if ON.get() {
        w.add_css_class(CLASS);
    } else {
        w.remove_css_class(CLASS);
    }
}

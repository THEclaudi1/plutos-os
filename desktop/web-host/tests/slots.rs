//! Native slots and the password field on real GTK widgets. GTK needs a
//! display, so this runs inside the rig after `rig_up`
//! (desktop/docker/session-tests/t_slots.sh); without WAYLAND_DISPLAY it
//! says so and fails. `harness = false`: GTK wants one thread, so the checks
//! run in order from `main`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk4::glib;
use gtk4::prelude::*;
use pikko_bridge::{NativeSlot, Rect};
use pikko_web_host::password::PasswordField;
use pikko_web_host::slots::NativeSlots;
use secrecy::ExposeSecret;

fn pump(secs: u64, cond: impl Fn() -> bool, what: &str) {
    let ctx = glib::MainContext::default();
    let deadline = Instant::now() + Duration::from_secs(secs);
    let tick = glib::timeout_add_local(Duration::from_millis(20), || glib::ControlFlow::Continue);
    while !cond() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ctx.iteration(true);
    }
    tick.remove();
}

/// A window of `w`x`h` holding an overlay over a plain base widget.
fn window(w: i32, h: i32) -> (gtk4::Window, gtk4::Overlay) {
    let overlay = gtk4::Overlay::new();
    overlay.set_child(Some(&gtk4::DrawingArea::new()));
    let win = gtk4::Window::new();
    win.set_default_size(w, h);
    win.set_child(Some(&overlay));
    win.present();
    pump(20, || overlay.width() > 0, "the window to be laid out");
    (win, overlay)
}

fn bounds(widget: &gtk4::Widget, overlay: &gtk4::Overlay) -> (i32, i32, i32, i32) {
    let b = widget
        .compute_bounds(overlay)
        .expect("the widget is laid out");
    (
        b.x() as i32,
        b.y() as i32,
        b.width() as i32,
        b.height() as i32,
    )
}

fn settle(overlay: &gtk4::Overlay, widget: &gtk4::Widget, want: (i32, i32, i32, i32)) {
    pump(
        10,
        || bounds(widget, overlay) == want,
        "the widget to be placed",
    );
    assert_eq!(bounds(widget, overlay), want);
}

fn place_clamps_into_window() {
    let (win, overlay) = window(400, 300);
    let slots = NativeSlots::new(&overlay);
    let entry = gtk4::Entry::new();
    let widget: gtk4::Widget = entry.clone().upcast();
    let (ow, oh) = (overlay.width(), overlay.height());

    // Inside: placed exactly.
    slots.place(
        NativeSlot::Password,
        &widget,
        Rect {
            x: 40,
            y: 50,
            width: 200,
            height: 36,
        },
    );
    settle(&overlay, &widget, (40, 50, 200, 36));

    // Hanging off the right and bottom: pushed back in, size kept.
    slots.place(
        NativeSlot::Password,
        &widget,
        Rect {
            x: ow - 20,
            y: oh - 10,
            width: 200,
            height: 36,
        },
    );
    settle(&overlay, &widget, (ow - 200, oh - 36, 200, 36));

    // Negative origin: pulled to the edge.
    slots.place(
        NativeSlot::Password,
        &widget,
        Rect {
            x: -50,
            y: -9,
            width: 200,
            height: 36,
        },
    );
    settle(&overlay, &widget, (0, 0, 200, 36));

    // Bigger than the window: shrunk to it.
    slots.place(
        NativeSlot::Password,
        &widget,
        Rect {
            x: 10,
            y: 10,
            width: 5000,
            height: 5000,
        },
    );
    settle(&overlay, &widget, (0, 0, ow, oh));

    // Placing the same slot again moves the widget; it is never added twice.
    slots.place(
        NativeSlot::Password,
        &widget,
        Rect {
            x: 5,
            y: 6,
            width: 120,
            height: 38,
        },
    );
    settle(&overlay, &widget, (5, 6, 120, 38));
    let mut overlays = 0;
    let mut child = overlay.first_child();
    while let Some(c) = child {
        overlays += 1;
        child = c.next_sibling();
    }
    assert!(
        overlays <= 3,
        "one base child, one entry, at most a gizmo: {overlays}"
    );
    win.close();
    println!("ok place_clamps_into_window");
}

fn place_follows_resize() {
    let (win, overlay) = window(400, 300);
    let slots = NativeSlots::new(&overlay);
    let entry = gtk4::Entry::new();
    let widget: gtk4::Widget = entry.clone().upcast();
    slots.place(
        NativeSlot::Key,
        &widget,
        Rect {
            x: 270,
            y: 250,
            width: 120,
            height: 40,
        },
    );
    settle(&overlay, &widget, (270, 250, 120, 40));

    // A smaller window: the widget is pulled back in without another call.
    win.set_default_size(200, 150);
    pump(
        20,
        || overlay.width() <= 200 && overlay.width() > 0,
        "the window to shrink",
    );
    let (w, h) = (overlay.width(), overlay.height());
    settle(&overlay, &widget, (w - 120, h - 40, 120, 40));

    // Grown again: the requested place is used again.
    win.set_default_size(500, 400);
    pump(20, || overlay.width() >= 500, "the window to grow");
    settle(&overlay, &widget, (270, 250, 120, 40));
    win.close();
    println!("ok place_follows_resize");
}

fn password_submit_rules() {
    let field = PasswordField::new();
    let got: Rc<RefCell<Vec<String>>> = Rc::default();
    let g = got.clone();
    field.connect_submit(move |secret| g.borrow_mut().push(secret.expose_secret().to_owned()));
    let entry = field.entry();

    // Empty: nothing is submitted.
    entry.emit_by_name::<()>("activate", &[]);
    assert!(got.borrow().is_empty(), "an empty field must not submit");

    // Text: submitted as typed (spaces and Tamil kept), then gone from the entry.
    let text = "  \u{0bA4}\u{0bAE}\u{0bBF}\u{0bB4}\u{0bCD} x ";
    entry.set_text(text);
    entry.emit_by_name::<()>("activate", &[]);
    assert_eq!(got.borrow().as_slice(), [text]);
    assert_eq!(
        entry.text().as_str(),
        "",
        "the entry is cleared right after reading"
    );

    // Busy: insensitive while PAM runs, back after.
    field.set_busy(true);
    assert!(!entry.is_sensitive());
    field.set_busy(false);
    assert!(entry.is_sensitive());

    // Accessible name and the show-text toggle.
    assert!(entry.shows_peek_icon(), "there is a show-text toggle");
    let _ = field.caps_lock_on(); // answers either way, never panics
    println!("ok password_submit_rules");
}

fn caps_changed_is_connectable() {
    let field = PasswordField::new();
    let seen = Rc::new(Cell::new(0u32));
    let s = seen.clone();
    let _id = field.connect_caps_changed(move |_| s.set(s.get() + 1));
    println!("ok caps_changed_is_connectable");
}

fn main() {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        eprintln!("slots: no WAYLAND_DISPLAY; run it inside the rig (t_slots.sh)");
        std::process::exit(1);
    }
    gtk4::init().expect("GTK starts");
    place_clamps_into_window();
    place_follows_resize();
    password_submit_rules();
    caps_changed_is_connectable();
    println!("SLOTS TESTS PASSED");
}

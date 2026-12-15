//! The stage 2 interim carrier on GTK's main loop (Task 12). The carrier
//! itself (`pap::interim`) is plain std; this watches its socket, flushes
//! it when it takes more, and tries to connect every [`RETRY`] while the
//! helper is away (the helper and its socket come and go with agentd's
//! sessions, and exist only while `[pap] interim` is on). Task 22 deletes
//! it with the carrier.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use gtk4::gio;
use gtk4::gio::prelude::*;
use gtk4::glib;

use crate::pap::InterimCarrier;

/// How often a carrier with no helper tries again.
pub const RETRY: Duration = Duration::from_secs(2);

thread_local! {
    static CARRIERS: RefCell<Vec<Weak<InterimCarrier>>> = const { RefCell::new(Vec::new()) };
    static NEXT_TAG: Cell<u32> = const { Cell::new(1) };
    static TIMER: Cell<bool> = const { Cell::new(false) };
}

/// The carrier of one app window's surface (`app_id` as the compositor
/// knows the window). Dropping the last `Rc` closes its connection.
pub fn app_carrier(app_id: &str) -> Rc<InterimCarrier> {
    start(InterimCarrier::app(app_id, next_tag()))
}

/// The carrier of one shell surface (`dock`, `menubar`, …).
pub fn shell_carrier(surface: &str) -> Rc<InterimCarrier> {
    start(InterimCarrier::shell(surface, next_tag()))
}

/// Tags are unique in this process.
fn next_tag() -> u32 {
    NEXT_TAG.with(|t| {
        let tag = t.get();
        t.set(tag.wrapping_add(1).max(1));
        tag
    })
}

fn start(carrier: InterimCarrier) -> Rc<InterimCarrier> {
    let c = Rc::new(carrier);
    let weak = Rc::downgrade(&c);
    c.set_blocked(move || {
        if let Some(c) = weak.upgrade() {
            watch_writes(&c);
        }
    });
    try_connect(&c);
    CARRIERS.with(|l| l.borrow_mut().push(Rc::downgrade(&c)));
    ensure_timer();
    c
}

/// Connects if it can, and watches the new connection for the helper's
/// messages.
fn try_connect(c: &Rc<InterimCarrier>) {
    if c.is_connected() || !c.connect() {
        return;
    }
    let Some(socket) = gio_socket(c) else {
        c.disconnect();
        return;
    };
    let generation = c.generation();
    let weak = Rc::downgrade(c);
    let source = gio::prelude::SocketExtManual::create_source(
        &socket,
        glib::IOCondition::IN | glib::IOCondition::HUP | glib::IOCondition::ERR,
        None::<&gio::Cancellable>,
        None,
        glib::Priority::DEFAULT,
        move |_, _| match weak.upgrade() {
            Some(c) if c.generation() == generation && c.readable() => glib::ControlFlow::Continue,
            _ => glib::ControlFlow::Break,
        },
    );
    source.attach(None);
}

/// Flushes the connection whenever it takes more, until nothing waits.
fn watch_writes(c: &Rc<InterimCarrier>) {
    if !c.begin_write_watch() {
        return;
    }
    let Some(socket) = gio_socket(c) else {
        c.disconnect();
        return;
    };
    let generation = c.generation();
    let weak = Rc::downgrade(c);
    let source = gio::prelude::SocketExtManual::create_source(
        &socket,
        glib::IOCondition::OUT | glib::IOCondition::HUP | glib::IOCondition::ERR,
        None::<&gio::Cancellable>,
        None,
        glib::Priority::DEFAULT,
        move |_, _| match weak.upgrade() {
            Some(c) if c.generation() == generation && c.writable() => glib::ControlFlow::Continue,
            _ => glib::ControlFlow::Break,
        },
    );
    source.attach(None);
}

/// A GLib socket on a copy of the connection's descriptor (the watch owns
/// the copy; the carrier shuts the connection itself down when it ends).
fn gio_socket(c: &InterimCarrier) -> Option<gio::Socket> {
    let stream = c.stream_clone()?;
    gio::Socket::from_fd(stream.into()).ok()
}

/// Tries every carrier with no connection again every [`RETRY`], while any
/// carrier lives.
fn ensure_timer() {
    if TIMER.with(|t| t.replace(true)) {
        return;
    }
    glib::timeout_add_local(RETRY, || {
        let live: Vec<Rc<InterimCarrier>> = CARRIERS.with(|l| {
            let mut l = l.borrow_mut();
            l.retain(|w| w.strong_count() > 0);
            l.iter().filter_map(Weak::upgrade).collect()
        });
        if live.is_empty() {
            TIMER.with(|t| t.set(false));
            return glib::ControlFlow::Break;
        }
        for c in &live {
            try_connect(c);
        }
        glib::ControlFlow::Continue
    });
}

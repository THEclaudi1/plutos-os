//! The computer-control bar (design 9.2.9): one web surface per screen at
//! the top centre (under the menu bar, which reserves its height), over
//! everything (the overlay layer), 40 px tall. It exists only while a
//! session shows a bar (`working`, `paused`, `needs_you`): the host opens
//! one per screen on the first such `Bar` and closes them all on `hidden`.
//! The keyboard is exclusively the bar's while paused (Esc stops the
//! session) and nobody's otherwise. The page lets clicks through anywhere
//! but the pill; the whole surface is a protected rectangle (`bar`), so
//! computer control never acts on its own bar.
//!
//! Its text comes from the helper and is outside text: plain, short, text
//! nodes only.

use gtk4::gdk;
use gtk4::prelude::*;
use gtk4_layer_shell::{KeyboardMode, Layer};
use pikko_shell_core::protected::Rect;
use pikko_web_host::layer::{self, Edges, LayerSpec};

use crate::protect;

/// The layer-shell namespace of every bar.
pub const NAMESPACE: &str = "pikko-ccbar";

/// The surface's size: wide enough for the pill's longest line, and the
/// pill's 40 px.
pub const SIZE: (i32, i32) = (720, 40);

/// What a bar's rectangle is called in the protected registry.
pub const PROTECTED_WHAT: &str = "bar";

/// Where a bar sits on `monitor`: centred along the top, below the menu
/// bar, taking no keyboard until the host says so.
pub fn spec(monitor: &gdk::Monitor) -> LayerSpec {
    LayerSpec {
        layer: Layer::Overlay,
        anchors: Edges {
            top: true,
            bottom: false,
            left: false,
            right: false,
        },
        exclusive: 0,
        keyboard: KeyboardMode::None,
        monitor: Some(monitor.clone()),
        namespace: NAMESPACE,
    }
}

/// The registry id of the bar on the screen named `connector`.
pub fn protected_id(connector: &str) -> String {
    format!("ccbar:{connector}")
}

/// The bar's rectangle in layout points. Where its place is unknown the
/// whole plane counts: protecting too much is the safe way to be wrong.
fn protected_rect(win: &gtk4::Window) -> Rect {
    match layer::surface_origin(win) {
        Some(o) => {
            let w = if win.width() > 0 { win.width() } else { SIZE.0 };
            let h = if win.height() > 0 {
                win.height()
            } else {
                SIZE.1
            };
            Rect::new(o.x, o.y, f64::from(w), f64::from(h))
        }
        None => Rect::new(-100_000.0, -100_000.0, 200_000.0, 200_000.0),
    }
}

/// Registers `win` (the bar on `connector`) as a protected surface while
/// it is on screen, and drops it when it goes.
pub fn protect_window(win: &gtk4::Window, connector: &str) {
    let id = protected_id(connector);
    let on_map = id.clone();
    win.connect_map(move |w| {
        let rect = protected_rect(w);
        protect::with(|r| r.set_native(&on_map, PROTECTED_WHAT, rect));
    });
    win.connect_unmap(move |_| protect::with(|r| r.remove(&id)));
}

/// Re-reads where a mapped bar is (before a snapshot).
pub fn refresh_protected(win: &gtk4::Window, connector: &str) {
    if win.is_mapped() {
        let rect = protected_rect(win);
        protect::with(|r| r.set_native(&protected_id(connector), PROTECTED_WHAT, rect));
    }
}

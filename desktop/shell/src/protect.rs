//! The shell's protected-surface registry: one per process, on the GTK
//! main thread. Web surfaces report into it through the bridge
//! (`surface_set_protected_rects`), native windows register themselves,
//! and Task 20's guard reads [`Host::protected_snapshot`]. The logic is
//! `pikko_shell_core::protected`; this is only where it lives and how GTK
//! windows feed it.
//!
//! [`Host::protected_snapshot`]: crate::host::Host::protected_snapshot

use std::cell::RefCell;

use gtk4::prelude::*;
use pikko_bridge::Surface;
use pikko_shell_core::protected::{Point, ProtectedRegistry, Rect};

use crate::host::layer;

thread_local! {
    static REGISTRY: RefCell<ProtectedRegistry> = RefCell::new(ProtectedRegistry::new());
}

/// Runs `f` on the registry.
pub fn with<R>(f: impl FnOnce(&mut ProtectedRegistry) -> R) -> R {
    REGISTRY.with(|r| f(&mut r.borrow_mut()))
}

/// The surface's name as the registry and the test hooks know it
/// (`dock`, `banners`, `test_page`).
pub fn surface_name(surface: Surface) -> String {
    serde_json::to_value(surface)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Where `win` is, as the registry wants it: not a place at all (NaN)
/// when the compositor hasn't said, so what it reports can't be trusted.
pub fn origin_of(win: &gtk4::Window) -> Point {
    match layer::surface_origin(win) {
        Some(p) => Point { x: p.x, y: p.y },
        None => Point {
            x: f64::NAN,
            y: f64::NAN,
        },
    }
}

/// `win`'s input region in layout points: what the page set, or the whole
/// window until it sets anything.
pub fn input_region(win: &gtk4::Window) -> Vec<Rect> {
    let o = layer::surface_origin(win).unwrap_or(layer::Point { x: 0.0, y: 0.0 });
    if layer::input_rects_set(win) {
        layer::input_rects(win)
            .iter()
            .map(|r| {
                Rect::new(
                    o.x + f64::from(r.x),
                    o.y + f64::from(r.y),
                    f64::from(r.width),
                    f64::from(r.height),
                )
            })
            .collect()
    } else {
        vec![Rect::new(
            o.x,
            o.y,
            f64::from(win.width()),
            f64::from(win.height()),
        )]
    }
}

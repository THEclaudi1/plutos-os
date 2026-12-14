//! Native slots: places a native widget (the password or key field) over a
//! web view at the rectangle the page asked for.
//!
//! The page only says where; the host draws the widget, so what is typed
//! never enters web code. The rectangle is in the window's logical pixels.
//! It is clamped into the window every time the overlay is laid out, so it
//! follows a resize with no further call from the page.

use std::cell::RefCell;
use std::rc::Rc;

use gtk4::gdk;
use gtk4::prelude::*;
use pikko_bridge::{NativeSlot, Rect};

struct Placed {
    slot: NativeSlot,
    widget: gtk4::Widget,
    /// What the page asked for (before clamping).
    want: Rect,
}

/// The native widgets placed over one overlay. Cheap to clone.
#[derive(Clone)]
pub struct NativeSlots {
    overlay: gtk4::Overlay,
    placed: Rc<RefCell<Vec<Placed>>>,
}

/// `want` pulled into a `w` x `h` window: no bigger than the window (at
/// least 1 x 1) and never hanging over an edge.
pub fn clamp(want: Rect, w: i32, h: i32) -> Rect {
    let (w, h) = (w.max(1), h.max(1));
    let width = i32::try_from(want.width).unwrap_or(i32::MAX).clamp(1, w);
    let height = i32::try_from(want.height).unwrap_or(i32::MAX).clamp(1, h);
    Rect {
        x: want.x.clamp(0, w - width),
        y: want.y.clamp(0, h - height),
        // Both are in 1..=window size, so they fit u32.
        width: width.unsigned_abs(),
        height: height.unsigned_abs(),
    }
}

impl NativeSlots {
    /// Takes over placing the overlay's overlay children.
    pub fn new(overlay: &gtk4::Overlay) -> NativeSlots {
        let placed: Rc<RefCell<Vec<Placed>>> = Rc::default();
        let p = placed.clone();
        overlay.connect_get_child_position(move |overlay, child| {
            let placed = p.borrow();
            let entry = placed.iter().find(|e| &e.widget == child)?;
            let r = clamp(entry.want, overlay.width(), overlay.height());
            Some(gdk::Rectangle::new(
                r.x,
                r.y,
                r.width.try_into().unwrap_or(1),
                r.height.try_into().unwrap_or(1),
            ))
        });
        NativeSlots {
            overlay: overlay.clone(),
            placed,
        }
    }

    /// Shows `widget` over the web view at `rect` for `slot`. Placing the
    /// same slot again moves it; a different widget replaces the old one.
    pub fn place(&self, slot: NativeSlot, widget: &gtk4::Widget, rect: Rect) {
        let mut placed = self.placed.borrow_mut();
        let old = placed.iter().position(|e| e.slot == slot);
        if let Some(i) = old {
            if &placed[i].widget == widget {
                placed[i].want = rect;
                drop(placed);
                self.overlay.queue_resize();
                return;
            }
            let gone = placed.remove(i);
            self.overlay.remove_overlay(&gone.widget);
        }
        if widget.parent().as_ref() != Some(self.overlay.upcast_ref()) {
            self.overlay.add_overlay(widget);
        }
        // Fill: the overlay's child rectangle is the widget's whole allocation.
        widget.set_halign(gtk4::Align::Fill);
        widget.set_valign(gtk4::Align::Fill);
        placed.push(Placed {
            slot,
            widget: widget.clone(),
            want: rect,
        });
        drop(placed);
        self.overlay.queue_resize();
    }

    /// Takes the widget for `slot` away (it stays alive in the caller).
    pub fn remove(&self, slot: NativeSlot) {
        let mut placed = self.placed.borrow_mut();
        if let Some(i) = placed.iter().position(|e| e.slot == slot) {
            let gone = placed.remove(i);
            self.overlay.remove_overlay(&gone.widget);
        }
    }

    /// The widget placed for `slot`, if any.
    pub fn widget(&self, slot: NativeSlot) -> Option<gtk4::Widget> {
        self.placed
            .borrow()
            .iter()
            .find(|e| e.slot == slot)
            .map(|e| e.widget.clone())
    }

    /// Where `slot`'s widget is now, in the overlay's pixels, after clamping.
    pub fn rect_of(&self, slot: NativeSlot) -> Option<Rect> {
        let widget = self.widget(slot)?;
        let b = widget.compute_bounds(&self.overlay)?;
        Some(Rect {
            x: b.x().round() as i32,
            y: b.y().round() as i32,
            width: b.width().round().max(0.0) as u32,
            height: b.height().round().max(0.0) as u32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn clamp_keeps_what_fits() {
        assert_eq!(clamp(r(10, 20, 100, 30), 400, 300), r(10, 20, 100, 30));
    }

    #[test]
    fn clamp_pulls_in_from_every_edge() {
        assert_eq!(clamp(r(390, 290, 100, 30), 400, 300), r(300, 270, 100, 30));
        assert_eq!(clamp(r(-5, -6, 100, 30), 400, 300), r(0, 0, 100, 30));
    }

    #[test]
    fn clamp_shrinks_to_the_window() {
        assert_eq!(clamp(r(10, 10, 5000, 9000), 400, 300), r(0, 0, 400, 300));
        assert_eq!(
            clamp(r(0, 0, u32::MAX, u32::MAX), 400, 300),
            r(0, 0, 400, 300)
        );
    }

    #[test]
    fn clamp_never_collapses_to_nothing() {
        assert_eq!(clamp(r(3, 3, 0, 0), 400, 300), r(3, 3, 1, 1));
        assert_eq!(clamp(r(3, 3, 10, 10), 0, 0), r(0, 0, 1, 1));
    }
}

//! The warning bar under a pane: what a typed line or a held paste would do,
//! and the buttons to go on or stop. A native widget, so it can be read by a
//! screen reader and found by the rig through AT-SPI.

use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;

/// What the bar is about.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BarKind {
    Line,
    Paste,
}

pub struct BarAction {
    pub label: String,
    pub destructive: bool,
    pub run: Box<dyn Fn()>,
}

/// What a test reads back: a plain copy of what is on show.
#[derive(Clone, Debug)]
#[allow(dead_code)] // read by the test hooks only
pub struct BarInfo {
    pub kind: BarKind,
    pub title: String,
    pub plain: String,
    pub text: String,
    pub buttons: Vec<String>,
}

/// How much of a held paste the bar shows (the whole text is still held).
const SHOWN_CHARS: usize = 2000;

pub struct DangerBar {
    pub root: gtk4::Box,
    title: gtk4::Label,
    plain: gtk4::Label,
    text_scroll: gtk4::ScrolledWindow,
    text: gtk4::Label,
    buttons: gtk4::Box,
    info: RefCell<Option<BarInfo>>,
    cancel: RefCell<Option<gtk4::Button>>,
}

impl DangerBar {
    pub fn new() -> Rc<DangerBar> {
        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        root.set_margin_start(8);
        root.set_margin_end(8);
        root.set_margin_top(6);
        root.set_margin_bottom(6);
        root.add_css_class("card");
        root.set_visible(false);
        root.set_widget_name("pikko-danger-bar");
        root.update_property(&[gtk4::accessible::Property::Label("Danger warning")]);

        let title = gtk4::Label::new(None);
        title.set_xalign(0.0);
        title.set_wrap(true);
        title.add_css_class("heading");
        let plain = gtk4::Label::new(None);
        plain.set_xalign(0.0);
        plain.set_wrap(true);
        plain.set_selectable(false);

        let text = gtk4::Label::new(None);
        text.set_xalign(0.0);
        text.set_yalign(0.0);
        text.set_selectable(false);
        text.add_css_class("monospace");
        let text_scroll = gtk4::ScrolledWindow::new();
        text_scroll.set_child(Some(&text));
        text_scroll.set_max_content_height(140);
        text_scroll.set_propagate_natural_height(true);
        text_scroll.set_visible(false);

        let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        buttons.set_halign(gtk4::Align::End);

        root.append(&title);
        root.append(&plain);
        root.append(&text_scroll);
        root.append(&buttons);

        let bar = Rc::new(DangerBar {
            root,
            title,
            plain,
            text_scroll,
            text,
            buttons,
            info: RefCell::new(None),
            cancel: RefCell::new(None),
        });
        // Escape is Cancel.
        let keys = gtk4::EventControllerKey::new();
        let weak = Rc::downgrade(&bar);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk4::gdk::Key::Escape
                && let Some(b) = weak.upgrade()
            {
                // Cloned out first: the click hides the bar and clears it.
                let cancel = b.cancel.borrow().clone();
                if let Some(c) = cancel {
                    c.emit_clicked();
                    return gtk4::glib::Propagation::Stop;
                }
            }
            gtk4::glib::Propagation::Proceed
        });
        bar.root.add_controller(keys);
        bar
    }

    pub fn is_shown(&self) -> bool {
        self.info.borrow().is_some()
    }

    pub fn info(&self) -> Option<BarInfo> {
        self.info.borrow().clone()
    }

    /// Shows the bar. The first action is Cancel and holds the focus, so a
    /// stray Return never runs anything.
    pub fn show(
        &self,
        kind: BarKind,
        title: &str,
        plain: &str,
        text: Option<&str>,
        actions: Vec<BarAction>,
    ) {
        while let Some(c) = self.buttons.first_child() {
            self.buttons.remove(&c);
        }
        self.title.set_text(title);
        self.plain.set_text(plain);
        let shown: String = text
            .map(|t| {
                let mut s: String = t.chars().take(SHOWN_CHARS).collect();
                if t.chars().count() > SHOWN_CHARS {
                    s.push_str("\n…");
                }
                s
            })
            .unwrap_or_default();
        self.text.set_text(&shown);
        self.text_scroll.set_visible(text.is_some());

        let mut labels = Vec::new();
        *self.cancel.borrow_mut() = None;
        for (i, a) in actions.into_iter().enumerate() {
            labels.push(a.label.clone());
            let b = gtk4::Button::with_label(&a.label);
            if a.destructive {
                b.add_css_class("destructive-action");
            }
            let run = a.run;
            b.connect_clicked(move |_| run());
            if i == 0 {
                *self.cancel.borrow_mut() = Some(b.clone());
            }
            self.buttons.append(&b);
        }
        *self.info.borrow_mut() = Some(BarInfo {
            kind,
            title: title.to_string(),
            plain: plain.to_string(),
            text: text.unwrap_or_default().to_string(),
            buttons: labels,
        });
        self.root.set_visible(true);
        let cancel = self.cancel.borrow().clone();
        if let Some(c) = cancel {
            c.grab_focus();
        }
    }

    pub fn hide(&self) {
        *self.info.borrow_mut() = None;
        *self.cancel.borrow_mut() = None;
        self.root.set_visible(false);
        while let Some(c) = self.buttons.first_child() {
            self.buttons.remove(&c);
        }
    }
}

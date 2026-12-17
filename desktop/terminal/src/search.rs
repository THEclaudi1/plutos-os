//! Ctrl+Shift+F: a search bar over the focused pane. The text is searched
//! literally (escaped, never a regular expression the person typed).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::{gdk, glib};
use vte4::prelude::*;

use crate::pane::Pane;

type Target = Box<dyn Fn() -> Option<Rc<Pane>>>;

pub struct SearchBar {
    pub root: gtk4::Box,
    entry: gtk4::SearchEntry,
    note: gtk4::Label,
    target: Target,
    found: Cell<Option<bool>>,
    wrapped: Cell<bool>,
    last: RefCell<String>,
}

impl SearchBar {
    pub fn new(target: Target) -> Rc<SearchBar> {
        let root = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        root.set_margin_start(6);
        root.set_margin_end(6);
        root.set_margin_top(4);
        root.set_margin_bottom(4);
        root.set_visible(false);
        let entry = gtk4::SearchEntry::new();
        entry.set_hexpand(true);
        entry.set_placeholder_text(Some("Search this terminal"));
        let prev = gtk4::Button::from_icon_name("go-up-symbolic");
        prev.set_tooltip_text(Some("Previous match"));
        let next = gtk4::Button::from_icon_name("go-down-symbolic");
        next.set_tooltip_text(Some("Next match"));
        let note = gtk4::Label::new(None);
        note.set_width_chars(16);
        note.set_xalign(0.0);
        let close = gtk4::Button::from_icon_name("window-close-symbolic");
        close.set_tooltip_text(Some("Close search"));
        for b in [&prev, &next, &close] {
            b.add_css_class("flat");
        }
        root.append(&entry);
        root.append(&prev);
        root.append(&next);
        root.append(&note);
        root.append(&close);

        let bar = Rc::new(SearchBar {
            root,
            entry,
            note,
            target,
            found: Cell::new(None),
            wrapped: Cell::new(false),
            last: RefCell::new(String::new()),
        });

        let b = bar.clone();
        bar.entry.connect_search_changed(move |_| b.changed());
        let b = bar.clone();
        bar.entry.connect_activate(move |_| b.find(true, false));
        let b = bar.clone();
        bar.entry.connect_next_match(move |_| b.find(true, false));
        let b = bar.clone();
        bar.entry
            .connect_previous_match(move |_| b.find(false, false));
        let b = bar.clone();
        bar.entry.connect_stop_search(move |_| b.close());
        let b = bar.clone();
        next.connect_clicked(move |_| b.find(true, false));
        let b = bar.clone();
        prev.connect_clicked(move |_| b.find(false, false));
        let b = bar.clone();
        close.connect_clicked(move |_| b.close());

        // Shift+Enter: the previous match. Esc is the entry's stop-search.
        let keys = gtk4::EventControllerKey::new();
        let b = bar.clone();
        keys.connect_key_pressed(move |_, key, _, state| {
            if matches!(key, gdk::Key::Return | gdk::Key::KP_Enter)
                && state.contains(gdk::ModifierType::SHIFT_MASK)
            {
                b.find(false, false);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        bar.entry.add_controller(keys);
        bar
    }

    pub fn is_open(&self) -> bool {
        self.root.is_visible()
    }

    pub fn open(&self) {
        self.root.set_visible(true);
        self.entry.grab_focus();
        self.entry.select_region(0, -1);
    }

    /// Esc: hide the bar, drop the search, and give the pane focus back.
    pub fn close(&self) {
        self.root.set_visible(false);
        self.note.set_text("");
        self.found.set(None);
        self.wrapped.set(false);
        if let Some(p) = (self.target)() {
            p.term.search_set_regex(None, 0);
            p.term.unselect_all();
            p.term.grab_focus();
        }
    }

    fn changed(&self) {
        let text = self.entry.text().to_string();
        *self.last.borrow_mut() = text.clone();
        if let Some(p) = (self.target)() {
            p.term.unselect_all();
            match (text.is_empty(), Pane::search_regex(&text)) {
                (false, Some(re)) => p.term.search_set_regex(Some(&re), 0),
                _ => p.term.search_set_regex(None, 0),
            }
        }
        self.find(true, true);
    }

    /// Finds the next or previous match, wrapping once. `fresh` is a first
    /// search after typing: starting at the top is not a wrap.
    fn find(&self, forward: bool, fresh: bool) {
        let Some(p) = (self.target)() else { return };
        if self.entry.text().is_empty() {
            self.found.set(None);
            self.wrapped.set(false);
            self.note.set_text("");
            return;
        }
        let t = &p.term;
        let step = |t: &vte4::Terminal| {
            if forward {
                t.search_find_next()
            } else {
                t.search_find_previous()
            }
        };
        t.search_set_wrap_around(false);
        let mut found = step(t);
        let mut wrapped = false;
        if !found {
            t.search_set_wrap_around(true);
            found = step(t);
            wrapped = found && !fresh;
            t.search_set_wrap_around(false);
        }
        self.found.set(Some(found));
        self.wrapped.set(wrapped);
        self.note.set_text(if !found {
            "No match"
        } else if wrapped {
            if forward {
                "Wrapped to the top"
            } else {
                "Wrapped to the bottom"
            }
        } else {
            ""
        });
    }

    /// For the test hook.
    pub fn status(&self) -> (bool, String, Option<bool>, bool) {
        (
            self.is_open(),
            self.entry.text().to_string(),
            self.found.get(),
            self.wrapped.get(),
        )
    }
}

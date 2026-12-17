//! The card under a pane that shows what the assistant suggested for a `#`
//! line. A native widget. It can put the command at the prompt (typed, never
//! run); there is no run action anywhere in it.

use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use pikko_apps_core::term::ask::{SuggestionRefusal, validate_suggestion};
use pikko_apps_core::term::danger::classify;
use pikko_ipc::Where;

use crate::ask::{DOWN, Outcome, STOPPED};

/// What a test reads back: a plain copy of what is on show.
#[derive(Clone, Debug, Default)]
#[allow(dead_code)] // read by the test hooks only
pub struct CardInfo {
    /// `working`, `suggestion`, `refused`, `message`, `stopped` or `down`.
    pub state: String,
    pub tag: Option<String>,
    pub command: String,
    pub parts: Vec<String>,
    pub warning: Option<String>,
    pub message: String,
    pub buttons: Vec<String>,
}

pub struct SuggestCard {
    pub root: gtk4::Box,
    tag: gtk4::Label,
    status: gtk4::Label,
    command: gtk4::Label,
    parts: gtk4::Box,
    warning: gtk4::Label,
    buttons: gtk4::Box,
    info: RefCell<Option<CardInfo>>,
    on_close: RefCell<Option<Box<dyn Fn()>>>,
}

/// Text from outside, made safe to look at: line breaks show as a mark and
/// other control characters as a dot, so nothing hidden is drawn.
fn readable(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\n' | '\r' => '\u{21b5}',
            c if c.is_control() => '\u{b7}',
            c => c,
        })
        .collect()
}

fn tag_words(place: Option<Where>) -> Option<&'static str> {
    match place? {
        Where::Device => Some("on this device"),
        Where::Cloud => Some("in the cloud"),
    }
}

impl SuggestCard {
    pub fn new() -> Rc<SuggestCard> {
        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        root.set_margin_start(8);
        root.set_margin_end(8);
        root.set_margin_top(6);
        root.set_margin_bottom(6);
        root.add_css_class("card");
        root.set_visible(false);
        root.set_widget_name("pikko-suggest-card");
        root.update_property(&[gtk4::accessible::Property::Label("Command suggestion")]);

        let head = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let status = gtk4::Label::new(None);
        status.set_xalign(0.0);
        status.set_wrap(true);
        status.set_hexpand(true);
        status.add_css_class("heading");
        let tag = gtk4::Label::new(None);
        tag.add_css_class("dim-label");
        tag.set_visible(false);
        head.append(&status);
        head.append(&tag);

        let command = gtk4::Label::new(None);
        command.set_xalign(0.0);
        command.set_wrap(true);
        command.set_selectable(false);
        command.add_css_class("monospace");
        command.set_visible(false);

        let parts = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        let warning = gtk4::Label::new(None);
        warning.set_xalign(0.0);
        warning.set_wrap(true);
        warning.add_css_class("error");
        warning.set_visible(false);

        let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        buttons.set_halign(gtk4::Align::End);

        root.append(&head);
        root.append(&command);
        root.append(&parts);
        root.append(&warning);
        root.append(&buttons);

        let card = Rc::new(SuggestCard {
            root,
            tag,
            status,
            command,
            parts,
            warning,
            buttons,
            info: RefCell::new(None),
            on_close: RefCell::new(None),
        });
        // Escape closes the card.
        let keys = gtk4::EventControllerKey::new();
        let weak = Rc::downgrade(&card);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk4::gdk::Key::Escape
                && let Some(c) = weak.upgrade()
                && c.is_shown()
            {
                c.close();
                return gtk4::glib::Propagation::Stop;
            }
            gtk4::glib::Propagation::Proceed
        });
        card.root.add_controller(keys);
        card
    }

    pub fn is_shown(&self) -> bool {
        self.info.borrow().is_some()
    }

    pub fn info(&self) -> Option<CardInfo> {
        self.info.borrow().clone()
    }

    /// Called after the card closes, so the pane can take the focus back.
    pub fn set_on_close(&self, f: impl Fn() + 'static) {
        *self.on_close.borrow_mut() = Some(Box::new(f));
    }

    pub fn close(&self) {
        self.hide();
        if let Some(f) = self.on_close.borrow().as_ref() {
            f();
        }
    }

    pub fn hide(&self) {
        *self.info.borrow_mut() = None;
        self.root.set_visible(false);
        self.clear();
    }

    fn clear(&self) {
        while let Some(c) = self.buttons.first_child() {
            self.buttons.remove(&c);
        }
        while let Some(c) = self.parts.first_child() {
            self.parts.remove(&c);
        }
        self.tag.set_visible(false);
        self.command.set_visible(false);
        self.warning.set_visible(false);
    }

    fn close_button(self: &Rc<Self>) -> gtk4::Button {
        let b = gtk4::Button::with_label("Close");
        let weak = Rc::downgrade(self);
        b.connect_clicked(move |_| {
            if let Some(c) = weak.upgrade() {
                c.close();
            }
        });
        b
    }

    /// The working state: no buttons but Close, no where-tag (agentd has not
    /// said where it runs yet).
    pub fn show_working(self: &Rc<Self>) {
        self.clear();
        self.status.set_text("Thinking about a command\u{2026}");
        let close = self.close_button();
        self.buttons.append(&close);
        *self.info.borrow_mut() = Some(CardInfo {
            state: "working".into(),
            buttons: vec!["Close".into()],
            ..CardInfo::default()
        });
        self.root.set_visible(true);
    }

    /// Shows an answer. `put` gets the checked command, one plain line, and
    /// must only type it at the prompt.
    pub fn show_outcome(self: &Rc<Self>, outcome: Outcome, put: Rc<dyn Fn(&str)>) {
        match outcome {
            Outcome::Suggestion {
                command,
                parts,
                place,
            } => self.show_suggestion(&command, &parts, place, put),
            Outcome::Message(m) => self.show_plain("message", &m),
            Outcome::Stopped => self.show_plain("stopped", STOPPED),
            Outcome::Down => self.show_plain("down", DOWN),
        }
    }

    /// A message and Close. For `down` there is nothing else to offer.
    fn show_plain(self: &Rc<Self>, state: &str, message: &str) {
        self.clear();
        let text = readable(message);
        self.status.set_text(&text);
        let close = self.close_button();
        self.buttons.append(&close);
        *self.info.borrow_mut() = Some(CardInfo {
            state: state.into(),
            message: text,
            buttons: vec!["Close".into()],
            ..CardInfo::default()
        });
        self.root.set_visible(true);
        close.grab_focus();
    }

    fn show_suggestion(
        self: &Rc<Self>,
        command: &str,
        parts: &[(String, String)],
        place: Option<Where>,
        put: Rc<dyn Fn(&str)>,
    ) {
        self.clear();
        let checked = validate_suggestion(command);
        let shown = readable(command);
        self.command.set_text(&shown);
        self.command.set_visible(true);

        let tag = tag_words(place);
        if let Some(t) = tag {
            self.tag.set_text(t);
            self.tag.set_visible(true);
        }

        let mut part_lines = Vec::new();
        for (bit, means) in parts {
            let line = format!("{} means {}", readable(bit), readable(means));
            let l = gtk4::Label::new(Some(&line));
            l.set_xalign(0.0);
            l.set_wrap(true);
            self.parts.append(&l);
            part_lines.push(line);
        }

        // A warning on the command is shown with it (only for a command that
        // could be put at the prompt).
        let warning = checked
            .as_ref()
            .ok()
            .and_then(|c| classify(c))
            .map(|w| format!("{} {}", readable(&w.title), readable(&w.plain)));
        if let Some(w) = &warning {
            self.warning.set_text(w);
            self.warning.set_visible(true);
        }

        let mut labels = Vec::new();
        let (state, message) = match checked {
            Ok(cmd) => {
                self.status.set_text("Here is a command you could use:");
                let b = gtk4::Button::with_label("Put at my prompt");
                b.add_css_class("suggested-action");
                let weak = Rc::downgrade(self);
                let parts_owned = parts.to_vec();
                b.connect_clicked(move |_| {
                    let Some(c) = weak.upgrade() else { return };
                    // Checked again at the moment of the click.
                    match validate_suggestion(&cmd) {
                        Ok(ok) => {
                            c.hide();
                            put(&ok);
                        }
                        Err(r) => c.show_refusal(&cmd, &parts_owned, place, r),
                    }
                });
                self.buttons.append(&b);
                labels.push("Put at my prompt".to_string());
                ("suggestion", String::new())
            }
            Err(r) => {
                self.status.set_text(r.words());
                ("refused", r.words().to_string())
            }
        };
        let close = self.close_button();
        self.buttons.append(&close);
        labels.push("Close".to_string());
        *self.info.borrow_mut() = Some(CardInfo {
            state: state.into(),
            tag: tag.map(String::from),
            command: shown,
            parts: part_lines,
            warning,
            message,
            buttons: labels,
        });
        self.root.set_visible(true);
        close.grab_focus();
    }

    /// The card again, with no put button and the refusal in words.
    fn show_refusal(
        self: &Rc<Self>,
        command: &str,
        parts: &[(String, String)],
        place: Option<Where>,
        r: SuggestionRefusal,
    ) {
        // Re-render through the normal path: the check fails the same way.
        let _ = r;
        self.show_suggestion(command, parts, place, Rc::new(|_| {}));
    }
}

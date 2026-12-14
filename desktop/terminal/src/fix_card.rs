//! The card under a block that failed.
//!
//! It exists only while the assistant is on. What it can say comes from two places:
//! a hint read from the output on this device (nothing sent), or an ask to the
//! assistant, which sends only the command line and its exit code, shown here in full
//! before the click. "Run it" puts a command at the prompt and never presses Enter.

use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use pikko_apps_core::term::fixhint::Hint;

/// What a test reads back: a plain copy of what is on show.
#[derive(Clone, Debug, Default)]
#[allow(dead_code)] // read by the test hooks only
pub struct FixInfo {
    pub text: String,
    pub command: Option<String>,
    pub explain_shown: bool,
    /// What an ask would send, exactly.
    pub sends: Option<String>,
    pub buttons: Vec<String>,
}

pub struct FixCard {
    pub root: gtk4::Box,
    text: gtk4::Label,
    command: gtk4::Label,
    explain: gtk4::Label,
    sends: gtk4::Label,
    source: gtk4::Label,
    buttons: gtk4::Box,
    info: RefCell<Option<FixInfo>>,
    on_dismiss: RefCell<Option<Box<dyn Fn()>>>,
}

/// The callbacks the pane gives the card.
pub struct FixActions {
    /// Puts a checked command at the prompt. Never runs it.
    pub put: Rc<dyn Fn(&str)>,
    /// Sends exactly this question to the assistant (the card already showed it).
    pub ask: Rc<dyn Fn(String)>,
}

impl FixCard {
    pub fn new() -> Rc<FixCard> {
        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        root.set_margin_start(8);
        root.set_margin_end(8);
        root.set_margin_top(6);
        root.set_margin_bottom(6);
        root.add_css_class("pikko-fix");
        root.set_visible(false);
        root.set_widget_name("pikko-fix-card");
        root.update_property(&[gtk4::accessible::Property::Label(
            "Suggested fix for the command that failed",
        )]);

        let text = gtk4::Label::new(None);
        text.set_xalign(0.0);
        text.set_wrap(true);
        text.add_css_class("heading");
        let command = gtk4::Label::new(None);
        command.set_xalign(0.0);
        command.set_halign(gtk4::Align::Start);
        command.set_wrap(true);
        command.add_css_class("monospace");
        command.add_css_class("pikko-fix-cmd");
        command.set_visible(false);
        let explain = gtk4::Label::new(None);
        explain.set_xalign(0.0);
        explain.set_wrap(true);
        explain.set_visible(false);
        let sends = gtk4::Label::new(None);
        sends.set_xalign(0.0);
        sends.set_wrap(true);
        sends.add_css_class("dim-label");
        sends.add_css_class("caption");
        sends.set_visible(false);
        let source = gtk4::Label::new(None);
        source.set_xalign(1.0);
        source.add_css_class("dim-label");
        source.add_css_class("caption");
        let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let foot = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        foot.append(&buttons);
        source.set_hexpand(true);
        foot.append(&source);

        root.append(&text);
        root.append(&command);
        root.append(&explain);
        root.append(&sends);
        root.append(&foot);

        let card = Rc::new(FixCard {
            root,
            text,
            command,
            explain,
            sends,
            source,
            buttons,
            info: RefCell::new(None),
            on_dismiss: RefCell::new(None),
        });
        let keys = gtk4::EventControllerKey::new();
        let weak = Rc::downgrade(&card);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk4::gdk::Key::Escape
                && let Some(c) = weak.upgrade()
                && c.is_shown()
            {
                c.dismiss();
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

    #[allow(dead_code)] // read by the test hooks only
    pub fn info(&self) -> Option<FixInfo> {
        self.info.borrow().clone()
    }

    /// Called when the person says "Not now", so the pane can take the focus back.
    pub fn set_on_dismiss(&self, f: impl Fn() + 'static) {
        *self.on_dismiss.borrow_mut() = Some(Box::new(f));
    }

    /// "Not now" or Escape: the card goes and focus returns to the terminal.
    pub fn dismiss(&self) {
        self.hide();
        if let Some(f) = self.on_dismiss.borrow().as_ref() {
            f();
        }
    }

    pub fn hide(&self) {
        *self.info.borrow_mut() = None;
        self.root.set_visible(false);
        self.command.set_visible(false);
        self.explain.set_visible(false);
        self.sends.set_visible(false);
        while let Some(c) = self.buttons.first_child() {
            self.buttons.remove(&c);
        }
    }

    fn button(
        self: &Rc<Self>,
        label: &str,
        primary: bool,
        f: impl Fn(&Rc<FixCard>) + 'static,
    ) -> gtk4::Button {
        let b = gtk4::Button::with_label(label);
        if primary {
            b.add_css_class("suggested-action");
        }
        let weak = Rc::downgrade(self);
        b.connect_clicked(move |_| {
            if let Some(c) = weak.upgrade() {
                f(&c);
            }
        });
        self.buttons.append(&b);
        b
    }

    /// Shows the card for a failed command.
    ///
    /// * With a hint that has a command: Run it, Explain, Not now.
    /// * With a hint and no command: Explain, Suggest a fix (an ask), Not now.
    /// * With no hint: the question an ask would send, Suggest a fix, Not now.
    pub fn show(
        self: &Rc<Self>,
        exit: i32,
        hint: Option<Hint>,
        question: Option<String>,
        actions: FixActions,
    ) {
        self.hide();
        let mut labels = Vec::new();
        let mut shown_command = None;
        let mut shown_question = None;
        let FixActions { put, ask } = actions;

        match &hint {
            Some(h) => {
                self.text.set_text(&h.text);
                self.source
                    .set_text("Worked out on this device. Nothing was sent.");
                self.explain.set_text(&h.explain);
                if let Some(cmd) = &h.command {
                    self.command.set_text(cmd);
                    self.command.set_visible(true);
                    shown_command = Some(cmd.clone());
                    let cmd = cmd.clone();
                    let put = put.clone();
                    let b = self.button("Run it", true, move |c| {
                        // Typed at the prompt; the person presses Enter.
                        c.hide();
                        put(&cmd);
                    });
                    b.set_tooltip_text(Some(
                        "Puts the command at your prompt. Press Enter to run it.",
                    ));
                    labels.push("Run it".to_string());
                }
                self.button("Explain", false, |c| {
                    let on = !c.explain.is_visible();
                    c.explain.set_visible(on);
                    if let Some(i) = c.info.borrow_mut().as_mut() {
                        i.explain_shown = on;
                    }
                });
                labels.push("Explain".to_string());
            }
            None => {
                self.text.set_text(&format!(
                    "That command failed with exit code {exit}. Want the assistant to suggest a fix?"
                ));
                self.source.set_text("");
            }
        }
        if shown_command.is_none()
            && let Some(q) = question
        {
            self.sends.set_text(&format!("Asking sends only this: {q}"));
            self.sends.set_visible(true);
            shown_question = Some(q.clone());
            self.button("Suggest a fix", hint.is_none(), move |c| {
                c.hide();
                ask(q.clone());
            });
            labels.push("Suggest a fix".to_string());
        }
        self.button("Not now", false, |c| c.dismiss());
        labels.push("Not now".to_string());

        *self.info.borrow_mut() = Some(FixInfo {
            text: self.text.text().to_string(),
            command: shown_command,
            explain_shown: false,
            sends: shown_question,
            buttons: labels,
        });
        self.root.set_visible(true);
    }
}

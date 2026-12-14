//! The strip under the terminal: where the shell is (folder and git branch chips) and a
//! Command / Ask switch.
//!
//! The shell keeps editing the line, as it always has; this strip does not replace the
//! prompt. In Command mode Enter runs the line, exactly as before. In Ask mode Enter does not
//! run it: the typed line is cleared from the prompt and sent as a `#` question (the same
//! path, the same card, the same privacy rule: only the question text goes anywhere).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk4::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InputMode {
    Command,
    Ask,
}

type ModeFn = Box<dyn Fn(InputMode)>;

pub struct InputBar {
    pub root: gtk4::Box,
    folder: gtk4::Label,
    branch: gtk4::Label,
    hint: gtk4::Label,
    command_btn: gtk4::ToggleButton,
    ask_btn: gtk4::ToggleButton,
    mode: Cell<InputMode>,
    quiet: Cell<bool>,
    ghost: Cell<bool>,
    on_mode: RefCell<Option<ModeFn>>,
}

thread_local! {
    static CSS_DONE: Cell<bool> = const { Cell::new(false) };
}

/// The chip look, once per process: a rounded pill tinted from the text colour, so it follows
/// the theme (dark, light, high contrast) and never fixes a colour of its own.
pub fn install_css() {
    if CSS_DONE.with(|d| d.replace(true)) {
        return;
    }
    let Some(display) = gtk4::gdk::Display::default() else {
        return;
    };
    let css = gtk4::CssProvider::new();
    css.load_from_string(
        ".pikko-chip { border-radius: 999px; padding: 1px 10px; background-color: alpha(currentColor, 0.10); }\n\
         .pikko-chip-branch { background-color: alpha(currentColor, 0.16); }\n\
         .pikko-hdr-btn { min-width: 20px; min-height: 0; padding: 1px 2px; margin: 0; }\n\
         .pikko-saved-panel { border-right: 1px solid alpha(currentColor, 0.30); }\n\
         .pikko-block-bar { border-radius: 10px; padding: 2px; }\n\
         .pikko-fix { border-radius: 14px; padding: 8px 12px; border: 1px solid alpha(currentColor, 0.35); }\n\
         .pikko-fix-cmd { border-radius: 8px; padding: 4px 10px; background-color: alpha(currentColor, 0.10); }\n",
    );
    gtk4::style_context_add_provider_for_display(
        &display,
        &css,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

fn chip(css2: Option<&str>, name: &str) -> gtk4::Label {
    let l = gtk4::Label::new(None);
    l.add_css_class("pikko-chip");
    l.add_css_class("caption");
    if let Some(c) = css2 {
        l.add_css_class(c);
    }
    l.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
    l.set_max_width_chars(40);
    l.set_visible(false);
    l.update_property(&[gtk4::accessible::Property::Label(name)]);
    l
}

impl InputBar {
    pub fn new() -> Rc<InputBar> {
        let root = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        root.set_margin_start(8);
        root.set_margin_end(8);
        root.set_margin_top(4);
        root.set_margin_bottom(4);
        root.set_visible(false);
        root.set_widget_name("pikko-input-bar");
        root.update_property(&[gtk4::accessible::Property::Label(
            "Where you are, and input mode",
        )]);

        let folder = chip(None, "Folder");
        let branch = chip(Some("pikko-chip-branch"), "Git branch");
        let hint = gtk4::Label::new(None);
        hint.add_css_class("dim-label");
        hint.add_css_class("caption");
        hint.set_hexpand(true);
        hint.set_xalign(1.0);
        hint.set_ellipsize(gtk4::pango::EllipsizeMode::End);

        let command_btn = gtk4::ToggleButton::with_label("Command");
        let ask_btn = gtk4::ToggleButton::with_label("Ask");
        ask_btn.set_group(Some(&command_btn));
        command_btn.set_active(true);
        command_btn.set_tooltip_text(Some("Enter runs what you type (Ctrl+Shift+Q switches)"));
        ask_btn.set_tooltip_text(Some(
            "Enter asks the assistant what you type, and runs nothing (Ctrl+Shift+Q switches)",
        ));
        let modes = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        modes.add_css_class("linked");
        modes.append(&command_btn);
        modes.append(&ask_btn);
        modes.set_tooltip_text(None);
        modes.update_property(&[gtk4::accessible::Property::Label("Input mode")]);

        root.append(&folder);
        root.append(&branch);
        root.append(&hint);
        root.append(&modes);

        let bar = Rc::new(InputBar {
            root,
            folder,
            branch,
            hint,
            command_btn,
            ask_btn,
            mode: Cell::new(InputMode::Command),
            quiet: Cell::new(false),
            ghost: Cell::new(false),
            on_mode: RefCell::new(None),
        });
        for (btn, mode) in [
            (bar.command_btn.clone(), InputMode::Command),
            (bar.ask_btn.clone(), InputMode::Ask),
        ] {
            let weak = Rc::downgrade(&bar);
            btn.connect_toggled(move |b| {
                let Some(me) = weak.upgrade() else { return };
                if b.is_active() && !me.quiet.get() {
                    me.apply_mode(mode, true);
                }
            });
        }
        bar.apply_mode(InputMode::Command, false);
        bar
    }

    pub fn set_on_mode(&self, f: impl Fn(InputMode) + 'static) {
        *self.on_mode.borrow_mut() = Some(Box::new(f));
    }

    pub fn mode(&self) -> InputMode {
        self.mode.get()
    }

    fn apply_mode(&self, mode: InputMode, notify: bool) {
        self.mode.set(mode);
        self.show_hint();
        if notify && let Some(f) = self.on_mode.borrow().as_ref() {
            f(mode);
        }
    }

    fn show_hint(&self) {
        self.hint.set_text(match self.mode.get() {
            InputMode::Command if self.ghost.get() => {
                "Tab or Right arrow takes the grey suggestion; Enter runs the line"
            }
            InputMode::Command => "Enter runs the line",
            InputMode::Ask => "Enter asks the assistant; nothing runs",
        });
    }

    /// A suggestion is on show (or not): the hint says how to take it.
    pub fn set_ghost_hint(&self, on: bool) {
        if self.ghost.replace(on) != on {
            self.show_hint();
        }
    }

    /// Sets the mode from outside (the shortcut), keeping the buttons in step.
    pub fn set_mode(&self, mode: InputMode) {
        self.quiet.set(true);
        match mode {
            InputMode::Command => self.command_btn.set_active(true),
            InputMode::Ask => self.ask_btn.set_active(true),
        }
        self.quiet.set(false);
        self.apply_mode(mode, true);
    }

    /// Ask needs the assistant; with it off the switch stays on Command.
    pub fn set_ask_available(&self, on: bool) {
        self.ask_btn.set_sensitive(on);
        self.ask_btn.set_tooltip_text(Some(if on {
            "Enter asks the assistant what you type, and runs nothing (Ctrl+Shift+Q switches)"
        } else {
            "The assistant is off, so Ask is not available"
        }));
        if !on && self.mode.get() == InputMode::Ask {
            self.set_mode(InputMode::Command);
        }
    }

    pub fn set_context(&self, folder: Option<&str>, branch: Option<&str>) {
        match folder {
            Some(f) => {
                self.folder.set_text(f);
                self.folder.set_visible(true);
            }
            None => self.folder.set_visible(false),
        }
        match branch {
            Some(b) => {
                self.branch.set_text(b);
                self.branch.set_visible(true);
            }
            None => self.branch.set_visible(false),
        }
    }

    /// The words on show, for the test hooks.
    #[allow(dead_code)] // read by the test hooks only
    pub fn info(&self) -> (String, String, &'static str) {
        (
            if self.folder.is_visible() {
                self.folder.text().to_string()
            } else {
                String::new()
            },
            if self.branch.is_visible() {
                self.branch.text().to_string()
            } else {
                String::new()
            },
            match self.mode.get() {
                InputMode::Command => "command",
                InputMode::Ask => "ask",
            },
        )
    }
}

//! What the shell integration's events turn into: prompt marks, the gutter
//! (a failed command's exit code, a long command's duration), jumping between
//! prompts, "Copy last output", the long-command notice and the footer.
//!
//! Events come from the FIFO (`integration.rs`). For each Prompt, Command and
//! Done the cursor row is read once the screen has caught up, then turned into
//! an absolute line with the vertical adjustment.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk4::prelude::*;
use gtk4::{gio, glib};
use pikko_apps_core::term::blocks::BlockBook;
use pikko_apps_core::term::events::ShellEvent;
use pikko_apps_core::term::marks::{PromptMarks, should_notify};
use vte4::prelude::*;

use crate::pane::Pane;

pub const GUTTER_WIDTH: i32 = 124;
/// A Command or Done row is read at the next screen change, or this long after.
const QUICK: Duration = Duration::from_millis(15);
/// A Prompt row is read once the screen has been quiet this long, so a
/// multi-line prompt has finished printing and the cursor is on its last line.
const SETTLE: Duration = Duration::from_millis(30);
/// A Command (the typed line is read off the screen) waits this long for a quiet screen, at most
/// `COMMAND_MAX`, so a command that prints at once is still read.
const COMMAND_SETTLE: Duration = Duration::from_millis(20);
const COMMAND_MAX: Duration = Duration::from_millis(120);
/// Shown in the gutter next to the exit code only above this.
pub const SHOW_DURATION_MS: u64 = 1000;
const NOTE_SECONDS: u32 = 6;
pub const NO_MARKS_NOTE: &str =
    "Prompt marks and the danger check on Enter aren't available for this shell.";
const FIRST_WORD_MAX: usize = 32;
/// A typed command is read over at most this many rows.
const MAX_COMMAND_ROWS: i64 = 40;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Idle,
    AtPrompt,
    Running,
}

struct Pending {
    ev: ShellEvent,
    arrived: Instant,
}

/// The grey text after the cursor: the rest of a command run before in this folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ghost {
    pub line: i64,
    pub col: i64,
    pub text: String,
}

pub struct MarkState {
    pub marks: RefCell<PromptMarks>,
    pub book: RefCell<BlockBook>,
    pub phase: Cell<Phase>,
    pub commands_run: Cell<u32>,
    pub last_line: RefCell<String>,
    pub last_truncated: Cell<bool>,
    /// True once the shell has really reported a prompt.
    pub active: Cell<bool>,
    pub shell_cwd: RefCell<Option<String>>,
    /// The git branch the shell last reported (none outside a repository).
    pub shell_branch: RefCell<Option<String>>,
    /// Draws the blocks over the terminal: separators, edges, chips, the selection.
    pub layer: gtk4::DrawingArea,
    /// The column left of the terminal the layer draws status marks in; a click selects a block.
    pub spacer: gtk4::Box,
    /// The block actions, shown over the selected block.
    pub toolbar: gtk4::Box,
    pub toolbar_name: gtk4::Label,
    /// The header buttons of the blocks on screen, placed in the gutter beside their rows.
    pub header_fixed: gtk4::Fixed,
    pub header_rows: RefCell<std::collections::HashMap<u64, crate::header_ui::HeaderRow>>,
    pub ghost: RefCell<Option<Ghost>>,
    /// The last key typed in the pane: a suggestion is not taken while its echo is pending.
    pub last_key: Cell<Instant>,
    /// The terminal's colours as last applied (the fold paints over output with the background).
    pub bg: Cell<(f64, f64, f64)>,
    pub footer: gtk4::Box,
    note: gtk4::Label,
    copy_button: gtk4::Button,
    note_gen: Cell<u32>,
    pending: RefCell<VecDeque<Pending>>,
    last_change: Cell<Instant>,
    timer_running: Cell<bool>,
}

impl MarkState {
    /// When the screen last changed.
    pub fn last_change_pub(&self) -> Instant {
        self.last_change.get()
    }

    pub fn new() -> MarkState {
        let layer = gtk4::DrawingArea::new();
        layer.set_hexpand(true);
        layer.set_vexpand(true);
        layer.set_can_target(false);
        layer.set_visible(false);
        // The layer draws marks here and in the terminal's own area; the terminal does not move.
        let spacer = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        spacer.set_width_request(GUTTER_WIDTH);
        spacer.set_hexpand(false);
        spacer.set_visible(false);
        let toolbar = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        let toolbar_name = gtk4::Label::new(None);
        let header_fixed = gtk4::Fixed::new();
        // Exactly the gutter wide: a wider one would push the terminal to the right of where
        // the layer draws (the layer assumes the terminal starts at GUTTER_WIDTH).
        header_fixed.set_hexpand(false);
        header_fixed.set_vexpand(true);
        header_fixed.set_size_request(GUTTER_WIDTH, -1);
        spacer.append(&header_fixed);

        let note = gtk4::Label::new(None);
        note.set_xalign(0.0);
        note.set_hexpand(true);
        note.set_wrap(true);
        note.add_css_class("dim-label");
        note.set_visible(false);
        let copy_button = gtk4::Button::with_label("Copy last output");
        copy_button.add_css_class("flat");
        copy_button.set_tooltip_text(Some("Copy last output (Ctrl+Shift+Y)"));
        copy_button.set_visible(false);
        let footer = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        footer.set_margin_start(6);
        footer.set_margin_end(6);
        footer.append(&note);
        footer.append(&copy_button);
        footer.set_visible(false);

        MarkState {
            marks: RefCell::new(PromptMarks::new()),
            book: RefCell::new(BlockBook::new()),
            phase: Cell::new(Phase::Idle),
            commands_run: Cell::new(0),
            last_line: RefCell::new(String::new()),
            last_truncated: Cell::new(false),
            active: Cell::new(false),
            shell_cwd: RefCell::new(None),
            shell_branch: RefCell::new(None),
            layer,
            spacer,
            toolbar,
            toolbar_name,
            header_fixed,
            header_rows: RefCell::new(std::collections::HashMap::new()),
            ghost: RefCell::new(None),
            last_key: Cell::new(Instant::now()),
            bg: Cell::new((0.09, 0.08, 0.10)),
            footer,
            note,
            copy_button,
            note_gen: Cell::new(0),
            pending: RefCell::new(VecDeque::new()),
            last_change: Cell::new(Instant::now()),
            timer_running: Cell::new(false),
        }
    }
}

impl Default for MarkState {
    fn default() -> Self {
        Self::new()
    }
}

fn notify_threshold_ms() -> u64 {
    #[cfg(feature = "test-hooks")]
    if let Some(s) = std::env::var("PIKKO_NOTIFY_AFTER_S")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
    {
        return s.saturating_mul(1000);
    }
    10_000
}

impl Pane {
    /// Wires the gutter, the copy button and the screen watcher. Called once
    /// from `Pane::new`, with the integration decided.
    pub fn wire_marks(self: &Rc<Self>, integration: bool) {
        let m = &self.marks;
        if integration {
            m.layer.set_visible(true);
            m.spacer.set_visible(true);
            m.footer.set_visible(true);
            m.copy_button.set_visible(true);
        }
        self.wire_blocks(integration);
        let weak = Rc::downgrade(self);
        self.term.connect_contents_changed(move |_| {
            if let Some(p) = weak.upgrade() {
                p.marks.last_change.set(Instant::now());
                p.flush_events();
                p.sync_toolbar();
                p.update_ghost();
            }
        });
        let weak = Rc::downgrade(self);
        m.copy_button.connect_clicked(move |_| {
            if let Some(p) = weak.upgrade() {
                p.copy_last_output();
                p.term.grab_focus();
            }
        });
        if !integration {
            self.say(NO_MARKS_NOTE);
        }
    }

    /// A short line in the footer, gone after a few seconds.
    pub fn say(self: &Rc<Self>, text: &str) {
        let m = &self.marks;
        let gen_ = m.note_gen.get().wrapping_add(1);
        m.note_gen.set(gen_);
        m.note.set_text(text);
        m.note.set_visible(true);
        m.footer.set_visible(true);
        let weak = Rc::downgrade(self);
        glib::timeout_add_seconds_local_once(NOTE_SECONDS, move || {
            if let Some(p) = weak.upgrade()
                && p.marks.note_gen.get() == gen_
            {
                p.marks.note.set_visible(false);
                p.marks.note.set_text("");
                p.marks.footer.set_visible(p.marks.copy_button.is_visible());
            }
        });
    }

    /// One parsed, nonce-checked event from the FIFO.
    pub fn on_shell_event(self: &Rc<Self>, ev: ShellEvent) {
        let m = &self.marks;
        match ev {
            ShellEvent::Cwd { path } => {
                if path.starts_with('/') {
                    *m.shell_cwd.borrow_mut() = Some(path);
                }
            }
            ShellEvent::Git { branch } => {
                *m.shell_branch.borrow_mut() = branch;
            }
            ShellEvent::Line { text, truncated } => {
                // Only while a line is being typed.
                if m.phase.get() == Phase::AtPrompt {
                    *m.last_line.borrow_mut() = text.clone();
                    m.last_truncated.set(truncated);
                    // The Enter guard may be waiting for exactly this.
                    self.guard_line(&text);
                }
            }
            ev @ (ShellEvent::Prompt | ShellEvent::Command { .. } | ShellEvent::Done { .. }) => {
                if matches!(ev, ShellEvent::Prompt) {
                    m.active.set(true);
                }
                m.pending.borrow_mut().push_back(Pending {
                    ev,
                    arrived: Instant::now(),
                });
                self.ensure_timer();
            }
        }
    }

    fn ensure_timer(self: &Rc<Self>) {
        let m = &self.marks;
        if m.timer_running.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(10), move || {
            let Some(p) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            p.flush_events();
            if p.marks.pending.borrow().is_empty() {
                p.marks.timer_running.set(false);
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
    }

    /// Resolves queued events in order, once the screen has caught up.
    fn flush_events(self: &Rc<Self>) {
        let m = &self.marks;
        loop {
            let now = Instant::now();
            let ready = match m.pending.borrow().front() {
                None => return,
                Some(h) => match h.ev {
                    ShellEvent::Prompt => {
                        now.duration_since(h.arrived.max(m.last_change.get())) >= SETTLE
                    }
                    // The typed line is read at a Command: wait for its last characters to be
                    // drawn (the FIFO and the pty are separate paths), but never for long.
                    ShellEvent::Command { .. } => {
                        now.duration_since(h.arrived.max(m.last_change.get())) >= COMMAND_SETTLE
                            || now.duration_since(h.arrived) >= COMMAND_MAX
                    }
                    _ => m.last_change.get() > h.arrived || now.duration_since(h.arrived) >= QUICK,
                },
            };
            if !ready {
                return;
            }
            let Some(h) = m.pending.borrow_mut().pop_front() else {
                return;
            };
            let (col, row) = self.cursor_cell();
            self.apply(h.ev, row, col);
        }
    }

    /// The scrollback line at the top of the screen (the screen is the last
    /// `page_size` lines).
    pub(crate) fn screen_top_pub(&self) -> i64 {
        self.screen_top()
    }

    fn screen_top(&self) -> i64 {
        self.term
            .vadjustment()
            .map(|a| (a.upper() - a.page_size()).round().max(0.0) as i64)
            .unwrap_or(0)
    }

    /// The cursor as (column, absolute line).
    fn cursor_cell(&self) -> (i64, i64) {
        let (col, row) = self.term.cursor_position();
        (col, self.screen_top() + row)
    }

    fn apply(self: &Rc<Self>, ev: ShellEvent, line: i64, col: i64) {
        let m = &self.marks;
        match ev {
            ShellEvent::Prompt => {
                m.marks.borrow_mut().on_prompt(line);
                m.book.borrow_mut().on_prompt(line, col);
                m.phase.set(Phase::AtPrompt);
                m.last_line.borrow_mut().clear();
                m.last_truncated.set(false);
                self.refresh_context();
            }
            ShellEvent::Command { text_len } => {
                m.commands_run.set(m.commands_run.get().saturating_add(1));
                m.phase.set(Phase::Running);
                // The typed text is not kept by the guard; the block keeps the command line.
                m.last_line.borrow_mut().clear();
                m.last_truncated.set(false);
                let (command, out_line) = self.typed_command(text_len, line);
                let cwd = m.shell_cwd.borrow().clone();
                let branch = m.shell_branch.borrow().clone();
                // The folder history behind the ghost suggestion (kept on this device only).
                let hist_cwd = cwd.clone().or_else(|| self.cwd());
                if let Some(d) = hist_cwd {
                    self.ctx.record_history(&command, &d);
                }
                m.book
                    .borrow_mut()
                    .on_command(out_line, command, cwd, branch);
                // A new command: the old fix card is about the old one.
                self.fix.hide();
            }
            ShellEvent::Done { exit, millis } => {
                m.marks.borrow_mut().on_done(exit, millis);
                m.phase.set(Phase::Idle);
                let closed = m
                    .book
                    .borrow_mut()
                    .on_done(line, col, exit, millis)
                    .cloned();
                if let Some(b) = closed {
                    self.maybe_notify(b.first_word(), exit, millis);
                    self.offer_fix(&b);
                }
            }
            _ => {}
        }
        m.layer.queue_draw();
        self.sync_toolbar();
        self.update_ghost();
    }

    /// What was typed at the last prompt, read from the screen (the shell never sends command
    /// text), and the line the output starts on. The text runs from the prompt's end to the
    /// first hard line break: a command that wrapped is one line to VTE, and output that
    /// already arrived sits after that break and is never read as the command. The output line
    /// comes from the rows the typed text fills, not from the cursor, which the command's own
    /// output may already have moved.
    fn typed_command(&self, _text_len: u32, cmd_line: i64) -> (String, i64) {
        let Some((row, col)) = self
            .marks
            .book
            .borrow()
            .last()
            .map(|b| (b.prompt, b.prompt_col))
        else {
            return (String::new(), cmd_line);
        };
        let cols = self.term.column_count().max(1);
        let last = (cmd_line - 1).min(row + MAX_COMMAND_ROWS).max(row);
        let (text, _) = self.term.text_range_format(
            vte4::Format::Text,
            row as _,
            col as _,
            last as _,
            cols as _,
        );
        let text = text.map(|t| t.to_string()).unwrap_or_default();
        let typed = text.split('\n').next().unwrap_or("").trim_end();
        let n = typed.chars().count() as i64;
        let rows_used = ((col + n + cols - 1) / cols).max(1);
        let out_line = (row + rows_used).min(cmd_line).max(row + 1);
        (
            pikko_apps_core::term::blocks::clean_command(typed),
            out_line,
        )
    }

    fn window_focused(&self) -> bool {
        self.term
            .root()
            .and_then(|r| r.downcast::<gtk4::Window>().ok())
            .is_some_and(|w| w.is_active())
    }

    /// A command that ran at least 10 s and ended while the window is not in
    /// front: "<first word> finished" and the exit code, nothing more.
    fn maybe_notify(&self, first_word: &str, exit: i32, millis: u64) {
        let threshold = notify_threshold_ms();
        // `should_notify` holds the rule; shifting by the threshold keeps one
        // place for it when a rig test shortens the time.
        let shifted = millis.saturating_add(10_000u64.saturating_sub(threshold));
        if !should_notify(shifted, self.window_focused()) {
            return;
        }
        let Some(app) = gio::Application::default() else {
            return;
        };
        let title = if first_word.is_empty() {
            "Command finished".to_string()
        } else {
            format!("{first_word} finished")
        };
        let n = gio::Notification::new(&title);
        n.set_body(Some(&format!("Exit code {exit}")));
        app.send_notification(None, &n);
    }

    /// Ctrl+Shift+Up/Down: put the previous or next prompt at the top of the
    /// screen. Past the last prompt, return to the live end.
    pub fn jump(&self, dir: i32) {
        let Some(adj) = self.term.vadjustment() else {
            return;
        };
        let here = adj.value().round() as i64;
        let marks = self.marks.marks.borrow();
        let max = (adj.upper() - adj.page_size()).max(0.0);
        if dir < 0 {
            if let Some(l) = marks.prev(here) {
                adj.set_value(l as f64);
            }
        } else if let Some(l) = marks.next(here) {
            adj.set_value((l as f64).min(max));
        } else {
            adj.set_value(max);
        }
        drop(marks);
        // The block at the top of the screen is the one in hand.
        self.select_block_at(adj.value().round() as i64);
    }

    /// The text between the last finished command's Command and Done marks.
    pub fn last_output_text(&self) -> Option<String> {
        let i = self
            .marks
            .book
            .borrow()
            .blocks()
            .iter()
            .rposition(|b| b.exit.is_some() && b.is_command())?;
        self.block_output_text(i)
    }

    /// The output of block `i`, read from the screen and scrollback.
    pub fn block_output_text(&self, i: usize) -> Option<String> {
        let (start, end) = self.marks.book.borrow().output_range(i)?;
        let cols = self.term.column_count();
        let (text, _) =
            self.term
                .text_range_format(vte4::Format::Text, start as _, 0, end as _, cols as _);
        let text = text?.to_string();
        let text = text.trim_end_matches(['\n', '\r']).to_string();
        (!text.is_empty()).then_some(text)
    }

    /// Toolbar button and Ctrl+Shift+Y: the selected block's output, else the last one's.
    pub fn copy_last_output(self: &Rc<Self>) {
        let target = self.marks.book.borrow().target();
        match target.and_then(|i| self.block_output_text(i)) {
            Some(text) => {
                self.term.display().clipboard().set_text(&text);
                self.say("Copied the output.");
            }
            None => self.say("There is no finished command output to copy."),
        }
    }

    /// Asks the shell for the line being typed (Tasks 19 and 20). Only between
    /// a Prompt and its Command; the answer fills `last_line`.
    #[allow(dead_code)] // used by the Ask-the-AI tasks
    pub fn request_line(&self) {
        if self.marks.active.get() && self.marks.phase.get() == Phase::AtPrompt {
            self.feed_child(crate::integration::LINE_REPORT_KEYS);
        }
    }

    /// Test hook: the pane is treated as sitting at a prompt (a shell busy
    /// with something else never reports one).
    #[cfg(feature = "test-hooks")]
    pub fn force_at_prompt(&self) {
        self.marks.active.set(true);
        self.marks.phase.set(Phase::AtPrompt);
    }

    /// Marks, oldest first, for the test hooks.
    #[cfg(feature = "test-hooks")]
    pub fn mark_lines(&self) -> Vec<i64> {
        let marks = self.marks.marks.borrow();
        let mut out = Vec::new();
        let mut at = -1;
        while let Some(n) = marks.next(at) {
            out.push(n);
            at = n;
        }
        out
    }
}

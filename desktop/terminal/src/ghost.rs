//! The ghost suggestion: the rest of a command this person ran before in this folder, drawn
//! grey after the cursor. Right arrow or Tab at the end of the line types it; anything else
//! ignores it.
//!
//! Purely local. The suggestion comes from `Ctx::history` (a file on this device) and is
//! worked out from the typed text on the screen; nothing here sends a word anywhere. Taking it
//! types the rest of the line and never presses Enter, so the Enter check still applies.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk4::prelude::*;
use pikko_apps_core::term::ask::validate_suggestion;
use vte4::prelude::*;

use crate::input_bar::InputMode;
use crate::marks_ui::{Ghost, Phase};
use crate::pane::Pane;

/// A key typed this recently, with the screen not yet changed, may still be on its way back
/// from the shell: the suggestion is not taken then (the key goes through as it always did).
const ECHO_WAIT: Duration = Duration::from_millis(80);

impl Pane {
    /// What the ghost would be right now, from the screen and the history.
    fn compute_ghost(&self) -> Option<Ghost> {
        let m = &self.marks;
        if !m.active.get() || m.phase.get() != Phase::AtPrompt {
            return None;
        }
        if self.input.mode() != InputMode::Command {
            return None;
        }
        // With broadcast on, a key goes to every pane; the suggestion would go to one.
        if self.peers_now_pub() {
            return None;
        }
        let (prompt_line, prompt_col) = {
            let book = m.book.borrow();
            let b = book.last()?;
            if b.is_command() || b.exit.is_some() {
                return None;
            }
            (b.prompt, b.prompt_col)
        };
        let (col, row) = self.term.cursor_position();
        let line = self.screen_top_pub() + row;
        if line != prompt_line || col < prompt_col {
            return None;
        }
        let cols = self.term.column_count().max(1);
        let (text, _) = self.term.text_range_format(
            vte4::Format::Text,
            prompt_line as _,
            prompt_col as _,
            prompt_line as _,
            cols as _,
        );
        let text = text.map(|t| t.to_string()).unwrap_or_default();
        let on_row = text.split('\n').next().unwrap_or("").trim_end().to_string();
        // Plain one-column characters only: what is typed lines up with the cells.
        if !on_row.is_ascii() {
            return None;
        }
        let offset = (col - prompt_col) as usize;
        // Text after the cursor (the person moved back into the line): no suggestion.
        if on_row.len() > offset {
            return None;
        }
        let typed = format!("{on_row:<offset$}");
        if typed.trim().is_empty() {
            return None;
        }
        let cwd = m.shell_cwd.borrow().clone().or_else(|| self.cwd())?;
        let rest = self.ctx.history.borrow().suggest(&typed, &cwd)?;
        // It must fit on this row, so that what is drawn is what would be typed.
        if rest.chars().count() as i64 + col >= cols {
            return None;
        }
        validate_suggestion(&rest).ok()?;
        Some(Ghost {
            line,
            col,
            text: rest,
        })
    }

    /// Recomputes the ghost and redraws when it changed. Cheap enough to run on every
    /// screen change: one row of text, and only at a prompt.
    pub fn update_ghost(&self) {
        let m = &self.marks;
        // Nothing to do (and no text to read) while a command runs.
        if m.ghost.borrow().is_none() && m.phase.get() != Phase::AtPrompt {
            return;
        }
        let new = self.compute_ghost();
        if *m.ghost.borrow() != new {
            self.input.set_ghost_hint(new.is_some());
            *m.ghost.borrow_mut() = new;
            m.layer.queue_draw();
        }
    }

    /// Right arrow or Tab: types the suggestion's text (never Enter). False when there is
    /// none to take, and the key goes on to the shell as usual.
    pub fn accept_ghost(self: &Rc<Self>) -> bool {
        let m = &self.marks;
        if m.ghost.borrow().is_none() {
            return false;
        }
        if m.last_key.get() > m.last_change_pub() && m.last_key.get().elapsed() < ECHO_WAIT {
            return false;
        }
        // Worked out again, so what is typed is what is on screen now.
        let Some(g) = self.compute_ghost() else {
            self.update_ghost();
            return false;
        };
        let Ok(text) = validate_suggestion(&g.text) else {
            return false;
        };
        self.feed_child(text.as_bytes());
        *m.ghost.borrow_mut() = None;
        self.input.set_ghost_hint(false);
        m.layer.queue_draw();
        true
    }

    /// Notes that a key was typed (for the echo wait above).
    pub fn note_key(&self) {
        self.marks.last_key.set(Instant::now());
    }

    /// The suggestion's text, for the test hooks.
    #[cfg(feature = "test-hooks")]
    pub fn ghost_text(&self) -> Option<String> {
        self.marks.ghost.borrow().as_ref().map(|g| g.text.clone())
    }
}

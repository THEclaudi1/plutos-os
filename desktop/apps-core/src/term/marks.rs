//! Prompt marks for jump-to-previous/next prompt and "last command output".

use std::collections::VecDeque;

pub const MAX_MARKS: usize = 2000;

#[derive(Debug, Default, Clone)]
pub struct PromptMarks {
    marks: VecDeque<i64>,
    last_done: Option<(i32, u64)>,
}

impl PromptMarks {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.marks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.marks.is_empty()
    }

    /// Records a prompt at an absolute line. Marks stay sorted and unique.
    pub fn on_prompt(&mut self, abs_line: i64) {
        match self.marks.back() {
            Some(&last) if abs_line <= last => {
                if let Err(pos) = self.marks.binary_search(&abs_line) {
                    self.marks.insert(pos, abs_line);
                }
            }
            _ => self.marks.push_back(abs_line),
        }
        while self.marks.len() > MAX_MARKS {
            self.marks.pop_front();
        }
    }

    pub fn on_done(&mut self, exit: i32, millis: u64) {
        self.last_done = Some((exit, millis));
    }

    pub fn last_done(&self) -> Option<(i32, u64)> {
        self.last_done
    }

    /// The scrollback lost `dropped` lines at the top: shift marks up and forget those gone.
    pub fn on_scrolled_out(&mut self, dropped: i64) {
        if dropped <= 0 {
            return;
        }
        self.marks = self
            .marks
            .iter()
            .filter(|&&m| m >= dropped)
            .map(|&m| m - dropped)
            .collect();
    }

    /// The nearest mark strictly above `from`.
    pub fn prev(&self, from: i64) -> Option<i64> {
        self.marks.iter().rev().find(|&&m| m < from).copied()
    }

    /// The nearest mark strictly below `from`.
    pub fn next(&self, from: i64) -> Option<i64> {
        self.marks.iter().find(|&&m| m > from).copied()
    }

    /// Output lines of the last finished command as `[start, end)`: from the line after the
    /// second-to-last prompt to the last prompt.
    pub fn last_output_range(&self) -> Option<(i64, i64)> {
        let n = self.marks.len();
        if n < 2 {
            return None;
        }
        let (start, end) = (self.marks[n - 2] + 1, self.marks[n - 1]);
        (start < end).then_some((start, end))
    }
}

/// Notify about a finished command only when it was long and the window is not focused.
pub fn should_notify(millis: u64, window_focused: bool) -> bool {
    millis >= 10_000 && !window_focused
}

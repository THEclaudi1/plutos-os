//! The paste guard: text headed for a pane is read, checked line by line and
//! held behind the warning bar when any line is dangerous.

use pikko_apps_core::term::danger::{Warning, classify};

/// The first warning among the lines of `text`, if any.
pub fn paste_warning(text: &str) -> Option<Warning> {
    text.split(['\n', '\r']).find_map(classify)
}

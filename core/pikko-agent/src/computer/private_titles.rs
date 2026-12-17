//! Private browser windows, known by their titles in every language the
//! browsers ship. `NeverShow::hides` asks this, so the screenshot loop, the
//! PAP bridge, the Mac's reader and the judge all read the same list.
//!
//! The title is all there is: on Wayland a private window has the same app
//! id as any other (Firefox and Chromium alike), and neither browser marks it
//! for assistive apps except in its name. Firefox puts the words in the
//! window's title, Chrome and the browsers built on it only in the window's
//! accessible name, which the readers check too.
//!
//! The words are looked for only where the browsers put them, so an ordinary
//! window whose page or file is about private windows isn't hidden.

mod words;

use words::{HEADS, OPENINGS, TAILS};

/// What separates the parts of an ordinary window's title.
const SEPARATORS: [&str; 4] = [" — ", " – ", " - ", " | "];

/// True if `title` is one a browser gives a private window.
pub(super) fn is_private(title: &str) -> bool {
    let title = clean(title);
    let t = title.trim();
    // "page - Google Chrome (anonym)", "page — Navigation privée".
    TAILS.iter().any(|w| {
        t.strip_suffix(w)
            .is_some_and(|before| w.starts_with(['(', '（']) || ends_a_word(before))
    })
    // "page — Navigation privée de Mozilla Firefox": after the words comes
    // the browser's name and nothing else.
    || HEADS.iter().any(|w| {
        t.rfind(w).is_some_and(|at| {
            let name = &t[at + w.len()..];
            ends_a_word(&t[..at]) && !SEPARATORS.iter().any(|s| name.contains(s))
        })
    })
    || OPENINGS.iter().any(|w| t.starts_with(w))
}

/// Whether a word can start after `before`.
fn ends_a_word(before: &str) -> bool {
    !before.ends_with(char::is_alphanumeric)
}

/// Small letters, no marks for writing direction, single spaces (the words
/// are written so too).
fn clean(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    for c in title.chars() {
        match c {
            '\u{61c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}' => {}
            c if c.is_whitespace() => {
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            c => out.extend(c.to_lowercase()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_are_written_as_titles_are_read() {
        for w in [TAILS, HEADS, OPENINGS].concat() {
            assert_eq!(clean(w), w);
            assert!(w.chars().filter(|c| c.is_alphabetic()).count() > 1, "{w}");
        }
    }

    #[test]
    fn every_word_is_found_where_the_browsers_put_it() {
        for w in TAILS {
            assert!(is_private(&format!("Page - Browser {w}")), "{w}");
            assert!(is_private(w), "{w}");
        }
        for w in HEADS {
            assert!(is_private(&format!("Page — {w}Browser")), "{w}");
        }
        for w in OPENINGS {
            assert!(is_private(&format!("{w}Page")), "{w}");
        }
    }
}

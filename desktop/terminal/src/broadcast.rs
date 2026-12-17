//! Broadcast typing: Ctrl+Shift+B types into every pane of a tab. The banner
//! and the key-to-bytes mapping live here.

use gtk4::gdk::{Key, ModifierType as M};
use gtk4::prelude::*;

pub const BANNER_TEXT: &str =
    "Broadcast is on: what you type goes to every pane in this tab. Ctrl+Shift+B turns it off.";

/// The strip shown across the tab while broadcast is on.
pub fn banner() -> gtk4::Label {
    let l = gtk4::Label::new(Some(BANNER_TEXT));
    l.set_xalign(0.0);
    l.set_wrap(true);
    l.set_margin_start(8);
    l.set_margin_end(8);
    l.set_margin_top(4);
    l.set_margin_bottom(4);
    l.add_css_class("warning");
    l.set_widget_name("pikko-broadcast-banner");
    l.set_visible(false);
    l
}

/// The bytes a key press sends to a shell, for the keys broadcast mirrors:
/// text, Backspace, Tab, Escape, the arrows, Home/End/Delete and Ctrl+letter.
/// Return is not here (it goes through each pane's own Enter guard), and
/// Ctrl+Shift chords are the Terminal's own shortcuts.
pub fn key_bytes(key: Key, state: M) -> Option<Vec<u8>> {
    let ctrl = state.contains(M::CONTROL_MASK);
    let alt = state.contains(M::ALT_MASK) || state.contains(M::META_MASK);
    if state.contains(M::SUPER_MASK) || (ctrl && state.contains(M::SHIFT_MASK)) {
        return None;
    }
    let mut out: Vec<u8> = Vec::new();
    if alt {
        out.push(0x1b);
    }
    let named: Option<&[u8]> = match key {
        Key::BackSpace => Some(b"\x7f"),
        Key::Tab => Some(b"\t"),
        Key::Escape => Some(b"\x1b"),
        Key::Up => Some(b"\x1b[A"),
        Key::Down => Some(b"\x1b[B"),
        Key::Right => Some(b"\x1b[C"),
        Key::Left => Some(b"\x1b[D"),
        Key::Home => Some(b"\x1b[H"),
        Key::End => Some(b"\x1b[F"),
        Key::Delete => Some(b"\x1b[3~"),
        _ => None,
    };
    if let Some(b) = named {
        out.extend_from_slice(b);
        return Some(out);
    }
    let c = key.to_unicode()?;
    if ctrl {
        let lower = c.to_ascii_lowercase();
        if lower.is_ascii_lowercase() {
            out.push(lower as u8 - b'a' + 1);
            return Some(out);
        }
        return None;
    }
    if c.is_control() {
        return None;
    }
    let mut buf = [0u8; 4];
    out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
    Some(out)
}

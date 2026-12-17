//! Cleaning of text that comes from outside (Wi-Fi names, device names,
//! printer names, window titles) before it is shown.
use unicode_segmentation::UnicodeSegmentation;

/// Control characters and the bidi controls that can reorder text. U+200C and
/// U+200D are kept: Tamil and Hindi need them.
fn is_stripped(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
                | '\u{061C}' | '\u{2028}' | '\u{2029}'
        )
}

/// Strips control and bidi-control characters, then cuts at a grapheme
/// boundary. When cut, the result ends with `…` and is at most `max_chars`
/// chars (exactly `max_chars` unless the next grapheme is longer than the room left).
pub fn clean_label(raw: &str, max_chars: usize) -> String {
    let cleaned: String = raw.chars().filter(|c| !is_stripped(*c)).collect();
    if cleaned.chars().count() <= max_chars {
        return cleaned;
    }
    if max_chars == 0 {
        return String::new();
    }
    let room = max_chars - 1;
    let mut out = String::new();
    let mut used = 0;
    for g in cleaned.graphemes(true) {
        let n = g.chars().count();
        if used + n > room {
            break;
        }
        out.push_str(g);
        used += n;
    }
    out.push('…');
    out
}

/// Like [`clean_label`] for bytes that may not be UTF-8 (lossy).
pub fn clean_label_bytes(raw: &[u8], max_chars: usize) -> String {
    clean_label(&String::from_utf8_lossy(raw), max_chars)
}

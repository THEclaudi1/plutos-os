//! Keyboard layout from GNOME's input-source setting, so a Pikko session
//! types with the same layouts the user picked in GNOME Settings.

/// labwc/xkbcommon layout lists: `XKB_DEFAULT_LAYOUT` and
/// `XKB_DEFAULT_VARIANT`, comma separated, one slot per layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XkbLayout {
    pub layouts: String,
    pub variants: String,
}

/// Reads the text `gsettings get org.gnome.desktop.input-sources sources`
/// prints, e.g. `[('xkb', 'us'), ('xkb', 'in+tam'), ('ibus', 'm17n:ta:phonetic')]`,
/// and keeps the `xkb` sources in order (`in+tam` is layout `in`, variant
/// `tam`). Non-xkb sources are ignored. Returns `None` when there is no xkb
/// source or the text is not a list of string pairs; a value with anything
/// but letters, digits, `_` and `-` makes the whole answer `None`, so labwc
/// falls back to its default instead of getting a strange layout name.
pub fn xkb_from_gnome_sources(sources: &str) -> Option<XkbLayout> {
    let strings = quoted_strings(sources)?;
    if strings.len() % 2 != 0 {
        return None;
    }
    let mut layouts = Vec::new();
    let mut variants = Vec::new();
    for pair in strings.chunks(2) {
        if pair[0] != "xkb" {
            continue;
        }
        let (layout, variant) = match pair[1].split_once('+') {
            Some((l, v)) => (l, v),
            None => (pair[1].as_str(), ""),
        };
        if !is_xkb_name(layout) || !(variant.is_empty() || is_xkb_name(variant)) {
            return None;
        }
        layouts.push(layout.to_string());
        variants.push(variant.to_string());
    }
    if layouts.is_empty() {
        return None;
    }
    Some(XkbLayout {
        layouts: layouts.join(","),
        variants: variants.join(","),
    })
}

fn is_xkb_name(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Every quoted string in GVariant text, in order. `None` if a quote is
/// left open.
fn quoted_strings(text: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\'' && c != '"' {
            continue;
        }
        let quote = c;
        let mut s = String::new();
        loop {
            match chars.next()? {
                '\\' => s.push(chars.next()?),
                ch if ch == quote => break,
                ch => s.push(ch),
            }
        }
        out.push(s);
    }
    Some(out)
}

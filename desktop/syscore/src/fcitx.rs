//! fcitx5 `profile` file: one group "Default", the keyboard layout first, then each input method.

pub fn profile(ims: &[String], default_layout: &str) -> String {
    let first = ims
        .first()
        .cloned()
        .unwrap_or_else(|| format!("keyboard-{default_layout}"));
    let mut s =
        format!("[Groups/0]\nName=Default\nDefault Layout={default_layout}\nDefaultIM={first}\n\n");
    let mut n = 0;
    let mut push = |name: &str| {
        s.push_str(&format!("[Groups/0/Items/{n}]\nName={name}\nLayout=\n\n"));
        n += 1;
    };
    push(&format!("keyboard-{default_layout}"));
    for im in ims {
        push(im);
    }
    s.push_str("[GroupOrder]\n0=Default\n");
    s
}

/// The input methods of the profile, without the keyboard layout entries.
pub fn parse_profile(s: &str) -> Vec<String> {
    let mut in_item = false;
    let mut out = Vec::new();
    for line in s.lines().map(str::trim) {
        if line.starts_with('[') {
            in_item = line.starts_with("[Groups/0/Items/");
        } else if in_item
            && let Some(name) = line.strip_prefix("Name=")
            && !name.starts_with("keyboard-")
        {
            out.push(name.to_string());
        }
    }
    out
}

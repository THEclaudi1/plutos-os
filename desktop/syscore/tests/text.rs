use pikko_syscore::text::{clean_label, clean_label_bytes};

#[test]
fn clean_label_strips_controls_and_bidi_overrides() {
    assert_eq!(clean_label("Home\u{7}-5G\u{202e}gpj", 32), "Home-5Ggpj");
    assert_eq!(
        clean_label("a\u{2066}b\u{2069}c\u{200e}d\u{200f}e\nf", 32),
        "abcdef"
    );
}

#[test]
fn clean_label_keeps_tamil_and_zwj() {
    assert_eq!(clean_label("தமிழ்", 32), "தமிழ்");
    assert_eq!(clean_label("क्\u{200d}ष", 32), "क्\u{200d}ष");
    assert_eq!(clean_label("a\u{200c}b", 32), "a\u{200c}b");
}

#[test]
fn clean_label_caps_at_grapheme_with_ellipsis() {
    let long = "a".repeat(5000);
    let out = clean_label(&long, 32);
    assert_eq!(out.chars().count(), 32);
    assert!(out.ends_with('…'));
    // "e" + combining acute is one grapheme: never split.
    let combo = format!("{}e\u{301}e\u{301}", "a".repeat(29));
    let out = clean_label(&combo, 31);
    assert!(out.ends_with('…'));
    assert!(
        !out.contains('\u{301}')
            || out.matches('\u{301}').count() == out.matches("e\u{301}").count()
    );
    assert!(out.chars().count() <= 31);
    let split = clean_label("ae\u{301}", 3);
    assert_eq!(split, "ae\u{301}");
    let cut = clean_label("aae\u{301}", 3);
    assert_eq!(cut, "aa…");
    let kept_whole = clean_label("ae\u{301}e\u{301}", 3);
    assert_eq!(kept_whole, "a…");
}

#[test]
fn clean_label_bytes_is_lossy_for_invalid_utf8() {
    assert_eq!(clean_label_bytes(b"ab\xffcd", 32), "ab\u{fffd}cd");
    assert_eq!(clean_label_bytes(b"x\x07y", 32), "xy");
}

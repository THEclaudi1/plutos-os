use pikko_apps_core::term::ask::{SuggestionRefusal, parse_ask, validate_suggestion};

#[test]
fn parses_ask_lines() {
    assert_eq!(
        parse_ask("# find big files in Downloads").as_deref(),
        Some("find big files in Downloads")
    );
    assert_eq!(parse_ask("##  hi").as_deref(), Some("hi"));
    assert_eq!(parse_ask("   # indented").as_deref(), Some("indented"));
    assert_eq!(parse_ask("#"), None);
    assert_eq!(parse_ask("echo # no"), None);
    assert_eq!(parse_ask(&format!("# {}", "a".repeat(501))), None);
    assert!(parse_ask(&format!("# {}", "a".repeat(500))).is_some());
}

#[test]
fn good_suggestion_passes() {
    assert_eq!(
        validate_suggestion("du -ah ~ | sort -rh | head").unwrap(),
        "du -ah ~ | sort -rh | head"
    );
}

#[test]
fn bad_suggestions_are_refused() {
    assert_eq!(
        validate_suggestion("ls\nrm x"),
        Err(SuggestionRefusal::MultiLine)
    );
    assert!(validate_suggestion("echo \x1b[31m").is_err());
    assert!(validate_suggestion("echo \x07").is_err());
    assert!(validate_suggestion("echo \0").is_err());
    assert!(validate_suggestion("echo \u{85}").is_err());
    assert!(validate_suggestion("echo \x7f").is_err());
    assert_eq!(
        validate_suggestion(&"a".repeat(1001)),
        Err(SuggestionRefusal::TooLong)
    );
    assert!(validate_suggestion(&"a".repeat(1000)).is_ok());
}

#[test]
fn refusal_words_are_plain() {
    assert_eq!(
        SuggestionRefusal::MultiLine.words(),
        "That suggestion has more than one line, so I haven't put it at your prompt. Here it is to read."
    );
}

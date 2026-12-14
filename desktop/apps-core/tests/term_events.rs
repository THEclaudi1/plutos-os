use pikko_apps_core::term::events::{ShellEvent, b64_encode, parse_line};

#[test]
fn accepts_good_lines() {
    assert_eq!(
        parse_line("v1 n0nce prompt", "n0nce"),
        Some(ShellEvent::Prompt)
    );
    assert_eq!(
        parse_line("v1 n0nce command 12", "n0nce"),
        Some(ShellEvent::Command { text_len: 12 })
    );
    assert_eq!(
        parse_line("v1 n0nce done 1 2500\n", "n0nce"),
        Some(ShellEvent::Done {
            exit: 1,
            millis: 2500
        })
    );
    let l = format!("v1 n0nce cwd {}", b64_encode(b"/home/a b"));
    assert_eq!(
        parse_line(&l, "n0nce"),
        Some(ShellEvent::Cwd {
            path: "/home/a b".into()
        })
    );
}

#[test]
fn rejects_wrong_nonce_version_and_size() {
    assert_eq!(parse_line("v1 other prompt", "n0nce"), None);
    assert_eq!(parse_line("v2 n0nce prompt", "n0nce"), None);
    let big = format!("v1 n0nce cwd {}", "A".repeat(5 * 1024));
    assert_eq!(parse_line(&big, "n0nce"), None);
    assert_eq!(parse_line("v1 n0nce done x 1", "n0nce"), None);
    assert_eq!(parse_line("v1 n0nce prompt extra", "n0nce"), None);
}

#[test]
fn line_event_round_trips_text_and_truncated_flag() {
    for (text, flag, s) in [("ls -la", false, "0"), ("héllo wörld $(x)", true, "1")] {
        let l = format!("v1 n line {} {}", b64_encode(text.as_bytes()), s);
        assert_eq!(
            parse_line(&l, "n"),
            Some(ShellEvent::Line {
                text: text.into(),
                truncated: flag
            })
        );
    }
    let max = "a".repeat(2900);
    let l = format!("v1 n line {} 0", b64_encode(max.as_bytes()));
    assert!(parse_line(&l, "n").is_some());
    let over = "a".repeat(2901);
    let l = format!("v1 n line {} 0", b64_encode(over.as_bytes()));
    assert_eq!(parse_line(&l, "n"), None);
}

#[test]
fn line_event_with_bad_base64_is_none() {
    assert_eq!(parse_line("v1 n line !!!! 0", "n"), None);
    assert_eq!(parse_line("v1 n line abc 0", "n"), None);
    assert_eq!(parse_line("v1 n line YQ== 2", "n"), None);
    assert_eq!(parse_line("v1 n line /w== 0", "n"), None); // not UTF-8
}

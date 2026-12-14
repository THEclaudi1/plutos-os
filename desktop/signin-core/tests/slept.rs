use chrono::NaiveDateTime;
use pikko_signin_core::slept::*;

fn dt(s: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap()
}

const LOG: &str = "\
2026-11-29 08:00:00 upgrade old:amd64 1 2
2026-11-30 01:00:00 status installed foo:amd64 1
2026-11-30 02:00:00 upgrade alpha:amd64 1 2
2026-11-30 02:00:05 upgrade beta:all 1 2
2026-11-30 02:00:09 upgrade alpha:amd64 2 3
2026-11-30 02:01:00 upgrade gamma:amd64 1 2
";

#[test]
fn counts_distinct_upgrades_since() {
    let c = updates_card(LOG, dt("2026-11-30 00:00:00"), false).unwrap();
    assert_eq!(c.kind, SleptKind::Updates);
    assert_eq!(c.text, "3 updates installed. Nothing needs a restart.");
}

#[test]
fn singular_text() {
    let c = updates_card(LOG, dt("2026-11-30 02:00:30"), false).unwrap();
    assert_eq!(c.text, "1 update installed. Nothing needs a restart.");
}

#[test]
fn restart_text() {
    let c = updates_card(LOG, dt("2026-11-30 00:00:00"), true).unwrap();
    assert_eq!(c.text, "3 updates installed. Restart to finish.");
}

#[test]
fn zero_is_none() {
    assert!(updates_card(LOG, dt("2026-12-01 00:00:00"), false).is_none());
    assert!(updates_card("", dt("2026-11-30 00:00:00"), true).is_none());
}

#[test]
fn held_text_cases() {
    assert_eq!(held_text(0), None);
    assert_eq!(held_text(1).unwrap(), "1 notification is waiting.");
    assert_eq!(held_text(4).unwrap(), "4 notifications are waiting.");
}

#[test]
fn since_file_round_trips() {
    let at = dt("2026-11-30 09:30:15");
    let f = since_file("c3", at);
    assert_eq!(f, "c3\n2026-11-30T09:30:15\n");
    assert_eq!(parse_since(&f, "c3", dt("2026-11-30 10:00:00")), at);
}

#[test]
fn since_of_another_session_is_now() {
    let now = dt("2026-11-30 10:00:00");
    let f = since_file("c3", dt("2026-11-30 09:00:00"));
    assert_eq!(parse_since(&f, "c4", now), now);
}

#[test]
fn future_or_ancient_or_garbage_since_is_now() {
    let now = dt("2026-11-30 10:00:00");
    assert_eq!(
        parse_since(&since_file("c3", dt("2026-11-30 10:00:01")), "c3", now),
        now
    );
    assert_eq!(
        parse_since(&since_file("c3", dt("2026-10-01 10:00:00")), "c3", now),
        now
    );
    assert_eq!(parse_since("c3\nnonsense\n", "c3", now), now);
    assert_eq!(parse_since("", "c3", now), now);
}

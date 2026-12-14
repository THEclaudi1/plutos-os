use pikko_apps_core::term::marks::{PromptMarks, should_notify};

fn marks(lines: &[i64]) -> PromptMarks {
    let mut m = PromptMarks::new();
    for &l in lines {
        m.on_prompt(l);
    }
    m
}

#[test]
fn jump_prev_next() {
    let m = marks(&[0, 10, 25]);
    assert_eq!(m.prev(25), Some(10));
    assert_eq!(m.prev(11), Some(10));
    assert_eq!(m.prev(0), None);
    assert_eq!(m.next(0), Some(10));
    assert_eq!(m.next(10), Some(25));
    assert_eq!(m.next(25), None);
}

#[test]
fn scrolled_out_shifts_and_drops() {
    let mut m = marks(&[2, 10, 25]);
    m.on_scrolled_out(5);
    assert_eq!(m.len(), 2);
    assert_eq!(m.next(-1), Some(5));
    assert_eq!(m.prev(100), Some(20));
}

#[test]
fn last_output_range_between_marks() {
    let mut m = marks(&[3]);
    assert_eq!(m.last_output_range(), None);
    m.on_prompt(10);
    assert_eq!(m.last_output_range(), Some((4, 10)));
    m.on_prompt(11);
    assert_eq!(m.last_output_range(), None);
}

#[test]
fn caps_at_2000_marks() {
    let m = marks(&(0..2100).collect::<Vec<_>>());
    assert_eq!(m.len(), 2000);
    assert_eq!(m.next(-1), Some(100));
}

#[test]
fn done_is_remembered() {
    let mut m = PromptMarks::new();
    m.on_done(2, 3000);
    assert_eq!(m.last_done(), Some((2, 3000)));
}

#[test]
fn notify_only_after_10s_when_unfocused() {
    assert!(should_notify(10_000, false));
    assert!(!should_notify(9_999, false));
    assert!(!should_notify(60_000, true));
}

//! The command bar's keyboard safety and its file searches: Esc always
//! closes the bar from the host's side (a hung page can't keep the
//! keyboard), except that a page with its Actions menu open gets a short
//! moment to close the menu itself; and at most one search reads files at
//! a time, newer queries replacing the one waiting. Windows mode lists app
//! windows by their installed app's name, as plain text.

use std::time::{Duration, Instant};

use pikko_bridge::WindowView;
use pikko_shell_core::appmatch::AppEntry;
use pikko_shell_core::cmdbar::{
    DOUBLE_ESC, ESC_GRACE, EscKeys, Escape, OneSearch, Turn, window_views,
};
use pikko_shell_core::toplevel::Toplevel;

#[test]
fn esc_closes_the_bar_unless_the_page_has_a_menu_open() {
    let t0 = Instant::now();
    let mut esc = EscKeys::default();
    assert_eq!(esc.press(t0, false), Escape::CloseNow);
    esc.reset();
    assert_eq!(esc.press(t0, true), Escape::PageFirst { start_timer: true });
    // Long enough for a working page to answer (a key and one bridge
    // message), short enough that Esc still feels like it works.
    assert_eq!(ESC_GRACE, Duration::from_millis(300));
}

/// Task 21's review: a second Esc within a second closes the bar whatever
/// the page last said about its menu (a page that keeps saying "menu open"
/// can't hold the keyboard).
#[test]
fn a_second_esc_within_a_second_always_closes() {
    assert_eq!(DOUBLE_ESC, Duration::from_secs(1));
    let t0 = Instant::now();
    let mut esc = EscKeys::default();
    assert_eq!(esc.press(t0, true), Escape::PageFirst { start_timer: true });
    // The page closed the menu, then opened it again at once.
    esc.timer_done();
    assert_eq!(
        esc.press(t0 + Duration::from_millis(900), true),
        Escape::CloseNow
    );
    // More than a second apart: the menu gets its Esc again.
    let mut esc = EscKeys::default();
    assert_eq!(esc.press(t0, true), Escape::PageFirst { start_timer: true });
    esc.timer_done();
    assert_eq!(
        esc.press(t0 + Duration::from_millis(1500), true),
        Escape::PageFirst { start_timer: true }
    );
    // The bar closed in between: a new start.
    let mut esc = EscKeys::default();
    assert_eq!(esc.press(t0, false), Escape::CloseNow);
    esc.reset();
    assert_eq!(
        esc.press(t0 + Duration::from_millis(200), true),
        Escape::PageFirst { start_timer: true }
    );
}

/// Task 21's review: Esc held down repeats; the fallback timer started by
/// the first press is not restarted by the repeats (which would put the
/// close off for as long as the key is held).
#[test]
fn a_held_esc_starts_the_fallback_timer_once() {
    let t0 = Instant::now();
    let mut esc = EscKeys::default();
    assert_eq!(esc.press(t0, true), Escape::PageFirst { start_timer: true });
    // Repeats more than a second later (a slow repeat rate), the timer
    // still running (its callback is late): no second timer.
    assert_eq!(
        esc.press(t0 + Duration::from_millis(1100), true),
        Escape::PageFirst { start_timer: false }
    );
    assert_eq!(
        esc.press(t0 + Duration::from_millis(2200), true),
        Escape::PageFirst { start_timer: false }
    );
    // Once it has fired (or the page said the menu closed), a later Esc
    // may start one again.
    esc.timer_done();
    assert_eq!(
        esc.press(t0 + Duration::from_millis(3400), true),
        Escape::PageFirst { start_timer: true }
    );
}

fn win(id: u32, app_id: &str, title: &str) -> Toplevel {
    Toplevel {
        id,
        app_id: app_id.into(),
        title: title.into(),
        ..Toplevel::default()
    }
}

#[test]
fn windows_mode_lists_windows_by_app_and_title() {
    let apps = [AppEntry {
        id: "org.gnome.TextEditor.desktop".into(),
        name: "Text Editor".into(),
        wm_class: None,
    }];
    let mut editor = win(3, "org.gnome.TextEditor", "notes.txt \u{202e}evil");
    editor.activated = true;
    let mut term = win(5, "org.example.Terminal", "~/code");
    term.minimised = true;
    term.maximised = true;
    let windows = [editor, term, win(9, "", "")];
    let all = window_views(&windows, &apps, "");
    assert_eq!(
        all,
        [
            WindowView {
                id: 3,
                title: "notes.txt evil".into(),
                app: "Text Editor".into(),
                active: true,
                minimised: false,
                maximised: false,
            },
            WindowView {
                id: 5,
                title: "~/code".into(),
                app: "Terminal".into(),
                active: false,
                minimised: true,
                maximised: true,
            },
            WindowView {
                id: 9,
                title: "Window".into(),
                app: "Window".into(),
                active: false,
                minimised: false,
                maximised: false,
            },
        ]
    );
    let ids = |q: &str| -> Vec<u32> {
        window_views(&windows, &apps, q)
            .iter()
            .map(|w| w.id)
            .collect()
    };
    assert_eq!(ids("editor"), [3]);
    assert_eq!(ids("NOTES"), [3]);
    assert_eq!(ids("code"), [5]);
    assert!(ids("firefox").is_empty());
}

#[test]
fn one_file_search_at_a_time_newer_queries_replace_the_waiting_one() {
    let mut s = OneSearch::default();
    assert!(!s.is_running());
    assert_eq!(s.request(1), Turn::Run);
    assert!(s.is_running());
    // Typing fast: each new query replaces the one waiting, which is dropped.
    assert_eq!(s.request(2), Turn::Wait { dropped: None });
    assert_eq!(s.request(3), Turn::Wait { dropped: Some(2) });
    assert_eq!(s.request(4), Turn::Wait { dropped: Some(3) });
    // The running one ends: only the newest runs next.
    assert_eq!(s.done(), Some(4));
    assert!(s.is_running());
    assert_eq!(s.done(), None);
    assert!(!s.is_running());
    // Idle again: the next one runs at once.
    assert_eq!(s.request(5), Turn::Run);
    assert_eq!(s.done(), None);
}

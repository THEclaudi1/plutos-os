//! The safe desktop (design 9.5.6): the card pikko-safe shows after three
//! shell crashes in a minute, its fixed calls, and how labwc's root-menu
//! Log out goes when the shell is down (ruling P31).

use std::time::{Duration, Instant};

use pikko_shell_core::safe::{
    ARMED_AFTER, BUTTONS, COPY, Choice, LogOutRoute, SHELL_UNIT, START_MODE, SystemdCall,
    TRY_AGAIN_CALLS, armed, log_out_route, valid_session_id,
};

#[test]
fn the_card_says_exactly_the_designed_words() {
    assert_eq!(
        COPY,
        "Plutos's desktop keeps stopping. Your apps and files are safe."
    );
    assert_eq!(BUTTONS, ["Try again", "Open Terminal", "Log out"]);
    // "Go back to the Ubuntu desktop" is for converted machines (not in SP1).
    assert!(!BUTTONS.iter().any(|b| b.contains("Ubuntu")));
    let labels: Vec<&str> = Choice::ALL.iter().map(|c| c.label()).collect();
    assert_eq!(labels, BUTTONS);
}

#[test]
fn try_again_resets_then_starts_the_shell_unit_and_nothing_else() {
    assert_eq!(SHELL_UNIT, "pikko-shell.service");
    assert_eq!(START_MODE, "replace");
    assert_eq!(
        TRY_AGAIN_CALLS,
        [
            SystemdCall::ResetFailedUnit("pikko-shell.service"),
            SystemdCall::StartUnit("pikko-shell.service", "replace"),
        ]
    );
    assert_eq!(TRY_AGAIN_CALLS[0].method(), "ResetFailedUnit");
    assert_eq!(TRY_AGAIN_CALLS[1].method(), "StartUnit");
}

#[test]
fn a_press_right_after_the_card_shows_does_nothing() {
    let t0 = Instant::now();
    assert!(ARMED_AFTER >= Duration::from_millis(500));
    assert!(!armed(t0, t0));
    assert!(!armed(t0, t0 + ARMED_AFTER - Duration::from_millis(1)));
    assert!(armed(t0, t0 + ARMED_AFTER));
}

#[test]
fn only_a_plain_session_id_is_ever_terminated() {
    assert_eq!(valid_session_id(Some("3")), Some("3"));
    assert_eq!(valid_session_id(Some("c2")), Some("c2"));
    for bad in [
        None,
        Some(""),
        Some("3 4"),
        Some("../3"),
        Some("3\n"),
        Some("a-b"),
    ] {
        assert_eq!(valid_session_id(bad), None, "{bad:?}");
    }
}

#[test]
fn root_menu_log_out_asks_the_shell_when_it_runs_and_logind_when_it_is_down() {
    // The shell running: its confirm ("Log out now?") answers.
    assert_eq!(log_out_route(true), LogOutRoute::Shell);
    // No shell: no confirm UI; logind ends the session (design 9.5.6).
    assert_eq!(log_out_route(false), LogOutRoute::Logind);
}

#[test]
fn log_out_asks_a_second_time_with_cancel_first() {
    use pikko_shell_core::safe::{CANCEL, LOG_OUT_QUESTION};
    assert_eq!(
        LOG_OUT_QUESTION,
        "Log out now? Unsaved work in open apps may be lost."
    );
    assert_eq!(CANCEL, "Cancel");
}

#[test]
fn super_focuses_the_card_only_when_the_shell_is_down() {
    use pikko_shell_core::safe::{FocusRoute, SAFE_BUS_NAME, SAFE_PATH, focus_route};
    assert_eq!(SAFE_BUS_NAME, "org.pikkoos.Safe");
    assert_eq!(SAFE_PATH, "/org/pikkoos/Safe");
    // The shell running: Super is the ask bar's, card or not.
    assert_eq!(focus_route(true, true), FocusRoute::Shell);
    assert_eq!(focus_route(true, false), FocusRoute::Shell);
    // The shell down: Super gives the card the keyboard.
    assert_eq!(focus_route(false, true), FocusRoute::SafeCard);
    assert_eq!(focus_route(false, false), FocusRoute::Nothing);
}

#[test]
fn a_terminal_that_did_not_open_is_said_in_two_plain_lines() {
    use pikko_shell_core::safe::terminal_failure;
    assert_eq!(
        terminal_failure("no terminal is installed (Ptyxis, GNOME Terminal or foot)"),
        "Plutos couldn't open a terminal.\nNo terminal is installed (Ptyxis, GNOME Terminal or foot)."
    );
    assert_eq!(terminal_failure(""), "Plutos couldn't open a terminal.");
    assert!(!terminal_failure("x").contains(".:"));
}

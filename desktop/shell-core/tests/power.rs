//! Shut down, Restart and Log out (design 9.5.3), the restart toast (9.5.2)
//! and "Pikko was updated": the parts that need no GTK. Each window is asked
//! to close; after 10 seconds the apps still open are listed with "Shut
//! down anyway" / Cancel. Nothing goes ahead twice, nothing after Cancel,
//! and the toast never forces anything.

use std::time::{Duration, Instant};

use pikko_bridge::PowerAction;
use pikko_shell_core::appmatch::AppEntry;
use pikko_shell_core::power::{
    Inhibitor, PowerFlow, PowerStep, REMIND_AFTER, RestartToast, STILL_OPEN_AFTER, busy_words,
    exe_was_replaced,
};
use pikko_shell_core::toplevel::Toplevel;

fn window(id: u32, app_id: &str, title: &str) -> Toplevel {
    Toplevel {
        id,
        app_id: app_id.into(),
        title: title.into(),
        ..Toplevel::default()
    }
}

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

#[test]
fn windows_closing_in_time_proceeds() {
    let t0 = Instant::now();
    let windows = [
        window(3, "org.pikkoos.TestApp", "One"),
        window(7, "firefox", "Page"),
    ];
    let (mut flow, ask) = PowerFlow::start(PowerAction::ShutDown, &windows, t0);
    assert_eq!(ask, [3, 7], "every window is asked to close");
    assert_eq!(flow.action(), PowerAction::ShutDown);
    assert_eq!(flow.tick(t0 + secs(1)), PowerStep::Waiting);
    flow.on_closed(3);
    assert_eq!(flow.tick(t0 + secs(2)), PowerStep::Waiting);
    // A window that was never asked (an app's own save dialog) closing
    // changes nothing.
    flow.on_closed(99);
    assert!(!flow.all_closed());
    flow.on_closed(7);
    assert!(flow.all_closed());
    assert_eq!(flow.tick(t0 + secs(3)), PowerStep::Proceed);
    // Once only.
    assert_eq!(flow.tick(t0 + secs(4)), PowerStep::Waiting);
    assert_eq!(flow.force(), PowerStep::Waiting);
    assert!(flow.is_over());
}

#[test]
fn no_windows_proceeds_at_once() {
    let t0 = Instant::now();
    let (mut flow, ask) = PowerFlow::start(PowerAction::LogOut, &[], t0);
    assert!(ask.is_empty());
    assert_eq!(flow.tick(t0), PowerStep::Proceed);
}

#[test]
fn still_open_after_10s_lists_app_names() {
    assert_eq!(STILL_OPEN_AFTER, secs(10));
    let t0 = Instant::now();
    let apps = [AppEntry {
        id: "firefox_firefox.desktop".into(),
        name: "Firefox".into(),
        wm_class: None,
    }];
    let windows = [
        window(1, "org.pikkoos.TestApp", "Draft"),
        window(2, "org.pikkoos.TestApp", "Another"),
        window(3, "firefox", "Page"),
        window(4, "org.gnome.Calculator", "Calculator"),
        // Outside text: made plain (no bidi override, no control characters).
        window(5, "evil.\u{202e}ppA\u{7}", "x"),
    ];
    let (mut flow, _) = PowerFlow::start_with_apps(PowerAction::Restart, &windows, &apps, t0);
    flow.on_closed(4);
    assert_eq!(flow.tick(t0 + secs(9)), PowerStep::Waiting);
    assert_eq!(
        flow.tick(t0 + secs(10)),
        PowerStep::ShowStillOpen(vec!["TestApp".into(), "Firefox".into(), "ppA".into()]),
        "each app once, in order, by its installed name when there is one"
    );
    // Shown: nothing new until something changes.
    assert_eq!(flow.tick(t0 + secs(11)), PowerStep::Waiting);
    flow.on_closed(1);
    assert_eq!(
        flow.tick(t0 + secs(12)),
        PowerStep::Waiting,
        "TestApp still has a window"
    );
    flow.on_closed(3);
    assert_eq!(
        flow.tick(t0 + secs(13)),
        PowerStep::ShowStillOpen(vec!["TestApp".into(), "ppA".into()])
    );
    // The last ones close by themselves (saved, say): it goes ahead.
    flow.on_closed(2);
    flow.on_closed(5);
    assert_eq!(flow.tick(t0 + secs(14)), PowerStep::Proceed);
}

#[test]
fn shut_down_anyway_proceeds_once() {
    let t0 = Instant::now();
    let (mut flow, _) = PowerFlow::start(PowerAction::ShutDown, &[window(1, "a.B", "t")], t0);
    assert_eq!(
        flow.tick(t0 + secs(10)),
        PowerStep::ShowStillOpen(vec!["B".into()])
    );
    assert_eq!(flow.force(), PowerStep::Proceed);
    assert_eq!(
        flow.force(),
        PowerStep::Waiting,
        "a second click does nothing"
    );
    assert_eq!(flow.tick(t0 + secs(30)), PowerStep::Waiting);
}

#[test]
fn cancel_stops_flow() {
    let t0 = Instant::now();
    let (mut flow, _) = PowerFlow::start(PowerAction::LogOut, &[window(1, "a.B", "t")], t0);
    assert_eq!(
        flow.tick(t0 + secs(10)),
        PowerStep::ShowStillOpen(vec!["B".into()])
    );
    flow.cancel();
    assert!(flow.is_over());
    assert_eq!(
        flow.force(),
        PowerStep::Waiting,
        "Shut down anyway after Cancel"
    );
    flow.on_closed(1);
    assert_eq!(
        flow.tick(t0 + secs(11)),
        PowerStep::Waiting,
        "the last app closing after Cancel"
    );
    // Cancelled before the 10 seconds were up: no list either.
    let (mut early, _) = PowerFlow::start(PowerAction::ShutDown, &[window(1, "a.B", "t")], t0);
    early.cancel();
    assert_eq!(early.tick(t0 + secs(10)), PowerStep::Waiting);
    assert_eq!(early.deadline(), None);
}

#[test]
fn the_deadline_is_ten_seconds_after_the_start() {
    let t0 = Instant::now();
    let (mut flow, _) = PowerFlow::start(PowerAction::ShutDown, &[window(1, "a.B", "t")], t0);
    assert_eq!(flow.deadline(), Some(t0 + secs(10)));
    let _ = flow.tick(t0 + secs(10));
    assert_eq!(flow.deadline(), None, "shown: no more deadline");
}

#[test]
fn inhibitor_words() {
    assert_eq!(
        pikko_shell_core::power::inhibitor_words("Firefox", "downloading"),
        "Firefox is downloading"
    );
    use pikko_shell_core::power::inhibitor_words;
    assert_eq!(inhibitor_words("Firefox", ""), "Firefox is busy");
    assert_eq!(
        inhibitor_words("", "copying files"),
        "An app is copying files"
    );
    // Outside text: plain, short, no bidi overrides or markup tricks.
    let w = inhibitor_words("<b>Fire\u{202e}fox</b>\n", &"x".repeat(500));
    assert!(w.starts_with("<b>Firefox</b> is "), "{w}");
    assert!(w.chars().count() < 160, "{w}");
    assert!(!w.contains('\n'));
}

fn inh(what: &str, who: &str, why: &str, mode: &str) -> Inhibitor {
    Inhibitor {
        what: what.into(),
        who: who.into(),
        why: why.into(),
        mode: mode.into(),
    }
}

#[test]
fn only_blocking_shutdown_inhibitors_are_listed() {
    let list = [
        inh("shutdown:sleep", "Firefox", "downloading", "block"),
        inh("sleep", "Music", "playing", "block"),
        inh("shutdown", "Backup", "saving", "delay"),
        inh("idle:shutdown", "Updater", "installing", "block"),
        inh("shutdown", "Firefox", "downloading", "block"),
        inh("handle-power-key", "Plutos", "power key", "block"),
    ];
    assert_eq!(
        busy_words(PowerAction::ShutDown, &list),
        ["Firefox is downloading", "Updater is installing"],
        "blocking shutdown only, each once"
    );
    assert_eq!(
        busy_words(PowerAction::Restart, &list),
        busy_words(PowerAction::ShutDown, &list)
    );
    assert!(
        busy_words(PowerAction::LogOut, &list).is_empty(),
        "logging out isn't held up by them"
    );
}

#[test]
fn an_upgraded_binary_reads_deleted() {
    let n = pikko_shell_core::power::updated_notification();
    assert_eq!(
        format!("{}. {}", n.summary, n.body),
        "Plutos was updated. Log out and in to finish."
    );
    assert!(n.actions.is_empty(), "nothing to do but log out and in");
    assert!(exe_was_replaced("/usr/bin/pikko-shell (deleted)".as_ref()));
    assert!(!exe_was_replaced("/usr/bin/pikko-shell".as_ref()));
    assert!(!exe_was_replaced(
        "/usr/bin/pikko-shell (deleted)x".as_ref()
    ));
}

#[test]
fn the_restart_toast_shows_when_needed_and_never_while_held() {
    let t0 = Instant::now();
    let mut toast = RestartToast::default();
    assert!(!toast.want(t0, false), "nothing to restart for");
    toast.set_required(true);
    assert!(!toast.want(t0, true), "held (locked, presenting): queued");
    assert!(toast.want(t0, false), "shown once the hold is off");
    // Remind me: hidden for 4 hours, in memory only.
    assert_eq!(REMIND_AFTER, secs(4 * 3600));
    toast.remind_me(t0);
    assert!(!toast.want(t0 + secs(3600), false));
    assert_eq!(toast.next_check(t0 + secs(3600)), Some(t0 + REMIND_AFTER));
    assert!(toast.want(t0 + REMIND_AFTER, false));
    assert!(
        !toast.want(t0 + REMIND_AFTER, true),
        "still held back by a hold"
    );
    // The update was undone (the file went): nothing to show.
    toast.set_required(false);
    assert!(!toast.want(t0 + REMIND_AFTER, false));
    assert_eq!(toast.next_check(t0), None);
}

#[test]
fn a_snooze_of_any_length_hides_the_toast_until_it_ends() {
    // Remind me is a 4-hour snooze; the rig shortens it (test hooks only).
    let t0 = Instant::now();
    let mut toast = RestartToast::default();
    toast.set_required(true);
    toast.snooze(t0, secs(5));
    assert!(!toast.want(t0 + secs(4), false));
    assert_eq!(toast.next_check(t0), Some(t0 + secs(5)));
    assert!(toast.want(t0 + secs(5), false));
    let mut four_hours = RestartToast::default();
    four_hours.set_required(true);
    four_hours.remind_me(t0);
    assert_eq!(four_hours.next_check(t0), Some(t0 + REMIND_AFTER));
}

#[test]
fn the_dialog_lists_eight_apps_and_says_how_many_more() {
    use pikko_shell_core::power::{ask_view, power_view};
    let apps: Vec<String> = (1..=11).map(|i| format!("App {i}")).collect();
    let v = power_view(PowerAction::ShutDown, &apps, &[], false);
    assert_eq!(v.apps.len(), 8);
    assert_eq!(v.more, 3);
    assert!(!v.ask);
    let v = power_view(PowerAction::ShutDown, &apps[..8], &[], true);
    assert_eq!(v.more, 0);
    assert!(v.update);
    assert!(!power_view(PowerAction::LogOut, &apps, &[], true).update);
    // The question asked first lists nothing.
    let q = ask_view(PowerAction::Restart);
    assert!(q.ask && q.apps.is_empty() && q.busy.is_empty() && !q.update);
    assert_eq!(q.action, PowerAction::Restart);
}

/// "Update and …": PackageKit's Trigger, then Reboot(true). If the restart
/// is refused or cancelled (polkit), the update is untriggered again
/// (Offline.Cancel), so a later ordinary shut down doesn't install it.
#[test]
fn update_and_go_cancels_the_trigger_when_the_restart_is_refused() {
    use pikko_shell_core::power::update_and_go;
    use std::cell::RefCell;
    let run = |reboot_ok: bool, trigger_ok: bool| {
        let log = RefCell::new(Vec::<String>::new());
        let r = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(update_and_go(
                PowerAction::ShutDown,
                |a| {
                    log.borrow_mut().push(format!("Trigger {a}"));
                    async move {
                        if trigger_ok {
                            Ok(())
                        } else {
                            Err("no".to_owned())
                        }
                    }
                },
                || {
                    log.borrow_mut().push("Reboot".to_owned());
                    async move {
                        if reboot_ok {
                            Ok(())
                        } else {
                            Err("refused".to_owned())
                        }
                    }
                },
                || {
                    log.borrow_mut().push("Cancel".to_owned());
                    async { Ok(()) }
                },
            ));
        (r.is_ok(), log.into_inner())
    };
    assert_eq!(
        run(true, true),
        (true, vec!["Trigger power-off".into(), "Reboot".into()])
    );
    assert_eq!(
        run(false, true),
        (
            false,
            vec!["Trigger power-off".into(), "Reboot".into(), "Cancel".into()]
        )
    );
    assert_eq!(run(true, false), (false, vec!["Trigger power-off".into()]));
    // Log out has no update to install.
    let r = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(update_and_go(
            PowerAction::LogOut,
            |_| async { Ok(()) },
            || async { Ok(()) },
            || async { Ok(()) },
        ));
    assert!(r.is_err());
}

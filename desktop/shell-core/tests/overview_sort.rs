//! What the overview may send agentd to sort its windows: never-show apps
//! are kept back (they go to "Other" without being sent), and a title is
//! sent with its end, where browsers say a window is private.

use pikko_bridge::WindowView;
use pikko_ipc::WindowGroup;
use pikko_shell_core::nevershow::{NeverShow, kept_back_in_other, sort_briefs};
use pikko_shell_core::toplevel::Toplevel;

fn top(id: u32, app_id: &str, title: &str) -> Toplevel {
    Toplevel {
        id,
        app_id: app_id.into(),
        title: title.into(),
        activated: false,
        minimised: false,
        maximised: false,
        outputs: Vec::new(),
    }
}

fn view(t: &Toplevel, app: &str) -> WindowView {
    WindowView {
        id: t.id,
        // As the overview's list has it: cut to 80.
        title: t.title.chars().take(80).collect(),
        app: app.into(),
        active: false,
        minimised: false,
        maximised: false,
    }
}

#[test]
fn never_show_apps_are_kept_back_and_titles_keep_their_end() {
    let long_page = "Relevé de compte ".repeat(20);
    let private = format!("{long_page} — Navigation privée de Mozilla Firefox");
    let windows = [
        top(1, "org.gnome.Nautilus", "Downloads"),
        top(2, "org.keepassxc.KeePassXC", "Passwords.kdbx - KeePassXC"),
        top(3, "org.signal.Signal", "Signal"),
        top(4, "firefox", &private),
    ];
    let views = [
        view(&windows[0], "Files"),
        view(&windows[1], "KeePassXC"),
        view(&windows[2], "Signal"),
        view(&windows[3], "Firefox"),
    ];
    let list = NeverShow::from_read(Ok("bundle_ids = [\"org.signal.Signal\"]".into()));
    let (sent, kept) = sort_briefs(&windows, &views, &list);
    assert_eq!(kept, vec![2, 3]);
    let ids: Vec<u64> = sent.iter().map(|b| b.id).collect();
    assert_eq!(ids, vec![1, 4]);
    assert_eq!(sent[0].title, "Downloads");
    assert_eq!(sent[0].app, "Files");
    // agentd judges the title whole: its end is sent, however long it is.
    assert!(
        sent[1]
            .title
            .ends_with("— Navigation privée de Mozilla Firefox"),
        "{}",
        sent[1].title
    );
    assert!(sent[1].title.starts_with("Relevé de compte"));
    assert!(sent[1].title.chars().count() <= 200, "{}", sent[1].title);
}

#[test]
fn a_list_that_cant_be_read_keeps_every_window_back() {
    let windows = [top(1, "org.gnome.Nautilus", "Downloads")];
    let views = [view(&windows[0], "Files")];
    let (sent, kept) = sort_briefs(&windows, &views, &NeverShow::everything());
    assert!(sent.is_empty());
    assert_eq!(kept, vec![1]);
}

#[test]
fn kept_back_windows_go_to_other() {
    let g = |name: &str, ids: &[u64]| WindowGroup {
        name: name.into(),
        ids: ids.to_vec(),
    };
    assert_eq!(
        kept_back_in_other(vec![g("Work", &[1]), g("Other", &[4])], &[2, 3]),
        vec![g("Work", &[1]), g("Other", &[4, 2, 3])]
    );
    assert_eq!(
        kept_back_in_other(vec![g("Work", &[1])], &[2]),
        vec![g("Work", &[1]), g("Other", &[2])]
    );
    assert_eq!(kept_back_in_other(vec![], &[2]), vec![g("Other", &[2])]);
    assert_eq!(
        kept_back_in_other(vec![g("Work", &[1])], &[]),
        vec![g("Work", &[1])]
    );
}

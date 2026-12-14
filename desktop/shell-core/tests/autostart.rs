use pikko_shell_core::autostart::{DesktopEntry, SYSTEM_ALLOW, select};

fn e(id: &str, hidden: bool) -> DesktopEntry {
    DesktopEntry {
        id: id.into(),
        hidden,
    }
}

#[test]
fn allow_list_is_the_documented_one() {
    assert_eq!(
        SYSTEM_ALLOW,
        &[
            "gnome-keyring-pkcs11",
            "gnome-keyring-secrets",
            "gnome-keyring-ssh",
            "at-spi-dbus-bus",
            "xdg-user-dirs",
            "user-dirs-update-gtk",
        ]
    );
}

#[test]
fn allow_list_drops_unlisted_system_entries() {
    let system = [
        e("gnome-keyring-secrets", false),
        e("org.gnome.Evolution-alarm-notify", false),
        e("tracker-miner-fs-3", false),
        e("xdg-user-dirs", false),
    ];
    let got = select(&[], &system, SYSTEM_ALLOW);
    assert_eq!(got, vec!["gnome-keyring-secrets", "xdg-user-dirs"]);
}

#[test]
fn user_entries_always_count() {
    let user = [e("my-sync-tool", false), e("org.example.Notes", false)];
    let got = select(&user, &[], SYSTEM_ALLOW);
    assert_eq!(got, vec!["my-sync-tool", "org.example.Notes"]);
}

#[test]
fn user_hidden_entry_wins() {
    let user = [e("gnome-keyring-ssh", true), e("gone", true)];
    let system = [e("gnome-keyring-ssh", false), e("xdg-user-dirs", false)];
    let got = select(&user, &system, SYSTEM_ALLOW);
    assert_eq!(got, vec!["xdg-user-dirs"]);
}

#[test]
fn user_entry_overrides_unlisted_system_entry() {
    // A user copy of a system entry counts even when the system one is not
    // on the allow-list, and it is started once.
    let user = [e("tracker-miner-fs-3", false)];
    let system = [e("tracker-miner-fs-3", false)];
    let got = select(&user, &system, SYSTEM_ALLOW);
    assert_eq!(got, vec!["tracker-miner-fs-3"]);
}

#[test]
fn hidden_system_entry_does_not_count() {
    let system = [e("xdg-user-dirs", true)];
    assert!(select(&[], &system, SYSTEM_ALLOW).is_empty());
}

#[test]
fn duplicates_start_once() {
    let user = [e("a", false), e("a", false)];
    let system = [e("xdg-user-dirs", false), e("xdg-user-dirs", false)];
    assert_eq!(
        select(&user, &system, SYSTEM_ALLOW),
        vec!["xdg-user-dirs", "a"]
    );
}

use pikko_shell_core::autostart::{ShowIn, entry_from_desktop_file, exec_argv};

#[test]
fn desktop_file_hidden_is_read_from_the_main_group() {
    let text = "[Desktop Entry]\nType=Application\nName=X\nExec=x\nHidden=true\n";
    assert_eq!(entry_from_desktop_file("x", text, PIKKO), e("x", true));
    let text = "[Desktop Entry]\nExec=x\nHidden=false\n[Desktop Action a]\nHidden=true\n";
    assert_eq!(entry_from_desktop_file("x", text, PIKKO), e("x", false));
    assert_eq!(
        entry_from_desktop_file("x", "[Desktop Entry]\nExec=x\n", PIKKO),
        e("x", false)
    );
}

const PIKKO: ShowIn = ShowIn::Check(&["Plutos", "wlroots"]);

#[test]
fn gnome_autostart_disabled_counts_as_hidden() {
    let text = "[Desktop Entry]\nExec=x\nX-GNOME-Autostart-enabled=false\n";
    assert_eq!(entry_from_desktop_file("x", text, PIKKO), e("x", true));
    let text = "[Desktop Entry]\nExec=x\nX-GNOME-Autostart-enabled=true\n";
    assert_eq!(entry_from_desktop_file("x", text, PIKKO), e("x", false));
}

#[test]
fn only_show_in_another_desktop_counts_as_hidden() {
    let text = "[Desktop Entry]\nExec=x\nOnlyShowIn=GNOME;Unity;\n";
    assert_eq!(entry_from_desktop_file("x", text, PIKKO), e("x", true));
    let text = "[Desktop Entry]\nExec=x\nOnlyShowIn=GNOME;wlroots;\n";
    assert_eq!(entry_from_desktop_file("x", text, PIKKO), e("x", false));
}

#[test]
fn not_show_in_pikko_counts_as_hidden() {
    let text = "[Desktop Entry]\nExec=x\nNotShowIn=KDE;Plutos;\n";
    assert_eq!(entry_from_desktop_file("x", text, PIKKO), e("x", true));
    let text = "[Desktop Entry]\nExec=x\nNotShowIn=KDE;LXQt;\n";
    assert_eq!(entry_from_desktop_file("x", text, PIKKO), e("x", false));
}

#[test]
fn allow_listed_system_entries_ignore_only_show_in() {
    // Ubuntu's gnome-keyring entries say OnlyShowIn=GNOME;Unity;MATE; the
    // allow-list is Pikko's own decision to run them anyway.
    let ignore = ShowIn::IgnoreOnlyShowIn(&["Plutos", "wlroots"]);
    let text = "[Desktop Entry]\nExec=x\nOnlyShowIn=GNOME;Unity;MATE;\n";
    assert_eq!(entry_from_desktop_file("x", text, ignore), e("x", false));
    // ...but still honour NotShowIn, Hidden and X-GNOME-Autostart-enabled.
    let text = "[Desktop Entry]\nExec=x\nNotShowIn=Plutos;\n";
    assert_eq!(entry_from_desktop_file("x", text, ignore), e("x", true));
    let text = "[Desktop Entry]\nExec=x\nX-GNOME-Autostart-enabled=false\n";
    assert_eq!(entry_from_desktop_file("x", text, ignore), e("x", true));
}

#[test]
fn exec_line_becomes_a_fixed_argv() {
    let text = "[Desktop Entry]\nExec=/usr/bin/gnome-keyring-daemon --start --components=secrets\n";
    assert_eq!(
        exec_argv(text),
        Some(vec![
            "/usr/bin/gnome-keyring-daemon".to_string(),
            "--start".into(),
            "--components=secrets".into()
        ])
    );
}

#[test]
fn exec_field_codes_are_dropped_and_quotes_kept() {
    let text = "[Desktop Entry]\nExec=\"/opt/My App/run\" --name \"a \\\"b\\\"\" %U %f 100%%\n";
    assert_eq!(
        exec_argv(text),
        Some(vec![
            "/opt/My App/run".to_string(),
            "--name".into(),
            "a \"b\"".into(),
            "100%".into()
        ])
    );
}

#[test]
fn exec_missing_or_empty_is_none() {
    assert_eq!(exec_argv("[Desktop Entry]\nName=x\n"), None);
    assert_eq!(exec_argv("[Desktop Entry]\nExec=\n"), None);
    assert_eq!(exec_argv("[Desktop Entry]\nExec=\"unterminated\n"), None);
}

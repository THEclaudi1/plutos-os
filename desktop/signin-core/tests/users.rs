use pikko_signin_core::users::*;
use std::path::PathBuf;

fn acc(uid: u32, name: &str, real: &str) -> AccountsUser {
    AccountsUser {
        uid,
        name: name.into(),
        real_name: real.into(),
        icon: None,
        locked: false,
        system: false,
    }
}

const PASSWD: &str = "root:x:0:0:root:/root:/bin/bash\n\
daemon:x:1:1:daemon:/usr/sbin:/usr/sbin/nologin\n\
meena:x:1000:1000:Meena K,,,:/home/meena:/bin/bash\n\
raj:x:1001:1001::/home/raj:/bin/zsh\n\
svc:x:1002:1002:Service:/home/svc:/usr/sbin/nologin\n\
fz:x:1003:1003:Falsy:/home/fz:/bin/false\n\
nobody:x:65534:65534:nobody:/nonexistent:/usr/sbin/nologin\n";

#[test]
fn accounts_service_down_falls_back_to_passwd() {
    let u = merge_users(None, PASSWD, "", &[]);
    let names: Vec<_> = u.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(names, ["meena", "raj"]);
    assert_eq!(u[0].display, "Meena K");
}

#[test]
fn locked_and_system_accounts_hidden() {
    let mut l = acc(1001, "lock", "Locked");
    l.locked = true;
    let mut s = acc(1002, "sys", "System");
    s.system = true;
    let u = merge_users(Some(vec![acc(1000, "a", "Ann"), l, s]), "", "", &[]);
    assert_eq!(u.len(), 1);
    assert_eq!(u[0].name, "a");
}

#[test]
fn no_real_name_uses_user_name() {
    let u = merge_users(Some(vec![acc(1000, "ann", "")]), "", "", &[]);
    assert_eq!(u[0].display, "ann");
}

#[test]
fn tamil_and_long_names_kept_and_capped() {
    let tamil = "அருணாச்சலம்";
    let u = merge_users(Some(vec![acc(1000, "a", tamil)]), "", "", &[]);
    assert_eq!(u[0].display, tamil);
    let long = "அ".repeat(100);
    let u = merge_users(Some(vec![acc(1000, "a", &long)]), "", "", &[]);
    assert_eq!(u[0].display.chars().count(), 64);
    let long = "x".repeat(200);
    let u = merge_users(Some(vec![acc(1000, "a", &long)]), "", "", &[]);
    assert_eq!(u[0].display.len(), 64);
}

#[test]
fn control_chars_stripped() {
    let u = merge_users(
        Some(vec![acc(1000, "a", "A\u{1b}[31mn\nn\u{0}")]),
        "",
        "",
        &[],
    );
    assert_eq!(u[0].display, "A[31mnn");
}

#[test]
fn one_user_is_single() {
    let u = merge_users(Some(vec![acc(1000, "a", "Ann")]), "", "", &[]);
    assert!(matches!(view(u, false), GreeterView::Single(x) if x.name == "a"));
}

#[test]
fn zero_users_is_no_users() {
    assert!(matches!(view(vec![], false), GreeterView::NoUsers));
}

#[test]
fn many_users_sorted_case_insensitively() {
    let u = merge_users(
        Some(vec![
            acc(1002, "c", "carl"),
            acc(1000, "a", "Zed"),
            acc(1001, "b", "Bea"),
        ]),
        "",
        "",
        &[],
    );
    let d: Vec<_> = u.iter().map(|x| x.display.as_str()).collect();
    assert_eq!(d, ["Bea", "carl", "Zed"]);
    assert!(matches!(view(u, false), GreeterView::Many(v) if v.len() == 3));
}

#[test]
fn signed_in_flag_from_live_uids() {
    let u = merge_users(
        Some(vec![acc(1000, "a", "Ann"), acc(1001, "b", "Bob")]),
        "",
        "",
        &[1001],
    );
    assert!(!u[0].signed_in);
    assert!(u[1].signed_in);
}

#[test]
fn guest_flag_ignored_in_sp3() {
    let mk = || merge_users(Some(vec![acc(1000, "a", "Ann")]), "", "", &[]);
    let a = view(mk(), false);
    let b = view(mk(), true);
    assert_eq!(format!("{a:?}"), format!("{b:?}"));
    assert!(matches!(view(vec![], true), GreeterView::NoUsers));
}

#[test]
fn uid_range_from_login_defs() {
    let defs = "# c\nUID_MIN\t\t2000\nUID_MAX 3000\n";
    let passwd = "a:x:1000:1000::/h:/bin/bash\nb:x:2000:2000::/h:/bin/bash\nc:x:3000:3000::/h:/bin/bash\nd:x:3001:3001::/h:/bin/bash\n";
    let u = merge_users(None, passwd, defs, &[]);
    let n: Vec<_> = u.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(n, ["b", "c"]);
    // defaults when absent
    let u = merge_users(
        None,
        "z:x:60000:1::/h:/bin/sh\ny:x:60001:1::/h:/bin/sh\n",
        "",
        &[],
    );
    assert_eq!(u.len(), 1);
}

#[test]
fn icon_becomes_avatar() {
    let mut a = acc(1000, "a", "Ann");
    a.icon = Some(PathBuf::from("/var/lib/AccountsService/icons/a"));
    let u = merge_users(Some(vec![a]), "", "", &[]);
    assert_eq!(
        u[0].avatar,
        Some(PathBuf::from("/var/lib/AccountsService/icons/a"))
    );
}

fn two() -> Vec<LoginUser> {
    merge_users(
        Some(vec![acc(1000, "a", "Ann"), acc(1001, "b", "Bob")]),
        "",
        "",
        &[],
    )
}

#[test]
fn switch_hidden_with_one_user() {
    let one = merge_users(Some(vec![acc(1000, "a", "Ann")]), "", "", &[]);
    assert!(switch_item(SwitchMode::Fast, &one).is_none());
    assert!(switch_item(SwitchMode::LogOut, &[]).is_none());
}

#[test]
fn fast_mode_label_and_no_app_closing() {
    let i = switch_item(SwitchMode::Fast, &two()).unwrap();
    assert_eq!((i.label, i.closes_apps), ("Switch user", false));
    assert_eq!(SWITCH_MODE, SwitchMode::Fast);
}

#[test]
fn log_out_mode_label_warns_apps_close() {
    let i = switch_item(SwitchMode::LogOut, &two()).unwrap();
    assert_eq!((i.label, i.closes_apps), ("Log out to switch", true));
}

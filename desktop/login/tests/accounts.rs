#![cfg(target_os = "linux")]
mod common;

use std::process::{Command, Stdio};

use common::*;
use pikko_login::accounts;

#[test]
fn accounts_lists_cached_users() {
    block_on(async {
        let c = system().await;
        c.call_method(
            Some("org.freedesktop.Accounts"),
            "/org/freedesktop/Accounts",
            Some("org.freedesktop.DBus.Mock"),
            "AddUser",
            &(
                1500u32,
                "tester",
                "Test User",
                "/var/lib/icons/t.png",
                false,
                false,
            ),
        )
        .await
        .expect("AddUser");
        c.call_method(
            Some("org.freedesktop.Accounts"),
            "/org/freedesktop/Accounts",
            Some("org.freedesktop.DBus.Mock"),
            "AddUser",
            &(1501u32, "sysish", "", "", true, true),
        )
        .await
        .expect("AddUser");
        let users = accounts::list(&c).await.expect("service is present");
        let t = users.iter().find(|u| u.uid == 1500).expect("tester");
        assert_eq!(t.name, "tester");
        assert_eq!(t.real_name, "Test User");
        assert_eq!(
            t.icon.as_deref(),
            Some(std::path::Path::new("/var/lib/icons/t.png"))
        );
        assert!(!t.locked && !t.system);
        let s = users.iter().find(|u| u.uid == 1501).expect("sysish");
        assert!(s.icon.is_none() && s.locked && s.system);
    });
}

#[test]
fn accounts_service_absent_is_none() {
    // A private bus with nobody on it: the service is absent.
    let mut d = Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--nopidfile", "--print-address"])
        .stdout(Stdio::piped())
        .spawn()
        .expect("dbus-daemon");
    let mut addr = String::new();
    {
        use std::io::BufRead;
        let mut out = std::io::BufReader::new(d.stdout.take().unwrap());
        out.read_line(&mut addr).unwrap();
    }
    let addr = addr.trim().to_string();
    let got = block_on(async {
        let c = zbus::connection::Builder::address(addr.as_str())
            .build()
            .await
            .unwrap();
        accounts::list(&c).await
    });
    let _ = d.kill();
    let _ = d.wait();
    assert_eq!(got, None);
}

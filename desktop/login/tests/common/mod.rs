//! Shared helpers: tests run against the rig's logind and Accounts mocks on the
//! private system bus (docker/session-tests/t_login.sh starts them).
#![allow(dead_code)]

use std::time::{Duration, Instant};

use zbus::Connection;
use zbus::Variant;

pub fn block_on<F: std::future::Future>(f: F) -> F::Output {
    zbus::block_on(f)
}

pub async fn system() -> Connection {
    Connection::system()
        .await
        .expect("system bus: run these tests through desktop/docker/session-tests/t_login.sh")
}

pub fn logind_log() -> String {
    let p = std::env::var("PIKKO_LOGIND_CALLS")
        .expect("PIKKO_LOGIND_CALLS: run these tests through t_login.sh");
    std::fs::read_to_string(p).unwrap_or_default()
}

/// Waits up to 5 s for the mock's call log to contain `needle`.
pub fn log_has(needle: &str) -> bool {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        if logind_log().contains(needle) {
            return true;
        }
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Adds a session to the logind mock (id must be unique per test).
pub async fn add_session(conn: &Connection, id: &str, seat: &str, uid: u32, name: &str) {
    conn.call_method(
        Some("org.freedesktop.login1"),
        "/org/freedesktop/login1",
        Some("org.freedesktop.DBus.Mock"),
        "AddSession",
        &(id, seat, uid, name, true),
    )
    .await
    .expect("AddSession");
}

/// Sets one session property on the logind mock.
pub async fn set_prop(conn: &Connection, id: &str, key: &str, value: Variant<'_>) {
    let path = format!("/org/freedesktop/login1/session/_{id}");
    let props = std::collections::HashMap::from([(key, value)]);
    conn.call_method(
        Some("org.freedesktop.login1"),
        path.as_str(),
        Some("org.freedesktop.DBus.Mock"),
        "UpdateProperties",
        &("org.freedesktop.login1.Session", props),
    )
    .await
    .expect("UpdateProperties");
}

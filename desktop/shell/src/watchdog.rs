//! systemd readiness and watchdog (`Type=notify`, `WatchdogSec=`).
//!
//! `READY=1` is sent once the shell has started; after that a GLib
//! main-loop timeout sends `WATCHDOG=1` every half of the watchdog period.
//! The ping runs on the main loop, so a blocked loop stops it and systemd
//! kills and restarts the shell (the `OnFailure=` chain still applies).
//! Outside systemd (no `NOTIFY_SOCKET`) nothing is sent.

use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixDatagram};
use std::time::Duration;

use gtk4::glib;

/// Sends one notification datagram to `$NOTIFY_SOCKET`.
fn notify(state: &str) {
    let Some(path) = std::env::var_os("NOTIFY_SOCKET") else {
        return;
    };
    let bytes = std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str());
    let Ok(sock) = UnixDatagram::unbound() else {
        return;
    };
    let sent = match bytes.first() {
        // An abstract socket: "@name" stands for "\0name".
        Some(b'@') => SocketAddr::from_abstract_name(&bytes[1..])
            .and_then(|addr| sock.send_to_addr(state.as_bytes(), &addr)),
        Some(_) => sock.send_to(state.as_bytes(), &path),
        None => return,
    };
    if let Err(e) = sent {
        eprintln!("pikko-shell: sd_notify {state:?} failed: {e}");
    }
}

/// The ping interval: half of `$WATCHDOG_USEC`, when systemd set it for us.
fn ping_interval() -> Option<Duration> {
    // WATCHDOG_PID, when set, names the process the watchdog is for.
    if let Ok(pid) = std::env::var("WATCHDOG_PID")
        && pid.parse::<u32>().ok() != Some(std::process::id())
    {
        return None;
    }
    let usec: u64 = std::env::var("WATCHDOG_USEC").ok()?.parse().ok()?;
    (usec > 0).then(|| Duration::from_micros(usec / 2))
}

/// Reports READY=1 and starts the watchdog pings. Call from the GTK main
/// thread, once the shell is up.
pub fn start() {
    notify("READY=1");
    if let Some(every) = ping_interval() {
        notify("WATCHDOG=1");
        glib::timeout_add_local(every, || {
            notify("WATCHDOG=1");
            glib::ControlFlow::Continue
        });
    }
}

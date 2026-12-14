//! `org.pikkoos.ShellLock1` at `/org/pikkoos/ShellLock1` on the shell's
//! session-bus name: the one question the lock screen asks the shell, how
//! many notifications are held back (`HeldCount() -> u32`). Never any
//! text.
//!
//! Only the lock may ask: the caller's process (`GetConnectionUnixProcessID`
//! from the bus, then `/proc/<pid>/exe`) must be [`LOCK_EXE`]; anyone else
//! gets `org.freedesktop.DBus.Error.AccessDenied`. A caller that can't be
//! identified is refused too. (Test builds: `PIKKO_LOCKINFO_EXE` names the
//! allowed path instead.)

use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::Duration;

use gtk4::prelude::*;
use gtk4::{gio, glib};

use crate::host::Host;

const PATH: &str = "/org/pikkoos/ShellLock1";
const INTERFACE: &str = "org.pikkoos.ShellLock1";
/// The only program that may ask.
const LOCK_EXE: &str = "/usr/libexec/pikko/pikko-lock";
const XML: &str = r#"<node>
  <interface name="org.pikkoos.ShellLock1">
    <method name="HeldCount"><arg name="count" type="u" direction="out"/></method>
  </interface>
</node>"#;
const ASK_TIMEOUT: Duration = Duration::from_secs(2);

fn allowed_exe() -> PathBuf {
    #[cfg(feature = "test-hooks")]
    if let Some(p) = std::env::var_os("PIKKO_LOCKINFO_EXE").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    PathBuf::from(LOCK_EXE)
}

/// Serves the interface on the shell's session-bus connection.
pub fn register(
    host: &Rc<Host>,
    conn: &gio::DBusConnection,
) -> Result<gio::RegistrationId, glib::Error> {
    let node = gio::DBusNodeInfo::for_xml(XML)?;
    let iface = node
        .lookup_interface(INTERFACE)
        .expect("the interface is in XML");
    let host: Weak<Host> = Rc::downgrade(host);
    conn.register_object(PATH, &iface)
        .method_call(move |conn, _, _, _, method, _, invocation| {
            if method != "HeldCount" {
                invocation.return_dbus_error(
                    "org.freedesktop.DBus.Error.UnknownMethod",
                    &format!("no method {method}"),
                );
                return;
            }
            let host = host.clone();
            glib::MainContext::default().spawn_local(async move {
                if !caller_is_the_lock(&conn, invocation.sender().as_deref()).await {
                    invocation.return_dbus_error(
                        "org.freedesktop.DBus.Error.AccessDenied",
                        "only the lock screen may ask",
                    );
                    return;
                }
                let Some(host) = host.upgrade() else {
                    invocation.return_dbus_error(
                        "org.freedesktop.DBus.Error.Failed",
                        "the shell is stopping",
                    );
                    return;
                };
                let (_, held, _) = host.notifications().counts();
                invocation.return_value(Some(&(held,).to_variant()));
            });
        })
        .build()
}

/// Whether the bus connection `sender` belongs to the lock screen program.
async fn caller_is_the_lock(conn: &gio::DBusConnection, sender: Option<&str>) -> bool {
    let Some(sender) = sender else {
        return false;
    };
    let reply = conn
        .call_future(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "GetConnectionUnixProcessID",
            Some(&(sender,).to_variant()),
            Some(glib::VariantTy::new("(u)").expect("a valid type")),
            gio::DBusCallFlags::NONE,
            ASK_TIMEOUT.as_millis() as i32,
        )
        .await;
    let Some(pid) = reply.ok().and_then(|r| r.child_value(0).get::<u32>()) else {
        return false;
    };
    std::fs::read_link(format!("/proc/{pid}/exe")).is_ok_and(|exe| exe == allowed_exe())
}

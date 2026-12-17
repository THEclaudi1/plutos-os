//! The one question the lock asks the shell: how many notifications it is
//! holding back. The lock never receives notification text.
//!
//! `org.pikkoos.ShellLock1.HeldCount() -> u32` on the shell's session-bus
//! name, at `/org/pikkoos/ShellLock1` (Task 12 serves it and checks that the
//! caller is `pikko-lock`).

use std::time::Duration;

use gtk4::{gio, glib};

pub const NAME: &str = "org.pikkoos.Shell";
pub const PATH: &str = "/org/pikkoos/ShellLock1";
pub const INTERFACE: &str = "org.pikkoos.ShellLock1";
const TIMEOUT: Duration = Duration::from_secs(2);

/// How many notifications are held, or `None` when the shell is not
/// answering (not running, refused, or too slow). Never starts the shell.
pub async fn held_count() -> Option<u32> {
    let conn = gio::bus_get_future(gio::BusType::Session).await.ok()?;
    let reply = conn
        .call_future(
            Some(NAME),
            PATH,
            INTERFACE,
            "HeldCount",
            None,
            Some(glib::VariantTy::new("(u)").ok()?),
            gio::DBusCallFlags::NO_AUTO_START,
            TIMEOUT.as_millis() as i32,
        )
        .await
        .ok()?;
    reply.child_value(0).get::<u32>()
}

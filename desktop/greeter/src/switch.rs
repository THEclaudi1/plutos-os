//! `pikko-greeter --switch`: the second sign-in screen, run by the
//! `pikko-greeter-switch.service` greetd on the next VT while someone's
//! session sits locked behind it.
//!
//! Choosing a person who has a live session (class `user`, seat `seat0`)
//! brings that session to the front (logind `ActivateSession`); its own lock
//! screen asks for the password. Then this greetd is stopped
//! (`StopUnit("pikko-greeter-switch.service", "replace")`, the one unit and
//! verb polkit allows) and the greeter exits. Anyone else signs in through
//! greetd as usual and the new session stays beside the others (the unit is
//! then left running: it holds that session).

use pikko_login::sessions::{self, LiveSession};
use zbus::Connection;

/// The one unit this greeter stops.
pub const SWITCH_UNIT: &str = "pikko-greeter-switch.service";

/// Whether this run is the switch greeter (`--switch`, and nothing else).
pub fn requested(args: impl IntoIterator<Item = String>) -> bool {
    args.into_iter().skip(1).any(|a| a == "--switch")
}

/// The session to bring to the front for `uid`, if they have one.
pub fn target(live: &[LiveSession], uid: u32) -> Option<String> {
    sessions::session_of(live, uid).map(|s| s.id.clone())
}

/// Activates session `id`, then stops the switch greetd. Activation comes
/// first and a failure there stops nothing: the person stays on the sign-in
/// screen and can try again.
pub async fn activate_and_stop(conn: &Connection, id: &str) -> Result<(), String> {
    sessions::activate(conn, id)
        .await
        .map_err(|e| format!("ActivateSession: {e}"))?;
    conn.call_method(
        Some("org.freedesktop.systemd1"),
        "/org/freedesktop/systemd1",
        Some("org.freedesktop.systemd1.Manager"),
        "StopUnit",
        &(SWITCH_UNIT, "replace"),
    )
    .await
    .map(|_| ())
    .map_err(|e| format!("StopUnit {SWITCH_UNIT}: {e}"))
}

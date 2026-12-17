//! The system's time zone for first-run's Privacy screen: read from
//! `org.freedesktop.timedate1` (`Timezone`) and shown read-only. Nothing
//! here sets it.

use zbus::Connection;

use crate::services::clock;

/// The zone's name (`Asia/Kolkata`), or "" when timedated can't say.
pub async fn read() -> String {
    let Ok(conn) = Connection::system().await else {
        return String::new();
    };
    clock::timezone(&conn, true)
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
}

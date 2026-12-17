//! A banner from an app, through the shell's own `org.freedesktop.Notifications`
//! server. The shell makes every string plain text and short before it shows
//! it, and shows `app` as the banner's app name.

use std::collections::HashMap;

use zbus::Variant;

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";

/// Sends one banner: `text` is the title line, with no body, no icon, no
/// actions and no hints. Errors are plain words.
pub async fn banner(app: &str, text: &str) -> Result<(), String> {
    const FAILED: &str = "I couldn't show that notification.";
    let conn = zbus::Connection::session()
        .await
        .map_err(|_| FAILED.to_owned())?;
    let hints: HashMap<&str, Variant<'_>> = HashMap::new();
    conn.call_method(
        Some(NAME),
        PATH,
        Some(NAME),
        "Notify",
        &(app, 0u32, "", text, "", Vec::<&str>::new(), hints, -1i32),
    )
    .await
    .map_err(|_| FAILED.to_owned())?;
    Ok(())
}

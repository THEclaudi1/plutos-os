//! The sessions logind lists as live.

use std::collections::HashMap;

use zbus::Connection;
use zbus::OwnedVariant;

use crate::session::ManagerProxy;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveSession {
    pub id: String,
    pub uid: u32,
    pub name: String,
    pub class: String,
    pub seat: Option<String>,
    pub active: bool,
}

fn text(props: &HashMap<String, OwnedVariant>, key: &str) -> String {
    props
        .get(key)
        .and_then(|v| <&str>::try_from(v).ok())
        .unwrap_or("")
        .to_string()
}

/// Every session logind knows (`ListSessions`, then each one's `Class`,
/// `Active` and `State`). A session that is closing is left out. A session
/// that vanishes between the two calls is skipped.
pub async fn live(conn: &Connection) -> zbus::Result<Vec<LiveSession>> {
    let manager = ManagerProxy::new(conn).await?;
    let mut out = Vec::new();
    for (id, uid, name, seat, path) in manager.list_sessions().await? {
        let props = zbus::fdo::PropertiesProxy::builder(conn)
            .destination("org.freedesktop.login1")
            .path(path.as_str())
            .build()
            .await?;
        let Ok(props) = props
            .get_all(zbus::names::InterfaceName::from_static_str_unchecked(
                "org.freedesktop.login1.Session",
            ))
            .await
        else {
            continue;
        };
        if text(&props, "State") == "closing" {
            continue;
        }
        out.push(LiveSession {
            id,
            uid,
            name,
            class: text(&props, "Class"),
            seat: (!seat.is_empty()).then_some(seat),
            active: props
                .get("Active")
                .and_then(|v| bool::try_from(v).ok())
                .unwrap_or(false),
        });
    }
    Ok(out)
}

/// The uids with a session of class `user` on `seat0`, each once, in order of
/// first appearance.
pub fn live_uids(sessions: &[LiveSession]) -> Vec<u32> {
    let mut uids = Vec::new();
    for s in sessions {
        if s.class == "user" && s.seat.as_deref() == Some("seat0") && !uids.contains(&s.uid) {
            uids.push(s.uid);
        }
    }
    uids
}

/// The live session of `uid` that counts (class `user`, seat `seat0`); the
/// active one when there are several.
pub fn session_of(sessions: &[LiveSession], uid: u32) -> Option<&LiveSession> {
    let mut mine = sessions
        .iter()
        .filter(|s| s.uid == uid && s.class == "user" && s.seat.as_deref() == Some("seat0"));
    let first = mine.next()?;
    if first.active {
        return Some(first);
    }
    Some(mine.find(|s| s.active).unwrap_or(first))
}

/// Brings the session `id` to the front (logind `ActivateSession`: its VT
/// becomes the current one). The session's own lock screen, if it has one,
/// is still up; nothing here unlocks anything.
pub async fn activate(conn: &Connection, id: &str) -> zbus::Result<()> {
    ManagerProxy::new(conn).await?.activate_session(id).await
}

//! This session in logind, found through `pikko_login::session::own_session`
//! (`$XDG_SESSION_ID`, else the user's Display session; R16):
//! - Log out, Restart and Shut down, once the shell's flow goes ahead
//!   (apps asked to close first, the apps still open listed; see
//!   `pikko_shell_core::power`): `TerminateSession` for this session only,
//!   `Reboot(true)` and `PowerOff(true)` (interactive: polkit asks when an
//!   inhibitor or another user's session needs it). Nothing else calls
//!   them. What holds the computer up comes from `ListInhibitors`;
//! - Sleep (the command bar's command): the manager's `Suspend`;
//! - the lock: the lock manager sets and reads the session's `LockedHint`
//!   (through `pikko_login`) and answers logind's `Lock` signal for the
//!   session, so `loginctl lock-session` locks too
//!   ([`watch_lock_requests`]);
//! - whether it is locked: the session's `LockedHint`, followed
//!   ([`watch_locked`]; notifications are held while it is true).

use futures_util::StreamExt;
use pikko_login::session::{self, SessionRef};
use pikko_shell_core::power::Inhibitor;
use zbus::message::Type as MessageType;
use zbus::{Connection, MatchRule, MessageStream};

use crate::services::status::{Follow, system_bus_loop};

const LOGIND: &str = "org.freedesktop.login1";
const SESSION: &str = "org.freedesktop.login1.Session";

/// Why logging out didn't start, in plain words for the page.
pub const NO_SESSION: &str = "Plutos can't tell which session to end.";
pub const NOT_ENDED: &str = "Plutos couldn't log you out. Try again.";

/// Ends this session through logind. Only the shell's Log out flow calls
/// it, once it goes ahead.
pub async fn log_out() -> Result<(), &'static str> {
    let conn = Connection::system().await.map_err(|_| NOT_ENDED)?;
    let id = session::own_session(&conn)
        .await
        .map_err(|e| {
            eprintln!("pikko-shell: no session to end: {e}");
            NO_SESSION
        })?
        .id;
    conn.call_method(
        Some(LOGIND),
        "/org/freedesktop/login1",
        Some("org.freedesktop.login1.Manager"),
        "TerminateSession",
        &(id.as_str(),),
    )
    .await
    .map_err(|e| {
        eprintln!("pikko-shell: logind TerminateSession failed: {e}");
        NOT_ENDED
    })?;
    Ok(())
}

pub const NOT_ASLEEP: &str = "Plutos couldn't put the computer to sleep. Try again.";

/// Turns the computer off (`PowerOff(true)`), or restarts it
/// (`Reboot(true)`): interactive, so polkit asks when something holds it
/// up. Only the shell's flow calls it, once it goes ahead.
pub async fn power_off_or_reboot(reboot: bool) -> Result<(), String> {
    let method = if reboot { "Reboot" } else { "PowerOff" };
    let conn = Connection::system().await.map_err(|e| e.to_string())?;
    conn.call_method(
        Some(LOGIND),
        "/org/freedesktop/login1",
        Some("org.freedesktop.login1.Manager"),
        method,
        &(true,),
    )
    .await
    .map_err(|e| format!("logind {method}: {e}"))?;
    Ok(())
}

/// logind's inhibitors now (`ListInhibitors`): what, who, why and mode
/// (outside text, made plain by `pikko_shell_core::power`). Empty when
/// logind can't be asked.
pub async fn inhibitors() -> Vec<Inhibitor> {
    let Ok(conn) = Connection::system().await else {
        return Vec::new();
    };
    let Ok(reply) = conn
        .call_method(
            Some(LOGIND),
            "/org/freedesktop/login1",
            Some("org.freedesktop.login1.Manager"),
            "ListInhibitors",
            &(),
        )
        .await
    else {
        return Vec::new();
    };
    let list: Vec<(String, String, String, String, u32, u32)> =
        reply.body().deserialize().unwrap_or_default();
    list.into_iter()
        .map(|(what, who, why, mode, _, _)| Inhibitor {
            what,
            who,
            why,
            mode,
        })
        .collect()
}

/// Calls `lock` whenever logind asks this session to lock (its `Lock`
/// signal: `loginctl lock-session`, `Session.Lock` from anywhere). (A
/// session left locked is the lock manager's start-up reconcile.) The
/// session comes from `own_session`; when it can't be found, it is tried
/// again with a backoff.
pub async fn watch_lock_requests(lock: impl Fn()) {
    system_bus_loop("lock requests", |conn| follow_lock(conn, &lock)).await;
}

async fn follow_lock(conn: Connection, lock: &impl Fn()) -> Follow {
    let Ok(owner) = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender("org.freedesktop.DBus")
        .interface("org.freedesktop.DBus")
        .member("NameOwnerChanged")
        .arg(0, LOGIND)
        .build()
    else {
        return Follow::Ended { started: false };
    };
    let Ok(owner) = MessageStream::for_match_rule(owner, &conn, None).await else {
        return Follow::Ended { started: false };
    };
    let sref = match session::own_session(&conn).await {
        Ok(r) => r,
        Err(e) => {
            eprintln!("pikko-shell: no session for lock requests: {e}");
            return Follow::Ended { started: false };
        }
    };
    let Ok(rule) = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender(LOGIND)
        .path(sref.path.as_str())
        .interface(SESSION)
        .member("Lock")
        .build()
    else {
        return Follow::Ended { started: false };
    };
    let Ok(requests) = MessageStream::for_match_rule(rule, &conn, None).await else {
        return Follow::Ended { started: false };
    };
    enum News {
        Lock,
        Owner,
    }
    let mut news =
        futures_util::stream::select(requests.map(|_| News::Lock), owner.map(|_| News::Owner));
    while let Some(n) = news.next().await {
        match n {
            News::Lock => lock(),
            News::Owner => break,
        }
    }
    Follow::Ended { started: true }
}

/// Asks logind to suspend (`Suspend`, interactive: polkit may ask).
pub async fn suspend() -> Result<(), &'static str> {
    let conn = Connection::system().await.map_err(|_| NOT_ASLEEP)?;
    conn.call_method(
        Some(LOGIND),
        "/org/freedesktop/login1",
        Some("org.freedesktop.login1.Manager"),
        "Suspend",
        &(true,),
    )
    .await
    .map_err(|e| {
        eprintln!("pikko-shell: logind Suspend failed: {e}");
        NOT_ASLEEP
    })?;
    Ok(())
}

/// Calls `send` with whether this session is locked now, then again
/// whenever its `LockedHint` changes or logind comes back, for as long as
/// `send` returns true. The session comes from `own_session`; when it can't
/// be found, it is tried again with a backoff.
pub async fn watch_locked(send: impl Fn(bool) -> bool) {
    system_bus_loop("the lock state", |conn| follow_locked(conn, &send)).await;
}

async fn follow_locked(conn: Connection, send: &impl Fn(bool) -> bool) -> Follow {
    // logind leaving or coming back: look the session up again.
    let Ok(owner) = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender("org.freedesktop.DBus")
        .interface("org.freedesktop.DBus")
        .member("NameOwnerChanged")
        .arg(0, LOGIND)
        .build()
    else {
        return Follow::Ended { started: false };
    };
    let Ok(owner) = MessageStream::for_match_rule(owner, &conn, None).await else {
        return Follow::Ended { started: false };
    };
    let sref: SessionRef = match session::own_session(&conn).await {
        Ok(r) => r,
        Err(e) => {
            eprintln!("pikko-shell: no session for the lock state: {e}");
            return Follow::Ended { started: false };
        }
    };
    let changes = Box::pin(session::locked_hint_stream(&conn, &sref));
    let Ok(locked) = session::locked_hint(&conn, &sref).await else {
        return Follow::Ended { started: false };
    };
    if !send(locked) {
        return Follow::Stop;
    }
    enum News {
        Locked(bool),
        Owner,
    }
    let mut news =
        futures_util::stream::select(changes.map(News::Locked), owner.map(|_| News::Owner));
    while let Some(n) = news.next().await {
        match n {
            News::Locked(locked) => {
                if !send(locked) {
                    return Follow::Stop;
                }
            }
            // Gone or back: start again (the session may have a new path).
            News::Owner => break,
        }
    }
    Follow::Ended { started: true }
}

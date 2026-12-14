//! Small helpers for the services that follow the session bus (now
//! playing, tray icons): a deadline for a call to an outside program, and
//! a loop that connects again, with a backoff, when the bus goes away.

use std::time::Duration;

use futures_util::future::{Either, select};
use gtk4::glib;
use pikko_shell_core::agent::Backoff;
use zbus::Connection;

/// How long one outside program gets to answer.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(2);

/// `fut`'s answer, or `None` when it takes longer than `d`.
pub async fn timeout<T>(d: Duration, fut: impl Future<Output = T>) -> Option<T> {
    futures_util::pin_mut!(fut);
    let late = glib::timeout_future(d);
    match select(fut, late).await {
        Either::Left((v, _)) => Some(v),
        Either::Right(_) => None,
    }
}

/// How one run of a session-bus follower ended.
pub enum Outcome {
    /// Its listener is gone (the shell is going away): stop for good.
    Stop,
    /// The connection or its signals ended: connect again. `started`: it
    /// got as far as sending its first value (only then does the backoff
    /// start again from its shortest wait).
    Ended { started: bool },
}

/// Runs `follow` on a session-bus connection again and again: when there
/// is no session bus, or a run ends, it waits (0.5 s doubling to 5 s) and
/// connects anew. Each kind of trouble is logged once. `what` names the
/// follower.
pub async fn session_loop<F, Fut>(what: &str, mut follow: F)
where
    F: FnMut(Connection) -> Fut,
    Fut: Future<Output = Outcome>,
{
    let mut backoff = Backoff::new();
    let (mut said_no_bus, mut said_ended) = (false, false);
    loop {
        match Connection::session().await {
            Ok(conn) => match follow(conn).await {
                Outcome::Stop => return,
                Outcome::Ended { started } => {
                    if started {
                        backoff.reset();
                    }
                    if !said_ended {
                        said_ended = true;
                        eprintln!("pikko-shell: lost the session bus for {what}; trying again");
                    }
                }
            },
            Err(e) if !said_no_bus => {
                said_no_bus = true;
                eprintln!("pikko-shell: no session bus ({e}) for {what}; trying again");
            }
            Err(_) => {}
        }
        glib::timeout_future(backoff.next_delay()).await;
    }
}

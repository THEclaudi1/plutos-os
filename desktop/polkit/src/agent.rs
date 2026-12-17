//! The `org.freedesktop.PolicyKit1.AuthenticationAgent` object and its registration.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use futures_channel::oneshot;
use futures_util::future::{Either, select};
use zbus::message::Header;
use zbus::{Connection, DBusError};
use zbus::{OwnedVariant as OwnedValue, Variant as Value};

use crate::{HelperResult, HelperRunner, PromptAnswer, PromptRequest, PromptUi};

/// Where the agent is exported on the system bus.
pub const AGENT_PATH: &str = "/org/pikkoos/PolicyKit1/AuthenticationAgent";
/// Shown above the field when the last password did not work.
pub const RETRY_NOTE: &str = "That password didn't work.";
/// Passwords the person may try for one request.
const MAX_ATTEMPTS: usize = 3;
const LOCALE: &str = "en_US.UTF-8";
const AUTHORITY_NAME: &str = "org.freedesktop.PolicyKit1";
const AUTHORITY_PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
const AUTHORITY_IFACE: &str = "org.freedesktop.PolicyKit1.Authority";

pub struct AgentOptions {
    /// The logind session id (`pikko_login::session::own_session`).
    pub session_id: String,
    /// The only uid whose `BeginAuthentication` and `CancelAuthentication` are
    /// answered. polkitd runs as root: production passes `0`.
    pub allowed_caller_uid: u32,
}

/// Errors on the wire. The variant names are the tail of the D-Bus error name
/// (prefix `org.freedesktop`).
#[derive(Debug, DBusError)]
#[zbus(prefix = "org.freedesktop")]
pub enum AgentError {
    #[zbus(error)]
    ZBus(zbus::Error),
    #[zbus(name = "DBus.Error.AccessDenied")]
    AccessDenied(String),
    #[zbus(name = "PolicyKit1.Error.Cancelled")]
    Cancelled(String),
    #[zbus(name = "PolicyKit1.Error.Failed")]
    Failed(String),
}

type Identity = (String, HashMap<String, OwnedValue>);

/// The identity to authenticate as: the current uid when listed, otherwise the
/// first `unix-user`. `unix-group` (and netgroup) entries are skipped.
pub fn pick_identity(identities: &[Identity], current_uid: u32) -> Option<u32> {
    let users: Vec<u32> = identities
        .iter()
        .filter(|(kind, _)| kind == "unix-user")
        .filter_map(|(_, d)| d.get("uid").and_then(|v| u32::try_from(v).ok()))
        .collect();
    if users.contains(&current_uid) {
        Some(current_uid)
    } else {
        users.first().copied()
    }
}

/// One prompt at a time; later requests wait in order. The turn is handed to the
/// next waiter inside the channel, so a waiter that is dropped on the way
/// passes it on instead of losing it.
#[derive(Default)]
struct Turns {
    state: Mutex<TurnState>,
}

#[derive(Default)]
struct TurnState {
    busy: bool,
    waiters: VecDeque<oneshot::Sender<Turn>>,
}

struct Turn {
    /// `None` once the turn was given back unclaimed (nothing left to release).
    turns: Option<Arc<Turns>>,
}

impl Turns {
    fn lock(&self) -> MutexGuard<'_, TurnState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn acquire(self: &Arc<Self>) -> Turn {
        let rx = {
            let mut s = self.lock();
            if !s.busy {
                s.busy = true;
                return Turn {
                    turns: Some(self.clone()),
                };
            }
            let (tx, rx) = oneshot::channel();
            s.waiters.push_back(tx);
            rx
        };
        // The sender is only dropped after it handed over a Turn.
        rx.await.expect("turn handed over")
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let Some(turns) = self.turns.take() else {
            return;
        };
        loop {
            let next = {
                let mut s = turns.lock();
                match s.waiters.pop_front() {
                    Some(tx) => tx,
                    None => {
                        s.busy = false;
                        return;
                    }
                }
            };
            // `busy` stays true: the new Turn owns it. A dead waiter gives the
            // Turn back, and dropping that one hands on again.
            match next.send(Turn {
                turns: Some(turns.clone()),
            }) {
                Ok(()) => return,
                Err(mut back) => back.turns = None,
            }
        }
    }
}

/// Shows the retry note on every ask after a wrong password.
struct NoteUi<'a> {
    inner: &'a dyn PromptUi,
    note: Option<&'static str>,
}

#[async_trait]
impl PromptUi for NoteUi<'_> {
    async fn ask(&self, req: &PromptRequest, retry_note: Option<&str>) -> PromptAnswer {
        self.inner.ask(req, retry_note.or(self.note)).await
    }
    fn close(&self) {
        self.inner.close();
    }
}

struct Shared {
    opts: AgentOptions,
    current_uid: u32,
    ui: Arc<dyn PromptUi>,
    helper: Arc<dyn HelperRunner>,
    turns: Arc<Turns>,
    cancels: Mutex<HashMap<String, oneshot::Sender<()>>>,
}

impl Shared {
    fn cancels(&self) -> MutexGuard<'_, HashMap<String, oneshot::Sender<()>>> {
        self.cancels.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn authorize_caller(
        &self,
        conn: &Connection,
        hdr: &Header<'_>,
    ) -> Result<(), AgentError> {
        let denied = || AgentError::AccessDenied("only polkitd may call the agent".into());
        let sender = hdr.sender().ok_or_else(denied)?;
        let dbus = zbus::fdo::DBusProxy::new(conn).await?;
        let uid = dbus
            .get_connection_unix_user(sender.clone().into())
            .await
            .map_err(|_| denied())?;
        if uid == self.opts.allowed_caller_uid {
            Ok(())
        } else {
            tracing::warn!("refused a polkit agent call from another user");
            Err(denied())
        }
    }

    /// The prompt and helper rounds for one request, once it has its turn.
    async fn authenticate(
        &self,
        conn: &Connection,
        req: &PromptRequest,
        cookie: &str,
        identity_uid: u32,
    ) -> Result<(), AgentError> {
        for attempt in 0..MAX_ATTEMPTS {
            let ui = NoteUi {
                inner: self.ui.as_ref(),
                note: (attempt > 0).then_some(RETRY_NOTE),
            };
            match self.helper.verify(identity_uid, cookie, &ui, req).await {
                HelperResult::Authenticated => {
                    self.respond(conn, cookie, identity_uid).await;
                    return Ok(());
                }
                HelperResult::Cancelled => break,
                HelperResult::Failed => tracing::debug!(attempt, "wrong password"),
            }
        }
        Err(AgentError::Cancelled("authentication was cancelled".into()))
    }

    /// Tells polkitd who authenticated, before `BeginAuthentication` returns.
    /// polkitd lets only root send this; the real helper (which runs as root)
    /// has already said it, so a refusal here is logged, not fatal.
    async fn respond(&self, conn: &Connection, cookie: &str, identity_uid: u32) {
        let identity = (
            "unix-user",
            HashMap::from([("uid", Value::U32(identity_uid))]),
        );
        let r = conn
            .call_method(
                Some(AUTHORITY_NAME),
                AUTHORITY_PATH,
                Some(AUTHORITY_IFACE),
                "AuthenticationAgentResponse2",
                &(self.current_uid, cookie, identity),
            )
            .await;
        if let Err(e) = r {
            tracing::warn!(error = %e, "AuthenticationAgentResponse2 was refused");
        }
    }
}

struct AuthAgent(Arc<Shared>);

#[zbus::interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl AuthAgent {
    #[allow(clippy::too_many_arguments)] // the polkit method's own arguments
    async fn begin_authentication(
        &self,
        action_id: String,
        message: String,
        icon_name: String,
        details: HashMap<String, String>,
        cookie: String,
        identities: Vec<Identity>,
        #[zbus(header)] hdr: Header<'_>,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<(), AgentError> {
        let sh = &self.0;
        sh.authorize_caller(conn, &hdr).await?;
        let identity_uid = pick_identity(&identities, sh.current_uid)
            .ok_or_else(|| AgentError::Failed("no user to authenticate as".into()))?;
        let req = PromptRequest {
            caller_pid: details
                .get("polkit.caller-pid")
                .and_then(|p| p.parse().ok()),
            details: details.into_iter().collect(),
            action_id,
            message,
            icon_name,
        };
        tracing::debug!(action_id = %req.action_id, "authentication requested");

        let (cancel_tx, cancel_rx) = oneshot::channel();
        {
            let mut c = sh.cancels();
            if c.contains_key(&cookie) {
                return Err(AgentError::Failed("that cookie is already in use".into()));
            }
            c.insert(cookie.clone(), cancel_tx);
        }
        let had_turn = std::sync::atomic::AtomicBool::new(false);
        let work = async {
            let _turn = sh.turns.acquire().await;
            had_turn.store(true, std::sync::atomic::Ordering::SeqCst);
            sh.authenticate(conn, &req, &cookie, identity_uid).await
        };
        let outcome = match select(Box::pin(work), cancel_rx).await {
            Either::Left((r, _)) => r,
            // CancelAuthentication fired (a dropped sender never happens: the map owns it).
            Either::Right((_, work)) => {
                drop(work);
                Err(AgentError::Cancelled("authentication was cancelled".into()))
            }
        };
        sh.cancels().remove(&cookie);
        // Only the request that held the turn has a prompt to take away.
        if had_turn.load(std::sync::atomic::Ordering::SeqCst) {
            sh.ui.close();
        }
        outcome
    }

    async fn cancel_authentication(
        &self,
        cookie: String,
        #[zbus(header)] hdr: Header<'_>,
        #[zbus(connection)] conn: &Connection,
    ) -> Result<(), AgentError> {
        self.0.authorize_caller(conn, &hdr).await?;
        if let Some(tx) = self.0.cancels().remove(&cookie) {
            let _ = tx.send(());
        }
        Ok(())
    }
}

type Subject<'a> = (&'static str, HashMap<&'static str, Value<'a>>);

/// Arguments of `RegisterAuthenticationAgent`. polkit's Authority.xml declares
/// the agent's object path as a plain string (`(sa{sv})ss`), NOT an object path
/// (`o`): polkitd rejects an `o` with "Type of message ... does not match".
fn register_args(session_id: &str) -> (Subject<'_>, &'static str, &'static str) {
    (subject(session_id), LOCALE, AGENT_PATH)
}

/// Arguments of `UnregisterAuthenticationAgent` (`(sa{sv})s`, same quirk).
fn unregister_args(session_id: &str) -> (Subject<'_>, &'static str) {
    (subject(session_id), AGENT_PATH)
}

fn subject(session_id: &str) -> Subject<'_> {
    (
        "unix-session",
        HashMap::from([("session-id", Value::from(session_id))]),
    )
}

/// Keeps the agent registered. Dropping it unregisters (in the background);
/// [`AgentHandle::unregister`] does it and waits.
pub struct AgentHandle {
    conn: Connection,
    session_id: String,
    armed: bool,
}

async fn unregister_on(conn: &Connection, session_id: &str) -> zbus::Result<()> {
    let r = conn
        .call_method(
            Some(AUTHORITY_NAME),
            AUTHORITY_PATH,
            Some(AUTHORITY_IFACE),
            "UnregisterAuthenticationAgent",
            &unregister_args(session_id),
        )
        .await
        .map(|_| ());
    let _ = conn
        .object_server()
        .remove::<AuthAgent, _>(AGENT_PATH)
        .await;
    r
}

impl AgentHandle {
    pub async fn unregister(mut self) -> zbus::Result<()> {
        self.armed = false;
        unregister_on(&self.conn, &self.session_id).await
    }
}

impl Drop for AgentHandle {
    fn drop(&mut self) {
        if self.armed {
            let conn = self.conn.clone();
            let session_id = std::mem::take(&mut self.session_id);
            // A short-lived thread, so the drop never blocks (or runs inside) the
            // caller's executor.
            let _ = std::thread::Builder::new()
                .name("pikko-polkit-unregister".into())
                .spawn(move || {
                    let _ = zbus::block_on(unregister_on(&conn, &session_id));
                });
        }
    }
}

/// Exports the agent on `conn` (the system bus) and registers it with polkitd
/// for the logind session `opts.session_id`.
pub async fn serve(
    conn: &Connection,
    opts: AgentOptions,
    ui: Arc<dyn PromptUi>,
    helper: Arc<dyn HelperRunner>,
) -> zbus::Result<AgentHandle> {
    let session_id = opts.session_id.clone();
    let shared = Arc::new(Shared {
        opts,
        current_uid: rustix::process::getuid().as_raw(),
        ui,
        helper,
        turns: Arc::new(Turns::default()),
        cancels: Mutex::new(HashMap::new()),
    });
    conn.object_server()
        .at(AGENT_PATH, AuthAgent(shared))
        .await?;
    let registered = conn
        .call_method(
            Some(AUTHORITY_NAME),
            AUTHORITY_PATH,
            Some(AUTHORITY_IFACE),
            "RegisterAuthenticationAgent",
            &register_args(&session_id),
        )
        .await;
    if let Err(e) = registered {
        let _ = conn
            .object_server()
            .remove::<AuthAgent, _>(AGENT_PATH)
            .await;
        return Err(e);
    }
    Ok(AgentHandle {
        conn: conn.clone(),
        session_id,
        armed: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::Type;

    fn sig<T: Type>(_: &T) -> String {
        T::SIGNATURE.to_string()
    }

    // polkit's Authority.xml: Register (sa{sv}) s s; Unregister (sa{sv}) s.
    #[test]
    fn register_signature_matches_polkit() {
        assert_eq!(sig(&register_args("c1")), "((sa{sv})ss)");
    }

    #[test]
    fn unregister_signature_matches_polkit() {
        assert_eq!(sig(&unregister_args("c1")), "((sa{sv})s)");
    }
}

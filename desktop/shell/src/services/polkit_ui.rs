//! Pikko's polkit agent in the shell: the `PromptUi` that
//! [`pikko_polkit::serve`] drives, drawn as the native prompt card
//! ([`crate::native::prompt`]), and the loop that keeps the agent exported
//! and registered on the system bus for this session.
//!
//! - The agent runs on zbus's own thread; the card is GTK, on the main loop.
//!   They talk over a channel: [`ShellPromptUi::ask`] sends the request and
//!   waits for the answer, and takes the card away when it is dropped (a
//!   cancelled request, a finished one).
//! - **Nothing shows over the lock.** While the session's `LockedHint` is
//!   true an ask is answered `Cancel` at once, and a card that is open when
//!   the lock engages is taken away (answered `Cancel`). Until the first
//!   `LockedHint` is read the session counts as locked.
//! - The shell leaving the bus makes polkitd's pending call fail; a
//!   restarted shell registers again at start, and again whenever polkitd
//!   itself restarts.
//! - The app's name comes from the caller pid's cgroup and exe
//!   ([`pikko_shell_core::callername`]); the password is handed on in a
//!   `SecretString` and never logged.

use std::cell::RefCell;
use std::pin::pin;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use async_trait::async_trait;
use futures_util::StreamExt;
use futures_util::future::{Either, select};
use gtk4::glib;
use pikko_login::session;
use pikko_polkit::{
    AgentOptions, HelperRunner, PromptAnswer, PromptRequest, PromptUi, RealHelper, serve,
};
use pikko_shell_core::callername::caller_name;
use pikko_shell_core::prompts::PromptKind;
use zbus::message::Type as MessageType;
use zbus::{Connection, MatchRule, MessageStream};

use crate::native::prompt::{self, PromptResult, PromptSpec};
use crate::services::apps;
use crate::services::logind;
use crate::services::status::{Follow, system_bus_loop};

const POLKIT: &str = "org.freedesktop.PolicyKit1";
/// The card's title.
const TITLE: &str = "An app wants to make a system change";
/// The longest message shown (it is polkit's own text, made plain).
const MAX_MESSAGE: usize = 300;

enum UiMsg {
    Ask {
        id: u64,
        req: PromptRequest,
        note: Option<String>,
        reply: async_channel::Sender<PromptAnswer>,
    },
    /// The ask `id` is over (answered or dropped): its card goes.
    Withdraw(u64),
}

/// The `PromptUi` the agent uses. Cheap to share; `Send + Sync`.
pub struct ShellPromptUi {
    tx: async_channel::Sender<UiMsg>,
    locked: Arc<AtomicBool>,
    next: AtomicU64,
}

/// Takes the card away when the ask that opened it is over, however it
/// ended.
struct WithdrawOnDrop {
    tx: async_channel::Sender<UiMsg>,
    id: u64,
}

impl Drop for WithdrawOnDrop {
    fn drop(&mut self) {
        let _ = self.tx.try_send(UiMsg::Withdraw(self.id));
    }
}

#[async_trait]
impl PromptUi for ShellPromptUi {
    async fn ask(&self, req: &PromptRequest, retry_note: Option<&str>) -> PromptAnswer {
        // Nothing can show above the lock.
        if self.locked.load(Ordering::SeqCst) {
            return PromptAnswer::Cancel;
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = async_channel::bounded(1);
        let _withdraw = WithdrawOnDrop {
            tx: self.tx.clone(),
            id,
        };
        let sent = self
            .tx
            .send(UiMsg::Ask {
                id,
                req: req.clone(),
                note: retry_note.map(str::to_owned),
                reply,
            })
            .await;
        if sent.is_err() {
            return PromptAnswer::Cancel;
        }
        answer.recv().await.unwrap_or(PromptAnswer::Cancel)
    }

    /// Every ask takes its own card away when it ends ([`WithdrawOnDrop`]),
    /// so a late `close` can never take away the next request's card.
    fn close(&self) {}
}

/// The card that is open: the ask it answers, and how to take it away.
type Current = Rc<RefCell<Option<(u64, async_channel::Sender<()>)>>>;

fn withdraw(current: &Current) {
    if let Some((_, w)) = current.borrow_mut().take() {
        let _ = w.try_send(());
    }
}

/// Starts the agent on the system bus and the main-loop side of its prompts.
/// Main loop only.
pub fn start() {
    let (tx, rx) = async_channel::unbounded::<UiMsg>();
    let locked = Arc::new(AtomicBool::new(true));
    let ui = Arc::new(ShellPromptUi {
        tx,
        locked: locked.clone(),
        next: AtomicU64::new(1),
    });
    let current: Current = Rc::default();
    let ctx = glib::MainContext::default();

    // The lock: no new card, and the open one goes.
    let (flag, cur) = (locked.clone(), current.clone());
    ctx.spawn_local(async move {
        logind::watch_locked(move |is_locked| {
            flag.store(is_locked, Ordering::SeqCst);
            if is_locked {
                withdraw(&cur);
            }
            true
        })
        .await;
    });

    // The cards.
    let (cur, flag) = (current, locked);
    ctx.spawn_local(async move {
        while let Ok(msg) = rx.recv().await {
            match msg {
                UiMsg::Ask {
                    id,
                    req,
                    note,
                    reply,
                } => {
                    // One card at a time (the agent queues requests).
                    withdraw(&cur);
                    if flag.load(Ordering::SeqCst) {
                        let _ = reply.try_send(PromptAnswer::Cancel);
                        continue;
                    }
                    let (w_tx, w_rx) = async_channel::bounded::<()>(1);
                    *cur.borrow_mut() = Some((id, w_tx));
                    let cur = cur.clone();
                    glib::MainContext::default().spawn_local(async move {
                        let spec = spec_for(&req, note);
                        let card = prompt::show(spec);
                        // Withdrawn: the card future is dropped, which
                        // closes the card.
                        let answer = match select(pin!(card), pin!(w_rx.recv())).await {
                            Either::Left((PromptResult::Password(p), _)) => {
                                PromptAnswer::Password(p)
                            }
                            Either::Left(_) | Either::Right(_) => PromptAnswer::Cancel,
                        };
                        let _ = reply.try_send(answer);
                        let mut c = cur.borrow_mut();
                        if c.as_ref().is_some_and(|(i, _)| *i == id) {
                            *c = None;
                        }
                    });
                }
                UiMsg::Withdraw(id) => {
                    let mine = cur.borrow().as_ref().is_some_and(|(i, _)| *i == id);
                    if mine {
                        withdraw(&cur);
                    }
                }
            }
        }
    });

    // The agent itself, kept registered.
    let helper: Arc<dyn HelperRunner> = Arc::new(RealHelper::new());
    ctx.spawn_local(async move {
        system_bus_loop("the polkit agent", |conn| {
            follow(conn, ui.clone(), helper.clone())
        })
        .await;
    });
}

/// The card for one request.
fn spec_for(req: &PromptRequest, note: Option<String>) -> PromptSpec {
    PromptSpec {
        kind: PromptKind::SystemChange,
        title: TITLE.to_owned(),
        body: plain_message(&req.message),
        app_name: req.caller_pid.and_then(app_name_of),
        note,
        confirm_label: "Allow".to_owned(),
        cancel_label: "Not now".to_owned(),
        want_password: true,
        password_label: format!("Password for {}", glib::user_name().to_string_lossy()),
        confirm_password: false,
        choice_label: None,
    }
}

/// Polkit's message with control characters turned into spaces, capped.
fn plain_message(s: &str) -> String {
    let s: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_MESSAGE)
        .collect();
    s.trim().to_owned()
}

/// The app behind a process, from its cgroup and executable. `None` shows
/// "An app".
fn app_name_of(pid: u32) -> Option<String> {
    let cgroup = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap_or_default();
    let exe = std::fs::read_link(format!("/proc/{pid}/exe"))
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    caller_name(&cgroup, &exe, &apps::installed())
}

/// The uid allowed to call the agent: root (polkitd). Test hooks only:
/// `PIKKO_POLKIT_CALLER_UID` replaces it (the rig's mock Authority is not
/// root).
fn allowed_caller_uid() -> u32 {
    #[cfg(feature = "test-hooks")]
    if let Some(uid) = std::env::var("PIKKO_POLKIT_CALLER_UID")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        return uid;
    }
    0
}

/// Registers the agent on a fresh system-bus connection and holds it until
/// polkitd changes owner (a restart: register again) or the bus goes.
async fn follow(conn: Connection, ui: Arc<ShellPromptUi>, helper: Arc<dyn HelperRunner>) -> Follow {
    // Before registering, so a polkitd restart in between is not missed.
    let Ok(rule) = MatchRule::builder()
        .msg_type(MessageType::Signal)
        .sender("org.freedesktop.DBus")
        .interface("org.freedesktop.DBus")
        .member("NameOwnerChanged")
        .arg(0, POLKIT)
        .build()
    else {
        return Follow::Ended { started: false };
    };
    let Ok(mut owner) = MessageStream::for_match_rule(rule, &conn, None).await else {
        return Follow::Ended { started: false };
    };
    let sref = match session::own_session(&conn).await {
        Ok(r) => r,
        Err(e) => {
            eprintln!("pikko-shell: no session for the polkit agent: {e}");
            return Follow::Ended { started: false };
        }
    };
    let opts = AgentOptions {
        session_id: sref.id,
        allowed_caller_uid: allowed_caller_uid(),
    };
    let handle = match serve(&conn, opts, ui, helper).await {
        Ok(h) => h,
        Err(e) => {
            eprintln!("pikko-shell: the polkit agent is not registered: {e}");
            return Follow::Ended { started: false };
        }
    };
    // Until polkitd changes owner or the connection ends.
    let _ = owner.next().await;
    drop(handle);
    Follow::Ended { started: true }
}

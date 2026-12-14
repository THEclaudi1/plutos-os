//! gnome-keyring's questions in Pikko's own card: the [`KeyringUi`] that
//! [`pikko_keyring_prompter::register`] drives, drawn as the native prompt
//! card ([`crate::native::prompt`]). It replaces `gcr-prompter` while the
//! shell owns `org.gnome.keyring.SystemPrompter` and `PrivatePrompter`; the
//! stock prompter stays installed and is never started meanwhile.
//!
//! - The prompter runs its requests on the GTK main loop, but the trait is
//!   `Send + Sync`, so a request goes over a channel to a main-loop task
//!   (as the polkit agent's does) and its answer comes back the same way.
//! - gcr's title, message, description, warning and labels are outside
//!   text: control characters become spaces, lengths are capped, and GTK
//!   shows them as text, never markup.
//! - A new password (`password_new`) shows two native fields and "The two
//!   passwords don't match." until they are equal. A choice label shows as a
//!   native check box whose state goes back through the request.
//! - **Nothing shows over the lock.** While the session's `LockedHint` is
//!   true every request is dismissed at once, and cards that are open or
//!   waiting when the lock engages are taken away (answered "no"). Until the
//!   first `LockedHint` is read the session counts as locked.
//! - Cards show one at a time: a request waits for the open card (the system
//!   prompter's own single-prompt rule is libgcr's).
//! - The password is handed on in a `SecretString` and never logged.

use std::cell::RefCell;
use std::collections::HashMap;
use std::pin::pin;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use async_trait::async_trait;
use futures_util::future::{Either, select};
use gtk4::glib;
use pikko_keyring_prompter::{KeyringHandle, KeyringRequest, KeyringUi, register};
use secrecy::SecretString;

use crate::native::prompt::{self, PromptKind, PromptResult, PromptSpec};
use crate::services::logind;

/// Longest title, message, description, warning and label shown.
const MAX_TITLE: usize = 120;
const MAX_TEXT: usize = 400;
const MAX_LABEL: usize = 60;

#[derive(Clone, Copy, PartialEq)]
enum Ask {
    Password,
    Confirm,
}

enum Answer {
    Password(SecretString),
    Confirmed,
    Cancelled,
}

enum UiMsg {
    Ask {
        id: u64,
        kind: Ask,
        req: KeyringRequest,
        reply: async_channel::Sender<Answer>,
    },
    /// The ask `id` is over (answered or dropped): its card, or its place in
    /// the queue, goes.
    Withdraw(u64),
}

/// The `KeyringUi` the prompter uses. Cheap to share; `Send + Sync`.
pub struct ShellKeyringUi {
    tx: async_channel::Sender<UiMsg>,
    locked: Arc<AtomicBool>,
    next: AtomicU64,
}

struct WithdrawOnDrop {
    tx: async_channel::Sender<UiMsg>,
    id: u64,
}

impl Drop for WithdrawOnDrop {
    fn drop(&mut self) {
        let _ = self.tx.try_send(UiMsg::Withdraw(self.id));
    }
}

impl ShellKeyringUi {
    async fn ask(&self, kind: Ask, req: &KeyringRequest) -> Answer {
        // Nothing can show above the lock.
        if self.locked.load(Ordering::SeqCst) {
            return Answer::Cancelled;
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
                kind,
                req: req.clone(),
                reply,
            })
            .await;
        if sent.is_err() {
            return Answer::Cancelled;
        }
        answer.recv().await.unwrap_or(Answer::Cancelled)
    }
}

#[async_trait]
impl KeyringUi for ShellKeyringUi {
    async fn password(&self, r: &KeyringRequest) -> Option<SecretString> {
        match self.ask(Ask::Password, r).await {
            Answer::Password(p) => Some(p),
            Answer::Confirmed | Answer::Cancelled => None,
        }
    }

    async fn confirm(&self, r: &KeyringRequest) -> bool {
        matches!(self.ask(Ask::Confirm, r).await, Answer::Confirmed)
    }

    /// Every ask takes its own card away when it ends ([`WithdrawOnDrop`]),
    /// so a late `close` can never take away the next request's card.
    fn close(&self) {}
}

/// The asks that are open or waiting, by id, and how to withdraw each.
type Active = Rc<RefCell<HashMap<u64, async_channel::Sender<()>>>>;

fn withdraw(active: &Active, id: u64) {
    if let Some(w) = active.borrow_mut().remove(&id) {
        let _ = w.try_send(());
    }
}

fn withdraw_all(active: &Active) {
    for (_, w) in active.borrow_mut().drain() {
        let _ = w.try_send(());
    }
}

thread_local! {
    /// Held for the life of the shell: dropping it would give the names back.
    static HANDLE: RefCell<Option<KeyringHandle>> = const { RefCell::new(None) };
}

/// Registers the prompter names and the main-loop side of the cards. Main
/// loop only.
pub fn start() {
    let (tx, rx) = async_channel::unbounded::<UiMsg>();
    let locked = Arc::new(AtomicBool::new(true));
    let ui = Arc::new(ShellKeyringUi {
        tx,
        locked: locked.clone(),
        next: AtomicU64::new(1),
    });
    let active: Active = Rc::default();
    let ctx = glib::MainContext::default();

    // The lock: no new card, and every open or waiting one goes.
    let (flag, act) = (locked.clone(), active.clone());
    ctx.spawn_local(async move {
        logind::watch_locked(move |is_locked| {
            flag.store(is_locked, Ordering::SeqCst);
            if is_locked {
                withdraw_all(&act);
            }
            true
        })
        .await;
    });

    // The cards, one at a time: a one-slot channel is the turn.
    let (turn_tx, turn_rx) = async_channel::bounded::<()>(1);
    ctx.spawn_local(async move {
        while let Ok(msg) = rx.recv().await {
            match msg {
                UiMsg::Ask {
                    id,
                    kind,
                    req,
                    reply,
                } => {
                    if locked.load(Ordering::SeqCst) {
                        let _ = reply.try_send(Answer::Cancelled);
                        continue;
                    }
                    let (w_tx, w_rx) = async_channel::bounded::<()>(1);
                    active.borrow_mut().insert(id, w_tx);
                    let (active, locked) = (active.clone(), locked.clone());
                    let (turn_tx, turn_rx) = (turn_tx.clone(), turn_rx.clone());
                    glib::MainContext::default().spawn_local(async move {
                        let answer = run_one(kind, &req, &w_rx, &turn_tx, &turn_rx, &locked).await;
                        withdraw(&active, id);
                        let _ = reply.try_send(answer);
                    });
                }
                UiMsg::Withdraw(id) => withdraw(&active, id),
            }
        }
    });

    match register(ui) {
        Ok(handle) => HANDLE.with(|h| *h.borrow_mut() = Some(handle)),
        Err(e) => eprintln!("pikko-shell: the keyring prompter is not registered: {e}"),
    }
}

/// Waits for the turn, shows the card, gives the turn back.
async fn run_one(
    kind: Ask,
    req: &KeyringRequest,
    withdrawn: &async_channel::Receiver<()>,
    turn_tx: &async_channel::Sender<()>,
    turn_rx: &async_channel::Receiver<()>,
    locked: &AtomicBool,
) -> Answer {
    // Take the turn, unless this ask is withdrawn first.
    match select(pin!(turn_tx.send(())), pin!(withdrawn.recv())).await {
        Either::Left((Ok(()), _)) => {}
        Either::Left((Err(_), _)) | Either::Right(_) => return Answer::Cancelled,
    }
    let answer = if locked.load(Ordering::SeqCst) {
        Answer::Cancelled
    } else {
        let card = prompt::show(spec_for(kind, req));
        // Withdrawn: the card future is dropped, which closes the card.
        match select(pin!(card), pin!(withdrawn.recv())).await {
            Either::Left((result, _)) => answer_of(result, req),
            Either::Right(_) => Answer::Cancelled,
        }
    };
    let _ = turn_rx.try_recv();
    answer
}

fn answer_of(result: PromptResult, req: &KeyringRequest) -> Answer {
    match result {
        PromptResult::Password(p) => Answer::Password(p),
        PromptResult::Confirmed => Answer::Confirmed,
        PromptResult::Answered { password, chosen } => {
            req.choice_chosen.store(chosen, Ordering::SeqCst);
            match password {
                Some(p) => Answer::Password(p),
                None => Answer::Confirmed,
            }
        }
        PromptResult::Cancelled => Answer::Cancelled,
    }
}

/// The card for one request.
fn spec_for(kind: Ask, r: &KeyringRequest) -> PromptSpec {
    let password = kind == Ask::Password;
    let body = [plain(&r.message, MAX_TEXT), plain(&r.description, MAX_TEXT)]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    let warning = plain(&r.warning, MAX_TEXT);
    let choice = plain(&r.choice_label, MAX_LABEL);
    let title = plain(&r.title, MAX_TITLE);
    PromptSpec {
        kind: if password {
            PromptKind::KeyringUnlock
        } else {
            PromptKind::KeyringConfirm
        },
        title: if title.is_empty() {
            "Your keyring needs you".to_owned()
        } else {
            title
        },
        body,
        app_name: None,
        note: (!warning.is_empty()).then_some(warning),
        confirm_label: label_or(&r.continue_label, "Continue"),
        cancel_label: label_or(&r.cancel_label, "Cancel"),
        want_password: password,
        password_label: if r.password_new {
            "New password".to_owned()
        } else {
            "Password".to_owned()
        },
        confirm_password: password && r.password_new,
        choice_label: (!choice.is_empty()).then_some(choice),
    }
}

fn label_or(s: &str, default: &str) -> String {
    let s = plain(s, MAX_LABEL);
    if s.is_empty() { default.to_owned() } else { s }
}

/// gcr's text with control characters turned into spaces (a newline stays
/// one), capped.
fn plain(s: &str, max: usize) -> String {
    let s: String = s
        .chars()
        .map(|c| if c != '\n' && c.is_control() { ' ' } else { c })
        .take(max)
        .collect();
    s.trim().to_owned()
}

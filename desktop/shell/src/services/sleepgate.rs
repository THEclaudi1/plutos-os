//! Lock before sleep: a logind delay inhibitor on sleep (`Inhibit("sleep",
//! "Pikko", "Locking the screen", "delay")`) held for as long as the
//! shell runs, driven by `pikko_signin_core::sleep::SleepGate`:
//!
//! - `PrepareForSleep(true)` while the lock screen doesn't cover the
//!   session: a lock is requested, and the inhibitor is released as soon
//!   as `Covered` turns true, or after [`SLEEP_LOCK_WAIT`] (4 s, under
//!   logind's 5 s default) whatever happens, so sleeping is never held up
//!   for long;
//! - `PrepareForSleep(true)` while it already covers it: released at once;
//! - `PrepareForSleep(false)` (resume): the inhibitor is taken again.
//!
//! Releasing is dropping the inhibitor's file descriptor.
//!
//! A take that fails (logind not up yet, the bus busy) is retried after 1 s,
//! 2 s, 4 s ... up to every 60 s, for as long as the inhibitor is wanted
//! and not held. A resume also puts the screens back on and starts the idle
//! state over ([`idle::resumed`]).

use std::cell::RefCell;
use std::os::fd::OwnedFd;
use std::rc::Rc;
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use gtk4::glib;
use pikko_signin_core::sleep::{SleepCmd, SleepGate, SleepInput};
use zbus::message::Type as MessageType;
use zbus::{Connection, MatchRule, MessageStream};

use crate::services::{idle, lockmgr};

const LOGIND: &str = "org.freedesktop.login1";
/// How often the gate is ticked while it waits for the lock.
const TICK: Duration = Duration::from_millis(250);
/// The wait before the first retry of a failed take, doubled up to the cap.
const RETRY_FIRST: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(60);

enum Msg {
    Prepare(bool),
    Covered(bool),
    Tick,
}

struct Gate {
    gate: SleepGate,
    conn: Option<Connection>,
    inhibitor: Option<OwnedFd>,
    tick: Option<glib::SourceId>,
    /// A failed take is retried until it works (or is no longer wanted).
    retry: Option<glib::SourceId>,
    retry_wait: Duration,
}

/// Starts the gate. Call once, at start.
pub fn start() {
    let (tx, rx) = async_channel::unbounded::<Msg>();
    // The signal, from logind only (the sender is matched by name).
    let signals = tx.clone();
    glib::MainContext::default().spawn_local(async move {
        follow_prepare(signals).await;
    });
    let (covered, changes) = lockmgr::subscribe_covered();
    let state = Rc::new(RefCell::new(Gate {
        gate: SleepGate::new(),
        conn: None,
        inhibitor: None,
        tick: None,
        retry: None,
        retry_wait: RETRY_FIRST,
    }));
    let ticks = tx.clone();
    glib::MainContext::default().spawn_local({
        let state = state.clone();
        async move {
            // Cover state first, then the inhibitor: a sleep that starts
            // from now on is held.
            let now = Instant::now();
            state
                .borrow_mut()
                .gate
                .step(SleepInput::Covered(covered), now);
            take(&state).await;
            let covered_msgs = changes.map(Msg::Covered);
            let all = futures_util::stream::select(rx, covered_msgs);
            futures_util::pin_mut!(all);
            while let Some(msg) = all.next().await {
                let input = match msg {
                    Msg::Prepare(b) => {
                        if !b {
                            // Woke up: screens on, idle state from scratch.
                            idle::resumed();
                        }
                        SleepInput::PrepareForSleep(b)
                    }
                    Msg::Covered(c) => SleepInput::Covered(c),
                    Msg::Tick => SleepInput::Tick,
                };
                let cmds = state.borrow_mut().gate.step(input, Instant::now());
                for cmd in cmds {
                    match cmd {
                        SleepCmd::RequestLock if lock_before_sleep() => {
                            lockmgr::request_lock();
                            start_ticks(&state, &ticks);
                        }
                        // Lock before sleep is off (the live session): no lock, and
                        // sleeping is not held up.
                        SleepCmd::RequestLock | SleepCmd::ReleaseInhibitor => {
                            stop_ticks(&state);
                            let mut g = state.borrow_mut();
                            // Released on purpose: no retries until taken again.
                            if let Some(id) = g.retry.take() {
                                id.remove();
                            }
                            g.inhibitor = None;
                            g.conn = None;
                        }
                        SleepCmd::TakeInhibitor => take(&state).await,
                    }
                }
            }
        }
    });
}

/// The `lock-before-sleep` setting (true when the key is missing).
fn lock_before_sleep() -> bool {
    use gtk4::gio::{self, prelude::*};
    gio::SettingsSchemaSource::default()
        .and_then(|src| src.lookup("org.pikkoos.shell", true))
        .filter(|schema| schema.has_key("lock-before-sleep"))
        .map(|_| gio::Settings::new("org.pikkoos.shell").boolean("lock-before-sleep"))
        .unwrap_or(true)
}

/// Ticks the gate while it waits for the lock.
fn start_ticks(state: &Rc<RefCell<Gate>>, ticks: &async_channel::Sender<Msg>) {
    let mut g = state.borrow_mut();
    if g.tick.is_some() {
        return;
    }
    let ticks = ticks.clone();
    g.tick = Some(glib::timeout_add_local(TICK, move || {
        let _ = ticks.try_send(Msg::Tick);
        glib::ControlFlow::Continue
    }));
}

fn stop_ticks(state: &Rc<RefCell<Gate>>) {
    if let Some(id) = state.borrow_mut().tick.take() {
        id.remove();
    }
}

/// Takes the delay inhibitor, when it isn't held. A failure is retried
/// with a growing wait ([`schedule_retry`]).
async fn take(state: &Rc<RefCell<Gate>>) {
    if state.borrow().inhibitor.is_some() {
        return;
    }
    // A take now replaces any retry that was waiting.
    if let Some(id) = state.borrow_mut().retry.take() {
        id.remove();
    }
    if !try_take(state).await {
        schedule_retry(state);
    }
}

/// Retries [`take`] after the current wait, which doubles up to a minute.
fn schedule_retry(state: &Rc<RefCell<Gate>>) {
    let mut g = state.borrow_mut();
    if g.retry.is_some() || g.inhibitor.is_some() {
        return;
    }
    let wait = g.retry_wait;
    g.retry_wait = (wait * 2).min(RETRY_MAX);
    let state = state.clone();
    g.retry = Some(glib::timeout_add_local_once(wait, move || {
        // This source is spent; drop its id before taking again.
        state.borrow_mut().retry = None;
        glib::MainContext::default().spawn_local(async move { take(&state).await });
    }));
}

/// One try at taking the inhibitor; whether it is held now.
async fn try_take(state: &Rc<RefCell<Gate>>) -> bool {
    let conn = match Connection::system().await {
        Ok(c) => c,
        Err(e) => {
            eprintln!("pikko-shell: no system bus for the sleep inhibitor: {e}");
            return false;
        }
    };
    let reply = conn
        .call_method(
            Some(LOGIND),
            "/org/freedesktop/login1",
            Some("org.freedesktop.login1.Manager"),
            "Inhibit",
            &("sleep", "Plutos", "Locking the screen", "delay"),
        )
        .await;
    match reply.map(|r| r.body().deserialize::<zbus::OwnedFd>()) {
        Ok(Ok(fd)) => {
            let mut g = state.borrow_mut();
            // The connection stays for as long as the inhibitor is held
            // (logind drops it when the connection goes away).
            g.conn = Some(conn);
            g.inhibitor = Some(fd.into());
            g.retry_wait = RETRY_FIRST;
            true
        }
        Ok(Err(e)) => {
            eprintln!("pikko-shell: the sleep inhibitor wasn't a descriptor: {e}");
            false
        }
        Err(e) => {
            eprintln!("pikko-shell: the sleep inhibitor wasn't taken: {e}");
            false
        }
    }
}

/// `PrepareForSleep` from logind, for good (connecting again after a
/// failure).
async fn follow_prepare(tx: async_channel::Sender<Msg>) {
    loop {
        if let Ok(conn) = Connection::system().await
            && let Ok(rule) = MatchRule::builder()
                .msg_type(MessageType::Signal)
                .sender(LOGIND)
                .interface("org.freedesktop.login1.Manager")
                .member("PrepareForSleep")
                .build()
            && let Ok(mut stream) = MessageStream::for_match_rule(rule, &conn, None).await
        {
            while let Some(Ok(msg)) = stream.next().await {
                if let Ok(going) = msg.body().deserialize::<bool>()
                    && tx.send(Msg::Prepare(going)).await.is_err()
                {
                    return;
                }
            }
        }
        glib::timeout_future(Duration::from_secs(2)).await;
    }
}

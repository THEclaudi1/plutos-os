//! Switch user (design 9.1.6, fast switching): the session is locked
//! first, and only once the lock screen covers it does the shell ask the
//! system manager to start `pikko-greeter-switch.service`, a second greetd
//! on the next VT. The session, its apps and its windows are left exactly
//! as they are: nothing here closes or signals an app, and nothing here
//! unlocks anything (only `pikko-lock`, after PAM says yes).
//!
//! The one system call is `StartUnit("pikko-greeter-switch.service",
//! "replace")` on the **system** bus (polkit allows exactly that unit and
//! verbs for an active local user, `50-pikko-greeter-switch.rules`).
//! If the lock does not come up in time, nothing is started: an unlocked
//! session is never left behind another VT's sign-in screen.

use std::cell::Cell;
use std::time::Duration;

use gtk4::glib;
use pikko_signin_core::users::{
    LoginUser, SWITCH_MODE, SwitchItem, SwitchMode, merge_users, switch_item,
};
use zbus::Connection;

use crate::services::lockmgr;

/// The second greetd's unit.
pub const SWITCH_UNIT: &str = "pikko-greeter-switch.service";

/// How long the lock screen has to cover the session.
const COVER_WITHIN: Duration = Duration::from_secs(5);

thread_local! {
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

const SYSTEMD: &str = "org.freedesktop.systemd1";
const SYSTEMD_PATH: &str = "/org/freedesktop/systemd1";
const MANAGER: &str = "org.freedesktop.systemd1.Manager";

/// Why the switch did not start; the words are for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwitchError {
    /// The lock screen did not cover the session in time.
    NotLocked,
    /// No system bus, or the system manager refused.
    NotStarted(String),
}

impl SwitchError {
    pub fn words(&self) -> &'static str {
        match self {
            SwitchError::NotLocked => {
                "Plutos couldn't lock the screen, so it didn't switch. Try again."
            }
            SwitchError::NotStarted(_) => "Plutos couldn't switch user. Try again.",
        }
    }
}

impl std::fmt::Display for SwitchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SwitchError::NotLocked => f.write_str("the lock screen did not cover the session"),
            SwitchError::NotStarted(e) => write!(f, "{SWITCH_UNIT} did not start: {e}"),
        }
    }
}

/// Locks, waits for `Covered`, then starts the switch greeter. Main loop
/// only (the lock manager lives there).
pub async fn switch() -> Result<(), SwitchError> {
    // One switch at a time (a second click while the first waits).
    if BUSY.replace(true) {
        return Ok(());
    }
    let result = switch_inner().await;
    BUSY.set(false);
    result
}

async fn switch_inner() -> Result<(), SwitchError> {
    let (covered, updates) = lockmgr::subscribe_covered();
    if !covered {
        lockmgr::request_lock();
        wait_covered(updates).await?;
    }
    // The lock may have gone again while we waited; check before leaving.
    if !lockmgr::covered() {
        return Err(SwitchError::NotLocked);
    }
    start_switch_unit().await
}

async fn wait_covered(updates: async_channel::Receiver<bool>) -> Result<(), SwitchError> {
    let wait = async {
        while let Ok(c) = updates.recv().await {
            if c {
                return true;
            }
        }
        false
    };
    let late = glib::timeout_future(COVER_WITHIN);
    match futures_util::future::select(Box::pin(wait), late).await {
        futures_util::future::Either::Left((true, _)) => Ok(()),
        _ => Err(SwitchError::NotLocked),
    }
}

async fn start_switch_unit() -> Result<(), SwitchError> {
    let conn = Connection::system()
        .await
        .map_err(|e| SwitchError::NotStarted(e.to_string()))?;
    conn.call_method(
        Some(SYSTEMD),
        SYSTEMD_PATH,
        Some(MANAGER),
        "StartUnit",
        &(SWITCH_UNIT, "replace"),
    )
    .await
    .map(|_| ())
    .map_err(|e| SwitchError::NotStarted(e.to_string()))
}

/// The Pikko menu's item, read when the menu opens: everyone who can sign
/// in (`merge_users` over AccountsService, `/etc/passwd`, `login.defs` and
/// the live sessions), then `switch_item(SWITCH_MODE, ..)`. `None` with
/// fewer than two people.
pub async fn menu_item() -> Option<SwitchItem> {
    let users = people().await;
    switch_item(SWITCH_MODE, &users)
}

/// Whether a Switch user request starts the fast switch (else the Log out
/// flow carries it, with its apps-will-close warning).
pub fn fast() -> bool {
    SWITCH_MODE == SwitchMode::Fast
}

async fn people() -> Vec<LoginUser> {
    let conn = Connection::system().await.ok();
    let (accounts, live) = match &conn {
        Some(c) => (
            pikko_login::accounts::list(c).await,
            pikko_login::sessions::live(c).await.unwrap_or_default(),
        ),
        None => (None, Vec::new()),
    };
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let defs = std::fs::read_to_string("/etc/login.defs").unwrap_or_default();
    merge_users(
        accounts,
        &passwd,
        &defs,
        &pikko_login::sessions::live_uids(&live),
    )
}

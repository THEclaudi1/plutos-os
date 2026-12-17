//! The lock's entry points for the rest of the shell (design 9.1.5):
//! [`lock_now`] is the one call Super+L (`Shell1.Lock`), the menu bar's
//! and the command bar's Lock make, and [`watch_logind`] starts the lock
//! manager ([`super::lockmgr`]: the reconcile at start, `Covered`) and
//! answers logind's `Lock` signal for this session (`loginctl
//! lock-session`). The lock screen itself is `pikko-lock`; nothing here
//! runs or follows a lock screen process.

use gtk4::glib;

use crate::services::{lockmgr, logind};

/// Locks the screen. Returns at once; nothing happens when the lock is
/// already up. Main loop only.
pub fn lock_now() {
    lockmgr::request_lock();
}

/// Starts the lock manager, and answers logind's `Lock` signal.
pub fn watch_logind() {
    lockmgr::start();
    glib::MainContext::default().spawn_local(logind::watch_lock_requests(lock_now));
}

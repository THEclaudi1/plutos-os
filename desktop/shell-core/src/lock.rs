//! What the shell knows about the lock (design 9.1.5). The lock screen
//! itself is `pikko-lock` (sub-project 3), started as the user unit
//! `pikko-lock.service` by the shell's lock manager; the shell never runs
//! or follows a lock screen process itself.
//!
//! Notifications are held (`HoldReason::Locked`, banners go to history
//! only) exactly while logind's `LockedHint` on this session is true. The
//! shell sets the hint before it starts the lock screen, and never clears
//! it: only `pikko-lock`, after a real unlock, does.

/// Whether notifications are held for the lock: it follows logind's
/// `LockedHint` and nothing else.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LockedHold {
    hint: bool,
}

impl LockedHold {
    /// logind's `LockedHint` changed; whether notifications are held.
    pub fn hint(&mut self, locked: bool) -> bool {
        self.hint = locked;
        self.held()
    }

    pub fn held(&self) -> bool {
        self.hint
    }
}

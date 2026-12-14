//! The password attempt: what a submit does, and what PAM's answer shows.
//! One attempt at a time; an empty secret goes to PAM like any other; an over-long secret is
//! Wrong and never sent to PAM.

use pikko_auth::{AuthOutcome, MAX_SECRET_BYTES};
use pikko_bridge::LockAuthState;

/// What to do with a submit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Submit {
    /// Drop it (an attempt is running).
    Ignore,
    /// Shown as Wrong; PAM is not called.
    Wrong,
    /// Send it to PAM on a worker thread.
    Run,
}

pub fn decide(busy: bool, bytes: usize) -> Submit {
    if busy {
        Submit::Ignore
    } else if bytes > MAX_SECRET_BYTES {
        Submit::Wrong
    } else {
        Submit::Run
    }
}

/// What the page shows after PAM answered with something other than
/// success. `wrong` is the count of wrong passwords including this one.
pub fn shown(outcome: AuthOutcome, wrong: u32) -> LockAuthState {
    match outcome {
        AuthOutcome::Success => LockAuthState::Idle,
        AuthOutcome::Wrong => LockAuthState::Wrong { attempts: wrong },
        AuthOutcome::TooManyTries => LockAuthState::TooManyTries,
        AuthOutcome::NeedsNewPassword => LockAuthState::NeedsNewPassword,
        AuthOutcome::Unavailable => LockAuthState::Unavailable,
    }
}

/// The PAM service: `pikko-lock`; test builds may name another.
pub fn pam_service() -> String {
    #[cfg(feature = "test-hooks")]
    if let Ok(s) = std::env::var("PIKKO_LOCK_PAM_SERVICE")
        && !s.is_empty()
    {
        return s;
    }
    "pikko-lock".to_owned()
}

/// The current user's login name: the passwd entry for this uid, else `$USER`.
pub fn current_user() -> String {
    let uid = rustix::process::getuid().as_raw();
    if let Ok(passwd) = std::fs::read_to_string("/etc/passwd") {
        for line in passwd.lines() {
            let f: Vec<&str> = line.split(':').collect();
            if f.len() > 2 && f[2].parse::<u32>() == Ok(uid) {
                return f[0].to_owned();
            }
        }
    }
    std::env::var("USER").unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decide_rules() {
        assert_eq!(decide(false, 0), Submit::Run);
        assert_eq!(decide(true, 5), Submit::Ignore);
        assert_eq!(decide(false, 1), Submit::Run);
        assert_eq!(decide(false, MAX_SECRET_BYTES), Submit::Run);
        assert_eq!(decide(false, MAX_SECRET_BYTES + 1), Submit::Wrong);
        assert_eq!(decide(true, MAX_SECRET_BYTES + 1), Submit::Ignore);
    }

    #[test]
    fn shown_states() {
        assert_eq!(
            shown(AuthOutcome::Wrong, 3),
            LockAuthState::Wrong { attempts: 3 }
        );
        assert_eq!(
            shown(AuthOutcome::TooManyTries, 3),
            LockAuthState::TooManyTries
        );
        assert_eq!(
            shown(AuthOutcome::NeedsNewPassword, 0),
            LockAuthState::NeedsNewPassword
        );
        assert_eq!(
            shown(AuthOutcome::Unavailable, 0),
            LockAuthState::Unavailable
        );
    }
}

//! "While you slept": what happened on the computer since this lock began.
//! Only the updates card exists today (ruling R7); the unfinished-work and
//! weather cards wait for agentd's later phases.
//!
//! The start time is the `lock-since` file `pikko-lock` itself wrote (R19). A
//! missing file, another session's id, garbage or a future time all mean
//! `since = now`, so the card is empty rather than listing old upgrades.

use std::fs;
use std::path::PathBuf;

use chrono::NaiveDateTime;
use pikko_bridge::{SleptCardView, SleptKind};
use pikko_signin_core::slept::{SleptCard, SleptKind as CoreKind, parse_since, updates_card};

use crate::since;

/// Where the cards' facts come from.
#[derive(Debug, Clone)]
pub struct Sources {
    pub dpkg_log: PathBuf,
    pub reboot_required: PathBuf,
    pub lock_since: PathBuf,
}

impl Sources {
    /// The system's own files and this user's `lock-since`.
    pub fn system() -> Sources {
        Sources {
            dpkg_log: PathBuf::from("/var/log/dpkg.log"),
            reboot_required: PathBuf::from("/run/reboot-required"),
            lock_since: since::path(&since::state_dir()),
        }
    }
}

fn view(card: SleptCard) -> SleptCardView {
    SleptCardView {
        kind: match card.kind {
            CoreKind::Updates => SleptKind::Updates,
            CoreKind::Unfinished => SleptKind::Unfinished,
            CoreKind::Weather => SleptKind::Weather,
        },
        text: card.text,
    }
}

/// The cards for session `session_id` at local time `now`.
pub fn gather_from(src: &Sources, session_id: &str, now: NaiveDateTime) -> Vec<SleptCardView> {
    let from = match fs::read_to_string(&src.lock_since) {
        Ok(content) => parse_since(&content, session_id, now),
        Err(_) => now,
    };
    if from >= now {
        return Vec::new();
    }
    let log = fs::read_to_string(&src.dpkg_log).unwrap_or_default();
    let restart = src.reboot_required.exists();
    updates_card(&log, from, restart)
        .map(view)
        .into_iter()
        .collect()
}

/// The cards for this session, from the system's files. The session id is
/// the one `pikko-lock` wrote into `lock-since` (`$XDG_SESSION_ID` when the
/// caller has nothing better).
pub fn gather_for(session_id: &str, now: NaiveDateTime) -> Vec<SleptCardView> {
    gather_from(&Sources::system(), session_id, now)
}

/// [`gather_for`] with the session id from `$XDG_SESSION_ID`.
pub fn gather(now: NaiveDateTime) -> Vec<SleptCardView> {
    let id = std::env::var("XDG_SESSION_ID").unwrap_or_default();
    gather_for(&id, now)
}

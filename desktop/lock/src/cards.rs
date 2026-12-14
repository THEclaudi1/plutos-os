//! What the lock screen shows for agentd's answer to an ask.
//!
//! Locked means locked: agentd itself refuses most things and never raises an
//! approval card. Whatever it answers, only three shapes reach the page.

use pikko_bridge::LockCard;
use pikko_ipc::Response;

/// What the page says to anything the lock cannot do for the person.
pub const AFTER_UNLOCK: &str = "I can do that after you unlock.";

/// `Done` and `Working` pass through, `Refused` keeps agentd's words, and
/// every other answer (an approval card included) becomes
/// [`AFTER_UNLOCK`]. The where-tag is dropped: nothing runs in the cloud
/// while locked, so the lock screen never shows one.
pub fn lock_card(r: Response) -> LockCard {
    match r {
        Response::Done { message, .. } => LockCard::Done { message },
        Response::Working { .. } => LockCard::Working,
        Response::Refused { message, .. } => LockCard::Refused { message },
        _ => LockCard::Refused {
            message: AFTER_UNLOCK.to_owned(),
        },
    }
}

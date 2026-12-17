//! Settings' Accounts page: the reply types of the `Accounts*` calls. Plain
//! words only; no field carries a path, a user id or a password.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// One person who has an account on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct AccountView {
    /// The name shown (the full name when there is one, else the user name),
    /// with control characters removed.
    pub name: String,
    /// The signed-in person: the page marks this row "You".
    pub you: bool,
    /// Can change settings for everyone on this computer.
    pub admin: bool,
    /// The name of the picture the signed-in person set here (never a path;
    /// the host serves it at `settings/accounts/picture/<name>`). Always
    /// `None` for anyone else: only your own picture is ever served.
    pub picture: Option<String>,
}

/// The reply to `AccountsList`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct AccountsListReply {
    pub users: Vec<AccountView>,
    /// How the signed-in person proves who they are. Only "Password" for
    /// now (fingerprint and face come in a later phase).
    pub sign_in: String,
}

/// The reply to `AccountsChangePassword`: the page learns only whether it
/// changed, and a sentence in plain words. Never a password, never PAM's own
/// text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../../ui/src/gen/apps/")]
pub struct PasswordChangeReply {
    pub changed: bool,
    pub message: String,
}

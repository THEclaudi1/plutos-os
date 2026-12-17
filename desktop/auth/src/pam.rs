//! PAM authentication through `pam-client`.

use std::ffi::{CStr, CString};
use std::path::Path;

use pam_client::{Context, ConversationHandler, ErrorCode, Flag};
use secrecy::{ExposeSecret, SecretString};

use crate::MAX_SECRET_BYTES;

/// What a sign-in attempt came to. Nothing here says why a password was wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthOutcome {
    Success,
    Wrong,
    TooManyTries,
    NeedsNewPassword,
    /// PAM could not decide (unknown service, module failure, expired account).
    Unavailable,
}

/// Blocking authentication. Callers run it on a thread.
pub trait Authenticator: Send + Sync {
    fn authenticate(&self, user: &str, secret: SecretString) -> AuthOutcome;
}

/// The PAM results Pikko tells apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PamCode {
    Success,
    AuthErr,
    MaxTries,
    AcctExpired,
    NewAuthtokReqd,
    UserUnknown,
    Other(i32),
}

/// Map a PAM result to an outcome. An unknown user is `Wrong`, so the screen
/// never says which user names exist.
pub fn map_pam(code: PamCode) -> AuthOutcome {
    match code {
        PamCode::Success => AuthOutcome::Success,
        PamCode::AuthErr | PamCode::UserUnknown => AuthOutcome::Wrong,
        PamCode::MaxTries => AuthOutcome::TooManyTries,
        PamCode::NewAuthtokReqd => AuthOutcome::NeedsNewPassword,
        PamCode::AcctExpired | PamCode::Other(_) => AuthOutcome::Unavailable,
    }
}

fn code_of(code: ErrorCode) -> PamCode {
    match code {
        ErrorCode::AUTH_ERR => PamCode::AuthErr,
        ErrorCode::MAXTRIES => PamCode::MaxTries,
        ErrorCode::ACCT_EXPIRED => PamCode::AcctExpired,
        ErrorCode::NEW_AUTHTOK_REQD => PamCode::NewAuthtokReqd,
        ErrorCode::USER_UNKNOWN => PamCode::UserUnknown,
        other => PamCode::Other(other as i32),
    }
}

/// Answers the first hidden prompt with the secret and nothing else. A second
/// hidden prompt (a retry loop) and any visible prompt are refused, so one
/// submit is exactly one attempt.
struct Conv {
    secret: Option<CString>,
}

impl ConversationHandler for Conv {
    fn prompt_echo_on(&mut self, _prompt: &CStr) -> Result<CString, ErrorCode> {
        Err(ErrorCode::CONV_ERR)
    }
    fn prompt_echo_off(&mut self, _prompt: &CStr) -> Result<CString, ErrorCode> {
        self.secret.take().ok_or(ErrorCode::CONV_ERR)
    }
    fn text_info(&mut self, _msg: &CStr) {}
    fn error_msg(&mut self, _msg: &CStr) {}
}

/// PAM through one named service (`/etc/pam.d/<service>`).
#[derive(Debug, Clone)]
pub struct PamAuth {
    service: String,
}

impl PamAuth {
    pub fn new(service: &str) -> PamAuth {
        PamAuth {
            service: service.to_owned(),
        }
    }

    /// PAM silently falls back to the `other` service for a name it does not
    /// know; that would be a different policy from the one asked for.
    fn service_exists(&self) -> bool {
        let s = &self.service;
        if s.is_empty() || s.contains('/') || s.contains('\0') || s == "." || s == ".." {
            return false;
        }
        ["/etc/pam.d", "/usr/lib/pam.d", "/usr/etc/pam.d"]
            .iter()
            .any(|dir| Path::new(dir).join(s).is_file())
    }

    fn run(&self, user: &str, secret: &SecretString) -> AuthOutcome {
        let Ok(cpass) = CString::new(secret.expose_secret()) else {
            return AuthOutcome::Wrong; // an embedded NUL can never be a typed password
        };
        let mut ctx = match Context::new(
            &self.service,
            Some(user),
            Conv {
                secret: Some(cpass),
            },
        ) {
            Ok(c) => c,
            Err(e) => return map_pam(code_of(e.code())),
        };
        if let Err(e) = ctx.authenticate(Flag::NONE) {
            return map_pam(code_of(e.code()));
        }
        if let Err(e) = ctx.acct_mgmt(Flag::NONE) {
            return map_pam(code_of(e.code()));
        }
        // Refresh credentials (keyring, kerberos). A pseudo session establishes
        // them and deletes them again on drop; no login session is opened.
        // A failure here does not change who the person is, so it is not fatal.
        if let Ok(mut session) = ctx.open_pseudo_session(Flag::SILENT) {
            let _ = session.refresh_credentials(Flag::SILENT);
        }
        AuthOutcome::Success
    }
}

impl Authenticator for PamAuth {
    fn authenticate(&self, user: &str, secret: SecretString) -> AuthOutcome {
        let bytes = secret.expose_secret().len();
        // An empty secret is sent to PAM like any other: the stack's `nullok` decides
        // (the live user has no password; an account with a password refuses it).
        if bytes > MAX_SECRET_BYTES || user.is_empty() || user.contains('\0') {
            return AuthOutcome::Wrong; // no PAM call, no truncation
        }
        if !self.service_exists() {
            return AuthOutcome::Unavailable;
        }
        self.run(user, &secret)
    }
}

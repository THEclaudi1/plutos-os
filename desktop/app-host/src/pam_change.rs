//! The real password change: PAM's `passwd` service and `chauthtok`, through
//! `pam-client`. The conversation answers PAM's hidden prompts from the two
//! secrets (current, then new, then the new one again) and refuses anything
//! else, so one call is exactly one attempt. Nothing typed is logged, and
//! PAM's own words are only ever read by `plain_refusal`, never shown.
//!
//! Only the signed-in person's own password: the user name is the signed-in
//! account's, and PAM, not Pikko, decides whether it may change.
//!
//! This talks to the real PAM stack. It is never run by tests; it is
//! checked at the founder run on the reference laptop.

use std::cell::RefCell;
use std::ffi::{CStr, CString};
use std::rc::Rc;

use pam_client::{Context, ConversationHandler, ErrorCode, Flag};
use pikko_ipc::SecretString;
use pikko_settings::backend::accounts::{ChangeError, PasswordChanger};

/// The service whose stack changes a password.
const SERVICE: &str = "passwd";
/// The most of PAM's own words kept to tell a refusal apart.
const MAX_HINT: usize = 400;

/// Answers the hidden prompts in order: current, new, new again.
struct Conv {
    answers: Vec<Option<CString>>,
    next: usize,
    /// What the password-quality module said, for `plain_refusal` only.
    said: Rc<RefCell<String>>,
}

impl Conv {
    fn note(&self, msg: &CStr) {
        let mut said = self.said.borrow_mut();
        if said.len() < MAX_HINT {
            said.push_str(&msg.to_string_lossy());
            said.push(' ');
        }
    }
}

/// Answers PAM never asked for are wiped, not just freed.
impl Drop for Conv {
    fn drop(&mut self) {
        for a in self.answers.drain(..).flatten() {
            let mut bytes = a.into_bytes();
            for b in bytes.iter_mut() {
                // SAFETY: a valid, exclusive reference; volatile so the
                // write is not optimised away.
                unsafe { std::ptr::write_volatile(b, 0) };
            }
        }
    }
}

impl ConversationHandler for Conv {
    fn prompt_echo_on(&mut self, _prompt: &CStr) -> Result<CString, ErrorCode> {
        Err(ErrorCode::CONV_ERR)
    }

    fn prompt_echo_off(&mut self, _prompt: &CStr) -> Result<CString, ErrorCode> {
        // A fourth hidden prompt is a retry loop: refuse it.
        // Each answer is handed over once (PAM then owns it).
        let a = self
            .answers
            .get_mut(self.next)
            .and_then(Option::take)
            .ok_or(ErrorCode::CONV_ERR)?;
        self.next += 1;
        Ok(a)
    }

    fn text_info(&mut self, msg: &CStr) {
        self.note(msg);
    }

    fn error_msg(&mut self, msg: &CStr) {
        self.note(msg);
    }
}

pub struct PamChanger {
    user: String,
}

impl PamChanger {
    pub fn new(user: &str) -> PamChanger {
        PamChanger {
            user: user.to_owned(),
        }
    }
}

impl PasswordChanger for PamChanger {
    fn change(&self, current: SecretString, new: SecretString) -> Result<(), ChangeError> {
        let (Ok(c), Ok(n)) = (CString::new(current.expose()), CString::new(new.expose())) else {
            // An embedded NUL can never be a typed password.
            return Err(ChangeError::Unavailable);
        };
        let said = Rc::new(RefCell::new(String::new()));
        let conv = Conv {
            answers: vec![Some(c), Some(n.clone()), Some(n)],
            next: 0,
            said: said.clone(),
        };
        let mut ctx =
            Context::new(SERVICE, Some(&self.user), conv).map_err(|_| ChangeError::Unavailable)?;
        match ctx.chauthtok(Flag::NONE) {
            Ok(()) => Ok(()),
            Err(e) => Err(match e.code() {
                ErrorCode::AUTH_ERR | ErrorCode::AUTHTOK_RECOVERY_ERR => ChangeError::WrongCurrent,
                ErrorCode::MAXTRIES => ChangeError::TooManyTries,
                ErrorCode::AUTHTOK_ERR => ChangeError::Refused(said.borrow().clone()),
                // A conversation that was cut off after PAM said something
                // about the new password is a refusal too.
                ErrorCode::CONV_ERR if !said.borrow().is_empty() => {
                    ChangeError::Refused(said.borrow().clone())
                }
                _ => ChangeError::Unavailable,
            }),
        }
    }
}

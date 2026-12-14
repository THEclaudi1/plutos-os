//! The password prompt for network folders: the native window of
//! [`crate::secret_dialog`] (drawn by `pikko-app`, never a field in the web
//! page), asked with a user name and a Remember box. What is typed goes from
//! the entry to a [`Secret`] and from there straight to
//! `MountOperation::set_password`. It is never written to a log, a bridge
//! message, an event or a reply.

use crate::secret_dialog::{self, Secret};

/// Something that can ask the person for a password. `None`: they cancelled.
pub trait SecretPrompt {
    fn ask(&self, message: &str, user: Option<&str>, remember_allowed: bool) -> Option<Secret>;
}

/// The production prompt: a modal GTK4 window with a `gtk::PasswordEntry`,
/// above the app window.
pub struct NativePrompt {
    parent: Option<gtk4::Window>,
}

impl NativePrompt {
    pub fn new(parent: Option<gtk4::Window>) -> NativePrompt {
        NativePrompt { parent }
    }
}

impl SecretPrompt for NativePrompt {
    fn ask(&self, message: &str, user: Option<&str>, remember_allowed: bool) -> Option<Secret> {
        secret_dialog::ask_blocking(
            self.parent.as_ref(),
            &secret_dialog::Spec {
                title: "Password needed",
                message: Some(&shown_message(message)),
                field_label: "Password",
                user: Some(user.unwrap_or("")),
                remember: remember_allowed,
                accept: "Connect",
            },
        )
    }
}

/// The server's question, as plain text of a sane length (a server picks the
/// words; they are never treated as markup).
fn shown_message(m: &str) -> String {
    let clean: String = m
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(300)
        .collect();
    if clean.trim().is_empty() {
        "This folder needs a password.".to_owned()
    } else {
        clean
    }
}

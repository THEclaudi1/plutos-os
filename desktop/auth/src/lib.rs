//! PAM authentication and the greetd client for Pikko's lock screen, greeter
//! and polkit agent. Linux only: the crate is empty on other targets so the
//! workspace still builds on macOS.
//!
//! No secret is ever logged, put in a `Debug` string, truncated or sent over
//! a bridge. A secret longer than [`MAX_SECRET_BYTES`] counts as a wrong
//! password and no PAM or greetd call is made for it.
#![cfg(target_os = "linux")]

pub mod greetd;
pub mod pam;

pub use greetd::{GreetdClient, GreetdStep};
pub use pam::{AuthOutcome, Authenticator, PamAuth, PamCode, map_pam};

/// PAM's own limit is 512 bytes including the terminator, so nothing longer
/// than 511 bytes may reach PAM or greetd.
pub const MAX_SECRET_BYTES: usize = 511;

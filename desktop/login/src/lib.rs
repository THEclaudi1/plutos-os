//! The one place Pikko reads its logind session, AccountsService and the live
//! sessions, so the lock, the greeter and the shell never each guess a session
//! id or re-read Accounts. Linux only: the crate is empty on other targets so
//! the workspace still builds on macOS.
//!
//! Nobody calls `/org/freedesktop/login1/session/self`: it answers only for a
//! process inside the session scope, and user units are not (R16).
#![cfg(target_os = "linux")]

pub mod accounts;
pub mod session;
pub mod sessions;

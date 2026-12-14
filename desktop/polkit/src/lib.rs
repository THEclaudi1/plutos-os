//! The polkit authentication agent core: exports
//! `org.freedesktop.PolicyKit1.AuthenticationAgent` on the system bus, registers
//! it for the user's logind session, and turns each `BeginAuthentication` into
//! one native prompt (through [`PromptUi`]) and one helper conversation
//! (through [`HelperRunner`]). The prompt card itself is Task 22; the helper
//! here is real ([`RealHelper`], the socket-activated `polkit-agent-helper`)
//! or a fixture in tests.
//!
//! Secrets: the cookie and the password never reach a log, an error or the
//! [`PromptRequest`]. The password lives in a `SecretString` until it is
//! written to the helper, and the copy that was written is wiped.
//!
//! Linux only: the crate is empty on other targets so the workspace still
//! builds on macOS.
#![cfg(target_os = "linux")]

mod agent;
mod helper;

pub use agent::{AGENT_PATH, AgentHandle, AgentOptions, RETRY_NOTE, pick_identity, serve};
pub use helper::{HELPER_SOCKET, RealHelper};

use std::collections::BTreeMap;

use async_trait::async_trait;
use secrecy::SecretString;

/// What the prompt card shows. The cookie is not in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptRequest {
    pub action_id: String,
    pub message: String,
    pub icon_name: String,
    /// polkit's `polkit.caller-pid` detail, when it is present and a number.
    pub caller_pid: Option<u32>,
    pub details: BTreeMap<String, String>,
}

pub enum PromptAnswer {
    Password(SecretString),
    Cancel,
}

/// The native prompt. `ask` returns when the person answers or `close` is called.
#[async_trait]
pub trait PromptUi: Send + Sync {
    /// Shows the prompt (or re-asks, with `retry_note`) and waits for the answer.
    async fn ask(&self, req: &PromptRequest, retry_note: Option<&str>) -> PromptAnswer;
    /// Takes the prompt away. Safe to call when nothing is showing.
    fn close(&self);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperResult {
    Authenticated,
    Cancelled,
    Failed,
}

/// One password check for `uid`, driving `ui` for every secret the helper asks for.
#[async_trait]
pub trait HelperRunner: Send + Sync {
    async fn verify(
        &self,
        uid: u32,
        cookie: &str,
        ui: &dyn PromptUi,
        req: &PromptRequest,
    ) -> HelperResult;
}

//! The real helper: polkit's socket-activated `polkit-agent-helper`, spoken to
//! directly (the protocol of polkit's `polkitagentsession.c`). The helper does
//! the PAM conversation as root; we only carry its prompts to the native card
//! and the person's answer back.
//!
//! Wire protocol, one text line each way:
//!   we send   `<user name>\n<cookie>\n`
//!   it sends  `PAM_PROMPT_ECHO_OFF <prompt>` (we answer `<secret>\n`),
//!             `PAM_PROMPT_ECHO_ON <prompt>`, `PAM_ERROR_MSG <text>`,
//!             `PAM_TEXT_INFO <text>`, and finally `SUCCESS` or `FAILURE`.

use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use async_io::Async;
use async_trait::async_trait;
use futures_util::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use secrecy::ExposeSecret;
use zeroize::Zeroize;

use crate::{HelperResult, HelperRunner, PromptAnswer, PromptRequest, PromptUi};

/// The helper's socket on a systemd system (polkit 124 and later).
pub const HELPER_SOCKET: &str = "/run/polkit/agent-helper.socket";
/// PAM's own limit is 512 bytes including the end; nothing longer is ever sent.
const MAX_SECRET: usize = 511;
/// A helper line is a short prompt; more than this is not the helper.
const MAX_LINE: u64 = 4096;

pub struct RealHelper {
    socket: PathBuf,
}

impl RealHelper {
    pub fn new() -> Self {
        Self::with_socket(HELPER_SOCKET)
    }

    /// Another socket path (tests run a fake helper on one).
    pub fn with_socket(path: impl Into<PathBuf>) -> Self {
        Self {
            socket: path.into(),
        }
    }
}

impl Default for RealHelper {
    fn default() -> Self {
        Self::new()
    }
}

fn user_name(uid: u32) -> Option<String> {
    nix::unistd::User::from_uid(nix::unistd::Uid::from_raw(uid))
        .ok()
        .flatten()
        .map(|u| u.name)
}

#[async_trait]
impl HelperRunner for RealHelper {
    async fn verify(
        &self,
        uid: u32,
        cookie: &str,
        ui: &dyn PromptUi,
        req: &PromptRequest,
    ) -> HelperResult {
        let Some(name) = user_name(uid) else {
            tracing::warn!("no user name for the identity");
            return HelperResult::Failed;
        };
        // A cookie or name with a line break would add lines to the protocol.
        if cookie.contains(['\n', '\0']) || name.contains(['\n', '\0']) {
            return HelperResult::Failed;
        }
        let stream = match Async::<UnixStream>::connect(&self.socket).await {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!(error = %e, "cannot reach the polkit helper");
                return HelperResult::Failed;
            }
        };
        match converse(&stream, &name, cookie, ui, req).await {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(error = %e, "polkit helper conversation failed");
                HelperResult::Failed
            }
        }
        // Dropping the socket ends the helper's session, whatever the outcome
        // (this is also what a cancelled request does).
    }
}

async fn converse(
    stream: &Async<UnixStream>,
    name: &str,
    cookie: &str,
    ui: &dyn PromptUi,
    req: &PromptRequest,
) -> std::io::Result<HelperResult> {
    let mut out = stream;
    out.write_all(format!("{name}\n{cookie}\n").as_bytes())
        .await?;
    let mut input = BufReader::new(stream);
    loop {
        let mut line = String::new();
        let n = (&mut input).take(MAX_LINE).read_line(&mut line).await?;
        if n == 0 {
            return Ok(HelperResult::Failed); // the helper went away
        }
        let line = line.trim_end_matches(['\n', '\r']);
        if line.starts_with("PAM_PROMPT_ECHO_OFF") {
            match ui.ask(req, None).await {
                PromptAnswer::Cancel => return Ok(HelperResult::Cancelled),
                PromptAnswer::Password(p) => {
                    let secret = p.expose_secret();
                    // Too long, or a line break that would split it: a wrong
                    // password, never a truncated one.
                    if secret.len() > MAX_SECRET || secret.contains(['\n', '\0']) {
                        return Ok(HelperResult::Failed);
                    }
                    let mut wire = Vec::with_capacity(secret.len() + 1);
                    wire.extend_from_slice(secret.as_bytes());
                    wire.push(b'\n');
                    let sent = out.write_all(&wire).await;
                    wire.zeroize();
                    sent?;
                }
            }
        } else if line.starts_with("PAM_PROMPT_ECHO_ON") {
            // The card has no plain-text field: this is not a password check.
            return Ok(HelperResult::Failed);
        } else if line.starts_with("PAM_ERROR_MSG") || line.starts_with("PAM_TEXT_INFO") {
            tracing::debug!("polkit helper sent a message");
        } else if line.starts_with("SUCCESS") {
            return Ok(HelperResult::Authenticated);
        } else {
            // FAILURE, or a line that is not the helper's protocol.
            return Ok(HelperResult::Failed);
        }
    }
}

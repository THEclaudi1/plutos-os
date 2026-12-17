//! `#` asks: one request to agentd, `SuggestCommand`, answered by a model
//! that is offered no tools. Only the question text is sent; terminal output
//! and scrollback never are. Whatever comes back is only ever shown (see
//! `suggest_card`); nothing here runs a command.

use pikko_ipc::{Request, Response, Where};
use pikko_shell_core::agent::{AgentClient, AgentDown};

/// Shown when agentd answers with something that is not a suggestion and
/// wants to act (an approval, or a finished change).
pub const STOPPED: &str =
    "Plutos wanted to do something instead of suggesting a command, so I stopped.";
/// Shown when agentd is not running. The card has no button but Close.
pub const DOWN: &str = "Plutos's assistant isn't running.";
const UNREADABLE: &str = "I couldn't understand Plutos's assistant's answer.";
const FAILED: &str = "Something went wrong while asking Plutos's assistant.";

/// What one ask came to.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// A command to read, each part with what it means, and where it was made
    /// (only when agentd said).
    Suggestion {
        command: String,
        parts: Vec<(String, String)>,
        place: Option<Where>,
    },
    /// agentd's own plain words (a refusal or an error).
    Message(String),
    /// agentd tried to do something instead; any approval was declined.
    Stopped,
    /// agentd is not running.
    Down,
}

impl Outcome {
    /// The outcome for a failed worker (it panicked).
    pub fn failed() -> Outcome {
        Outcome::Message(FAILED.into())
    }
}

fn client() -> Option<AgentClient> {
    // The rig points the Terminal at a canned socket. Never in a package.
    #[cfg(feature = "test-hooks")]
    if let Some(p) = std::env::var_os("PIKKO_AGENTD_SOCKET").filter(|p| !p.is_empty()) {
        return Some(AgentClient::new(p));
    }
    AgentClient::from_env()
}

/// True while the assistant is running (agentd's socket is there). The fix card and the Ask
/// switch exist only then. Nothing is sent to find out.
pub fn assistant_available() -> bool {
    client().is_some_and(|c| c.socket().exists())
}

/// Sends the question and waits for the answer. Blocks: run it off the main
/// thread (`gio::spawn_blocking`). A new request is made only here, only for
/// a `#` line the user typed and pressed Return on.
pub fn suggest_blocking(question: String) -> Outcome {
    let Some(client) = client() else {
        return Outcome::Down;
    };
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return Outcome::failed();
    };
    rt.block_on(async move {
        match client
            .call(Request::SuggestCommand { text: question })
            .await
        {
            Err(AgentDown) => Outcome::Down,
            Ok(reply) => match reply {
                Response::Suggestion {
                    command,
                    parts,
                    place,
                } => Outcome::Suggestion {
                    command,
                    parts: parts.into_iter().map(|p| (p.bit, p.means)).collect(),
                    place,
                },
                Response::Refused { message, .. } | Response::Error { message } => {
                    Outcome::Message(message)
                }
                Response::NeedsApproval { id, .. } => {
                    // Never approved from here; leave nothing waiting.
                    let _ = client.call(Request::Decline { id }).await;
                    Outcome::Stopped
                }
                Response::Done { .. } => Outcome::Stopped,
                _ => Outcome::Message(UNREADABLE.into()),
            },
        }
    })
}

//! Approvals belong to the shell, never to an app window.
//!
//! An app module opens an event connection **before** it sends `Invoke`
//! ([`open_events`]). When agentd answers `NeedsApproval`, the module hands it
//! to [`present`], which calls `org.pikkoos.Shell1.ShowApproval` on the
//! session bus; the shell shows it on the dock card exactly like an ask-bar
//! approval, and its Approve button sends `AgentApprove { id }` from the
//! shell's own connection (agentd allows that because approvals are not bound
//! to connections). The module then learns the outcome from
//! `ApprovalSettled` on its event connection ([`wait_settled`]). No app window
//! shows or handles an approval.

use std::pin::Pin;
use std::time::Duration;

use futures_util::{Stream, StreamExt};
use pikko_ipc::{Response, Settled, Where};
use pikko_shell_core::agent::{AgentClient, AgentSignal};
use pikko_shell_core::shellctl::{BUS_NAME, INTERFACE, MAX_APPROVAL_JSON, PATH};
use serde_json::{Value, json};
use uuid::Uuid;

/// What agentd asked for, as `Response::NeedsApproval` carries it.
#[derive(Debug, Clone, PartialEq)]
pub struct NeedsApproval {
    pub id: Uuid,
    pub summary: String,
    pub details: Vec<String>,
    pub not_run: Vec<String>,
    pub approve_label: Option<String>,
    pub place: Option<Where>,
}

impl NeedsApproval {
    /// The fields of a `Response::NeedsApproval`; `None` for any other reply.
    pub fn from_response(r: &Response) -> Option<NeedsApproval> {
        match r {
            Response::NeedsApproval {
                id,
                summary,
                details,
                not_run,
                approve_label,
                place,
            } => Some(NeedsApproval {
                id: *id,
                summary: summary.clone(),
                details: details.clone(),
                not_run: not_run.clone(),
                approve_label: approve_label.clone(),
                place: *place,
            }),
            _ => None,
        }
    }
}

/// How an approval ended, as the module reports it to its page.
#[derive(Debug, Clone, PartialEq)]
pub struct Settlement {
    pub how: Settled,
    pub message: String,
    pub result: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalError {
    /// The payload would be over 16 KB; nothing was sent.
    TooLarge,
    /// The session bus or the shell didn't take it.
    Shell(String),
    /// agentd went away (or is too old) before the approval ended.
    AgentDown,
}

impl ApprovalError {
    pub fn words(&self) -> &'static str {
        match self {
            ApprovalError::TooLarge => {
                "That was too much to show for approval, so it wasn't started."
            }
            ApprovalError::Shell(_) => {
                "I couldn't show the question on your dock, so nothing was done."
            }
            ApprovalError::AgentDown => "Plutos's assistant isn't running.",
        }
    }
}

impl std::fmt::Display for ApprovalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.words())
    }
}

impl std::error::Error for ApprovalError {}

/// The `ShowApproval` payload: `{id, summary, details, not_run, approve_label,
/// where}`, at most [`MAX_APPROVAL_JSON`] bytes (the shell checks again).
pub fn payload(a: &NeedsApproval) -> Result<String, ApprovalError> {
    let mut v = json!({
        "id": a.id,
        "summary": a.summary,
        "details": a.details,
        "not_run": a.not_run,
    });
    let obj = v.as_object_mut().expect("a JSON object");
    if let Some(l) = &a.approve_label {
        obj.insert("approve_label".into(), json!(l));
    }
    if let Some(w) = a.place {
        obj.insert("where".into(), json!(w));
    }
    let text = v.to_string();
    if text.len() > MAX_APPROVAL_JSON {
        return Err(ApprovalError::TooLarge);
    }
    Ok(text)
}

/// Shows `a` on the shell's dock card. Returns once the shell has taken it.
pub async fn present(a: &NeedsApproval) -> Result<(), ApprovalError> {
    let json = payload(a)?;
    let conn = zbus::Connection::session()
        .await
        .map_err(|e| ApprovalError::Shell(e.to_string()))?;
    conn.call_method(
        Some(BUS_NAME),
        PATH,
        Some(INTERFACE),
        "ShowApproval",
        &(json,),
    )
    .await
    .map_err(|e| ApprovalError::Shell(e.to_string()))?;
    Ok(())
}

/// An open agentd event connection.
pub type Events = Pin<Box<dyn Stream<Item = AgentSignal> + Send>>;

/// Opens the event connection and waits (up to `within`) until agentd has
/// answered it, so it is certainly listening before the module's `Invoke`.
pub async fn open_events(agent: &AgentClient, within: Duration) -> Result<Events, ApprovalError> {
    let mut events: Events = Box::pin(agent.signals());
    let ready = tokio::time::timeout(within, async {
        while let Some(s) = events.next().await {
            match s {
                AgentSignal::Up(_) => return true,
                AgentSignal::Down | AgentSignal::TooOld => return false,
                AgentSignal::Event(_) => {}
            }
        }
        false
    })
    .await;
    match ready {
        Ok(true) => Ok(events),
        _ => Err(ApprovalError::AgentDown),
    }
}

/// Reads `events` until the `ApprovalSettled` for `id`, which carries the
/// tool's `result` (at most 4 KB). Other approvals' events are skipped.
pub async fn wait_settled(events: &mut Events, id: Uuid) -> Result<Settlement, ApprovalError> {
    while let Some(s) = events.next().await {
        match s {
            AgentSignal::Event(Response::ApprovalSettled {
                id: got,
                how,
                message,
                result,
                ..
            }) if got == id => {
                return Ok(Settlement {
                    how,
                    message,
                    result,
                });
            }
            AgentSignal::Down | AgentSignal::TooOld => return Err(ApprovalError::AgentDown),
            _ => {}
        }
    }
    Err(ApprovalError::AgentDown)
}

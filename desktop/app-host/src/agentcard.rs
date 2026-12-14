//! agentd's answer as an app shows it: the same card the dock shows, or (for
//! a file search, Files only) a list of files.
//!
//! Ruling 3's note: this is kept here, beside the app host, so the apps do
//! not reach into the dock's code; it delegates the card mapping to
//! `pikko_shell_core::dock::card_for`, the dock's own (no second copy to
//! drift), and the two merge later. `NeedsApproval.approve_label` defaults to
//! "Go ahead" there.

use pikko_app_bridge::AppAgentReply;
use pikko_ipc::Response;
use pikko_shell_core::agent::AgentDown;
use pikko_shell_core::dock::{MAX_CARD_MESSAGE, card_for, card_text};

/// `down`: agentd isn't running (`r` is then ignored).
///
/// `Response::FileResults` becomes `AppAgentReply::Files` with no results
/// here (Files' backend fills them through `Roots`, which drops what is
/// outside home and drives, and counts the dropped); every other answer is a
/// card.
pub fn card_from_response(r: &Response, down: bool) -> AppAgentReply {
    if down {
        return AppAgentReply::Card(card_for(Err(AgentDown)));
    }
    match r {
        Response::FileResults { message, place, .. } => AppAgentReply::Files {
            message: card_text(message, MAX_CARD_MESSAGE),
            place: *place,
            results: Vec::new(),
            hidden: 0,
        },
        other => AppAgentReply::Card(card_for(Ok(other.clone()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pikko_bridge::AgentCard;
    use pikko_ipc::{FileHit, Where};
    use uuid::Uuid;

    #[test]
    fn approval_label_defaults_to_go_ahead() {
        let r = Response::NeedsApproval {
            id: Uuid::nil(),
            summary: "Move 3 files".into(),
            details: vec!["a".into(), "b".into()],
            not_run: vec![],
            approve_label: None,
            place: None,
        };
        let AppAgentReply::Card(AgentCard::NeedsApproval {
            approve_label,
            details,
            ..
        }) = card_from_response(&r, false)
        else {
            panic!("not an approval card");
        };
        assert_eq!(approve_label, "Go ahead");
        assert_eq!(details, ["a", "b"]);
    }

    #[test]
    fn file_results_have_no_files_here() {
        let r = Response::FileResults {
            message: "Found one".into(),
            files: vec![FileHit {
                path: "/home/x/a.txt".into(),
                size: Some(3),
                modified: None,
            }],
            place: Some(Where::Device),
        };
        let AppAgentReply::Files {
            message,
            place,
            results,
            hidden,
        } = card_from_response(&r, false)
        else {
            panic!("not a file list");
        };
        assert_eq!(message, "Found one");
        assert_eq!(place, Some(Where::Device));
        assert!(results.is_empty());
        assert_eq!(hidden, 0);
    }

    #[test]
    fn down_is_assistant_off_and_errors_are_cards() {
        let r = Response::Error {
            message: "no".into(),
        };
        assert!(matches!(
            card_from_response(&r, true),
            AppAgentReply::Card(AgentCard::AssistantOff { .. })
        ));
        assert!(matches!(
            card_from_response(&r, false),
            AppAgentReply::Card(AgentCard::Error { .. })
        ));
    }
}

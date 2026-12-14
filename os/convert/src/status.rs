//! What `pikko-convert --status` and the app show.

use pikko_os_core::{Journal, JournalState, RemovalOffer, StepStatus, removal_offer};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConvertStatus {
    /// `Undone` also stands for "nothing was ever switched": there is no journal.
    pub state: JournalState,
    pub can_undo: bool,
    pub removal_offer: Option<RemovalOffer>,
    pub snapshot: Option<String>,
}

pub fn status_from(journal: Option<&Journal>, now_unix: u64) -> ConvertStatus {
    let Some(j) = journal else {
        return ConvertStatus {
            state: JournalState::Undone,
            can_undo: false,
            removal_offer: None,
            snapshot: None,
        };
    };
    let snapshot = j.snapshot.as_ref().map(|s| s.path.clone()).or_else(|| {
        // The snapshot step is written before the snapshot field is.
        j.steps.iter().find_map(|e| match (&e.step, e.status) {
            (pikko_os_core::Step::SnapshotTaken { id }, StepStatus::Intent | StepStatus::Done) => {
                Some(id.clone())
            }
            _ => None,
        })
    });
    ConvertStatus {
        state: j.state,
        can_undo: matches!(
            j.state,
            JournalState::Applying | JournalState::Applied | JournalState::Undoing
        ),
        removal_offer: removal_offer(j, now_unix, 0),
        snapshot,
    }
}

pub fn load_status(journal_path: &Path, now_unix: u64) -> io::Result<ConvertStatus> {
    let j = Journal::load(journal_path)?;
    Ok(status_from(j.as_ref(), now_unix))
}

/// The status in plain words, ending with how to go back.
pub fn words(st: &ConvertStatus) -> String {
    match st.state {
        JournalState::Applied => {
            let mut t = String::from("Plutos is your desktop.");
            if st.removal_offer.is_some() {
                t.push_str(" The old Ubuntu desktop can now be removed to free space.");
            }
            t.push_str("\nTo go back to the Ubuntu desktop: sudo pikko-convert --undo");
            t
        }
        JournalState::Applying => "Switching to Plutos did not finish. \
            To put everything back: sudo pikko-convert --undo"
            .into(),
        JournalState::Undoing => "Going back to the Ubuntu desktop did not finish. \
            To finish: sudo pikko-convert --undo"
            .into(),
        JournalState::GnomeRemoved => {
            "Plutos is your desktop. The old Ubuntu desktop was removed, so there is no undo \
             any more."
                .into()
        }
        JournalState::Undone => "This computer has not switched to Plutos, or it is back on the \
            Ubuntu desktop."
            .into(),
    }
}

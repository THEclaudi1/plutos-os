//! Undo for named actions (Task 17a).
//!
//! - Every named action of risk change or higher gets a change id (the
//!   one its invoke carries) and a line in the history, under the app's
//!   own label ("Insert row in Marks.xlsx").
//! - An app whose verb said `undo: app` returns an undo token; undo sends
//!   it back as `<namespace>.undo` in that app's window ([`AppUndo`]).
//! - Each task (one session) keeps one copy of the files its steps touch,
//!   taken before the first such step and added to by later ones
//!   ([`ScreenChanges::cover`]). A step whose token can't be used, or that
//!   has none, is put back from that copy.

use async_trait::async_trait;
use uuid::Uuid;

use crate::undo::UndoError;

/// Takes back one change an app made, with the undo token it returned.
#[async_trait]
pub trait AppUndo: Send + Sync {
    /// Invokes `<namespace>.undo` with `token` in a window of `app` keyed
    /// `window_key`. `Ok` only when the app said it was done.
    async fn undo(
        &self,
        app: &str,
        namespace: &str,
        window_key: &str,
        token: &[u8],
    ) -> Result<(), UndoError>;
}

/// The token a step's app returned, and where to send it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenToken {
    /// The app id (`org.pikkoos.Notes`).
    pub app: String,
    /// The verb's namespace (`notes`): its undo verb is `<namespace>.undo`.
    pub namespace: String,
    /// The window's key (`window.<app id>`).
    pub window_key: String,
    pub token: Vec<u8>,
}

/// One step of a task, done, for the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenStep {
    /// The id the invoke carried.
    pub change_id: Uuid,
    /// The app's own words for it, with the document it was in ("Insert
    /// row in Marks.xlsx"), for the history.
    pub label: String,
    /// The app's words alone ("Insert row"), for events, which never name
    /// files.
    pub app_label: String,
    pub token: Option<ScreenToken>,
    /// The task's file copy, if one was kept.
    pub task: Option<String>,
}

/// What [`ScreenChanges::cover`] managed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cover {
    /// The task's file copy (its id), once there is one.
    pub task: Option<String>,
    /// Why some of the files have no copy, in plain words. `None` when
    /// every file asked for is covered.
    pub limited: Option<String>,
}

/// Where a session's changes are kept: the task's one file copy and the
/// history the student undoes from.
#[async_trait]
pub trait ScreenChanges: Send + Sync {
    /// Makes sure the task's copy holds `documents` (the paths of the files
    /// the step's window has open) and `targets` (the paths behind its file
    /// tokens, whose folders are watched for new names too). With no
    /// `task` yet it is taken now; files already in it are not copied
    /// again, so its id never changes.
    async fn cover(
        &self,
        task: Option<&str>,
        documents: &[String],
        targets: &[String],
        goal: &str,
    ) -> Cover;
    /// Adds a done step to the history. Returns its change id when it can
    /// be put back.
    fn record(&self, step: ScreenStep) -> Option<Uuid>;
}

/// What a session has when nothing keeps its changes: nothing is copied
/// and nothing can be put back.
pub struct NoChanges;

/// What [`NoChanges`] says it couldn't do.
pub const NO_UNDO_HERE: &str = "I can't keep a copy of the files to undo with here.";

#[async_trait]
impl ScreenChanges for NoChanges {
    async fn cover(
        &self,
        _task: Option<&str>,
        documents: &[String],
        targets: &[String],
        _goal: &str,
    ) -> Cover {
        let any = !documents.is_empty() || !targets.is_empty();
        Cover {
            task: None,
            limited: any.then(|| NO_UNDO_HERE.to_string()),
        }
    }
    fn record(&self, _step: ScreenStep) -> Option<Uuid> {
        None
    }
}

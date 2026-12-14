//! What the engine tells the screen while it works.

use crate::stages::StageId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub stage: StageId,
    /// 1-based position of the stage in the run.
    pub stage_number: usize,
    pub stage_count: usize,
    /// Units the stage has finished (what a resume starts from).
    pub units_done: u64,
}

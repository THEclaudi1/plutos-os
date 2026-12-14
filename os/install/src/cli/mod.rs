//! `pikko-install`: the command line the Calamares launcher and job call
//! (plan Task 30A). Fixed argv only; everything else arrives as one JSON
//! document on stdin, and secrets only ever arrive there.
//!
//! - `check --json`: read-only; what prep.py turns into the first screens.
//! - `stage <StageId> [--target DIR]`: one stage of the engine, journal on the ESP.
//! - `verify-boot`: Windows' loader and its firmware entry are still there.
//! - `resume`: read-only; is there an unfinished install that may carry on?
//!
//! Exit codes are the job's contract (os/calamares/modules/pikko-job/main.py):
//! 0 done, 20 plug in, 21 put the stick back, 22 needs secrets, 2 bad argv or
//! stdin, 3 refused in plain words, 1 failed.

mod args;
mod payload;
mod run;

pub use args::{
    Command, UsageError, code_for, exit, parse_args, stage_before, stages_for, target_allowed,
};
pub use payload::{
    BadRequest, ModeName, Request, as_named, check_json, choose_disk, journal_may_move_to,
    mode_for, old_attempt_leftovers, parse_payload, payload_matches, payload_matches_on,
    planner_refusals, rename_node,
};
pub use run::{Env, Finish, SIDE_FILE, main, settle_after_rollback, unchecked_open_install};

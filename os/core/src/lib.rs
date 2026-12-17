//! Shared pieces of the Pikko OS tools: the crash-safe conversion journal and
//! the fixed-argv `Runner` / `Target` plumbing.

pub mod executor;
pub mod journal;
pub mod power;
pub mod preflight;
pub mod removal;
pub mod steps;
pub mod tools;

pub use executor::{
    ConvertError, Executor, ImageStepsError, Progress, image_steps, journal_path_for,
};
pub use journal::{
    Entry, FsOps, JOURNAL_PATH, Journal, JournalState, Profile, RealFs, SnapshotRef, StepStatus,
};
pub use power::{PowerFacts, on_power, power_facts_from, power_ok};
pub use preflight::{
    NEED_FREE_MB, OTHER_DESKTOPS, OTHER_DISPLAY_MANAGERS, Refusal, SystemFacts, facts_from_root,
    preflight,
};
pub use removal::{
    RemovalOffer, UNDO_AFTER_REMOVAL, mark_removed, removal_argv, removal_offer, removal_packages,
};
pub use steps::{Direction, Step, argv, diverted_sessions, plan, plan_image};
pub use tools::{Recorder, Runner, SystemRunner, Target, TargetError};

//! Hardware check for the live session. Looks at the computer and says, in
//! plain words, what will work. Results never leave the computer: this crate
//! has no upload code and no network dependency.

pub mod probes;
pub mod tools;
pub mod ui_backend;
pub mod verdict;

pub use probes::{check, check_with_sleep, probe, results_text, sleep_not_asked};
pub use verdict::{Fix, Part, PartResult, Sys, Verdict};

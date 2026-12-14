//! Terminal rules: danger warnings, "# ask" lines, shell integration events, prompt marks,
//! profiles, saved commands, the folder history behind the ghost suggestion and the fixed spawn table. Pure logic; nothing here runs a command.

pub mod ask;
pub mod blocks;
pub mod danger;
pub mod events;
pub mod fixhint;
pub mod history;
pub mod marks;
pub mod profiles;
pub mod saved;
pub mod spawn;

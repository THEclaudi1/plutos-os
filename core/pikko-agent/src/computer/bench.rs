//! How an action was done when it wasn't done by name. Task 7 adds the
//! benchmark's own counts here; Task 17 needs only [`Fallback`].

use serde::{Deserialize, Serialize};

/// The input an action fell back to, when its app didn't do it by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fallback {
    /// A click at the centre of the node.
    Point,
    /// The verb's own keyboard shortcut.
    Shortcut,
    /// A click on what the picture showed (stage 4).
    Picture,
    /// A click at a point the model guessed (stage 4).
    GuessedPoint,
}

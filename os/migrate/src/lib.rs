//! The Windows migration bundle: its manifest format and the program mapping.
//! Pure data and checks. No Windows access, no network.

pub mod manifest;
pub mod programs;

pub use manifest::{
    Browser, Error, FolderKind, Item, MANIFEST_VERSION, Manifest, is_forbidden, verify_bundle,
};
pub use programs::{Mapping, Program, TableProblem, map_programs, table_problems};

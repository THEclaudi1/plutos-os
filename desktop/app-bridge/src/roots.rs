//! Where Files may look: the home folder and mounted drives, nothing else.

use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Roots {
    pub home: PathBuf,
    pub drives: Vec<PathBuf>,
}

impl Roots {
    /// Whether `canonical` (an absolute path with links already resolved) is
    /// the home folder, a drive, or inside one. The check is by path
    /// component, so `/home/kavin2` is not under `/home/kavin`. A relative
    /// path, or one with a `..` in it, is never inside.
    pub fn contains(&self, canonical: &Path) -> bool {
        if !canonical.is_absolute() || canonical.components().any(|c| c == Component::ParentDir) {
            return false;
        }
        std::iter::once(&self.home)
            .chain(self.drives.iter())
            .any(|root| canonical.starts_with(root))
    }

    /// The same home with another set of drives.
    pub fn with_drives(&self, drives: Vec<PathBuf>) -> Roots {
        Roots {
            home: self.home.clone(),
            drives,
        }
    }
}

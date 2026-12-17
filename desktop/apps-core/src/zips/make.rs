//! Making a zip of files and folders.

use std::ffi::OsString;
use std::fs::Metadata;

use super::*;

/// Where the files of a new zip come from. Another program can put a link in
/// the place of a folder or a file at any moment, so the one Files gives
/// never follows any: a private file from somewhere else would be in a zip
/// that is sent to someone.
pub trait Origin {
    /// What is at `at` itself, also when that is a link.
    fn facts(&self, at: &Path) -> io::Result<Metadata>;

    /// Everything in the folder `at`, in whatever order, as long as `each`
    /// says to go on.
    fn list(&self, at: &Path, each: &mut dyn FnMut(OsString, Metadata) -> bool) -> io::Result<()>;

    /// Opens the file `at` to read it, and doesn't wait for a pipe.
    fn open(&self, at: &Path) -> io::Result<File>;
}

pub fn zip_name(_items: &[PathBuf], _folder: bool) -> String {
    String::new()
}

#[derive(Debug)]
pub struct Load;

impl Load {
    pub fn files(&self) -> u32 {
        0
    }

    pub fn size(&self) -> u64 {
        0
    }

    pub fn left_out(&self) -> Option<String> {
        None
    }

    pub fn fits(&self, _free: Option<u64>, _own_disk: bool) -> Result<(), ZipError> {
        Ok(())
    }
}

pub fn gather(
    _items: &[PathBuf],
    _from: &dyn Origin,
    _go_on: &dyn Fn() -> bool,
) -> Result<Load, ZipError> {
    Err(ZipError::Damaged)
}

pub fn compress(
    _load: Load,
    _from: &dyn Origin,
    _part: &Path,
    _own_disk: bool,
    _disk: &dyn Disk,
    _tick: &mut dyn FnMut(Progress) -> bool,
) -> Result<(), ZipError> {
    Err(ZipError::Damaged)
}

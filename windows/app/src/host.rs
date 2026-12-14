//! What the bridge asks of the machine. The trait keeps the bridge free of
//! Windows details; `real::RealHost` is the one implementation.

use crate::bridge::{BundleTarget, Pick};
use pikko_migrate::manifest::{Browser, FolderKind};
use pikko_migrate::programs::Program;
use pikko_usbtool::UsbDevice;
use pikko_win_core::actions::CommandRunner;
use pikko_win_core::checks::WinProbe;
use pikko_win_core::shrink::Shrinker;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// How the person is installing. Make-room only exists for `Beside`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Mode {
    Beside,
    Replace,
}

#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    pub phase: &'static str,
    pub done: u64,
    pub total: u64,
}

#[derive(Debug, Clone)]
pub struct FolderFound {
    pub kind: FolderKind,
    pub path: PathBuf,
    pub bytes: u64,
    pub files: u64,
}

/// What the PC has that could come along. Paths stay here, in the host;
/// the page sees names and sizes only.
#[derive(Debug, Clone, Default)]
pub struct Discovery {
    pub user: String,
    pub folders: Vec<FolderFound>,
    pub browsers: Vec<Browser>,
    pub bookmark_files: Vec<(Browser, PathBuf)>,
    pub wallpaper: Option<PathBuf>,
    pub fonts: Option<PathBuf>,
    pub wifi: Vec<String>,
    pub printers: Vec<String>,
    pub programs: Vec<Program>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drive {
    pub label: String,
    pub free_mb: u64,
}

/// The three downloaded files, in a folder the host chose.
#[derive(Debug, Clone)]
pub struct ImageFiles {
    pub iso_name: String,
    pub iso: PathBuf,
    pub sums: PathBuf,
    pub sig: PathBuf,
}

/// Errors are plain words for the person (no paths, no codes).
pub trait Host {
    /// Asks Windows again (after an action or a resize).
    fn refresh(&self);
    fn probe(&self) -> &dyn WinProbe;
    fn runner(&self) -> &dyn CommandRunner;
    fn shrinker(&self) -> &dyn Shrinker;
    fn discover(&self) -> Discovery;
    /// Where a bundle may go in this mode; the folder is built here, never taken from the page.
    fn bundle_targets(&self, mode: Mode) -> Vec<(Drive, BundleTarget)>;
    fn write_bundle(
        &self,
        target: &BundleTarget,
        picks: &[Pick],
        d: &Discovery,
        free_mb: u64,
        progress: &dyn Fn(Progress),
    ) -> Result<String, String>;
    fn download(&self, progress: &dyn Fn(Progress)) -> Result<ImageFiles, String>;
    fn verify(&self, files: &ImageFiles) -> Result<(), String>;
    fn sticks(&self) -> Vec<UsbDevice>;
    /// True when the stick holds `drive` (a letter). Unsure counts as true.
    fn stick_holds_drive(&self, dev: &UsbDevice, drive: &str) -> bool;
    fn write_stick(
        &self,
        files: &ImageFiles,
        dev: &UsbDevice,
        typed_name: &str,
        progress: &dyn Fn(Progress),
    ) -> Result<String, String>;
}

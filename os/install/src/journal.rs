//! The install journal on the ESP (R2). Same write discipline as the
//! conversion journal: write a temporary file, fsync, rename, fsync the folder.
//! It holds answers and disk facts and never a secret (R11).

use crate::plan::Mode;
use crate::stages::StageId;
use pikko_os_core::{FsOps, RealFs};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io;
use std::path::{Path, PathBuf};

pub const JOURNAL_VERSION: u32 = 1;
/// Bump when the partition layout the planner produces changes.
pub const LAYOUT_VERSION: u32 = 1;
/// Where the journal lives, relative to the ESP's mount point.
pub const ESP_JOURNAL: &str = "EFI/pikko-install/journal.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answers {
    pub locale: String,
    pub keyboard: String,
    pub timezone: String,
    pub hostname: String,
    pub login: String,
    pub full_name: String,
    pub picture: Option<String>,
    pub encrypt: bool,
    /// Install the graphics and Wi-Fi drivers this computer needs (`ubuntu-drivers install`).
    #[serde(default)]
    pub drivers: bool,
    /// Follow the testing update channel (test builds of the next release), for people who
    /// help test Plutos OS. Off unless the person ticked "Get test builds".
    #[serde(default)]
    pub testing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OriginalFacts {
    pub disk_id: String,
    pub disk_size_mb: u64,
    /// `sfdisk -d` as it was before any change.
    pub ptable_dump: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallJournal {
    pub version: u32,
    pub plan_hash: String,
    pub mode: Mode,
    pub original: OriginalFacts,
    pub answers: Answers,
    pub done: Vec<StageId>,
    /// The stage that is running (or was when we stopped) and the units it had finished.
    pub current: Option<(StageId, u64)>,
    pub started_unix: u64,
    /// Going back after a failure began but could not be finished or checked:
    /// some partitions of this attempt may still be on the drive, so it never
    /// carries on (the next check tells the person how to remove them).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rollback_incomplete: bool,
}

/// R13: sha256 of the canonical JSON of `{version, mode, original, layout_version}`.
/// Never includes current disk facts or answers. `serde_json::Value` keeps its
/// keys sorted, so the text is the same on every run.
pub fn plan_hash(version: u32, mode: &Mode, original: &OriginalFacts) -> String {
    let v = serde_json::json!({
        "version": version,
        "mode": mode,
        "original": original,
        "layout_version": LAYOUT_VERSION,
    });
    let bytes = serde_json::to_vec(&v).expect("plain data serialises");
    Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl InstallJournal {
    pub fn new(
        mode: Mode,
        original: OriginalFacts,
        answers: Answers,
        started_unix: u64,
    ) -> InstallJournal {
        InstallJournal {
            version: JOURNAL_VERSION,
            plan_hash: plan_hash(JOURNAL_VERSION, &mode, &original),
            mode,
            original,
            answers,
            done: Vec::new(),
            current: None,
            started_unix,
            rollback_incomplete: false,
        }
    }

    pub fn is_complete(&self) -> bool {
        self.done.contains(&StageId::Finish)
    }

    /// `Ok(None)` when there is no journal. An unknown version is refused.
    ///
    /// A FAT ESP is not atomic across a power cut: replacing `journal.json` by renaming
    /// `journal.json.tmp` over it can leave the old file with no data (its clusters freed) while
    /// the new one is complete (it was written and synced before the rename began; a successful
    /// rename leaves no `.tmp`). So a readable `.tmp` beside `path` is the newest journal, and it
    /// is read first: reading the damaged `journal.json` makes the kernel remount the ESP read-only.
    pub fn load(path: &Path) -> io::Result<Option<InstallJournal>> {
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        if let Ok(Some(j)) = Self::load_file(Path::new(&tmp)) {
            return Ok(Some(j));
        }
        Self::load_file(path)
    }

    fn load_file(path: &Path) -> io::Result<Option<InstallJournal>> {
        let data = match std::fs::read(path) {
            Ok(d) => d,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let bad = |m: String| io::Error::new(io::ErrorKind::InvalidData, m);
        let value: serde_json::Value =
            serde_json::from_slice(&data).map_err(|e| bad(format!("journal is not valid: {e}")))?;
        match value.get("version").and_then(|v| v.as_u64()) {
            Some(v) if v == u64::from(JOURNAL_VERSION) => {}
            Some(v) => return Err(bad(format!("unknown journal version {v}"))),
            None => return Err(bad("journal has no version".into())),
        }
        serde_json::from_value(value)
            .map(Some)
            .map_err(|e| bad(format!("journal is not valid: {e}")))
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        self.save_with(path, &RealFs)
    }

    pub fn save_with(&self, path: &Path, fs: &dyn FsOps) -> io::Result<()> {
        let data = serde_json::to_vec_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        fs.create_dir_all(dir)?;
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        fs.write_synced(&tmp, &data)?;
        fs.rename(&tmp, path)?;
        fs.sync_dir(dir)
    }
}

/// Look for an unfinished install on the given mounted ESPs.
pub fn resume_detect(esps: &[PathBuf]) -> Option<InstallJournal> {
    esps.iter()
        .filter_map(|esp| InstallJournal::load(&esp.join(ESP_JOURNAL)).ok().flatten())
        .find(|j| !j.is_complete())
}

use crate::retention::is_stale;
use crate::state::Snap;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const STATUS_PATH: &str = "/var/lib/pikko/snapup/status.json";
pub const ENABLED_MARKER: &str = "/var/lib/pikko/snapup/enabled";

pub const WORDS_DID_NOT_FINISH: &str =
    "Last night's update didn't finish. You're on the previous version. I'll try again tonight.";
pub const WORDS_FELL_BACK: &str = "Your computer is on the previous version because the new one didn't start. I'll try again tonight.";
const WORDS_APPLIED: &str = "Last night's update was installed.";

const SECURITY_PAUSE_DAYS: u64 = 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Safety {
    FullSnapshots,
    PikkoPackagesOnly,
}

impl Safety {
    /// `FullSnapshots` only when Task 27's marker exists.
    pub fn detect(marker: &Path) -> Safety {
        if marker.exists() {
            Safety::FullSnapshots
        } else {
            Safety::PikkoPackagesOnly
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    None,
    Applied { id: String },
    DidNotFinish,
    FellBack { id: String },
}

pub fn words_for(o: &Outcome) -> &'static str {
    match o {
        Outcome::None => "",
        Outcome::Applied { .. } => WORDS_APPLIED,
        Outcome::DidNotFinish => WORDS_DID_NOT_FINISH,
        Outcome::FellBack { .. } => WORDS_FELL_BACK,
    }
}

/// True when the last security update is more than 14 days old. No record yet: no warning.
pub fn warn_security_pause(last_security_update_unix: Option<u64>, now: u64) -> bool {
    last_security_update_unix.is_some_and(|t| now.saturating_sub(t) > SECURITY_PAUSE_DAYS * 86_400)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateStatus {
    pub safety: Safety,
    pub prepared: Option<Snap>,
    pub stale: bool,
    pub last_outcome: Outcome,
    pub last_security_update_unix: Option<u64>,
    pub words: String,
    #[serde(default)]
    pub warn_security_pause: bool,
}

impl UpdateStatus {
    pub fn new(
        safety: Safety,
        prepared: Option<Snap>,
        current_dpkg_sha: &str,
        last_outcome: Outcome,
        last_security_update_unix: Option<u64>,
        now: u64,
    ) -> Self {
        let stale = prepared
            .as_ref()
            .is_some_and(|p| is_stale(p, current_dpkg_sha));
        UpdateStatus {
            safety,
            prepared,
            stale,
            words: words_for(&last_outcome).to_string(),
            last_outcome,
            last_security_update_unix,
            warn_security_pause: warn_security_pause(last_security_update_unix, now),
        }
    }

    /// None when the file is missing or unreadable (callers show "no update info").
    pub fn load(path: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    }

    /// Atomic: write a sibling temp file, then rename.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(tmp, path)
    }
}

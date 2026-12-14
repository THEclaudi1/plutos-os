//! The list of recent cloud calls (`~/.local/share/pikko/cloud-log.json`).
//! It holds when, which model and what it cost. Never a prompt or a reply.

use std::path::{Path, PathBuf};

use pikko_ipc::CloudLogItem;

use crate::text::{clean_plain, write_atomic};

const KEEP: usize = 200;

pub struct CloudLog {
    file: PathBuf,
    /// Oldest first on disk, newest first from `items`.
    rows: Vec<CloudLogItem>,
}

impl CloudLog {
    /// A missing or damaged file starts an empty log.
    pub fn load(file: &Path) -> Self {
        let mut rows: Vec<CloudLogItem> = std::fs::read_to_string(file)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        if rows.len() > KEEP {
            rows.drain(..rows.len() - KEEP);
        }
        CloudLog {
            file: file.to_path_buf(),
            rows,
        }
    }

    /// A log that is kept in memory only (nothing is saved).
    pub fn in_memory() -> Self {
        CloudLog {
            file: PathBuf::new(),
            rows: Vec::new(),
        }
    }

    pub fn record(&mut self, at_unix: u64, model: &str, cost_usd: f64) {
        let cost = if cost_usd.is_finite() {
            cost_usd.max(0.0)
        } else {
            0.0
        };
        self.rows.push(CloudLogItem {
            at_unix,
            model: clean_plain(model, 80),
            cost_usd: cost,
        });
        if self.rows.len() > KEEP {
            self.rows.remove(0);
        }
        if self.file.as_os_str().is_empty() {
            return;
        }
        if let Ok(text) = serde_json::to_string(&self.rows) {
            let _ = write_atomic(&self.file, text.as_bytes());
        }
    }

    /// Newest first.
    pub fn items(&self) -> Vec<CloudLogItem> {
        self.rows.iter().rev().cloned().collect()
    }
}

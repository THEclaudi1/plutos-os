//! Low-disk and out-of-memory notice rules.

pub const DISK_COPY: &str = "Your disk is nearly full.";
pub const DISK_ACTION: &str = "Free up space";

const GIB: u64 = 1 << 30;

pub fn oom_copy(app_name: &str) -> String {
    format!(
        "{app_name} was using most of your memory, so it was closed to keep the computer running."
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskNotice {
    pub free_bytes: u64,
}

/// Warns once per crossing below `max(2 GiB, 5% of total)`; re-arms only when
/// free space exceeds 1.5 times that threshold.
#[derive(Debug, Clone)]
pub struct DiskMonitor {
    armed: bool,
}

impl Default for DiskMonitor {
    fn default() -> Self {
        DiskMonitor { armed: true }
    }
}

impl DiskMonitor {
    pub fn update(&mut self, free_bytes: u64, total_bytes: u64) -> Option<DiskNotice> {
        let threshold = (2 * GIB).max(total_bytes / 20);
        if self.armed {
            if free_bytes < threshold {
                self.armed = false;
                return Some(DiskNotice { free_bytes });
            }
        } else if u128::from(free_bytes) * 2 > u128::from(threshold) * 3 {
            self.armed = true;
        }
        None
    }
}

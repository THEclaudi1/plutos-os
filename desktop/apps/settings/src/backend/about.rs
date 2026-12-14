//! Settings' About page: the system's name, the computer's hardware, how
//! memory is used now, and the disk. Everything is read from fixed files and
//! shown as plain text.
//!
//! The title is `pikko_syscore::facts::about_title`, and the memory sentence
//! is `pikko_shell_core::mem::words`, unchanged: the page and `pikko-mem`
//! must say the same thing.

use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use gio::prelude::*;
use pikko_app_bridge::AboutInfoReply;
use pikko_shell_core::mem::{read_procs, summarize, words};
use pikko_syscore::facts::{about_title, hardware};
use serde_json::Value;

const FAILED: &str = "I couldn't read that.";
/// The most of any one of these files that is read.
const MAX_FILE: u64 = 1024 * 1024;

/// What the title calls this build: the preview session's desktop file marks
/// the preview.
const PREVIEW_MARK: &str = "/usr/share/wayland-sessions/pikko-preview.desktop";
const LABEL_PREVIEW: &str = "preview";
const LABEL_RELEASE: &str = "1.0";

pub struct About {
    os_release: PathBuf,
    cpuinfo: PathBuf,
    meminfo: PathBuf,
    product: PathBuf,
    preview_mark: PathBuf,
    proc_root: PathBuf,
}

fn read(p: &Path) -> Option<String> {
    let mut s = String::new();
    std::fs::File::open(p)
        .and_then(|f| f.take(MAX_FILE).read_to_string(&mut s))
        .ok()
        .map(|_| s)
}

/// "120 GB free of 500 GB" (decimal gigabytes, as drive makers count);
/// empty when either number is zero.
pub fn disk_words(free: u64, total: u64) -> String {
    if total == 0 {
        return String::new();
    }
    let gb = |b: u64| (b as f64 / 1_000_000_000.0).round() as u64;
    format!("{} GB free of {} GB", gb(free.min(total)), gb(total))
}

impl About {
    pub fn production() -> About {
        About {
            os_release: "/etc/os-release".into(),
            cpuinfo: "/proc/cpuinfo".into(),
            meminfo: "/proc/meminfo".into(),
            product: "/sys/class/dmi/id/product_name".into(),
            preview_mark: PREVIEW_MARK.into(),
            proc_root: "/proc".into(),
        }
    }

    fn label(&self) -> &'static str {
        if self.preview_mark.exists() {
            LABEL_PREVIEW
        } else {
            LABEL_RELEASE
        }
    }

    /// The title for an `os-release` text.
    pub fn title(&self, os_release: &str) -> String {
        about_title(os_release, self.label())
    }

    fn disk(&self) -> String {
        let root = gio::File::for_path("/");
        let Ok(info) =
            root.query_filesystem_info("filesystem::size,filesystem::free", gio::Cancellable::NONE)
        else {
            return String::new();
        };
        disk_words(
            info.attribute_uint64("filesystem::free"),
            info.attribute_uint64("filesystem::size"),
        )
    }

    /// `AboutInfo`. A part that can't be read is left empty, not an error.
    pub fn info(&self) -> Result<Value, String> {
        let os = read(&self.os_release).unwrap_or_default();
        let hw = hardware(
            &read(&self.cpuinfo).unwrap_or_default(),
            &read(&self.meminfo).unwrap_or_default(),
            read(&self.product).as_deref(),
        );
        let uid = std::fs::metadata("/proc/self")
            .map(|m| m.uid())
            .unwrap_or(0);
        let memory_words = words(&summarize(&read_procs(&self.proc_root, uid), None));
        let reply = AboutInfoReply {
            title: self.title(&os),
            cpu: hw.cpu,
            memory: hw.memory,
            model: hw.model,
            memory_words,
            disk: self.disk(),
        };
        serde_json::to_value(reply).map_err(|_| FAILED.to_owned())
    }
}

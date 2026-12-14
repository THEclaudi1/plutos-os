//! The real host: Windows through PowerShell, the USB tool, the downloader.

use crate::bridge::{BundleTarget, Pick};
use crate::host::{Discovery, Drive, Host, ImageFiles, Mode, Progress};
use crate::probe::{Probe, StorageShrinker};
use crate::{bundle, net, ps};
use pikko_usbtool::devices::os_devices;
use pikko_usbtool::{Confirm, UsbDevice};
use pikko_win_core::actions::{CommandRunner, SystemRunner};
use pikko_win_core::checks::WinProbe;
use pikko_win_core::shrink::Shrinker;
use std::sync::Arc;

pub struct RealHost {
    probe: Arc<Probe>,
    shrinker: StorageShrinker,
    runner: SystemRunner,
}

impl RealHost {
    pub fn new() -> RealHost {
        let probe = Arc::new(Probe::new());
        RealHost { shrinker: StorageShrinker { probe: probe.clone() }, probe, runner: SystemRunner }
    }
}

/// The disk number in `\\.\PHYSICALDRIVE<n>`; nothing else is accepted.
fn disk_number(id: &str) -> Option<u32> {
    let n = id.to_ascii_uppercase().strip_prefix(r"\\.\PHYSICALDRIVE")?.to_string();
    (!n.is_empty() && n.len() <= 4 && n.chars().all(|c| c.is_ascii_digit())).then(|| n.parse().ok())?
}

impl Host for RealHost {
    fn refresh(&self) {
        self.probe.refresh();
    }
    fn probe(&self) -> &dyn WinProbe {
        &*self.probe
    }
    fn runner(&self) -> &dyn CommandRunner {
        &self.runner
    }
    fn shrinker(&self) -> &dyn Shrinker {
        &self.shrinker
    }
    fn discover(&self) -> Discovery {
        bundle::discover()
    }
    fn bundle_targets(&self, mode: Mode) -> Vec<(Drive, BundleTarget)> {
        bundle::targets(mode)
    }
    fn write_bundle(&self, target: &BundleTarget, picks: &[Pick], d: &Discovery, free_mb: u64, progress: &dyn Fn(Progress)) -> Result<String, String> {
        bundle::write(target, picks, d, free_mb, progress)
    }
    fn download(&self, progress: &dyn Fn(Progress)) -> Result<ImageFiles, String> {
        net::download(progress)
    }
    fn verify(&self, files: &ImageFiles) -> Result<(), String> {
        pikko_usbtool::verify(&files.iso, &files.sums, &files.sig).map_err(|e| e.to_string())
    }
    fn sticks(&self) -> Vec<UsbDevice> {
        os_devices().removable()
    }
    fn stick_holds_drive(&self, dev: &UsbDevice, drive: &str) -> bool {
        let Some(n) = disk_number(&dev.id) else { return true };
        // `n` is a number; the script has no other variable part.
        let script = format!("(Get-Partition -DiskNumber {n} | Where-Object {{ $_.DriveLetter }} | ForEach-Object {{ [string]$_.DriveLetter }}) -join ','");
        match ps::run(&script) {
            Ok(letters) => letters.split(',').any(|l| l.eq_ignore_ascii_case(drive)),
            Err(_) => true,
        }
    }
    fn write_stick(&self, files: &ImageFiles, dev: &UsbDevice, typed_name: &str, progress: &dyn Fn(Progress)) -> Result<String, String> {
        let total = std::fs::metadata(&files.iso).map(|m| m.len()).unwrap_or(0);
        let confirm = Confirm { typed_device_name: typed_name.to_string() };
        pikko_usbtool::write(&files.iso, dev, &confirm, &|done| progress(Progress { phase: "stick", done, total }))
            .map_err(|e| e.to_string())?;
        Ok("The USB stick is ready, and what was written was read back and matches.".into())
    }
}

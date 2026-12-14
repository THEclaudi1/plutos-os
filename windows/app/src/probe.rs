//! Reads the PC for the checks and makes the system volume smaller with
//! Windows' own storage commands. Fails closed: when Windows can't be asked,
//! the numbers say "nothing to spare" and BitLocker counts as on.

use crate::ps;
use pikko_win_core::checks::{BitLocker, DiskMode, WinProbe};
use pikko_win_core::shrink::{ShrinkError, Shrinker};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
struct Snapshot {
    cpu64: bool,
    ram_mb: u64,
    free_gb: u64,
    secure_boot: Option<bool>,
    bitlocker: BitLocker,
    disk_mode: DiskMode,
    fast_startup: bool,
    hibernation: bool,
    uefi: bool,
    unallocated_mb: u64,
    smallest_mb: u64,
    current_mb: u64,
}

impl Snapshot {
    fn unknown() -> Snapshot {
        Snapshot {
            cpu64: false,
            ram_mb: 0,
            free_gb: 0,
            secure_boot: None,
            bitlocker: BitLocker::On,
            disk_mode: DiskMode::Unknown,
            fast_startup: false,
            hibernation: false,
            uefi: false,
            unallocated_mb: 0,
            smallest_mb: 0,
            current_mb: 0,
        }
    }
}

/// One fixed script; its output is one line of JSON.
const READ_PC: &str = r#"
$o = [ordered]@{}
$cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
$o.cpu64 = ($cpu.Architecture -eq 9)
$o.ram_mb = [int64]((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1MB)
$o.free_gb = [int64]((Get-PSDrive -Name C).Free / 1GB)
try { $o.secure_boot = [bool](Confirm-SecureBootUEFI) } catch { $o.secure_boot = $null }
try {
  $v = Get-CimInstance -Namespace 'root/CIMV2/Security/MicrosoftVolumeEncryption' -ClassName Win32_EncryptableVolume -Filter "DriveLetter='C:'" -ErrorAction Stop
  if ($null -eq $v) { $o.bitlocker = 'off' }
  elseif ($v.ProtectionStatus -eq 1) { $o.bitlocker = 'on' }
  elseif ($v.ProtectionStatus -eq 0 -and $v.ConversionStatus -ne 0) { $o.bitlocker = 'suspended' }
  elseif ($v.ProtectionStatus -eq 0) { $o.bitlocker = 'off' }
  else { $o.bitlocker = 'on' }
} catch { $o.bitlocker = 'on' }
$names = @(Get-CimInstance Win32_SCSIController | ForEach-Object { $_.Name }) + @(Get-CimInstance Win32_IDEController | ForEach-Object { $_.Name })
if ($names -match 'Rapid Storage|RST|VMD') { $o.disk_mode = 'rst' }
elseif ($names -match 'AHCI|NVM Express|NVMe|Standard') { $o.disk_mode = 'ahci' }
else { $o.disk_mode = 'unknown' }
$p = Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Power' -ErrorAction SilentlyContinue
$o.fast_startup = ($p.HiberbootEnabled -eq 1)
$q = Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Power' -ErrorAction SilentlyContinue
$o.hibernation = ($q.HibernateEnabled -eq 1)
$f = Get-ItemProperty 'HKLM:\System\CurrentControlSet\Control' -Name PEFirmwareType -ErrorAction SilentlyContinue
$o.uefi = ($f.PEFirmwareType -eq 2)
$part = Get-Partition -DriveLetter C
$disk = Get-Disk -Number $part.DiskNumber
$o.unallocated_mb = [int64]($disk.LargestFreeExtent / 1MB)
try { $s = Get-PartitionSupportedSize -DriveLetter C -ErrorAction Stop; $o.smallest_mb = [int64]($s.SizeMin / 1MB) }
catch { $o.smallest_mb = [int64]($part.Size / 1MB) }
$o.current_mb = [int64]($part.Size / 1MB)
ConvertTo-Json -InputObject $o -Compress
"#;

fn read() -> Option<Snapshot> {
    let v = ps::json(READ_PC).ok()?;
    let num = |k: &str| v.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
    let flag = |k: &str| v.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
    Some(Snapshot {
        cpu64: flag("cpu64"),
        ram_mb: num("ram_mb"),
        free_gb: num("free_gb"),
        secure_boot: v.get("secure_boot").and_then(|x| x.as_bool()),
        bitlocker: match v.get("bitlocker").and_then(|x| x.as_str()) {
            Some("off") => BitLocker::Off,
            Some("suspended") => BitLocker::Suspended,
            _ => BitLocker::On,
        },
        disk_mode: match v.get("disk_mode").and_then(|x| x.as_str()) {
            Some("rst") => DiskMode::IntelRst,
            Some("ahci") => DiskMode::Ahci,
            _ => DiskMode::Unknown,
        },
        fast_startup: flag("fast_startup"),
        hibernation: flag("hibernation"),
        uefi: flag("uefi"),
        unallocated_mb: num("unallocated_mb"),
        smallest_mb: num("smallest_mb"),
        current_mb: num("current_mb"),
    })
}

pub struct Probe {
    snap: Mutex<Snapshot>,
}

impl Probe {
    pub fn new() -> Probe {
        Probe { snap: Mutex::new(read().unwrap_or_else(Snapshot::unknown)) }
    }

    /// Asks Windows again. A failed read keeps the safe "unknown" numbers.
    pub fn refresh(&self) {
        let s = read().unwrap_or_else(Snapshot::unknown);
        *self.snap.lock().unwrap() = s;
    }

    fn get(&self) -> Snapshot {
        self.snap.lock().unwrap().clone()
    }
}

impl WinProbe for Probe {
    fn cpu_is_64bit(&self) -> bool {
        self.get().cpu64
    }
    fn ram_mb(&self) -> u64 {
        self.get().ram_mb
    }
    fn free_gb(&self) -> u64 {
        self.get().free_gb
    }
    fn secure_boot(&self) -> Option<bool> {
        self.get().secure_boot
    }
    fn bitlocker(&self) -> BitLocker {
        self.get().bitlocker
    }
    fn disk_mode(&self) -> DiskMode {
        self.get().disk_mode
    }
    fn fast_startup(&self) -> bool {
        self.get().fast_startup
    }
    fn hibernation(&self) -> bool {
        self.get().hibernation
    }
    fn uefi(&self) -> bool {
        self.get().uefi
    }
    fn unallocated_mb(&self) -> u64 {
        self.get().unallocated_mb
    }
    fn shrink_range_mb(&self) -> (u64, u64) {
        let s = self.get();
        (s.smallest_mb, s.current_mb)
    }
}

/// Windows' own Storage Management commands on the system volume. The only
/// value ever passed on is a number of megabytes.
pub struct StorageShrinker {
    pub probe: Arc<Probe>,
}

const SUPPORTED_RANGE: &str = r#"
$part = Get-Partition -DriveLetter C
$s = Get-PartitionSupportedSize -DriveLetter C
ConvertTo-Json -InputObject ([ordered]@{ smallest = [int64]($s.SizeMin / 1MB); current = [int64]($part.Size / 1MB) }) -Compress
"#;

impl Shrinker for StorageShrinker {
    fn supported_range_mb(&self) -> Result<(u64, u64), ShrinkError> {
        let v = ps::json(SUPPORTED_RANGE).map_err(ShrinkError::Unsupported)?;
        let n = |k: &str| v.get(k).and_then(|x| x.as_u64());
        match (n("smallest"), n("current")) {
            (Some(a), Some(b)) => Ok((a, b)),
            _ => Err(ShrinkError::Unsupported("no range".into())),
        }
    }

    fn resize_system_volume_mb(&self, new_mb: u64) -> Result<(), ShrinkError> {
        // `new_mb` is a number: nothing else is put in the script.
        let script = format!("Resize-Partition -DriveLetter C -Size ({new_mb}MB)");
        let r = ps::run(&script).map(|_| ()).map_err(ShrinkError::Failed);
        // The probe must see the new free space straight away.
        self.probe.refresh();
        r
    }
}

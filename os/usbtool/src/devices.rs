//! Finding USB sticks. The Linux backend reads `lsblk -J -b` (fixed argv); the Windows
//! backend is in `windows.rs`.

use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbDevice {
    /// Device path (`/dev/sdb`, `\\.\PhysicalDrive2`).
    pub id: String,
    /// What the person types to confirm: the maker and model, or the path when unknown.
    pub name: String,
    pub size_bytes: u64,
    pub removable: bool,
    /// The computer is running from this disk (or it holds a mounted system folder).
    pub is_system: bool,
}

pub trait Devices {
    /// Every removable disk, including ones flagged `is_system` so the screen can say why they are refused.
    fn removable(&self) -> Vec<UsbDevice>;
}

/// The fixed argv of the one Linux query.
pub const LSBLK_ARGV: [&str; 5] = ["lsblk", "-J", "-b", "-o", LSBLK_COLUMNS];
pub const LSBLK_COLUMNS: &str = "NAME,PATH,SIZE,RM,HOTPLUG,TYPE,MODEL,VENDOR,TRAN,MOUNTPOINTS";

/// Mount points whose presence marks a disk as the computer's own.
const SYSTEM_MOUNTS: [&str; 8] = [
    "/",
    "/boot",
    "/boot/efi",
    "/efi",
    "/home",
    "/usr",
    "/var",
    "[SWAP]",
];

#[derive(Deserialize)]
struct Lsblk {
    blockdevices: Vec<Node>,
}

#[derive(Deserialize, Default)]
struct Node {
    path: Option<String>,
    name: Option<String>,
    size: Option<Flexible>,
    rm: Option<Flexible>,
    hotplug: Option<Flexible>,
    #[serde(rename = "type")]
    kind: Option<String>,
    model: Option<String>,
    vendor: Option<String>,
    tran: Option<String>,
    mountpoints: Option<Vec<Option<String>>>,
    #[serde(default)]
    children: Vec<Node>,
}

/// lsblk prints numbers and booleans as numbers, strings or booleans depending on version.
#[derive(Deserialize)]
#[serde(untagged)]
enum Flexible {
    N(u64),
    B(bool),
    S(String),
}

impl Flexible {
    fn num(&self) -> u64 {
        match self {
            Flexible::N(n) => *n,
            Flexible::B(b) => *b as u64,
            Flexible::S(s) => s.trim().parse().unwrap_or(0),
        }
    }
    fn truthy(&self) -> bool {
        match self {
            Flexible::S(s) => matches!(s.trim(), "1" | "true"),
            other => other.num() != 0,
        }
    }
}

fn holds_system(node: &Node) -> bool {
    let own = node
        .mountpoints
        .iter()
        .flatten()
        .flatten()
        .any(|m| SYSTEM_MOUNTS.contains(&m.as_str()));
    own || node.children.iter().any(holds_system)
}

/// Turns `lsblk -J -b` output into the removable whole disks. Anything that cannot be read
/// gives an empty list, never a guess.
pub fn parse_lsblk(json: &str) -> Vec<UsbDevice> {
    let Ok(parsed) = serde_json::from_str::<Lsblk>(json) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for n in &parsed.blockdevices {
        if n.kind.as_deref() != Some("disk") {
            continue;
        }
        let usb = n.tran.as_deref() == Some("usb");
        let rm = n.rm.as_ref().is_some_and(Flexible::truthy);
        // A flag alone (hotplug on an eSATA bay) is not enough; the bus must say USB or the disk itself says removable.
        if !(usb || rm) {
            continue;
        }
        let id = match (&n.path, &n.name) {
            (Some(p), _) => p.clone(),
            (None, Some(name)) => format!("/dev/{name}"),
            _ => continue,
        };
        let label = format!(
            "{} {}",
            n.vendor.as_deref().unwrap_or("").trim(),
            n.model.as_deref().unwrap_or("").trim()
        );
        let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
        let _ = n.hotplug.as_ref();
        out.push(UsbDevice {
            name: if label.is_empty() { id.clone() } else { label },
            id,
            size_bytes: n.size.as_ref().map(Flexible::num).unwrap_or(0),
            removable: true,
            is_system: holds_system(n),
        });
    }
    out
}

/// Linux backend. `run` returns `lsblk`'s output for the fixed argv.
pub struct LinuxDevices<F: Fn(&[&str]) -> Option<String>> {
    run: F,
}

impl<F: Fn(&[&str]) -> Option<String>> LinuxDevices<F> {
    pub fn new(run: F) -> Self {
        LinuxDevices { run }
    }
}

impl<F: Fn(&[&str]) -> Option<String>> Devices for LinuxDevices<F> {
    fn removable(&self) -> Vec<UsbDevice> {
        (self.run)(&LSBLK_ARGV)
            .map(|j| parse_lsblk(&j))
            .unwrap_or_default()
    }
}

/// Runs the fixed argv without a shell.
pub fn run_fixed(argv: &[&str]) -> Option<String> {
    let (prog, args) = argv.split_first()?;
    let out = std::process::Command::new(prog).args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The backend for the machine the tool runs on.
pub fn os_devices() -> Box<dyn Devices> {
    #[cfg(target_os = "linux")]
    {
        Box::new(LinuxDevices::new(run_fixed))
    }
    #[cfg(windows)]
    {
        Box::new(crate::windows::WindowsDevices)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        struct None_;
        impl Devices for None_ {
            fn removable(&self) -> Vec<UsbDevice> {
                Vec::new()
            }
        }
        Box::new(None_)
    }
}

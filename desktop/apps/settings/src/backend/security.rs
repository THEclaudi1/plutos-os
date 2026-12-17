//! Settings' Security page: three read-only rows (firewall, disk encryption,
//! Secure Boot), each with a plain explanation. There are no switches here
//! (ruling 17): the page only says how things stand, and says "unknown" or
//! "can't tell" when the computer doesn't.
//!
//! The parsing is `pikko_syscore::facts`'; this module only reads the fixed
//! files. Under test-hooks `PIKKO_SYSFS_ROOT` stands in for the system's
//! files: `<root>/firmware/efi/…` for `/sys/firmware/efi/…`,
//! `<root>/block/…` for `/sys/block/…`, `<root>/mountinfo` for
//! `/proc/self/mountinfo` and `<root>/ufw.conf` for `/etc/ufw/ufw.conf`.

use std::io::Read;
use std::path::{Path, PathBuf};

use pikko_app_bridge::{SecurityInfoReply, SecurityRow};
use pikko_syscore::facts::{DmNode, Tri, firewall_enabled, root_encryption, secure_boot};
use serde_json::Value;

const FAILED: &str = "I couldn't read that.";
/// The most of any one file that is read.
const MAX_FILE: u64 = 1024 * 1024;
/// The most device-mapper nodes looked at.
const MAX_NODES: usize = 256;

const SECURE_BOOT_VAR: &str = "SecureBoot-8be4df61-93ca-11d2-aa0d-00a0c93ec93b";

pub const FIREWALL: &str = "Firewall";
pub const ENCRYPTION: &str = "Disk encryption";
pub const SECURE_BOOT: &str = "Secure Boot";

const FIREWALL_WHY: &str = "A firewall blocks other computers on the network from reaching your computer unless you asked for it.";
const ENCRYPTION_WHY: &str = "With disk encryption on, anyone who takes your computer can't read your files without your password.";
const SECURE_BOOT_WHY: &str =
    "Secure Boot checks that what starts your computer hasn't been changed by something else.";

pub struct Security {
    ufw_conf: PathBuf,
    mountinfo: PathBuf,
    efi_dir: PathBuf,
    block_dir: PathBuf,
}

fn read_bytes(p: &Path) -> Option<Vec<u8>> {
    let mut v = Vec::new();
    std::fs::File::open(p)
        .and_then(|f| f.take(MAX_FILE).read_to_end(&mut v))
        .ok()
        .map(|_| v)
}

fn read_text(p: &Path) -> Option<String> {
    read_bytes(p).map(|b| String::from_utf8_lossy(&b).into_owned())
}

impl Security {
    pub fn production() -> Security {
        #[cfg(feature = "test-hooks")]
        if let Some(root) = std::env::var_os("PIKKO_SYSFS_ROOT").filter(|r| !r.is_empty()) {
            return Security::at_root(Path::new(&root));
        }
        Security {
            ufw_conf: "/etc/ufw/ufw.conf".into(),
            mountinfo: "/proc/self/mountinfo".into(),
            efi_dir: "/sys/firmware/efi".into(),
            block_dir: "/sys/block".into(),
        }
    }

    /// A fixture root laid out as the module's note says.
    pub fn at_root(root: &Path) -> Security {
        Security {
            ufw_conf: root.join("ufw.conf"),
            mountinfo: root.join("mountinfo"),
            efi_dir: root.join("firmware/efi"),
            block_dir: root.join("block"),
        }
    }

    fn dm_nodes(&self) -> Vec<DmNode> {
        let Ok(rd) = std::fs::read_dir(&self.block_dir) else {
            return Vec::new();
        };
        let dirs: Vec<PathBuf> = rd
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("dm-"))
            .map(|e| e.path())
            .take(MAX_NODES)
            .collect();
        let name_of = |dir: &Path| read_text(&dir.join("dm/name")).map(|s| s.trim().to_owned());
        dirs.iter()
            .filter_map(|dir| {
                let name = name_of(dir)?;
                let uuid = read_text(&dir.join("dm/uuid"))
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                let slaves = std::fs::read_dir(dir.join("slaves"))
                    .map(|rd| {
                        rd.flatten()
                            .map(|e| {
                                let n = e.file_name().to_string_lossy().into_owned();
                                // A device-mapper slave is named dm-N; the
                                // nodes are named by their mapper name.
                                if n.starts_with("dm-") {
                                    name_of(&self.block_dir.join(&n)).unwrap_or(n)
                                } else {
                                    n
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                Some(DmNode { name, uuid, slaves })
            })
            .collect()
    }

    pub fn firewall(&self) -> &'static str {
        match read_text(&self.ufw_conf)
            .as_deref()
            .and_then(firewall_enabled)
        {
            Some(true) => "on",
            Some(false) => "off",
            None => "unknown",
        }
    }

    pub fn encryption(&self) -> &'static str {
        let Some(mountinfo) = read_text(&self.mountinfo) else {
            return "can't tell";
        };
        match root_encryption(&mountinfo, &self.dm_nodes()) {
            Tri::Yes => "on",
            Tri::No => "off",
            Tri::Unknown => "can't tell",
        }
    }

    pub fn secure_boot(&self) -> &'static str {
        // A computer that did not start through EFI has no Secure Boot.
        if !self.efi_dir.exists() {
            return "not supported";
        }
        let var = self.efi_dir.join("efivars").join(SECURE_BOOT_VAR);
        match read_bytes(&var).as_deref().and_then(secure_boot) {
            Some(true) => "on",
            Some(false) => "off",
            None => "can't tell",
        }
    }

    pub fn rows(&self) -> Vec<SecurityRow> {
        let row = |name: &str, state: &str, why: &str| SecurityRow {
            name: name.to_owned(),
            state: state.to_owned(),
            explanation: why.to_owned(),
        };
        vec![
            row(FIREWALL, self.firewall(), FIREWALL_WHY),
            row(ENCRYPTION, self.encryption(), ENCRYPTION_WHY),
            row(SECURE_BOOT, self.secure_boot(), SECURE_BOOT_WHY),
        ]
    }

    /// `SecurityInfo`.
    pub fn info(&self) -> Result<Value, String> {
        serde_json::to_value(SecurityInfoReply { rows: self.rows() }).map_err(|_| FAILED.to_owned())
    }
}

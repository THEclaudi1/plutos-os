//! System facts for Settings > About and Privacy, parsed from file contents the caller read.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tri {
    Yes,
    No,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DmNode {
    pub name: String,
    pub uuid: String,
    pub slaves: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hardware {
    pub cpu: String,
    pub memory: String,
    pub model: Option<String>,
}

/// An EFI variable: 4 attribute bytes, then the value byte.
pub fn secure_boot(efivar: &[u8]) -> Option<bool> {
    efivar.get(4).map(|b| *b == 1)
}

pub fn firewall_enabled(ufw_conf: &str) -> Option<bool> {
    ufw_conf
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .find_map(|l| l.strip_prefix("ENABLED="))
        .map(|v| v.trim().trim_matches('"').eq_ignore_ascii_case("yes"))
}

/// The mount source of `/` from /proc/self/mountinfo.
fn root_source(mountinfo: &str) -> Option<&str> {
    mountinfo.lines().find_map(|line| {
        let (pre, post) = line.split_once(" - ")?;
        let mut f = pre.split_whitespace();
        if f.nth(4)? != "/" {
            return None;
        }
        post.split_whitespace().nth(1)
    })
}

fn node_encrypted(name: &str, nodes: &[DmNode], depth: u8) -> Tri {
    if depth > 16 {
        return Tri::Unknown;
    }
    let Some(n) = nodes.iter().find(|n| n.name == name) else {
        // A leaf that is not a device-mapper node (a partition) is plain.
        return Tri::No;
    };
    if n.uuid.starts_with("CRYPT-") {
        return Tri::Yes;
    }
    let mut result = Tri::No;
    for s in &n.slaves {
        match node_encrypted(s, nodes, depth + 1) {
            Tri::Yes => return Tri::Yes,
            Tri::Unknown => result = Tri::Unknown,
            Tri::No => {}
        }
    }
    result
}

pub fn root_encryption(mountinfo: &str, nodes: &[DmNode]) -> Tri {
    let Some(src) = root_source(mountinfo) else {
        return Tri::Unknown;
    };
    let Some(name) = src
        .strip_prefix("/dev/mapper/")
        .or_else(|| src.strip_prefix("/dev/dm-"))
        .filter(|n| !n.is_empty())
    else {
        return Tri::No;
    };
    if !nodes.iter().any(|n| n.name == name) {
        return Tri::Unknown;
    }
    node_encrypted(name, nodes, 0)
}

fn os_value<'a>(os_release: &'a str, key: &str) -> Option<&'a str> {
    os_release.lines().find_map(|l| {
        let v = l.strip_prefix(key)?.strip_prefix('=')?;
        Some(v.trim().trim_matches('"').trim_matches('\''))
    })
}

pub fn about_title(os_release: &str, pikko_label: &str) -> String {
    match (
        os_value(os_release, "ID"),
        os_value(os_release, "VERSION_ID"),
    ) {
        (Some("ubuntu"), Some(v)) => format!("Plutos OS {pikko_label} on Ubuntu {v} LTS"),
        _ => format!("Plutos OS {pikko_label}"),
    }
}

pub fn hardware(cpuinfo: &str, meminfo: &str, product: Option<&str>) -> Hardware {
    let cpu = cpuinfo
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            (k.trim() == "model name").then(|| v.trim().to_string())
        })
        .unwrap_or_default();
    let kb: f64 = meminfo
        .lines()
        .find_map(|l| l.strip_prefix("MemTotal:"))
        .and_then(|v| v.split_whitespace().next())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.0);
    let model = product
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty());
    Hardware {
        cpu,
        memory: format!("{:.1} GB", kb / 1_048_576.0),
        model,
    }
}

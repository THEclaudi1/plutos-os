//! Read-only checks before anything is written (plan Task 24).
//!
//! Every program here is started through [`ReadOnly`], which refuses (panics on)
//! anything that is not on a short list of probes. The list is deliberately
//! exact, not a deny-list: an unknown program, or a known one with an
//! unexpected form, is a bug in the installer and must never run.
//!
//! The two NTFS probes allowed are the ones spike D measured (see
//! `os/spikes/d-ntfs-shrink/RESULT.md`):
//! - `ntfsresize --no-action --size N DEV`, WITHOUT `-f`: the only detector of a
//!   volume marked for a Windows check (exit 1, "scheduled for check");
//! - `ntfs-3g.probe --readwrite DEV`: exit 14 means hibernated, 18 means the
//!   volume cannot be opened.
//!
//! `ntfsfix -n` is not a detector and is never run. The installer never
//! resizes NTFS: every other `ntfsresize` form panics.

use crate::plan::{DiskFacts, Encrypted, FreeExtent, PartFacts, PartKind, Table};
use crate::refusal::Refusal;
use pikko_os_core::{PowerFacts, Runner, power_ok};
use serde_json::Value;
use std::io;
use std::path::Path;
use std::process::Output;

const MIB: u64 = 1024 * 1024;

/// Is this exact argv one of the read-only forms the installer may start?
pub fn is_read_only(argv: &[&str]) -> bool {
    let Some((prog, args)) = argv.split_first() else {
        return false;
    };
    let name = prog.rsplit('/').next().unwrap_or(prog);
    let plain = |s: &&str| !s.starts_with('-');
    match name {
        "smartctl" => matches!(args, ["-H", "-j", d] if plain(d)),
        "lsblk" | "lspci" => args.iter().all(|a| !a.is_empty()),
        "blkid" => {
            // -g garbage-collects the cache file; everything else only reads.
            !args.is_empty()
                && !args
                    .iter()
                    .any(|a| *a == "-g" || a.starts_with("--garbage"))
        }
        "sfdisk" => {
            let reads = args
                .iter()
                .any(|a| matches!(*a, "-J" | "--json" | "-d" | "--dump" | "-F" | "--list-free"));
            let writes = args.iter().any(|a| {
                matches!(
                    *a,
                    "--force" | "-f" | "-w" | "--wipe" | "-N" | "--part-label"
                ) || a.starts_with("--append")
                    || *a == "-a"
                    || *a == "--delete"
                    || *a == "--activate"
            });
            reads && !writes
        }
        "ntfsresize" => matches!(args, ["--no-action", "--size", n, d] if plain(n) && plain(d)),
        "ntfs-3g.probe" => matches!(args, ["--readwrite", d] if plain(d)),
        "head" => matches!(args, ["-c", n, d] if n.chars().all(|c| c.is_ascii_digit()) && plain(d)),
        _ => false,
    }
}

/// A [`Runner`] that panics before starting anything that is not read-only.
pub struct ReadOnly<'a> {
    inner: &'a dyn Runner,
}

impl<'a> ReadOnly<'a> {
    pub fn new(inner: &'a dyn Runner) -> Self {
        ReadOnly { inner }
    }
}

impl Runner for ReadOnly<'_> {
    fn run(&self, argv: &[&str]) -> io::Result<Output> {
        assert!(
            is_read_only(argv),
            "ReadOnly: refusing to start {argv:?}; the installer's checks only read"
        );
        self.inner.run(argv)
    }
}

pub struct CheckContext {
    pub power: PowerFacts,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckReport {
    pub refusals: Vec<Refusal>,
    pub notes: Vec<String>,
}

/// A bare name is a node under /dev; an absolute path (an image file in tests)
/// is used as is.
fn dev(node: &str) -> String {
    if node.starts_with('/') {
        node.to_string()
    } else {
        format!("/dev/{node}")
    }
}

fn text(o: &Output) -> String {
    let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&o.stderr));
    s
}

fn kv(out: &str, key: &str) -> Option<String> {
    out.lines().find_map(|l| {
        l.strip_prefix(key)?
            .strip_prefix('=')
            .map(|v| v.trim().to_string())
    })
}

// ---------------------------------------------------------------- probe_disks

const GPT_ESP: &str = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";
const GPT_MS_RECOVERY: &str = "DE94BBA4-06D1-4D40-A16A-BFD50179D6AC";

fn json_of(o: &Output) -> Option<Value> {
    serde_json::from_slice(&o.stdout).ok()
}

fn as_u64(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

fn as_bool(v: &Value) -> bool {
    v.as_bool()
        .unwrap_or_else(|| matches!(v.as_str(), Some("1" | "true")))
}

/// Start rounded up and end rounded down to whole MiB: never claim space that
/// is not entirely free.
fn extent_mb(start_b: u64, len_b: u64) -> Option<FreeExtent> {
    let s = start_b.div_ceil(MIB);
    let e = (start_b + len_b) / MIB;
    (e > s).then_some(FreeExtent {
        start_mb: s,
        size_mb: e - s,
    })
}

fn parse_free(out: &str, sector: u64) -> Vec<FreeExtent> {
    out.lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let start: u64 = f.next()?.parse().ok()?;
            let _end: u64 = f.next()?.parse().ok()?;
            let sectors: u64 = f.next()?.parse().ok()?;
            extent_mb(start * sector, sectors * sector)
        })
        .collect()
}

fn part_facts(r: &dyn Runner, p: &Value, sector: u64, gpt: bool) -> Option<PartFacts> {
    let node_path = p["node"].as_str()?;
    let node = node_path.rsplit('/').next()?.to_string();
    let start = as_u64(&p["start"])? * sector;
    let size = as_u64(&p["size"])? * sector;
    let ty = p["type"].as_str().unwrap_or("").to_ascii_uppercase();
    let blk = r
        .run(&["blkid", "-p", "-o", "export", &dev(&node)])
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let fs = kv(&blk, "TYPE").unwrap_or_default();
    let mut encrypted = Encrypted::No;
    let kind = if (gpt && ty == GPT_ESP) || (!gpt && ty == "EF") {
        PartKind::Esp
    } else if gpt && ty == GPT_MS_RECOVERY || (!gpt && ty == "27") {
        PartKind::WindowsRecovery
    } else if fs.eq_ignore_ascii_case("BitLocker") {
        encrypted = Encrypted::BitLocker;
        PartKind::WindowsNtfs {
            used_mb: size / MIB,
        }
    } else if fs.eq_ignore_ascii_case("crypto_LUKS") {
        encrypted = Encrypted::Luks;
        PartKind::Other
    } else if fs == "ntfs" {
        // Not measured here (that would need a resize probe): the whole size is
        // the safe upper bound. The planner never resizes, so it only informs.
        PartKind::WindowsNtfs {
            used_mb: size / MIB,
        }
    } else if matches!(fs.as_str(), "ext4" | "ext3" | "ext2" | "btrfs" | "xfs") {
        PartKind::Linux { fs }
    } else {
        PartKind::Other
    };
    Some(PartFacts {
        node,
        start_mb: start.div_ceil(MIB),
        size_mb: size / MIB,
        kind,
        encrypted,
    })
}

/// The facts of one disk: `sfdisk -J`, `sfdisk -F` and `blkid -p` per partition.
/// `id` is a node name under /dev, or an absolute path (a loop device in tests).
/// Read-only.
pub fn probe_disk(
    r: &dyn Runner,
    id: &str,
    name: &str,
    size_mb: u64,
    removable: bool,
) -> DiskFacts {
    let r = ReadOnly::new(r);
    let path = dev(id);
    let mut table = Table::None;
    let mut partitions = Vec::new();
    let mut sector = 512;
    if let Ok(o) = r.run(&["sfdisk", "-J", &path])
        && let Some(j) = json_of(&o)
    {
        let pt = &j["partitiontable"];
        table = match pt["label"].as_str() {
            Some("gpt") => Table::Gpt,
            Some("dos") => Table::Mbr,
            _ => Table::None,
        };
        sector = as_u64(&pt["sectorsize"]).unwrap_or(512);
        let gpt = table == Table::Gpt;
        for p in pt["partitions"].as_array().into_iter().flatten() {
            if let Some(pf) = part_facts(&r, p, sector, gpt) {
                partitions.push(pf);
            }
        }
    }
    let free = match r.run(&["sfdisk", "-F", &path]) {
        Ok(o) => parse_free(&String::from_utf8_lossy(&o.stdout), sector),
        Err(_) => vec![],
    };
    DiskFacts {
        id: id.to_string(),
        name: name.to_string(),
        size_mb,
        table,
        partitions,
        free,
        removable,
        uefi_boot: Path::new("/sys/firmware/efi").exists(),
    }
}

/// Reads every whole disk: `lsblk -J -b`, `blkid -p` per partition, `sfdisk -J`
/// and `sfdisk -F`. Read-only.
pub fn probe_disks(r: &dyn Runner) -> io::Result<Vec<DiskFacts>> {
    let r = ReadOnly::new(r);
    let lsblk = r.run(&["lsblk", "-J", "-b", "-o", "NAME,SIZE,TYPE,RM,MODEL"])?;
    let v = json_of(&lsblk)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "lsblk gave no JSON"))?;
    let mut out = Vec::new();
    for b in v["blockdevices"].as_array().into_iter().flatten() {
        if b["type"].as_str() != Some("disk") {
            continue;
        }
        let Some(id) = b["name"].as_str() else {
            continue;
        };
        let size = as_u64(&b["size"]).unwrap_or(0);
        // The name the person types to confirm a Replace: model and size, so two drives of the
        // same model but another size are told apart (the picker also shows the serial).
        let model = b["model"].as_str().unwrap_or(id).trim();
        let name = format!("{model} {} GB", size / (1024 * MIB));
        out.push(probe_disk(&r, id, &name, size / MIB, as_bool(&b["rm"])));
    }
    Ok(out)
}

/// Model and serial of every whole disk by name (`lsblk -d`), for the drive picker. Read-only;
/// empty when lsblk cannot answer.
pub fn disk_labels(r: &dyn Runner) -> std::collections::HashMap<String, (String, String)> {
    let r = ReadOnly::new(r);
    let mut out = std::collections::HashMap::new();
    let Ok(o) = r.run(&["lsblk", "-J", "-d", "-o", "NAME,TYPE,MODEL,SERIAL"]) else {
        return out;
    };
    let Some(v) = json_of(&o) else { return out };
    for b in v["blockdevices"].as_array().into_iter().flatten() {
        if let Some(n) = b["name"].as_str() {
            let g = |k: &str| b[k].as_str().unwrap_or("").trim().to_string();
            out.insert(n.to_string(), (g("model"), g("serial")));
        }
    }
    out
}

// --------------------------------------------------------------------- checks

fn push(v: &mut Vec<Refusal>, x: Refusal) {
    if !v.contains(&x) {
        v.push(x);
    }
}

fn smart_failing(r: &dyn Runner, d: &DiskFacts, notes: &mut Vec<String>) -> bool {
    match r.run(&["smartctl", "-H", "-j", &dev(&d.id)]) {
        Ok(o) => {
            // Only smartctl's own JSON counts: a shell-style "127" exit with no
            // output (tool missing) must never read as a failing drive.
            if let Some(j) = json_of(&o) {
                if let Some(p) = j["smart_status"]["passed"].as_bool() {
                    return !p;
                }
                // smartctl's exit bit 3 (8) is "disk failing".
                if j["smartctl"]["exit_status"]
                    .as_u64()
                    .is_some_and(|c| c & 8 != 0)
                {
                    return true;
                }
            }
            notes.push(format!("{}: no SMART health answer", d.id));
            false
        }
        Err(_) => {
            notes.push(format!("{}: smartctl is not available", d.id));
            false
        }
    }
}

fn has_rst(r: &dyn Runner, notes: &mut Vec<String>) -> bool {
    match r.run(&["lspci", "-nn"]) {
        Ok(o) => String::from_utf8_lossy(&o.stdout)
            .lines()
            .any(|l| l.contains("[0104]") && l.contains("[8086:")),
        Err(_) => {
            notes.push("lspci is not available, so Intel RST was not checked".into());
            false
        }
    }
}

fn bitlocker(r: &dyn Runner, node: &str) -> bool {
    let path = dev(node);
    if let Ok(o) = r.run(&["blkid", "-p", "-o", "export", &path])
        && kv(&String::from_utf8_lossy(&o.stdout), "TYPE")
            .is_some_and(|t| t.eq_ignore_ascii_case("BitLocker"))
    {
        return true;
    }
    // OEM id at bytes 3..11 of the boot sector.
    matches!(r.run(&["head", "-c", "512", &path]), Ok(o) if o.stdout.get(3..11) == Some(b"-FVE-FS-".as_slice()))
}

/// Runs every check in its fixed order and says everything that is wrong, in
/// the order it was found. `BiosBoot` is always first; a failing drive stops
/// the run before any other probe. Nothing here writes.
pub fn checks(d: &DiskFacts, r: &dyn Runner, ctx: &CheckContext) -> CheckReport {
    let r = ReadOnly::new(r);
    let mut rep = CheckReport::default();
    if !d.uefi_boot {
        push(&mut rep.refusals, Refusal::BiosBoot);
    }
    if !power_ok(&ctx.power) {
        push(
            &mut rep.refusals,
            Refusal::NeedPower {
                percent: ctx.power.battery_percent,
            },
        );
    }
    // The installer's arithmetic (MiB gaps, sfdisk sectors) assumes 512-byte sectors; say so
    // now instead of failing in the middle of the install.
    if let Ok(o) = r.run(&["lsblk", "-d", "-n", "-o", "LOG-SEC", &dev(&d.id)])
        && let Ok(n) = String::from_utf8_lossy(&o.stdout).trim().parse::<u64>()
        && n != 512
    {
        push(
            &mut rep.refusals,
            Refusal::UnsupportedLayout(format!(
                "this drive uses {n}-byte sectors; only drives with 512-byte sectors can be \
                 installed on"
            )),
        );
        return rep;
    }
    if smart_failing(&r, d, &mut rep.notes) {
        push(&mut rep.refusals, Refusal::DiskErrors);
        return rep;
    }
    if has_rst(&r, &mut rep.notes) {
        push(&mut rep.refusals, Refusal::IntelRst);
    }
    for p in &d.partitions {
        if !matches!(p.kind, PartKind::WindowsNtfs { .. } | PartKind::Other) {
            continue;
        }
        if p.encrypted == Encrypted::BitLocker || bitlocker(&r, &p.node) {
            push(&mut rep.refusals, Refusal::BitLocker);
            continue; // a locked volume cannot be probed
        }
        if !matches!(p.kind, PartKind::WindowsNtfs { .. }) {
            continue;
        }
        let path = dev(&p.node);
        // Hibernation: ntfs-3g.probe --readwrite exits 14. 18 = cannot be opened.
        match r.run(&["ntfs-3g.probe", "--readwrite", &path]) {
            Ok(o) => match o.status.code() {
                Some(14) => push(&mut rep.refusals, Refusal::WindowsHibernated),
                Some(18) => push(&mut rep.refusals, Refusal::WindowsMarkedForCheck),
                _ => {}
            },
            Err(_) => rep
                .notes
                .push(format!("{}: ntfs-3g.probe is not available", p.node)),
        }
        // Marked for check: the dry run WITHOUT -f refuses with this wording.
        let size = format!("{}M", p.size_mb.max(1));
        if let Ok(o) = r.run(&["ntfsresize", "--no-action", "--size", &size, &path])
            && o.status.code() != Some(0)
            && text(&o).contains("scheduled for check")
        {
            push(&mut rep.refusals, Refusal::WindowsMarkedForCheck);
        }
    }
    rep
}

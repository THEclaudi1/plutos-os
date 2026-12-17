//! The stdin document of `stage`, and the pure choices behind `check` and
//! `stage`: which disk, which mode, does a request match the journal.

use crate::journal::{Answers, InstallJournal};
use crate::plan::{DiskFacts, FreeExtent, MIN_LINUX_MB, Mode, PartFacts, PartKind, plan};
use crate::refusal::Refusal;
use crate::secrets::{SecretKind, Secrets};
use serde::Deserialize;
use serde_json::{Value, json};
use zeroize::Zeroize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModeName {
    Beside,
    Replace,
    Advanced,
}

/// The request without its secrets: safe to keep, compare and print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub mode: ModeName,
    /// Install beside: the whole size for Pikko, boot included, in MiB.
    pub linux_mb: u64,
    pub disk_id: String,
    /// Replace: the drive's name exactly as typed.
    pub typed_name: String,
    pub answers: Answers,
}

/// What pikko-job sends: `payload_for` in os/calamares/modules/pikko-job/main.py.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Doc {
    mode: ModeName,
    linux_mb: u64,
    disk_id: String,
    typed_name: String,
    answers: Answers,
    secrets: SecretsDoc,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SecretsDoc {
    #[serde(default)]
    account_password: Option<String>,
    #[serde(default)]
    luks_passphrase: Option<String>,
}

/// The stdin document could not be used. The words never quote the input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BadRequest(pub String);

impl std::fmt::Display for BadRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Reads the document and wipes `buf` (all zero bytes, same length), whether
/// it was good or not. Secrets go straight into [`Secrets`], which wipes them
/// when dropped; nothing else keeps them.
pub fn parse_payload(buf: &mut [u8]) -> Result<(Request, Secrets), BadRequest> {
    let parsed = serde_json::from_slice::<Doc>(buf);
    buf.zeroize();
    // serde's own message can quote a value (a secret in the wrong place):
    // only its position is kept.
    let doc = parsed.map_err(|e| {
        BadRequest(format!(
            "The install request on stdin could not be read (line {}, column {}). Nothing \
             was changed.",
            e.line(),
            e.column()
        ))
    })?;
    let mut secrets = Secrets::default();
    let SecretsDoc {
        account_password,
        luks_passphrase,
    } = doc.secrets;
    if let Some(p) = account_password {
        secrets.set(SecretKind::AccountPassword, p);
    }
    if let Some(p) = luks_passphrase {
        secrets.set(SecretKind::LuksPassphrase, p);
    }
    Ok((
        Request {
            mode: doc.mode,
            linux_mb: doc.linux_mb,
            disk_id: doc.disk_id,
            typed_name: doc.typed_name,
            answers: doc.answers,
        },
        secrets,
    ))
}

fn windows_node(d: &DiskFacts) -> Option<&str> {
    d.partitions
        .iter()
        .find(|p| matches!(p.kind, PartKind::WindowsNtfs { .. }))
        .map(|p| p.node.as_str())
}

/// The library's [`Mode`] for a request on this disk. Beside uses the disk's
/// Windows partition, the same one prep.py shows (the first).
pub fn mode_for(req: &Request, d: &DiskFacts) -> Result<Mode, Refusal> {
    Ok(match req.mode {
        ModeName::Beside => Mode::Beside {
            windows_node: windows_node(d)
                .ok_or_else(|| Refusal::UnsupportedLayout("Windows was not found".into()))?
                .to_string(),
            linux_mb: req.linux_mb,
        },
        ModeName::Replace => Mode::Replace {
            disk_id: req.disk_id.clone(),
            typed_name: req.typed_name.clone(),
        },
        ModeName::Advanced => Mode::Advanced,
    })
}

/// May this request carry on the install in `j`? Same disk and same kind of
/// install; Replace also needs the same typed name. The journal's own plan
/// wins on everything else (Beside's size is already on the disk; R13).
pub fn payload_matches(j: &InstallJournal, req: &Request) -> bool {
    payload_matches_on(j, req, j.original.disk_id == req.disk_id)
}

/// [`payload_matches`] when the disk's identity was proven another way
/// (`same_disk`): the journal was found on this disk's own start-up partition,
/// although the kernel now calls the disk by another name (sda and sdb swap
/// when a stick is in).
pub fn payload_matches_on(j: &InstallJournal, req: &Request, same_disk: bool) -> bool {
    same_disk
        && match (&j.mode, req.mode) {
            (Mode::Beside { .. }, ModeName::Beside) => true,
            (Mode::Replace { typed_name, .. }, ModeName::Replace) => *typed_name == req.typed_name,
            (Mode::Advanced, ModeName::Advanced) => true,
            _ => false,
        }
}

/// The disk the install would use: never removable, never the live medium; a
/// disk with Windows first, then the largest (the first of equals).
pub fn choose_disk<'a>(disks: &'a [DiskFacts], medium: Option<&str>) -> Option<&'a DiskFacts> {
    let is_medium =
        |d: &DiskFacts| medium.is_some_and(|m| d.id == m || d.id.rsplit('/').next() == Some(m));
    disks
        .iter()
        .filter(|d| !d.removable && !is_medium(d))
        .rev()
        .max_by_key(|d| (windows_node(d).is_some(), d.size_mb))
}

/// What the planner says about Install beside on this disk: only the two
/// refusals the choices screen shows softly (`NotEnoughSpace`, `NoUefiWindows`).
pub fn planner_refusals(d: &DiskFacts) -> Vec<Refusal> {
    let Some(win) = windows_node(d) else {
        return vec![];
    };
    if !d.uefi_boot {
        return vec![];
    }
    let mode = Mode::Beside {
        windows_node: win.to_string(),
        linux_mb: MIN_LINUX_MB,
    };
    match plan(&mode, d) {
        Err(r @ (Refusal::NotEnoughSpace { .. } | Refusal::NoUefiWindows)) => vec![r],
        _ => vec![],
    }
}

/// The `check --json` object (prep.py reads it).
pub fn check_json(
    disk: Option<&DiskFacts>,
    refusals: &[Refusal],
    notes: &[String],
    resume: Option<&InstallJournal>,
) -> Value {
    json!({
        "refusals": refusals,
        "disk": disk,
        "resume": resume.map(|j| json!({"done": j.done, "answers": j.answers})),
        "notes": notes,
    })
}

/// A partition node of disk `from` under the disk's other name `to`
/// (`sdb1` -> `sda1`, `nvme1n1p2` -> `nvme0n1p2`). Another disk's node is
/// returned as it is.
pub fn rename_node(node: &str, from: &str, to: &str) -> String {
    match node.strip_prefix(from) {
        Some(rest)
            if rest.is_empty()
                || rest.chars().all(|c| c.is_ascii_digit())
                || (rest.starts_with('p') && rest[1..].chars().all(|c| c.is_ascii_digit())) =>
        {
            format!("{to}{rest}")
        }
        _ => node.to_string(),
    }
}

/// The facts of disk `d` as they read under its old name `id`.
pub fn as_named(d: &DiskFacts, id: &str) -> DiskFacts {
    let mut n = d.clone();
    for p in &mut n.partitions {
        p.node = rename_node(&p.node, &d.id, id);
    }
    n.id = id.to_string();
    n
}

/// (start, size) in whole MiB of each partition of an `sfdisk -d` dump, the
/// way the disk facts round them (start up, size down; 512-byte sectors).
fn dump_rows(dump: &str) -> Vec<(u64, u64)> {
    dump.lines()
        .filter(|l| l.starts_with('/'))
        .filter_map(|l| l.split_once(" : ").map(|(_, rest)| rest))
        .filter_map(|rest| {
            let field = |key: &str| {
                rest.split(',')
                    .find_map(|kv| kv.trim().strip_prefix(key))
                    .and_then(|v| v.trim().strip_prefix('='))
                    .and_then(|v| v.trim().parse::<u64>().ok())
            };
            Some((field("start")?.div_ceil(2048), field("size")? / 2048))
        })
        .collect()
}

/// Partitions on the disk now that an earlier, unfinished attempt made. Only
/// a partition that is NOT in the table the attempt saved first (same start
/// and size) can be one, and then only if it carries Pikko's own name
/// (`pikko_named`, from the table's partition names) or lies in the free space
/// the attempt was planned into (`region`) and is not a Windows or start-up
/// kind. Anything else (a recovery partition a Windows update added, say) is
/// not the attempt's. Replace rewrote the whole table once `CreatePartitions`
/// started, so then every entry not in the saved table counts; Advanced makes
/// no partition of its own (Calamares's tool did, at the person's word).
/// Setting the attempt aside is safe only when this is empty (R13 is not
/// bent: nothing is resumed).
pub fn old_attempt_leftovers(
    j: &InstallJournal,
    now: &DiskFacts,
    region: Option<FreeExtent>,
    pikko_named: &[String],
) -> Vec<String> {
    let saved = dump_rows(&j.original.ptable_dump);
    let absent = |p: &PartFacts| !saved.contains(&(p.start_mb, p.size_mb));
    let named = |p: &PartFacts| pikko_named.contains(&p.node);
    let in_region = |p: &PartFacts| {
        region.is_some_and(|r| {
            p.start_mb < r.start_mb + r.size_mb && r.start_mb < p.start_mb + p.size_mb.max(1)
        }) && !matches!(
            p.kind,
            PartKind::WindowsNtfs { .. } | PartKind::WindowsRecovery | PartKind::Esp
        )
    };
    let wiped = matches!(j.mode, Mode::Replace { .. })
        && crate::stages::stage_started(j, crate::stages::StageId::CreatePartitions);
    now.partitions
        .iter()
        .filter(|p| match j.mode {
            Mode::Advanced => false,
            _ if wiped => absent(p),
            _ => absent(p) && (named(p) || in_region(p)),
        })
        .map(|p| p.node.clone())
        .collect()
}

/// May the journal move onto the ESP at `esp_source` (a /dev path, as
/// `findmnt` prints it)? Only when it is one of the request's own disk's ESPs:
/// the installer writes only to the disk the plan chose.
pub fn journal_may_move_to(d: &DiskFacts, esp_source: &str) -> bool {
    esp_source.starts_with("/dev/")
        && d.partitions
            .iter()
            .any(|p| p.kind == PartKind::Esp && esp_source == format!("/dev/{}", p.node))
}

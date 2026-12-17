//! What the commands do on the computer. Every program is started with a fixed
//! argv through a [`Runner`]; the read-only parts go through [`ReadOnly`].
//!
//! Where the journal lives (R2): on the ESP of the disk being installed to,
//! mounted at `/run/pikko-install/esp`. Install beside reuses Windows' ESP from
//! the first stage. Replace has no ESP until `Format` made one, and Advanced
//! has none of ours until `MountTarget`; until then the journal is kept in
//! `/run/pikko-install/journal.json` and is moved onto the ESP as soon as there
//! is one. Next to the journal: `ptable.dump` (Task 26) and [`SIDE_FILE`], the
//! disk facts the plan was made from and the target folder (no secrets).

use super::args::{Command, code_for, exit, parse_args, stage_before, stages_for, target_allowed};
use super::payload::{
    ModeName, Request, as_named, check_json, choose_disk, journal_may_move_to, mode_for,
    old_attempt_leftovers, parse_payload, payload_matches_on, planner_refusals, rename_node,
};
use crate::boot::{Bootloader, verify_boot};
use crate::checks::{CheckContext, ReadOnly, checks, disk_labels, probe_disk, probe_disks};
use crate::disk::{CreatePartitions, DiskSetup, Format, MountTarget, PTABLE_DUMP, SavePtable};
use crate::guard::{
    Guard, Inhibit, LOG_FILE, MediumWatch, PowerWatch, RollbackOutcome, StickPolicy,
    copy_squashfs_to_ram, failure_report_at, medium_disks_in, medium_node_in, mem_available_mb,
    stick_policy,
};
use crate::journal::{ESP_JOURNAL, InstallJournal, OriginalFacts};
use crate::plan::{DiskFacts, Mode, PartKind, plan};
use crate::refusal::Refusal;
use crate::secrets::{SecretKind, Secrets};
use crate::stages::{
    Ctx, Engine, PauseReason, Resume, Stage, StageError, StageId, resume_verdict, stage_started,
};
use crate::system::{Configure, CopySystem};
use pikko_os_core::{Runner, SystemRunner, power_facts_from};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// Next to the journal: the facts the plan was made from, and the target.
pub const SIDE_FILE: &str = "install-facts.json";
/// The largest stdin document accepted.
const MAX_STDIN: u64 = 1 << 20;
const MIB: u64 = 1024 * 1024;

/// Where things are. A package build always uses `/`; only a test build
/// (feature `fault-injection`) can point the fixed paths into a folder and
/// name the loop devices it may use.
pub struct Env {
    pub root: PathBuf,
    /// Commands run after a partition table changes (default: blockdev --rereadpt, udevadm settle).
    pub settle: Option<Vec<Vec<String>>>,
    /// Test builds only: the loop devices (`loopN`) that stand in for disks.
    pub test_disks: Option<Vec<String>>,
}

impl Env {
    pub fn production() -> Env {
        Env {
            root: PathBuf::from("/"),
            settle: None,
            test_disks: None,
        }
    }

    /// `PIKKO_INSTALL_TEST_ROOT`, `PIKKO_INSTALL_TEST_DISKS` (comma list of
    /// `loopN`) and `PIKKO_INSTALL_TEST_SETTLE` (`;`-separated argv lines) in a
    /// test build; nothing at all in a package build.
    pub fn from_process() -> Env {
        #[cfg(feature = "fault-injection")]
        {
            if let Ok(root) = std::env::var("PIKKO_INSTALL_TEST_ROOT") {
                let disks: Vec<String> = std::env::var("PIKKO_INSTALL_TEST_DISKS")
                    .unwrap_or_default()
                    .split(',')
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect();
                assert!(
                    disks.iter().all(
                        |d| d.starts_with("loop") && d[4..].chars().all(|c| c.is_ascii_digit())
                    ),
                    "test disks must be loop devices"
                );
                let settle = std::env::var("PIKKO_INSTALL_TEST_SETTLE").ok().map(|s| {
                    s.split(';')
                        .map(|l| l.split_whitespace().map(String::from).collect())
                        .filter(|v: &Vec<String>| !v.is_empty())
                        .collect()
                });
                return Env {
                    root: PathBuf::from(root),
                    settle,
                    test_disks: Some(disks),
                };
            }
        }
        Env::production()
    }

    fn p(&self, abs: &str) -> PathBuf {
        self.root.join(abs.trim_start_matches('/'))
    }

    fn state(&self) -> PathBuf {
        self.p("/run/pikko-install")
    }

    fn esp_dir(&self) -> PathBuf {
        self.state().join("esp")
    }

    fn run_journal(&self) -> PathBuf {
        self.state().join("journal.json")
    }

    fn default_target(&self) -> PathBuf {
        self.p("/target")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Side {
    facts: DiskFacts,
    target: PathBuf,
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn dev(id: &str) -> String {
    if id.starts_with('/') {
        id.to_string()
    } else {
        format!("/dev/{id}")
    }
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn print_line(v: &Value) {
    let mut o = io::stdout().lock();
    let _ = writeln!(o, "{v}");
    let _ = o.flush();
}

/// What one command ends with: an exit code and one JSON line on stdout.
struct Outcome {
    code: i32,
    line: Value,
}

fn refused(stage: Option<StageId>, words: impl Into<String>, refusal: Option<&Refusal>) -> Outcome {
    let mut v = json!({"result": "refused", "words": words.into()});
    if let Some(id) = stage {
        v["stage"] = id.name().into();
    }
    if let Some(r) = refusal {
        v["refusal"] = json!(r);
    }
    Outcome {
        code: exit::REFUSED,
        line: v,
    }
}

fn pause_words(r: &PauseReason) -> String {
    match r {
        PauseReason::PlugIn => Refusal::NeedPower { percent: None }.words(),
        PauseReason::PutStickBack => "Put the USB stick back in. The install carries on from \
            where it stopped; nothing that was already done is done twice."
            .into(),
        PauseReason::NeedSecrets(_) => "The password for your account is needed again. It is \
            never saved, so it has to be typed again to carry on."
            .into(),
    }
}

fn pause_name(r: &PauseReason) -> &'static str {
    match r {
        PauseReason::PlugIn => "PlugIn",
        PauseReason::PutStickBack => "PutStickBack",
        PauseReason::NeedSecrets(_) => "NeedSecrets",
    }
}

// ------------------------------------------------------------------ mounts

fn is_mounted(r: &dyn Runner, dir: &Path) -> bool {
    matches!(r.run(&["mountpoint", "-q", &s(dir)]), Ok(o) if o.status.success())
}

fn mount_esp(r: &dyn Runner, node: &str, dir: &Path, read_only: bool) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let opts = if read_only {
        "ro,nosuid,nodev,noexec"
    } else {
        "nosuid,nodev,noexec"
    };
    matches!(
        r.run(&["mount", "-t", "vfat", "-o", opts, &dev(node), &s(dir)]),
        Ok(o) if o.status.success()
    )
}

fn umount(r: &dyn Runner, dir: &Path) {
    let _ = r.run(&["umount", &s(dir)]);
}

fn esp_nodes(d: &DiskFacts) -> Vec<String> {
    d.partitions
        .iter()
        .filter(|p| p.kind == PartKind::Esp)
        .map(|p| p.node.clone())
        .collect()
}

// ------------------------------------------------------------------- disks

/// Whole disks the installer may use. A package build: `lsblk`'s disks. A
/// test build: only the named loop devices.
fn candidate_disks(env: &Env, r: &dyn Runner) -> io::Result<Vec<DiskFacts>> {
    let uefi = env.p("/sys/firmware/efi").exists();
    let mut out = match &env.test_disks {
        None => probe_disks(r)?,
        Some(names) => {
            let ro = ReadOnly::new(r);
            let mut v = vec![];
            for n in names {
                let o = ro.run(&["lsblk", "-b", "-n", "-d", "-o", "SIZE", &dev(n)])?;
                let size: u64 = String::from_utf8_lossy(&o.stdout)
                    .trim()
                    .parse()
                    .map_err(|_| io::Error::other("lsblk gave no size"))?;
                v.push(probe_disk(r, n, n, size / MIB, false));
            }
            v
        }
    };
    // Never the drive the live system runs from, however it is reached (partition, loop,
    // device-mapper).
    let on_medium = medium_disks_in(&env.root, &read(&env.p("/proc/mounts")));
    out.retain(|d| !on_medium.contains(&d.id));
    for d in &mut out {
        d.uefi_boot = uefi;
    }
    Ok(out)
}

fn medium(env: &Env) -> Option<String> {
    medium_node_in(&env.root, &read(&env.p("/proc/mounts")))
}

// ----------------------------------------------------------------- journal

struct Home {
    path: PathBuf,
    journal: InstallJournal,
    /// Found on this disk's own start-up partition. That, with the size and
    /// table checks of `resume_verdict`, is the disk's identity: the kernel's
    /// name can change between boots (sda and sdb swap when a stick is in),
    /// so the name the journal recorded is not.
    on_own_esp: bool,
}

fn load(path: &Path) -> Option<InstallJournal> {
    InstallJournal::load(path).ok().flatten()
}

/// Is `dev_path` (a /dev path) one of the disk's ESPs?
fn is_esp_of(d: &DiskFacts, dev_path: &str) -> bool {
    esp_nodes(d).iter().any(|n| dev(n) == dev_path)
}

/// This boot's journal for disk `d`: on the ESP mounted at the fixed place
/// when that ESP is `d`'s own (whatever name the journal recorded), else the
/// one kept in /run when it names `d` (names do not change within a boot).
fn this_boot(env: &Env, r: &dyn Runner, d: &DiskFacts) -> Option<Home> {
    let esp = env.esp_dir();
    if is_mounted(r, &esp) && source_of(r, &esp).is_some_and(|src| is_esp_of(d, &src)) {
        let path = esp.join(ESP_JOURNAL);
        if let Some(j) = load(&path) {
            return Some(Home {
                path,
                journal: j,
                on_own_esp: true,
            });
        }
    }
    let path = env.run_journal();
    load(&path)
        .filter(|j| j.original.disk_id == d.id)
        .map(|j| Home {
            path,
            journal: j,
            on_own_esp: false,
        })
}

/// An unfinished journal (and its notes) on one of the disk's own ESPs, read
/// through a read-only mount (after a restart: the Resume path). Whatever disk
/// name it recorded, it is this disk's.
fn on_disk_ro(
    env: &Env,
    r: &dyn Runner,
    d: &DiskFacts,
) -> Option<(String, InstallJournal, Option<Side>)> {
    let probe = env.state().join("probe-esp");
    for node in esp_nodes(d) {
        if !mount_esp(r, &node, &probe, true) {
            continue;
        }
        let jp = probe.join(ESP_JOURNAL);
        let j = load(&jp);
        let side = load_side(&jp);
        umount(r, &probe);
        if let Some(j) = j.filter(|j| !j.is_complete()) {
            return Some((node, j, side));
        }
    }
    None
}

/// The journal of the install on `d` with its notes, for reading only, and
/// whether it was found on `d`'s own ESP.
fn find_journal_ro(
    env: &Env,
    r: &dyn Runner,
    d: &DiskFacts,
) -> Option<(InstallJournal, Option<Side>, bool)> {
    if let Some(h) = this_boot(env, r, d) {
        let side = load_side(&h.path);
        return Some((h.journal, side, h.on_own_esp));
    }
    on_disk_ro(env, r, d).map(|(_, j, side)| (j, side, true))
}

/// The journal for a stage on the request's disk: this boot's, or one found on
/// the disk's ESP after a restart. That ESP is mounted at the fixed place
/// READ-ONLY: nothing is written (not even FAT's dirty flag) until the request
/// has been accepted and [`writable`] is called.
fn find_journal(env: &Env, r: &dyn Runner, d: Option<&DiskFacts>) -> Option<Home> {
    let d = d?;
    if let Some(h) = this_boot(env, r, d) {
        return Some(h);
    }
    let (node, _, _) = on_disk_ro(env, r, d)?;
    let esp = env.esp_dir();
    if !mount_esp(r, &node, &esp, true) {
        return None;
    }
    let path = esp.join(ESP_JOURNAL);
    load(&path).map(|j| Home {
        path,
        journal: j,
        on_own_esp: true,
    })
}

/// `d` as the journal names it, when the journal is `d`'s: recorded under the
/// same name, or found on `d`'s own ESP (then renamed back to the old name so
/// the journal's saved table and plan read the same). `None`: not this disk's.
fn as_journal_sees(j: &InstallJournal, d: &DiskFacts, on_own_esp: bool) -> Option<DiskFacts> {
    if j.original.disk_id == d.id {
        Some(d.clone())
    } else if on_own_esp {
        Some(as_named(d, &j.original.disk_id))
    } else {
        None
    }
}

/// Nodes (under the disk's current name) whose partition name is Pikko's own.
fn pikko_named(r: &dyn Runner, d: &DiskFacts) -> Vec<String> {
    let Ok(o) = ReadOnly::new(r).run(&["sfdisk", "-J", &dev(&d.id)]) else {
        return vec![];
    };
    let v: Value = serde_json::from_slice(&o.stdout).unwrap_or(Value::Null);
    v["partitiontable"]["partitions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["name"].as_str().is_some_and(|n| n.starts_with("pikko-")))
        .filter_map(|p| p["node"].as_str()?.rsplit('/').next().map(String::from))
        .collect()
}

/// What an earlier, unfinished attempt left on `d` (current name `d.id`), in
/// MiB, and whether it was a Replace that had started rewriting the drive.
fn leftovers(
    r: &dyn Runner,
    j: &InstallJournal,
    d: &DiskFacts,
    side: Option<&Side>,
) -> (u64, bool) {
    let old = &j.original.disk_id;
    let now = as_named(d, old);
    let named: Vec<String> = pikko_named(r, d)
        .iter()
        .map(|n| rename_node(n, &d.id, old))
        .collect();
    let region = side
        .and_then(|s| plan(&j.mode, &s.facts).ok())
        .and_then(|p| p.layout.region);
    let left = old_attempt_leftovers(j, &now, region, &named);
    let mb = now
        .partitions
        .iter()
        .filter(|p| left.contains(&p.node))
        .map(|p| p.size_mb.max(1))
        .sum();
    let replace_started =
        matches!(j.mode, Mode::Replace { .. }) && stage_started(j, StageId::CreatePartitions);
    (mb, replace_started)
}

/// The ESP at the fixed place, made writable once a request was accepted.
fn writable(env: &Env, r: &dyn Runner) -> bool {
    let esp = env.esp_dir();
    !is_mounted(r, &esp)
        || matches!(
            r.run(&["mount", "-o", "remount,rw,nosuid,nodev,noexec", &s(&esp)]),
            Ok(o) if o.status.success()
        )
}

/// The device mounted at `dir`, if any.
fn source_of(r: &dyn Runner, dir: &Path) -> Option<String> {
    r.run(&["findmnt", "-n", "-o", "SOURCE", &s(dir)])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|n| n.starts_with("/dev/"))
}

fn side_path(journal_path: &Path) -> PathBuf {
    journal_path.with_file_name(SIDE_FILE)
}

fn load_side(journal_path: &Path) -> Option<Side> {
    serde_json::from_str(&read(&side_path(journal_path))).ok()
}

fn save_side(journal_path: &Path, side: &Side) -> io::Result<()> {
    let body = serde_json::to_string_pretty(side).map_err(io::Error::other)?;
    crate::disk::write_atomic(&side_path(journal_path), &body)
}

/// Keep an older install's files (never delete them): a fresh start must not
/// pick up an old saved partition table.
fn set_aside(journal_path: &Path, why: &str) {
    for name in ["journal.json", PTABLE_DUMP, SIDE_FILE, LOG_FILE] {
        let p = journal_path.with_file_name(name);
        if p.exists() {
            let _ = std::fs::rename(&p, p.with_file_name(format!("{name}.{why}")));
        }
    }
}

/// Move the journal from /run onto the ESP once there is one: Replace after
/// `Format`, Advanced after `MountTarget` (its ESP, if Calamares mounted one).
fn settle_home(env: &Env, r: &dyn Runner, home: &mut Home, side: &Side, cur_id: &str) {
    if home.path != env.run_journal() {
        return;
    }
    let j = &home.journal;
    let node = match j.mode {
        Mode::Replace { .. } if j.done.contains(&StageId::Format) => {
            let now = probe_disk(r, cur_id, "", j.original.disk_size_mb, false);
            esp_nodes(&now).into_iter().next()
        }
        Mode::Advanced if j.done.contains(&StageId::MountTarget) => {
            // Calamares's partition tool may have put the start-up partition on
            // another drive. The journal is never written to a drive the request
            // did not name: then it stays in /run (Advanced has no resume before
            // the copy stage, R1; a failure log says "this session only").
            let src = source_of(r, &side.target.join("boot/efi"));
            let own = probe_disk(r, cur_id, "", j.original.disk_size_mb, false);
            match src {
                Some(s) if journal_may_move_to(&own, &s) => Some(s),
                Some(_) => {
                    eprintln!(
                        "pikko-install: the new system's start-up partition is on another \
                         drive; the install journal stays in memory for this session"
                    );
                    None
                }
                None => None,
            }
        }
        _ => None,
    };
    let Some(node) = node else { return };
    let esp = env.esp_dir();
    if is_mounted(r, &esp) {
        if source_of(r, &esp).as_deref() != Some(dev(&node).as_str()) || !writable(env, r) {
            return;
        }
    } else if !mount_esp(r, &node, &esp, false) {
        return;
    }
    let new = esp.join(ESP_JOURNAL);
    if j.save(&new).is_err() || save_side(&new, side).is_err() {
        return;
    }
    // The saved table and the failure log (if a stage failed earlier) go along.
    let extra = [PTABLE_DUMP, LOG_FILE].map(|n| home.path.with_file_name(n));
    for p in &extra {
        if let Ok(body) = std::fs::read_to_string(p)
            && crate::disk::write_atomic(
                &new.with_file_name(p.file_name().unwrap_or_default()),
                &body,
            )
            .is_err()
        {
            return;
        }
    }
    for p in [&home.path, &side_path(&home.path)]
        .into_iter()
        .chain(&extra)
    {
        let _ = std::fs::remove_file(p);
    }
    home.path = new;
}

// ------------------------------------------------------------ extra stages

/// `Checks`: the read-only checks and the plan already passed before the
/// journal was written; the stage records that.
struct ChecksDone;

impl Stage for ChecksDone {
    fn id(&self) -> StageId {
        StageId::Checks
    }
    fn needs(&self, _: &InstallJournal) -> &'static [SecretKind] {
        &[]
    }
    fn run(&self, ctx: &mut Ctx, _: u64) -> Result<(), StageError> {
        ctx.log("the read-only checks passed and the plan was made");
        Ok(())
    }
    fn safe_point(&self) -> bool {
        true
    }
}

/// `Finish`: the journal (marked finished) and the saved table mirrored into
/// the new system's `/var/log/pikko-install/`.
pub struct Finish {
    target: PathBuf,
}

impl Finish {
    pub fn new(target: PathBuf) -> Finish {
        Finish { target }
    }
}

impl Stage for Finish {
    fn id(&self) -> StageId {
        StageId::Finish
    }
    fn needs(&self, _: &InstallJournal) -> &'static [SecretKind] {
        &[]
    }
    fn run(&self, ctx: &mut Ctx, _: u64) -> Result<(), StageError> {
        let fail =
            |e: io::Error| StageError::Failed(format!("could not keep the install log: {e}"));
        let dir = self.target.join("var/log/pikko-install");
        let mut j = ctx.journal.clone();
        j.done.push(StageId::Finish);
        j.current = None;
        j.save(&dir.join("journal.json")).map_err(fail)?;
        let dump = ctx.journal_path.with_file_name(PTABLE_DUMP);
        if let Ok(body) = std::fs::read_to_string(&dump) {
            crate::disk::write_atomic(&dir.join(PTABLE_DUMP), &body).map_err(fail)?;
        }
        ctx.log("the install journal was copied into the new system");
        Ok(())
    }
    fn safe_point(&self) -> bool {
        true
    }
}

/// The disk stages' setup. The plan is made from the saved facts under the
/// journal's own disk name (R13); the devices are the disk's current ones
/// (`cur_id`), which differ when the kernel named the disk otherwise this boot.
fn disk_setup(
    env: &Env,
    j: &InstallJournal,
    side: &Side,
    cur_id: &str,
) -> Result<DiskSetup, Refusal> {
    let mut p = plan(&j.mode, &side.facts)?;
    let old = &j.original.disk_id;
    if let Some(n) = &p.layout.reuse_esp {
        p.layout.reuse_esp = Some(rename_node(n, old, cur_id));
    }
    let mut setup = DiskSetup::new(&dev(cur_id), p, &side.target);
    setup.top_dir = env.state().join("top");
    if let Some(st) = &env.settle {
        setup.settle = st.clone();
    }
    Ok(setup)
}

/// The image to copy: in memory when it fits (Task 29, `STICK_PULL`).
fn squashfs(env: &Env, r: &dyn Runner) -> PathBuf {
    let src = env.p("/cdrom/casper/filesystem.squashfs");
    let size_mb = std::fs::metadata(&src).map_or(0, |m| m.len() / MIB);
    let policy = stick_policy(
        &read(&env.p("/proc/cmdline")),
        mem_available_mb(&read(&env.p("/proc/meminfo"))).unwrap_or(0),
        size_mb,
    );
    if policy != StickPolicy::CopyToRam {
        return src;
    }
    let ram = env.state().join("ram");
    let have = ram.join("filesystem.squashfs");
    if std::fs::metadata(&have).is_ok_and(|m| m.len() / MIB == size_mb) {
        return have;
    }
    copy_squashfs_to_ram(r, &src, &ram).unwrap_or(src)
}

fn stage_for(
    id: StageId,
    env: &Env,
    r: &dyn Runner,
    j: &InstallJournal,
    side: &Side,
    cur_id: &str,
) -> Result<Box<dyn Stage>, Refusal> {
    let t = side.target.clone();
    Ok(match id {
        StageId::Checks => Box::new(ChecksDone),
        StageId::SavePtable => Box::new(SavePtable(disk_setup(env, j, side, cur_id)?)),
        StageId::CreatePartitions => Box::new(CreatePartitions(disk_setup(env, j, side, cur_id)?)),
        StageId::Format => Box::new(Format(disk_setup(env, j, side, cur_id)?)),
        StageId::MountTarget => Box::new(MountTarget(disk_setup(env, j, side, cur_id)?)),
        StageId::CopySystem => {
            let mut c = CopySystem::new(squashfs(env, r), t);
            c.work = env.state().join("copy");
            Box::new(c)
        }
        StageId::Configure => {
            let mut c = Configure::new(t);
            c.nm_source = env.p("/etc/NetworkManager/system-connections");
            c.picture_dir = env.p("/usr/share/pixmaps/faces");
            Box::new(c)
        }
        StageId::Bootloader => Box::new(Bootloader::new(t)),
        StageId::Finish => Box::new(Finish::new(t)),
    })
}

// ------------------------------------------------------------------- stage

/// What the journal becomes after a failure's rollback. Put back: this attempt
/// can never carry on as it was, so a new one starts from the beginning (the
/// journal is set aside, never deleted). Begun but not finished: the journal
/// STAYS, marked, so the next check still finds the attempt, says how to remove
/// what it left (Disk Management, or Replace) and Install beside is not offered
/// until that is done; it is set aside by a new start only when nothing of it is
/// left on the drive.
pub fn settle_after_rollback(j: &mut InstallJournal, path: &Path, rollback: &RollbackOutcome) {
    match rollback {
        RollbackOutcome::RolledBack => set_aside(path, "rolled-back"),
        RollbackOutcome::Incomplete(_) => {
            j.rollback_incomplete = true;
            let _ = j.save(path);
        }
        _ => {}
    }
}

/// The words for an unfinished journal where the new one would go that this
/// request did not check (`is_checked` false): it stops the install, nothing is
/// set aside silently (R13). `None` when there is no such journal.
pub fn unchecked_open_install(
    found: Option<&InstallJournal>,
    is_checked: bool,
) -> Option<&'static str> {
    (found.is_some_and(|j| !j.is_complete()) && !is_checked).then_some(
        "An earlier install that did not finish is still open in this session, so nothing \
         was changed. Restart the computer from the stick, then start the installer again.",
    )
}

/// Checks, plan and a new journal. Only `Checks` gets here.
fn start(
    env: &Env,
    r: &dyn Runner,
    req: &Request,
    facts: &DiskFacts,
    old: Option<&Home>,
) -> Result<(Home, Side), Outcome> {
    let id = Some(StageId::Checks);
    let ctx = CheckContext {
        power: power_facts_from(&env.root),
    };
    let rep = checks(facts, r, &ctx);
    if let Some(first) = rep.refusals.first() {
        if matches!(first, Refusal::NeedPower { .. }) {
            return Err(Outcome {
                code: exit::PLUG_IN,
                line: json!({"stage": "Checks", "result": "paused", "reason": "PlugIn",
                             "refusal": first, "words": first.words()}),
            });
        }
        return Err(refused(id, first.words(), Some(first)));
    }
    // An earlier attempt that cannot carry on is set aside only when that is
    // provably safe: for Install beside, only when nothing it made is left on
    // the drive. Replace and Advanced re-make the drive at the person's word.
    if let Some(o) = old {
        if as_journal_sees(&o.journal, facts, o.on_own_esp).is_none() {
            return Err(refused(
                id,
                "That is not the drive the installer checked. Nothing was changed.",
                None,
            ));
        }
        if req.mode == ModeName::Beside && !o.journal.is_complete() {
            let (left, replace_started) =
                leftovers(r, &o.journal, facts, load_side(&o.path).as_ref());
            if left > 0 {
                let e = Refusal::UnfinishedInstall {
                    leftover_mb: left,
                    replace_started,
                };
                return Err(refused(id, e.words(), Some(&e)));
            }
        }
    }
    let mode = mode_for(req, facts).map_err(|e| refused(id, e.words(), Some(&e)))?;
    let p = plan(&mode, facts).map_err(|e| refused(id, e.words(), Some(&e)))?;
    // Never a silent set-aside: an unfinished journal where the new one would
    // go, that is not the one checked above (leftovers and all), stops the
    // install. Read before anything is changed (read-only), so this refusal
    // really changes nothing.
    let esp = env.esp_dir();
    let (dest_path, dest, dest_is_old) = match &p.layout.reuse_esp {
        Some(node) => {
            let path = esp.join(ESP_JOURNAL);
            if is_mounted(r, &esp) && source_of(r, &esp).as_deref() == Some(dev(node).as_str()) {
                let is_old = old.is_some_and(|o| o.path == path);
                (path.clone(), load(&path), is_old)
            } else {
                let probe = env.state().join("probe-esp");
                let j = if mount_esp(r, node, &probe, true) {
                    let j = load(&probe.join(ESP_JOURNAL));
                    umount(r, &probe);
                    j
                } else {
                    None
                };
                (path, j, false)
            }
        }
        None => {
            let path = env.run_journal();
            let is_old = old.is_some_and(|o| o.path == path);
            (path.clone(), load(&path), is_old)
        }
    };
    if let Some(why) = unchecked_open_install(dest.as_ref(), dest_is_old) {
        return Err(refused(id, why, None));
    }
    // Accepted. Only from here on is anything changed.
    // A new start: nothing of an earlier attempt in this boot stays mounted
    // (Replace must never format a partition that is still in use).
    let mut earlier = DiskSetup::new(&dev(&facts.id), p.clone(), &env.default_target());
    earlier.top_dir = env.state().join("top");
    crate::disk::unmount_target(&earlier, r);
    let failed = |w: String| Outcome {
        code: exit::FAILED,
        line: json!({"stage": "Checks", "result": "failed", "words": w}),
    };
    if let Some(o) = old {
        if o.path.starts_with(&esp) && !writable(env, r) {
            return Err(failed(
                "The start-up partition of the drive could not be opened for writing, so \
                 nothing was changed."
                    .into(),
            ));
        }
        let why = if o.journal.is_complete() {
            "finished"
        } else if req.mode == ModeName::Replace {
            "replaced"
        } else {
            "abandoned"
        };
        set_aside(&o.path, why);
    }
    match &p.layout.reuse_esp {
        Some(node)
            if is_mounted(r, &esp) && source_of(r, &esp).as_deref() != Some(dev(node).as_str()) =>
        {
            umount(r, &esp)
        }
        None if is_mounted(r, &esp) => umount(r, &esp),
        _ => {}
    }
    let dump = ReadOnly::new(r)
        .run(&["sfdisk", "-d", &dev(&facts.id)])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let journal = InstallJournal::new(
        mode,
        OriginalFacts {
            disk_id: facts.id.clone(),
            disk_size_mb: facts.size_mb,
            ptable_dump: dump,
        },
        req.answers.clone(),
        now_unix(),
    );
    // Install beside keeps the journal on Windows' ESP from the start (R2).
    let path = dest_path;
    if let Some(node) = &p.layout.reuse_esp {
        let mounted_here = !is_mounted(r, &esp);
        let opened = if mounted_here {
            mount_esp(r, node, &esp, false)
        } else {
            writable(env, r)
        };
        if !opened {
            return Err(failed(
                "The start-up partition of the drive could not be opened, so nothing was \
                 changed."
                    .into(),
            ));
        }
        // The read-only look above can fail (a busy partition) and then saw no
        // journal at all. Read again now that it is open: an unfinished journal
        // that was not checked is never set aside silently.
        if let Some(why) = unchecked_open_install(load(&path).as_ref(), dest_is_old) {
            if mounted_here {
                umount(r, &esp);
            }
            return Err(refused(id, why, None));
        }
    }
    set_aside(&path, "old");
    let side = Side {
        facts: facts.clone(),
        target: env.default_target(),
    };
    journal
        .save(&path)
        .and_then(|()| save_side(&path, &side))
        .map_err(|e| {
            failed(format!(
                "The install journal could not be written ({e}). Nothing was changed."
            ))
        })?;
    let on_own_esp = path != env.run_journal();
    Ok((
        Home {
            path,
            journal,
            on_own_esp,
        },
        side,
    ))
}

fn cmd_stage(
    env: &Env,
    r: &dyn Runner,
    id: StageId,
    target: Option<PathBuf>,
    req: &Request,
    secrets: Secrets,
) -> Outcome {
    let sid = Some(id);
    if let Some(t) = &target
        && !target_allowed(t, req.mode, &read(Path::new("/proc/self/mountinfo")))
    {
        return Outcome {
            code: exit::USAGE,
            line: json!({"stage": id.name(), "result": "bad_request",
                         "words": "The folder given is not where the partition tool mounted the new system."}),
        };
    }
    if !stages_for(req.mode).contains(&id) {
        return refused(sid, "This step is not part of this kind of install.", None);
    }
    let disks = match candidate_disks(env, r) {
        Ok(d) => d,
        Err(e) => {
            return Outcome {
                code: exit::FAILED,
                line: json!({"stage": id.name(), "result": "failed",
                             "words": format!("The drives could not be read ({e}). Nothing was changed.")}),
            };
        }
    };
    let med = medium(env);
    let allowed: Vec<&DiskFacts> = disks
        .iter()
        .filter(|d| !d.removable && Some(d.id.as_str()) != med.as_deref())
        .collect();
    let named = allowed.iter().copied().find(|d| d.id == req.disk_id);
    let mut home = find_journal(env, r, named);
    // `Checks` over an earlier journal that will not carry on (finished, other
    // choices, or `resume_verdict` says no): it is set aside by `start`, and only
    // once the new request has passed every check and the plan.
    // The disk as the journal names it (None: not the journal's disk).
    let seen = |h: &Home| named.and_then(|n| as_journal_sees(&h.journal, n, h.on_own_esp));
    let mut old: Option<Home> = None;
    if id == StageId::Checks
        && home.as_ref().is_some_and(|h| {
            h.journal.is_complete()
                || !payload_matches_on(&h.journal, req, seen(h).is_some())
                || seen(h).is_none_or(|n| resume_verdict(&h.journal, &n) != Resume::Continue)
        })
    {
        old = home.take();
    }
    let (mut home, mut side) = match home {
        Some(h) => {
            if !payload_matches_on(&h.journal, req, seen(&h).is_some()) {
                return refused(
                    sid,
                    "An earlier install on this drive did not finish, and it was started with \
                     other choices. Choose the same way as before to carry on, or choose Replace \
                     to start over on the whole drive. Nothing more was changed.",
                    None,
                );
            }
            let Some(side) = load_side(&h.path) else {
                return refused(
                    sid,
                    "The saved install is missing its notes, so it won't carry on. Nothing more \
                     was changed.",
                    None,
                );
            };
            (h, side)
        }
        None => {
            if id != StageId::Checks {
                return refused(
                    sid,
                    "The install has not started yet, so this step cannot run. Start the \
                     install from the beginning.",
                    None,
                );
            }
            // The drive the person picked in the installer (any internal drive that is not the
            // live medium), not only the one `check` would have chosen by itself.
            let Some(facts) = named else {
                return refused(
                    sid,
                    "That is not the drive the installer checked. Nothing was changed.",
                    None,
                );
            };
            match start(env, r, req, facts, old.as_ref()) {
                Ok(x) => x,
                Err(o) => return o,
            }
        }
    };
    let j = &home.journal;
    if let Some(prev) = stage_before(req.mode, id, &j.done) {
        return refused(
            sid,
            format!(
                "An earlier step ({}) has not finished yet, so this one cannot start.",
                prev.name()
            ),
            None,
        );
    }
    // Same disk, same plan, a table consistent with what is done (R13). The
    // disk is the request's, seen under the journal's name.
    let Some((cur_id, now)) =
        named.and_then(|n| as_journal_sees(j, n, home.on_own_esp).map(|seen| (n.id.clone(), seen)))
    else {
        return refused(
            sid,
            "This is not the drive the install started on, so it won't carry on. Nothing more \
             was changed.",
            None,
        );
    };
    if let Resume::Refuse(w) = resume_verdict(j, &now) {
        return refused(sid, w, None);
    }
    // Accepted: only now may the ESP be written (a refusal above left it
    // mounted read-only, FAT's dirty flag untouched).
    if !writable(env, r) {
        return Outcome {
            code: exit::FAILED,
            line: json!({"stage": id.name(), "result": "failed",
                         "words": "The start-up partition of the drive could not be opened for writing, so nothing more was changed."}),
        };
    }
    settle_home(env, r, &mut home, &side, &cur_id);
    let j = &home.journal;
    if id == StageId::MountTarget && matches!(j.mode, Mode::Advanced) {
        let Some(t) = target else {
            return refused(
                sid,
                "Advanced needs the folder the partition tool mounted.",
                None,
            );
        };
        side.target = t;
        if let Err(e) = save_side(&home.path, &side) {
            return Outcome {
                code: exit::FAILED,
                line: json!({"stage": id.name(), "result": "failed",
                             "words": format!("The install notes could not be written ({e}).")}),
            };
        }
    }
    let stage = match stage_for(id, env, r, j, &side, &cur_id) {
        Ok(s) => s,
        Err(e) => return refused(sid, e.words(), Some(&e)),
    };
    let was_done = j.done.contains(&id);
    let mut guards: Vec<Box<dyn Guard>> = vec![];
    if let Some(m) = MediumWatch::detect(&env.root) {
        guards.push(Box::new(m));
    }
    guards.push(Box::new(PowerWatch::with_root(&env.root)));
    let mut engine =
        Engine::new(vec![stage], Box::new(SystemRunner), home.path.clone()).with_guards(guards);
    // A journal on the drive's ESP is written only while that ESP is still mounted there, never
    // to the empty folder left if it was unmounted. Test builds use fake mounts in a folder, so
    // only the package build checks.
    if home.on_own_esp && env.test_disks.is_none() {
        engine = engine.with_journal_mount(env.esp_dir());
    }
    *engine.secrets_mut() = secrets;
    // Sleep, idle and the lid are blocked while a stage runs (Task 29).
    let _awake = (env.test_disks.is_none() && !was_done)
        .then(Inhibit::acquire)
        .and_then(Result::ok);
    let mut journal = home.journal.clone();
    let res = engine.run(&mut journal, &|_| {});
    for l in engine.log() {
        eprintln!("pikko-install: {l}");
    }
    home.journal = journal;
    match res {
        Ok(()) => {
            settle_home(env, r, &mut home, &side, &cur_id);
            Outcome {
                code: exit::DONE,
                line: json!({"stage": id.name(), "result": if was_done { "skipped" } else { "done" }}),
            }
        }
        Err(StageError::Paused(why)) => Outcome {
            code: code_for(&StageError::Paused(why.clone())),
            line: json!({"stage": id.name(), "result": "paused", "reason": pause_name(&why),
                         "words": pause_words(&why)}),
        },
        Err(err) => {
            let what = match &err {
                StageError::Failed(m) | StageError::Journal(m) => m.clone(),
                StageError::Paused(_) => String::new(),
            };
            let mut words = what.clone();
            if let Ok(setup) = disk_setup(env, &home.journal, &side, &cur_id) {
                // The log lands next to the journal: on the drive's ESP, or in
                // /run (this session only) before the install has an ESP.
                let on_drive = home.path != env.run_journal();
                let rep = failure_report_at(
                    &setup,
                    r,
                    &home.path,
                    &home.journal,
                    &err,
                    engine.log(),
                    on_drive,
                );
                settle_after_rollback(&mut home.journal, &home.path, &rep.rollback);
                words = rep.words;
            }
            Outcome {
                code: code_for(&err),
                line: json!({"stage": id.name(), "result": "failed", "words": words, "reason": what}),
            }
        }
    }
}

// ------------------------------------------------------------------- check

fn cmd_check(env: &Env, r: &dyn Runner, want: Option<&str>) -> Outcome {
    let disks = match candidate_disks(env, r) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("pikko-install: the drives could not be read: {e}");
            return Outcome {
                code: exit::FAILED,
                line: Value::Null,
            };
        }
    };
    let med = medium(env);
    let chosen = match want {
        Some(w) => disks
            .iter()
            .find(|d| d.id == w && !d.removable && Some(d.id.as_str()) != med.as_deref()),
        None => choose_disk(&disks, med.as_deref()),
    };
    let ctx = CheckContext {
        power: power_facts_from(&env.root),
    };
    let (mut refusals, notes, resume) = match chosen {
        Some(d) => {
            let rep = checks(d, r, &ctx);
            let (mut refusals, mut notes) = (rep.refusals, rep.notes);
            let mut resume = None;
            // Any unfinished journal on this disk's own ESP counts, whatever
            // disk name it recorded (the kernel's names can change between boots).
            if let Some((j, side, own)) = find_journal_ro(env, r, d).filter(|f| !f.0.is_complete())
            {
                let seen = as_journal_sees(&j, d, own).unwrap_or_else(|| d.clone());
                if resume_verdict(&j, &seen) == Resume::Continue {
                    resume = Some(j);
                } else {
                    // Never a silent dead end: either it can be set aside safely
                    // when a new install starts, or the person is told what to do.
                    match leftovers(r, &j, d, side.as_ref()) {
                        (0, _) => notes.push(
                            "an earlier install that cannot carry on left nothing on the drive; \
                             it is set aside when a new install starts"
                                .into(),
                        ),
                        (mb, replace_started) => refusals.push(Refusal::UnfinishedInstall {
                            leftover_mb: mb,
                            replace_started,
                        }),
                    }
                }
            }
            (refusals, notes, resume)
        }
        None => {
            let mut v = vec![];
            if !env.p("/sys/firmware/efi").exists() {
                v.push(Refusal::BiosBoot);
            }
            if !pikko_os_core::power_ok(&ctx.power) {
                v.push(Refusal::NeedPower {
                    percent: ctx.power.battery_percent,
                });
            }
            v.push(Refusal::UnsupportedLayout(
                "no drive to install on was found".into(),
            ));
            (v, vec![], None)
        }
    };
    if let Some(d) = chosen {
        for p in planner_refusals(d) {
            if !refusals.contains(&p) {
                refusals.push(p);
            }
        }
    }
    let mut line = check_json(chosen, &refusals, &notes, resume.as_ref());
    // Every drive the person may pick, with model, size and serial (the picker's rows).
    let labels = if env.test_disks.is_none() {
        disk_labels(r)
    } else {
        Default::default()
    };
    let rows: Vec<Value> = disks
        .iter()
        .filter(|d| !d.removable && Some(d.id.as_str()) != med.as_deref())
        .map(|d| {
            let (model, serial) = labels.get(&d.id).cloned().unwrap_or_default();
            json!({"id": d.id, "name": d.name, "model": model, "serial": serial,
                   "size_mb": d.size_mb,
                   "windows": d.partitions.iter().any(|p| matches!(p.kind, PartKind::WindowsNtfs { .. })),
                   "chosen": chosen.is_some_and(|c| c.id == d.id)})
        })
        .collect();
    line["disks"] = Value::Array(rows);
    Outcome {
        code: exit::DONE,
        line,
    }
}

// ----------------------------------------------------- verify-boot, resume

fn cmd_verify_boot(env: &Env, r: &dyn Runner) -> Outcome {
    let during = env.p("/target/boot/efi");
    let esp = if is_mounted(r, &during) {
        during
    } else {
        env.p("/boot/efi")
    };
    match verify_boot(&esp, r) {
        Ok(()) => Outcome {
            code: exit::DONE,
            line: json!({"result": "ok"}),
        },
        Err(m) => Outcome {
            code: exit::FAILED,
            line: json!({"result": "failed",
                         "words": format!("Windows' start-up files or its place in the computer's start-up list are missing ({m}).")}),
        },
    }
}

fn mode_name(m: &Mode) -> &'static str {
    match m {
        Mode::Beside { .. } => "beside",
        Mode::Replace { .. } => "replace",
        Mode::Advanced => "advanced",
    }
}

fn cmd_resume(env: &Env, r: &dyn Runner) -> Outcome {
    let disks = match candidate_disks(env, r) {
        Ok(d) => d,
        Err(_) => {
            return Outcome {
                code: exit::FAILED,
                line: Value::Null,
            };
        }
    };
    // The unfinished journal names its own drive (`original.disk_id`): look at every drive the
    // person could have picked, the default one first, and carry on with the one that holds it.
    let med = medium(env);
    let first = choose_disk(&disks, med.as_deref());
    let is_medium = |d: &DiskFacts| {
        med.as_deref()
            .is_some_and(|m| d.id == m || d.id.rsplit('/').next() == Some(m))
    };
    let found = first
        .into_iter()
        .chain(disks.iter().filter(|d| !d.removable && !is_medium(d)))
        .find_map(|d| {
            find_journal_ro(env, r, d)
                .filter(|f| !f.0.is_complete())
                .map(|f| (d, f))
        });
    let Some((d, (j, side, own))) = found else {
        return Outcome {
            code: exit::FAILED,
            line: Value::Null,
        };
    };
    let seen = as_journal_sees(&j, d, own).unwrap_or_else(|| d.clone());
    let mut v = json!({"done": j.done, "answers": j.answers, "mode": mode_name(&j.mode),
                       "disk_id": j.original.disk_id, "disk_now": d.id});
    match resume_verdict(&j, &seen) {
        Resume::Continue => {
            v["verdict"] = "continue".into();
            Outcome {
                code: exit::DONE,
                line: v,
            }
        }
        Resume::Refuse(w) => {
            v["verdict"] = "refuse".into();
            let (left, replace_started) = leftovers(r, &j, d, side.as_ref());
            v["leftover_mb"] = left.into();
            v["words"] = if left > 0 {
                Refusal::UnfinishedInstall {
                    leftover_mb: left,
                    replace_started,
                }
                .words()
            } else {
                format!("{w} It left nothing on the drive, so a new install sets it aside.")
            }
            .into();
            Outcome {
                code: exit::REFUSED,
                line: v,
            }
        }
    }
}

// -------------------------------------------------------------------- main

fn read_stdin() -> io::Result<Zeroizing<Vec<u8>>> {
    // Room for the whole document up front, so the buffer never moves (a moved
    // buffer would leave an unwiped copy behind).
    let mut buf = Zeroizing::new(Vec::with_capacity(MAX_STDIN as usize + 1));
    io::stdin()
        .lock()
        .take(MAX_STDIN + 1)
        .read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_STDIN {
        return Err(io::Error::other("too long"));
    }
    Ok(buf)
}

/// The program. Returns the exit code.
pub fn main() -> i32 {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let cmd = match parse_args(&argv) {
        Ok(c) => c,
        Err(e) => {
            print_line(&json!({"result": "bad_request", "words": e.to_string()}));
            return exit::USAGE;
        }
    };
    let env = Env::from_process();
    let r = SystemRunner;
    let out = match cmd {
        Command::Check => cmd_check(&env, &r, None),
        Command::CheckDisk(id) => cmd_check(&env, &r, Some(&id)),
        Command::VerifyBoot => cmd_verify_boot(&env, &r),
        Command::Resume => cmd_resume(&env, &r),
        Command::Stage { id, target } => {
            let bad = |w: String| Outcome {
                code: exit::USAGE,
                line: json!({"stage": id.name(), "result": "bad_request", "words": w}),
            };
            match read_stdin() {
                Err(_) => bad(
                    "The install request on stdin could not be read. Nothing was changed.".into(),
                ),
                Ok(mut buf) => match parse_payload(&mut buf[..]) {
                    Err(e) => bad(e.to_string()),
                    Ok((req, secrets)) => cmd_stage(&env, &r, id, target, &req, secrets),
                },
            }
        }
    };
    if !out.line.is_null() {
        print_line(&out.line);
    }
    out.code
}

//! The disk stages: save the partition table, add our partitions in free space
//! that already exists, format them, mount them. Plus the rollback to Windows.
//!
//! Hard rules, all pinned by tests:
//! - the installer never resizes NTFS and never opens an NTFS volume for
//!   writing; no program started here is an NTFS tool;
//! - `CreatePartitions` only appends entries inside a free extent it observes
//!   on the disk now; it never changes, moves or deletes an existing entry;
//! - the passphrase goes to `cryptsetup` on stdin only;
//! - nothing is ever mounted over `/`.

mod create;
mod format;
mod mount;
mod save_ptable;

pub use create::CreatePartitions;
pub use format::Format;
pub use mount::MountTarget;
pub use save_ptable::SavePtable;

use crate::journal::InstallJournal;
use crate::plan::{DiskOp, PartitionPlan, Role};
use crate::stages::{Ctx, Stage, StageError, StageId};
use pikko_os_core::Runner;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Output;

/// Where the saved partition table lives, next to the journal.
pub const PTABLE_DUMP: &str = "ptable.dump";
pub const NAME_ESP: &str = "pikko-esp";
pub const NAME_BOOT: &str = "pikko-boot";
pub const NAME_ROOT: &str = "pikko-root";
pub const LINUX_TYPE: &str = "0FC63DAF-8483-4772-8E79-3D69D8478F99";
pub const ESP_TYPE: &str = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";
const MIB_SECTORS: u64 = 2048;

/// Everything the four stages share. The disk is a whole-disk device node (or,
/// in tests, a loop device); the partitions' nodes are derived from it.
#[derive(Debug, Clone)]
pub struct DiskSetup {
    pub disk: String,
    pub plan: PartitionPlan,
    /// The fixed `/target`, or Calamares's `rootMountPoint` for Advanced.
    pub target: PathBuf,
    /// A second copy of the saved partition table, on another drive the person chose.
    pub copy_to: Option<PathBuf>,
    /// Run after the table changes so the kernel and udev know the new nodes.
    pub settle: Vec<Vec<String>>,
    pub luks_name: String,
    /// Scratch mount point for the btrfs top level while the subvolumes are made.
    pub top_dir: PathBuf,
    /// Wait for each new partition's device node before formatting it. Off only in the tests,
    /// whose drive is a fake with no nodes.
    pub wait_for_nodes: bool,
}

impl DiskSetup {
    pub fn new(disk: &str, plan: PartitionPlan, target: &Path) -> DiskSetup {
        DiskSetup {
            disk: disk.to_string(),
            plan,
            target: target.to_path_buf(),
            copy_to: None,
            settle: vec![
                // util-linux (the image has no parted, so no partprobe).
                vec!["blockdev".into(), "--rereadpt".into(), disk.into()],
                vec!["udevadm".into(), "settle".into()],
            ],
            luks_name: NAME_ROOT.into(),
            top_dir: PathBuf::from("/run/pikko-install/top"),
            wait_for_nodes: true,
        }
    }

    /// The four stages, in engine order.
    pub fn stages(&self) -> Vec<Box<dyn Stage>> {
        vec![
            Box::new(SavePtable(self.clone())),
            Box::new(CreatePartitions(self.clone())),
            Box::new(Format(self.clone())),
            Box::new(MountTarget(self.clone())),
        ]
    }

    pub(crate) fn advanced(&self) -> bool {
        !self
            .plan
            .ops
            .iter()
            .any(|o| matches!(o, DiskOp::Create { .. }))
    }

    pub(crate) fn replace(&self) -> bool {
        self.plan.ops.iter().any(|o| matches!(o, DiskOp::WipeDisk))
    }

    pub(crate) fn mapper(&self) -> String {
        format!("/dev/mapper/{}", self.luks_name)
    }

    /// Tell the kernel about the new table, then wait for udev. Every step must work: a
    /// kernel that never learned the new partitions would make the next step format the
    /// wrong thing or nothing.
    pub(crate) fn settle(&self, r: &dyn Runner) -> Result<(), StageError> {
        for argv in &self.settle {
            let a: Vec<&str> = argv.iter().map(String::as_str).collect();
            match run_ok(r, &a, None) {
                Ok(_) => {}
                // --rereadpt is refused while any partition of the drive is in use; then
                // `partx` adds the new nodes and updates the changed ones.
                Err(e) if a.first() == Some(&"blockdev") && a.get(1) == Some(&"--rereadpt") => {
                    let disk = a.last().copied().unwrap_or_default();
                    let _ = r.run(&["partx", "-a", disk]);
                    run_ok(r, &["partx", "-u", disk], None).map_err(|_| e)?;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// The nodes of these partitions exist now (udev may take a moment after `settle`).
    pub(crate) fn require_nodes(&self, nodes: &[String]) -> Result<(), StageError> {
        if !self.wait_for_nodes {
            return Ok(());
        }
        for n in nodes {
            let mut found = false;
            for _ in 0..50 {
                if Path::new(n).exists() {
                    found = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            if !found {
                return Err(fail(format!(
                    "the new partition {n} did not appear after the table was written"
                )));
            }
        }
        Ok(())
    }
}

/// Node of partition `n`: `nvme0n1p3`, `sda3`, `/dev/loop5p3`.
pub fn part_node(disk: &str, n: u32) -> String {
    if disk.chars().last().is_some_and(|c| c.is_ascii_digit()) {
        format!("{disk}p{n}")
    } else {
        format!("{disk}{n}")
    }
}

pub(crate) fn dev_path(node: &str) -> String {
    if node.starts_with('/') {
        node.to_string()
    } else {
        format!("/dev/{node}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub number: u32,
    pub start: u64,
    pub size: u64,
    pub typ: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub(crate) struct TableView {
    pub entries: Vec<Entry>,
    first_lba: u64,
    last_lba: u64,
}

impl TableView {
    /// Whole-MiB free gaps as (start, size) in sectors, from the entries now on the disk.
    pub fn gaps(&self) -> Vec<(u64, u64)> {
        let mut es: Vec<&Entry> = self.entries.iter().collect();
        es.sort_by_key(|e| e.start);
        let mut out = vec![];
        let mut cursor = self.first_lba;
        let mut gap = |from: u64, to: u64| {
            let s = from.div_ceil(MIB_SECTORS) * MIB_SECTORS;
            let e = to / MIB_SECTORS * MIB_SECTORS;
            if e > s {
                out.push((s, e - s));
            }
        };
        for e in es {
            if e.start > cursor {
                gap(cursor, e.start);
            }
            cursor = cursor.max(e.start + e.size);
        }
        if self.last_lba + 1 > cursor {
            gap(cursor, self.last_lba + 1);
        }
        out
    }
}

pub(crate) fn fail(msg: impl Into<String>) -> StageError {
    StageError::Failed(msg.into())
}

/// Start a program and require success. Never echoes stdin.
pub(crate) fn run_ok(
    r: &dyn Runner,
    argv: &[&str],
    stdin: Option<&[u8]>,
) -> Result<Output, StageError> {
    let res = match stdin {
        Some(s) => r.run_with_stdin(argv, s),
        None => r.run(argv),
    };
    let o = res.map_err(|e| fail(format!("{} could not start: {e}", argv[0])))?;
    if o.status.success() {
        return Ok(o);
    }
    let err = String::from_utf8_lossy(&o.stderr);
    let err: String = err.trim().chars().take(300).collect();
    Err(fail(format!("{} failed ({}): {err}", argv[0], o.status)))
}

/// The table now on the drive; for Replace (`replace` true) a blank drive or one with a
/// non-GPT (MBR) table is an empty before-state, because the whole table is written new.
pub(crate) fn read_table_for(
    r: &dyn Runner,
    disk: &str,
    replace: bool,
) -> Result<TableView, StageError> {
    if !replace {
        return read_table(r, disk);
    }
    let gpt = matches!(
        r.run(&["sfdisk", "-J", disk]),
        Ok(o) if o.status.success()
            && serde_json::from_slice::<serde_json::Value>(&o.stdout)
                .is_ok_and(|v| v["partitiontable"]["label"].as_str() == Some("gpt"))
    );
    if gpt {
        return read_table(r, disk);
    }
    Ok(TableView {
        entries: vec![],
        first_lba: 2048,
        last_lba: 0,
    })
}

pub(crate) fn read_table(r: &dyn Runner, disk: &str) -> Result<TableView, StageError> {
    let o = run_ok(r, &["sfdisk", "-J", disk], None)?;
    let v: serde_json::Value = serde_json::from_slice(&o.stdout)
        .map_err(|_| fail("sfdisk gave no partition table (is the drive blank?)"))?;
    let pt = &v["partitiontable"];
    if pt["label"].as_str() != Some("gpt") {
        return Err(fail("the drive does not have a GPT partition table"));
    }
    let num = |x: &serde_json::Value| x.as_u64().or_else(|| x.as_str()?.parse().ok());
    let mut entries = vec![];
    for p in pt["partitions"].as_array().into_iter().flatten() {
        let node = p["node"].as_str().unwrap_or("");
        let digits: String = node
            .chars()
            .rev()
            .take_while(char::is_ascii_digit)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        entries.push(Entry {
            number: digits.parse().map_err(|_| fail("odd partition node"))?,
            start: num(&p["start"]).ok_or_else(|| fail("odd partition start"))?,
            size: num(&p["size"]).ok_or_else(|| fail("odd partition size"))?,
            typ: p["type"].as_str().unwrap_or("").to_ascii_uppercase(),
            name: p["name"].as_str().unwrap_or("").to_string(),
        });
    }
    if num(&pt["sectorsize"]).unwrap_or(512) != 512 {
        return Err(fail("only 512-byte sectors are handled"));
    }
    Ok(TableView {
        entries,
        first_lba: num(&pt["firstlba"]).unwrap_or(2048),
        last_lba: num(&pt["lastlba"]).ok_or_else(|| fail("no last sector"))?,
    })
}

pub(crate) fn role_name(role: Role) -> &'static str {
    match role {
        Role::Esp => NAME_ESP,
        Role::Boot => NAME_BOOT,
        Role::Root => NAME_ROOT,
    }
}

/// The device of a role: the reused Windows ESP by its node, ours by GPT name.
pub(crate) fn role_dev(
    setup: &DiskSetup,
    table: &TableView,
    role: Role,
) -> Result<String, StageError> {
    if role == Role::Esp
        && let Some(n) = &setup.plan.layout.reuse_esp
    {
        return Ok(dev_path(n));
    }
    // Ours is the entry with the role's name at the start the plan gave it (Replace has no
    // planned start: it made the whole table, so every pikko-* entry is ours).
    let start = create::wants(setup)
        .into_iter()
        .find(|w| w.role == role)
        .and_then(|w| w.start);
    table
        .entries
        .iter()
        .find(|e| e.name == role_name(role) && start.is_none_or(|s| e.start == s))
        .map(|e| part_node(&setup.disk, e.number))
        .ok_or_else(|| {
            fail(format!(
                "the {} partition is not on the drive",
                role_name(role)
            ))
        })
}

/// Write a file the way the journal is written: temporary file, fsync, rename,
/// fsync the folder.
pub(crate) fn write_atomic(path: &Path, body: &str) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_extension("tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(body.as_bytes())?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    std::fs::File::open(dir)?.sync_all()
}

/// `sfdisk -d` with the drive's own name blanked, so a dump compares equal
/// whatever the drive is called this time.
pub(crate) fn normalise_dump(dump: &str, disk: &str) -> String {
    dump.replace(disk, "DISK")
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Unmount the target and close the LUKS mapping, ignoring what is not there.
pub(crate) fn unmount_target(setup: &DiskSetup, r: &dyn Runner) {
    let t = setup.target.to_string_lossy().into_owned();
    if is_mounted(r, &t) {
        let _ = r.run(&["umount", "-R", &t]);
    }
    let top = setup.top_dir.to_string_lossy().into_owned();
    if is_mounted(r, &top) {
        let _ = r.run(&["umount", &top]);
    }
    if luks_active(setup, r) {
        let _ = r.run(&["cryptsetup", "close", &setup.luks_name]);
    }
}

pub(crate) fn is_mounted(r: &dyn Runner, dir: &str) -> bool {
    matches!(r.run(&["mountpoint", "-q", dir]), Ok(o) if o.status.success())
}

pub(crate) fn luks_active(setup: &DiskSetup, r: &dyn Runner) -> bool {
    matches!(r.run(&["cryptsetup", "status", &setup.luks_name]), Ok(o) if o.status.success())
}

/// Give the way back to Windows, only before the `Bootloader` stage: unmount,
/// delete our new partitions, write the saved table back and check it matches.
pub fn rollback_to_windows(setup: &DiskSetup, ctx: &Ctx) -> Result<(), StageError> {
    rollback(setup, ctx.runner, ctx.journal_path, &ctx.journal)
}

/// [`rollback_to_windows`] without an engine context (used by the tests and the
/// harness).
pub fn rollback(
    setup: &DiskSetup,
    r: &dyn Runner,
    journal_path: &Path,
    journal: &InstallJournal,
) -> Result<(), StageError> {
    rollback_detailed(setup, r, journal_path, journal).map_err(|(_, e)| e)
}

/// The disk an `sfdisk -d` dump was taken of (its `device:` line, else the
/// first partition's disk).
fn dump_device(dump: &str) -> Option<String> {
    dump.lines()
        .find_map(|l| l.strip_prefix("device:").map(|d| d.trim().to_string()))
        .or_else(|| {
            let first = dump
                .lines()
                .find(|l| l.starts_with('/') && l.contains(" : "))?;
            let dev = first.split(" : ").next()?.trim();
            let stem = dev.trim_end_matches(|c: char| c.is_ascii_digit());
            let stem = match stem.strip_suffix('p') {
                Some(d) if d.ends_with(|c: char| c.is_ascii_digit()) => d,
                _ => stem,
            };
            Some(stem.to_string())
        })
}

/// The dump with its disk's device names changed to `disk`: the same table,
/// written for the disk under the name the kernel gives it now (a restart can
/// turn sda into sdb).
pub(crate) fn rename_dump(dump: &str, disk: &str) -> String {
    let Some(from) = dump_device(dump).filter(|f| f != disk) else {
        return dump.to_string();
    };
    dump.lines()
        .map(|l| {
            if let Some(d) = l.strip_prefix("device:")
                && d.trim() == from
            {
                return format!("device: {disk}");
            }
            if let Some((dev, rest)) = l.split_once(" : ")
                && let Some(tail) = dev.trim().strip_prefix(from.as_str())
                && (tail.chars().all(|c| c.is_ascii_digit())
                    || (tail.starts_with('p') && tail[1..].chars().all(|c| c.is_ascii_digit())))
                && !tail.is_empty()
            {
                return format!("{disk}{tail} : {rest}");
            }
            l.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

/// [`rollback`], also saying whether anything was written before it stopped:
/// `Err((false, ..))` changed nothing; `Err((true, ..))` began to change the
/// table and could not finish or confirm it.
pub(crate) fn rollback_detailed(
    setup: &DiskSetup,
    r: &dyn Runner,
    journal_path: &Path,
    journal: &InstallJournal,
) -> Result<(), (bool, StageError)> {
    let before = |e: StageError| (false, e);
    let after = |e: StageError| (true, e);
    if journal.done.contains(&StageId::Bootloader)
        || journal.current.is_some_and(|c| c.0 == StageId::Bootloader)
    {
        return Err(before(fail(
            "The boot loader was already set up, so going back to Windows only is not safe \
             from here.",
        )));
    }
    if setup.advanced() {
        return Err(before(fail(
            "Advanced installs have no rollback; nothing was planned by Plutos.",
        )));
    }
    let disk = setup.disk.as_str();
    let saved = std::fs::read_to_string(journal_path.with_file_name(PTABLE_DUMP))
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| Some(journal.original.ptable_dump.clone()).filter(|s| !s.trim().is_empty()))
        .ok_or_else(|| before(fail("there is no saved partition table to put back")))?;
    // Under the disk's name now: the saved table may carry the name it had then.
    let saved = rename_dump(&saved, disk);
    unmount_target(setup, r);
    // Ours: every entry whose start was not in the saved table.
    let original_starts = dump_starts(&saved);
    let now = read_table(r, disk).map_err(before)?;
    let ours: Vec<String> = now
        .entries
        .iter()
        .filter(|e| !original_starts.contains(&e.start))
        .map(|e| e.number.to_string())
        .collect();
    if !ours.is_empty() {
        let mut argv = vec![
            "sfdisk",
            "--no-reread",
            "--no-tell-kernel",
            "--delete",
            disk,
        ];
        argv.extend(ours.iter().map(String::as_str));
        run_ok(r, &argv, None).map_err(after)?;
    }
    run_ok(
        r,
        &["sfdisk", "--no-reread", "--no-tell-kernel", disk],
        Some(saved.as_bytes()),
    )
    .map_err(after)?;
    setup.settle(r).map_err(after)?;
    let now = run_ok(r, &["sfdisk", "-d", disk], None).map_err(after)?;
    if normalise_dump(&String::from_utf8_lossy(&now.stdout), disk) != normalise_dump(&saved, disk) {
        return Err(after(fail(
            "the partition table does not match the saved one after the rollback",
        )));
    }
    Ok(())
}

fn dump_starts(dump: &str) -> Vec<u64> {
    dump.lines()
        .filter(|l| l.starts_with('/') && l.contains(" : "))
        .filter_map(|l| {
            l.split(',')
                .find_map(|kv| kv.trim().rsplit(" : ").next()?.strip_prefix("start="))
                .and_then(|v| v.trim().parse().ok())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{FreeExtent, Layout, SUBVOLS};
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;

    /// Answers `sfdisk -J` with a fixed exit code and text; counts the calls.
    struct Sfdisk(i32, &'static str, std::cell::Cell<u32>);
    impl Runner for Sfdisk {
        fn run(&self, argv: &[&str]) -> std::io::Result<Output> {
            assert_eq!(&argv[..2], ["sfdisk", "-J"], "{argv:?}");
            self.2.set(self.2.get() + 1);
            Ok(Output {
                status: ExitStatus::from_raw(self.0 << 8),
                stdout: self.1.as_bytes().to_vec(),
                stderr: vec![],
            })
        }
    }

    const GPT: &str = r#"{"partitiontable":{"label":"gpt","device":"/dev/loop9","unit":"sectors",
        "firstlba":34,"lastlba":999999,"partitions":[
        {"node":"/dev/loop9p1","start":2048,"size":204800,"type":"C12A7328-F81F-11D2-BA4B-00A0C93EC93B","name":"EFI"}]}}"#;
    const MBR: &str = r#"{"partitiontable":{"label":"dos","device":"/dev/loop9","unit":"sectors",
        "partitions":[{"node":"/dev/loop9p1","start":2048,"size":204800,"type":"7"}]}}"#;

    #[test]
    fn replace_treats_a_blank_drive_as_an_empty_table() {
        // sfdisk -J on a drive with no table exits 0 and prints nothing useful.
        for (code, text) in [(0, ""), (1, ""), (0, "{}")] {
            let r = Sfdisk(code, text, Default::default());
            let t = read_table_for(&r, "/dev/loop9", true).unwrap();
            assert!(t.entries.is_empty(), "{code} {text:?}");
            assert_eq!(t.first_lba, 2048);
        }
    }

    #[test]
    fn replace_treats_an_mbr_drive_as_an_empty_table() {
        let t = read_table_for(&Sfdisk(0, MBR, Default::default()), "/dev/loop9", true).unwrap();
        assert!(t.entries.is_empty());
    }

    #[test]
    fn replace_still_reads_a_gpt_table() {
        let t = read_table_for(&Sfdisk(0, GPT, Default::default()), "/dev/loop9", true).unwrap();
        assert_eq!(t.entries.len(), 1);
        assert_eq!(t.last_lba, 999_999);
    }

    #[test]
    fn beside_and_advanced_never_accept_a_blank_or_mbr_drive() {
        for text in ["", MBR] {
            let r = Sfdisk(0, text, Default::default());
            assert!(read_table_for(&r, "/dev/loop9", false).is_err(), "{text:?}");
        }
    }

    #[test]
    fn a_4kn_table_is_refused_when_read() {
        let text: &'static str = Box::leak(
            GPT.replace("\"unit\"", "\"sectorsize\":4096,\"unit\"")
                .into_boxed_str(),
        );
        let e = read_table(&Sfdisk(0, text, Default::default()), "/dev/loop9");
        assert!(e.is_err());
        assert!(format!("{e:?}").contains("512-byte"), "{e:?}");
    }

    fn entry(number: u32, start: u64, name: &str) -> Entry {
        Entry {
            number,
            start,
            size: 2048,
            typ: LINUX_TYPE.into(),
            name: name.into(),
        }
    }

    fn beside_setup() -> DiskSetup {
        let plan = PartitionPlan {
            ops: vec![
                DiskOp::Create {
                    role: Role::Boot,
                    size_mb: Some(1024),
                },
                DiskOp::Create {
                    role: Role::Root,
                    size_mb: None,
                },
            ],
            layout: Layout {
                subvols: SUBVOLS,
                boot_mb: 1024,
                region: Some(FreeExtent {
                    start_mb: 301,
                    size_mb: 50_000,
                }),
                reuse_esp: Some("loop9p1".into()),
            },
        };
        DiskSetup::new("/dev/loop9", plan, Path::new("/target"))
    }

    #[test]
    fn role_dev_matches_ours_by_planned_start_not_by_name_alone() {
        let setup = beside_setup();
        let boot_start = 301 * MIB_SECTORS;
        let root_start = boot_start + 1024 * MIB_SECTORS;
        // An older Pikko's partitions carry the same names, earlier on the drive.
        let table = TableView {
            entries: vec![
                entry(5, 100 * MIB_SECTORS, NAME_BOOT),
                entry(6, 200 * MIB_SECTORS, NAME_ROOT),
                entry(7, boot_start, NAME_BOOT),
                entry(8, root_start, NAME_ROOT),
            ],
            first_lba: 2048,
            last_lba: 999_999_999,
        };
        assert_eq!(
            role_dev(&setup, &table, Role::Boot).unwrap(),
            part_node("/dev/loop9", 7)
        );
        assert_eq!(
            role_dev(&setup, &table, Role::Root).unwrap(),
            part_node("/dev/loop9", 8)
        );
        // The reused Windows ESP is taken by its node, whatever the table holds.
        assert!(
            role_dev(&setup, &table, Role::Esp)
                .unwrap()
                .ends_with("loop9p1")
        );
    }

    #[test]
    fn role_dev_fails_when_ours_is_not_at_the_planned_start() {
        let setup = beside_setup();
        let table = TableView {
            entries: vec![entry(6, 200 * MIB_SECTORS, NAME_ROOT)],
            first_lba: 2048,
            last_lba: 999_999_999,
        };
        assert!(role_dev(&setup, &table, Role::Root).is_err());
    }
}

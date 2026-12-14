//! Disk stages (plan Task 26) against a scripted runner that models an `sfdisk`
//! table. The real programs run in `os/docker/install-tests/` (loop images).

use pikko_install::*;
use pikko_os_core::Runner;
use std::cell::RefCell;
use std::io;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{ExitStatus, Output};
use std::rc::Rc;

const MB: u64 = 1; // facts are in MiB
const GB: u64 = 1024;
const SEC_PER_MIB: u64 = 2048;
const DISK: &str = "/dev/loop9";
const PP: &str = "test-passphrase-Lm3#";
const LINUX_TYPE: &str = "0FC63DAF-8483-4772-8E79-3D69D8478F99";

#[derive(Clone, Debug)]
struct Ent {
    n: u32,
    start: u64,
    size: u64,
    typ: String,
    name: String,
}

fn ent(n: u32, start_mb: u64, size_mb: u64, typ: &str, name: &str) -> Ent {
    Ent {
        n,
        start: start_mb * SEC_PER_MIB,
        size: size_mb * SEC_PER_MIB,
        typ: typ.into(),
        name: name.into(),
    }
}

/// A disk with ESP, C: and Recovery, and `free_mb` unallocated after C:.
struct Model {
    ents: Vec<Ent>,
    last_lba: u64,
}

#[derive(Default)]
struct Log {
    calls: Vec<Vec<String>>,
    stdins: Vec<(Vec<String>, Vec<u8>)>,
}

struct Canned {
    model: RefCell<Model>,
    log: RefCell<Log>,
    active_luks: RefCell<bool>,
}

#[derive(Clone)]
struct Shared(Rc<Canned>);

fn status(code: i32) -> ExitStatus {
    ExitStatus::from_raw(code << 8)
}

fn out(code: i32, stdout: &str) -> Output {
    Output {
        status: status(code),
        stdout: stdout.as_bytes().to_vec(),
        stderr: vec![],
    }
}

impl Model {
    fn windows(free_mb: u64) -> Model {
        let rec_start = 301 + free_mb;
        Model {
            ents: vec![
                ent(
                    1,
                    1,
                    100,
                    "C12A7328-F81F-11D2-BA4B-00A0C93EC93B",
                    "EFI system partition",
                ),
                ent(
                    2,
                    101,
                    200,
                    "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7",
                    "Basic data partition",
                ),
                ent(
                    3,
                    rec_start,
                    100,
                    "DE94BBA4-06D1-4D40-A16A-BFD50179D6AC",
                    "Windows RE",
                ),
            ],
            last_lba: (rec_start + 100 + 1) * SEC_PER_MIB - 1,
        }
    }

    fn json(&self) -> String {
        let parts: Vec<String> = self
            .ents
            .iter()
            .map(|e| {
                format!(
                    r#"{{"node":"{DISK}p{}","start":{},"size":{},"type":"{}","name":"{}"}}"#,
                    e.n, e.start, e.size, e.typ, e.name
                )
            })
            .collect();
        format!(
            r#"{{"partitiontable":{{"label":"gpt","device":"{DISK}","unit":"sectors","firstlba":2048,"lastlba":{},"sectorsize":512,"partitions":[{}]}}}}"#,
            self.last_lba,
            parts.join(",")
        )
    }

    fn dump(&self) -> String {
        let mut s = format!("label: gpt\ndevice: {DISK}\nunit: sectors\nfirst-lba: 2048\n\n");
        for e in &self.ents {
            s += &format!(
                "{DISK}p{} : start={}, size={}, type={}, name=\"{}\"\n",
                e.n, e.start, e.size, e.typ, e.name
            );
        }
        s
    }

    fn append(&mut self, script: &str) {
        for line in script.lines().filter(|l| l.contains("start=")) {
            let f = |k: &str| {
                line.split(',')
                    .find_map(|kv| kv.trim().strip_prefix(k)?.strip_prefix('='))
                    .unwrap()
                    .trim()
                    .trim_matches('"')
                    .to_string()
            };
            let n = (1..)
                .find(|n| !self.ents.iter().any(|e| e.n == *n))
                .unwrap();
            self.ents.push(Ent {
                n,
                start: f("start").parse().unwrap(),
                size: f("size").parse().unwrap(),
                typ: f("type"),
                name: f("name"),
            });
        }
    }
}

impl Canned {
    fn shared(free_mb: u64) -> Shared {
        Shared(Rc::new(Canned {
            model: RefCell::new(Model::windows(free_mb)),
            log: RefCell::default(),
            active_luks: RefCell::new(false),
        }))
    }

    fn answer(&self, argv: &[&str], stdin: Option<&[u8]>) -> Output {
        let v: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
        let mut log = self.log.borrow_mut();
        log.calls.push(v.clone());
        if let Some(s) = stdin {
            log.stdins.push((v, s.to_vec()));
        }
        match argv {
            ["sfdisk", "-J", _] => out(0, &self.model.borrow().json()),
            ["sfdisk", "-d", _] => out(0, &self.model.borrow().dump()),
            ["sfdisk", rest @ ..] if rest.contains(&"--append") => {
                self.model
                    .borrow_mut()
                    .append(&String::from_utf8_lossy(stdin.unwrap()));
                out(0, "")
            }
            ["sfdisk", rest @ ..] if rest.contains(&"--delete") => {
                let i = rest.iter().position(|a| *a == "--delete").unwrap();
                let nums: Vec<u32> = rest[i + 2..].iter().map(|n| n.parse().unwrap()).collect();
                self.model
                    .borrow_mut()
                    .ents
                    .retain(|e| !nums.contains(&e.n));
                out(0, "")
            }
            ["sfdisk", _, _, _] if stdin.is_some() => {
                // A whole table written back from a dump.
                let mut m = self.model.borrow_mut();
                m.ents.clear();
                m.append(
                    &String::from_utf8_lossy(stdin.unwrap())
                        .replace(" : ", ", ")
                        .replace(DISK, "n"),
                );
                out(0, "")
            }
            ["cryptsetup", "status", _] => out(if *self.active_luks.borrow() { 0 } else { 4 }, ""),
            ["cryptsetup", "open", ..] => {
                *self.active_luks.borrow_mut() = true;
                out(0, "")
            }
            ["mountpoint", ..] => out(1, ""),
            _ => out(0, ""),
        }
    }

    fn calls(&self) -> Vec<Vec<String>> {
        self.log.borrow().calls.clone()
    }
}

impl Runner for Shared {
    fn run(&self, argv: &[&str]) -> io::Result<Output> {
        Ok(self.0.answer(argv, None))
    }
    fn run_with_stdin(&self, argv: &[&str], stdin: &[u8]) -> io::Result<Output> {
        Ok(self.0.answer(argv, Some(stdin)))
    }
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pikko-disk-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn facts(free_mb: u64) -> DiskFacts {
    let part = |node: &str, start, size, kind| PartFacts {
        node: node.into(),
        start_mb: start,
        size_mb: size,
        kind,
        encrypted: Encrypted::No,
    };
    DiskFacts {
        id: DISK.into(),
        name: "image".into(),
        size_mb: 301 + free_mb + 101,
        table: Table::Gpt,
        partitions: vec![
            part("loop9p1", 1, 100 * MB, PartKind::Esp),
            part(
                "loop9p2",
                101,
                200 * MB,
                PartKind::WindowsNtfs { used_mb: 100 },
            ),
            part(
                "loop9p3",
                301 + free_mb,
                100 * MB,
                PartKind::WindowsRecovery,
            ),
        ],
        free: vec![FreeExtent {
            start_mb: 301,
            size_mb: free_mb,
        }],
        removable: false,
        uefi_boot: true,
    }
}

fn beside_plan(free_mb: u64) -> PartitionPlan {
    plan(
        &Mode::Beside {
            windows_node: "loop9p2".into(),
            linux_mb: MIN_LINUX_MB,
        },
        &facts(free_mb),
    )
    .expect("plan")
}

fn answers(encrypt: bool) -> Answers {
    Answers {
        locale: "en_US.UTF-8".into(),
        keyboard: "us".into(),
        timezone: "UTC".into(),
        hostname: "h".into(),
        login: "u".into(),
        full_name: "U".into(),
        picture: None,
        encrypt,
        drivers: false,
        testing: false,
    }
}

fn journal(c: &Shared, encrypt: bool, free_mb: u64) -> InstallJournal {
    InstallJournal::new(
        Mode::Beside {
            windows_node: "loop9p2".into(),
            linux_mb: MIN_LINUX_MB,
        },
        OriginalFacts {
            disk_id: DISK.into(),
            disk_size_mb: 301 + free_mb + 101,
            ptable_dump: c.0.model.borrow().dump(),
        },
        answers(encrypt),
        0,
    )
}

fn setup_in(dir: &std::path::Path, plan: PartitionPlan) -> DiskSetup {
    let mut s = DiskSetup::new(DISK, plan, &dir.join("target"));
    s.top_dir = dir.join("top");
    s.wait_for_nodes = false;
    s
}

fn engine(setup: &DiskSetup, c: &Shared, dir: &std::path::Path) -> Engine {
    Engine::new(setup.stages(), Box::new(c.clone()), dir.join(ESP_JOURNAL))
}

fn argv_text(c: &Canned) -> String {
    c.calls()
        .iter()
        .map(|a| a.join(" "))
        .collect::<Vec<_>>()
        .join("\n")
}

const FREE: u64 = 42 * GB;

#[test]
fn stages_are_in_the_engine_order() {
    let c = Canned::shared(FREE);
    let setup = setup_in(&tmp("order"), beside_plan(FREE));
    let ids: Vec<_> = setup.stages().iter().map(|s| s.id()).collect();
    assert_eq!(
        ids,
        [
            StageId::SavePtable,
            StageId::CreatePartitions,
            StageId::Format,
            StageId::MountTarget
        ]
    );
    drop(c);
}

#[test]
fn installer_never_runs_ntfsresize_or_edits_existing_entries() {
    let c = Canned::shared(FREE);
    let dir = tmp("noresize");
    let setup = setup_in(&dir, beside_plan(FREE));
    let before: Vec<Ent> = c.0.model.borrow().ents.clone();
    let mut j = journal(&c, false, FREE);
    engine(&setup, &c, &dir).run(&mut j, &|_| {}).expect("run");
    let text = argv_text(&c.0);
    assert!(!text.contains("ntfsresize"), "{text}");
    assert!(
        !text.contains("ntfsfix") && !text.contains("ntfs-3g"),
        "{text}"
    );
    assert!(!text.contains("--delete"), "{text}");
    // Existing entries are exactly as they were; ours were added.
    let after = c.0.model.borrow().ents.clone();
    for b in &before {
        let a = after.iter().find(|e| e.n == b.n).expect("entry kept");
        assert_eq!(
            (a.start, a.size, &a.typ, &a.name),
            (b.start, b.size, &b.typ, &b.name)
        );
    }
    assert_eq!(after.len(), before.len() + 2);
    // Nothing is ever mkfs'd on an existing partition: only our two.
    for call in c.0.calls() {
        if call[0].starts_with("mkfs") {
            let d = call.last().unwrap();
            assert!(d.ends_with("p4") || d.ends_with("p5"), "{call:?}");
        }
    }
    // Our partitions are exactly in the free extent, boot then root.
    let boot = after.iter().find(|e| e.name == "pikko-boot").unwrap();
    let root = after.iter().find(|e| e.name == "pikko-root").unwrap();
    assert_eq!(boot.start, 301 * SEC_PER_MIB);
    assert_eq!(boot.size, BOOT_MB * SEC_PER_MIB);
    assert_eq!(root.start, boot.start + boot.size);
    assert_eq!(root.size, (MIN_LINUX_MB - BOOT_MB) * SEC_PER_MIB);
    assert_eq!(boot.typ, LINUX_TYPE);
    // The ESP is never formatted, the saved dump sits next to the journal.
    assert!(!argv_text(&c.0).contains("mkfs.vfat"));
    assert_eq!(
        std::fs::read_to_string(dir.join("EFI/pikko-install/ptable.dump")).unwrap(),
        j.original.ptable_dump
    );
}

#[test]
fn create_refuses_when_free_space_is_not_enough() {
    // The planner is given a big gap; the disk really has less (it changed).
    let plan = beside_plan(FREE);
    let c = Canned::shared(10 * GB);
    let dir = tmp("nospace");
    let setup = setup_in(&dir, plan);
    let mut j = journal(&c, false, 10 * GB);
    let before = c.0.model.borrow().dump();
    let err = engine(&setup, &c, &dir).run(&mut j, &|_| {}).unwrap_err();
    let want = Refusal::NotEnoughSpace {
        need_mb: MIN_LINUX_MB,
        have_mb: 10 * GB,
    }
    .words();
    assert_eq!(err, StageError::Failed(want));
    assert!(!argv_text(&c.0).contains("--append"));
    assert_eq!(c.0.model.borrow().dump(), before, "table unchanged");
    assert_eq!(j.current.map(|c| c.0), Some(StageId::CreatePartitions));
}

#[test]
fn create_is_idempotent_by_observation() {
    let c = Canned::shared(FREE);
    let dir = tmp("idem");
    let setup = setup_in(&dir, beside_plan(FREE));
    let mut j = journal(&c, false, FREE);
    // First run: the table is written and CreatePartitions is marked done.
    let mut e = Engine::new(
        setup
            .stages()
            .into_iter()
            .filter(|s| matches!(s.id(), StageId::SavePtable | StageId::CreatePartitions))
            .collect(),
        Box::new(c.clone()),
        dir.join(ESP_JOURNAL),
    );
    e.run(&mut j, &|_| {}).unwrap();
    let appends = |c: &Canned| {
        c.calls()
            .iter()
            .filter(|a| a.contains(&"--append".to_string()))
            .count()
    };
    assert_eq!(appends(&c.0), 1);
    // A journal that says CreatePartitions never finished: resume writes nothing more.
    j.done.retain(|s| *s != StageId::CreatePartitions);
    j.current = Some((StageId::CreatePartitions, 0));
    let mut e = Engine::new(
        setup
            .stages()
            .into_iter()
            .filter(|s| matches!(s.id(), StageId::SavePtable | StageId::CreatePartitions))
            .collect(),
        Box::new(c.clone()),
        dir.join(ESP_JOURNAL),
    );
    e.run(&mut j, &|_| {}).unwrap();
    assert_eq!(appends(&c.0), 1, "no second write");
}

#[test]
fn luks_passphrase_never_in_argv_or_journal() {
    let c = Canned::shared(FREE);
    let dir = tmp("luks");
    let setup = setup_in(&dir, beside_plan(FREE));
    let mut j = journal(&c, true, FREE);
    let mut e = engine(&setup, &c, &dir);
    // Asked for first: nothing runs until the passphrase is there.
    let err = e.run(&mut j, &|_| {}).unwrap_err();
    assert_eq!(
        err,
        StageError::Paused(PauseReason::NeedSecrets(vec![SecretKind::LuksPassphrase]))
    );
    assert!(
        !argv_text(&c.0).contains("cryptsetup") && !argv_text(&c.0).contains("mkfs"),
        "nothing was formatted without the passphrase"
    );
    e.secrets_mut().set(SecretKind::LuksPassphrase, PP.into());
    e.run(&mut j, &|_| {}).expect("run");
    let text = argv_text(&c.0);
    assert!(!text.contains(PP), "{text}");
    assert!(
        text.contains("cryptsetup luksFormat --type luks2"),
        "{text}"
    );
    assert!(text.contains("--key-file -"), "{text}");
    let piped: Vec<_> =
        c.0.log
            .borrow()
            .stdins
            .iter()
            .filter(|(a, _)| a[0] == "cryptsetup")
            .cloned()
            .collect();
    assert!(
        piped.len() >= 2,
        "format and open both read the key from stdin"
    );
    assert!(piped.iter().all(|(_, s)| s == PP.as_bytes()));
    for f in walk(&dir) {
        let body = std::fs::read(&f).unwrap();
        assert!(!String::from_utf8_lossy(&body).contains(PP), "{f:?}");
    }
    // btrfs goes on the opened mapper, never the raw partition.
    assert!(
        text.contains("mkfs.btrfs -q -f -L pikko-root /dev/mapper/pikko-root"),
        "{text}"
    );
}

fn walk(d: &std::path::Path) -> Vec<PathBuf> {
    let mut v = vec![];
    for e in std::fs::read_dir(d).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            v.extend(walk(&p));
        } else {
            v.push(p);
        }
    }
    v
}

#[test]
fn format_and_mount_need_the_passphrase_only_when_encrypting() {
    let c = Canned::shared(FREE);
    let setup = setup_in(&tmp("needs"), beside_plan(FREE));
    let plain = journal(&c, false, FREE);
    let enc = journal(&c, true, FREE);
    for s in setup.stages() {
        let want_enc = matches!(s.id(), StageId::Format | StageId::MountTarget);
        assert!(s.needs(&plain).is_empty(), "{:?}", s.id());
        assert_eq!(!s.needs(&enc).is_empty(), want_enc, "{:?}", s.id());
    }
}

#[test]
fn layout_makes_the_eight_subvolumes_and_mounts_them() {
    let c = Canned::shared(FREE);
    let dir = tmp("layout");
    let setup = setup_in(&dir, beside_plan(FREE));
    let mut j = journal(&c, false, FREE);
    engine(&setup, &c, &dir).run(&mut j, &|_| {}).expect("run");
    let text = argv_text(&c.0);
    for sv in SUBVOLS {
        assert!(
            text.contains("btrfs -q subvolume create") && text.contains(&format!("/{sv}")),
            "{sv}"
        );
        assert!(text.contains(&format!("-o subvol={sv} ")), "mount {sv}");
    }
    assert!(
        text.contains("mkfs.ext4 -q -F -L pikko-boot /dev/loop9p4"),
        "{text}"
    );
    // The ESP is mounted at /boot/efi and was never made.
    assert!(text.contains("/dev/loop9p1") && text.contains("boot/efi"));
}

#[test]
fn mount_refuses_the_real_root() {
    let c = Canned::shared(FREE);
    let dir = tmp("root");
    let mut setup = setup_in(&dir, beside_plan(FREE));
    setup.target = PathBuf::from("/");
    let mut j = journal(&c, false, FREE);
    let err = engine(&setup, &c, &dir).run(&mut j, &|_| {}).unwrap_err();
    assert!(matches!(err, StageError::Failed(_)), "{err:?}");
    assert!(!argv_text(&c.0).contains("mount -o"), "never mounts over /");
}

#[test]
fn rollback_restores_table_and_refuses_after_bootloader() {
    let c = Canned::shared(FREE);
    let dir = tmp("rollback");
    let setup = setup_in(&dir, beside_plan(FREE));
    let mut j = journal(&c, false, FREE);
    let saved = j.original.ptable_dump.clone();
    engine(&setup, &c, &dir).run(&mut j, &|_| {}).expect("run");
    assert_ne!(c.0.model.borrow().dump(), saved);
    // Too late once the bootloader has run.
    let mut late = j.clone();
    late.done.push(StageId::Bootloader);
    let err = rollback_with(&setup, &c, &dir.join(ESP_JOURNAL), &late).unwrap_err();
    assert!(matches!(err, StageError::Failed(_)));
    // Before it: ours are deleted by number and the saved dump is written back.
    rollback_with(&setup, &c, &dir.join(ESP_JOURNAL), &j).expect("rollback");
    let text = argv_text(&c.0);
    assert!(text.contains("--delete /dev/loop9 4 5"), "{text}");
    assert!(!text.contains("ntfsresize"));
}

fn rollback_with(
    setup: &DiskSetup,
    c: &Shared,
    journal_path: &std::path::Path,
    j: &InstallJournal,
) -> Result<(), StageError> {
    pikko_install::disk::rollback(setup, c, journal_path, j)
}

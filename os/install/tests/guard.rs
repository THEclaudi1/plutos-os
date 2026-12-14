//! Task 29: pausing (power, stick), the sleep lock's argv and the failure
//! report. Everything here is pure: a fake `/sys` tree, stub stages, a
//! recording runner. The real logind, the real stick pull in QEMU and the real
//! rollback on a loop disk are in `os/docker/install-tests/t_hard.sh`.

use pikko_install::guard::*;
use pikko_install::*;
use pikko_os_core::Recorder;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

const ALL: [StageId; 9] = [
    StageId::Checks,
    StageId::SavePtable,
    StageId::CreatePartitions,
    StageId::Format,
    StageId::MountTarget,
    StageId::CopySystem,
    StageId::Configure,
    StageId::Bootloader,
    StageId::Finish,
];

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pikko-guard-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn put(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// A fake `/sys/class/power_supply` with one laptop battery and one charger.
fn laptop(root: &Path, percent: u8, on_ac: bool) {
    let ps = "sys/class/power_supply";
    put(root, &format!("{ps}/BAT0/type"), "Battery\n");
    put(
        root,
        &format!("{ps}/BAT0/capacity"),
        &format!("{percent}\n"),
    );
    put(root, &format!("{ps}/AC/type"), "Mains\n");
    put(
        root,
        &format!("{ps}/AC/online"),
        if on_ac { "1\n" } else { "0\n" },
    );
}

fn journal() -> InstallJournal {
    InstallJournal::new(
        Mode::Replace {
            disk_id: "sda".into(),
            typed_name: "x".into(),
        },
        OriginalFacts {
            disk_id: "sda".into(),
            disk_size_mb: 100_000,
            ptable_dump: "label: gpt\ndevice: /dev/sda\nunit: sectors\n\n".into(),
        },
        Answers {
            locale: "en_US.UTF-8".into(),
            keyboard: "us".into(),
            timezone: "UTC".into(),
            hostname: "pikko".into(),
            login: "tester".into(),
            full_name: "Tester".into(),
            picture: None,
            encrypt: false,
            drivers: false,
            testing: false,
        },
        0,
    )
}

type Runs = Rc<RefCell<Vec<(StageId, u64)>>>;
type Hook = Rc<dyn Fn(StageId, u64)>;

/// Reports `units` one at a time, calling `hook(id, unit)` before each report.
struct Counting {
    id: StageId,
    units: u64,
    safe: bool,
    fail_at: Option<u64>,
    hook: Hook,
    runs: Runs,
}

impl Stage for Counting {
    fn id(&self) -> StageId {
        self.id
    }
    fn needs(&self, _: &InstallJournal) -> &'static [SecretKind] {
        &[]
    }
    fn run(&self, ctx: &mut Ctx, from: u64) -> Result<(), StageError> {
        self.runs.borrow_mut().push((self.id, from));
        for u in (from + 1)..=self.units {
            (self.hook)(self.id, u);
            if self.fail_at == Some(u) {
                return Err(StageError::Failed("a read failed".into()));
            }
            ctx.report(u)?;
        }
        Ok(())
    }
    fn safe_point(&self) -> bool {
        self.safe
    }
}

struct Rig {
    dir: PathBuf,
    runs: Runs,
    hook: Hook,
    units: u64,
    fail: Option<(StageId, u64)>,
    unsafe_stage: Option<StageId>,
}

impl Rig {
    fn new(name: &str) -> Rig {
        Rig {
            dir: tmp(name),
            runs: Rc::default(),
            hook: Rc::new(|_, _| {}),
            units: 3,
            fail: None,
            unsafe_stage: None,
        }
    }
    fn journal_path(&self) -> PathBuf {
        self.dir.join("esp/EFI/pikko-install/journal.json")
    }
    fn engine(&self, guards: Vec<Box<dyn Guard>>) -> Engine {
        let stages = ALL
            .iter()
            .map(|&id| {
                Box::new(Counting {
                    id,
                    units: self.units,
                    safe: self.unsafe_stage != Some(id),
                    fail_at: self.fail.filter(|f| f.0 == id).map(|f| f.1),
                    hook: self.hook.clone(),
                    runs: self.runs.clone(),
                }) as Box<dyn Stage>
            })
            .collect();
        Engine::new(stages, Box::new(Recorder::new()), self.journal_path()).with_guards(guards)
    }
    fn power(&self) -> Box<dyn Guard> {
        Box::new(PowerWatch::with_root(self.dir.join("sysroot")))
    }
    fn runs_of(&self, id: StageId) -> Vec<u64> {
        self.runs
            .borrow()
            .iter()
            .filter(|r| r.0 == id)
            .map(|r| r.1)
            .collect()
    }
}

#[test]
fn unplugged_below_50_pauses_at_next_safe_point() {
    let mut rig = Rig::new("unplug");
    let root = rig.dir.join("sysroot");
    laptop(&root, 80, true);
    // The charger is pulled and the battery is at 30% while SavePtable runs.
    {
        let root = root.clone();
        rig.hook = Rc::new(move |id, unit| {
            if id == StageId::SavePtable && unit == 2 {
                laptop(&root, 30, false);
            }
        });
    }
    let mut j = journal();
    let mut e = rig.engine(vec![rig.power()]);
    let r = e.run(&mut j, &|_| {});
    assert_eq!(r, Err(StageError::Paused(PauseReason::PlugIn)));
    // It stopped at the report right after unit 2 (the next safe point), not later.
    assert_eq!(j.done, vec![StageId::Checks]);
    assert_eq!(j.current, Some((StageId::SavePtable, 2)));
    let saved = InstallJournal::load(&rig.journal_path()).unwrap().unwrap();
    assert_eq!(saved.current, Some((StageId::SavePtable, 2)));
    assert_eq!(rig.runs_of(StageId::CreatePartitions), Vec::<u64>::new());

    // Still unplugged: it stays paused, before any stage starts again.
    let mut e = rig.engine(vec![rig.power()]);
    assert_eq!(
        e.run(&mut j, &|_| {}),
        Err(StageError::Paused(PauseReason::PlugIn))
    );
    assert_eq!(rig.runs_of(StageId::SavePtable), vec![0]);

    // Plugged in: carries on from unit 2 and finishes.
    laptop(&root, 30, true);
    let mut e = rig.engine(vec![rig.power()]);
    e.run(&mut j, &|_| {}).unwrap();
    assert_eq!(rig.runs_of(StageId::SavePtable), vec![0, 2]);
    assert_eq!(j.done, ALL.to_vec());
}

#[test]
fn a_stage_that_cannot_be_stopped_is_finished_first() {
    let mut rig = Rig::new("unsafe");
    rig.unsafe_stage = Some(StageId::Bootloader);
    let root = rig.dir.join("sysroot");
    laptop(&root, 80, true);
    {
        let root = root.clone();
        rig.hook = Rc::new(move |id, unit| {
            if id == StageId::Bootloader && unit == 1 {
                laptop(&root, 20, false);
            }
        });
    }
    let mut j = journal();
    let mut e = rig.engine(vec![rig.power()]);
    let r = e.run(&mut j, &|_| {});
    // Bootloader ran to its end (all 3 units), then the pause came before Finish.
    assert_eq!(r, Err(StageError::Paused(PauseReason::PlugIn)));
    assert!(j.done.contains(&StageId::Bootloader));
    assert!(!j.done.contains(&StageId::Finish));
    assert_eq!(rig.runs_of(StageId::Bootloader), vec![0]);
}

#[test]
fn no_battery_never_pauses() {
    let rig = Rig::new("nobattery");
    let root = rig.dir.join("sysroot");
    // No power_supply folder at all (a desktop, a container, a VM).
    std::fs::create_dir_all(&root).unwrap();
    assert_eq!(PowerWatch::with_root(&root).check(), None);
    // Only a charger that reads "offline" is still no battery.
    put(&root, "sys/class/power_supply/AC/type", "Mains\n");
    put(&root, "sys/class/power_supply/AC/online", "0\n");
    assert_eq!(PowerWatch::with_root(&root).check(), None);
    // A mouse's battery (scope Device) at 5% does not count.
    let m = "sys/class/power_supply/hid-mouse";
    put(&root, &format!("{m}/type"), "Battery\n");
    put(&root, &format!("{m}/scope"), "Device\n");
    put(&root, &format!("{m}/capacity"), "5\n");
    assert_eq!(PowerWatch::with_root(&root).check(), None);
    // And a whole install goes through.
    let mut j = journal();
    let mut e = rig.engine(vec![rig.power()]);
    e.run(&mut j, &|_| {}).unwrap();
    assert_eq!(j.done, ALL.to_vec());
}

#[test]
fn power_rule_is_the_shared_one() {
    let rig = Rig::new("rule");
    let root = rig.dir.join("sysroot");
    let w = PowerWatch::with_root(&root);
    laptop(&root, 50, false);
    assert_eq!(w.check(), Some(PauseReason::PlugIn), "50% is not above 50%");
    laptop(&root, 51, false);
    assert_eq!(w.check(), None);
    laptop(&root, 10, true);
    assert_eq!(w.check(), None, "on mains at any level");
}

#[test]
fn stick_pulled_mid_stage_pauses_and_a_failed_read_counts_as_a_pause() {
    let mut rig = Rig::new("stick");
    let root = rig.dir.join("sysroot");
    put(&root, "sys/class/block/sdb/size", "1\n");
    put(&root, "sys/class/block/sdb1/size", "1\n");
    {
        let root = root.clone();
        rig.hook = Rc::new(move |id, unit| {
            if id == StageId::CopySystem && unit == 2 {
                std::fs::remove_dir_all(root.join("sys/class/block/sdb")).unwrap();
            }
        });
    }
    let guard = || -> Vec<Box<dyn Guard>> { vec![Box::new(MediumWatch::new(&root, "sdb"))] };
    let mut j = journal();
    let mut e = rig.engine(guard());
    assert_eq!(
        e.run(&mut j, &|_| {}),
        Err(StageError::Paused(PauseReason::PutStickBack))
    );
    assert_eq!(j.current, Some((StageId::CopySystem, 2)));
    assert!(j.done.contains(&StageId::MountTarget));

    // The same pull, but the read itself fails first (no copy in memory): still a pause.
    let mut rig = Rig::new("stick-read");
    let root = rig.dir.join("sysroot");
    put(&root, "sys/class/block/sdb/size", "1\n");
    {
        let root = root.clone();
        rig.hook = Rc::new(move |id, unit| {
            if id == StageId::CopySystem && unit == 2 {
                let _ = std::fs::remove_dir_all(root.join("sys/class/block/sdb"));
            }
        });
    }
    rig.fail = Some((StageId::CopySystem, 2));
    let mut j = journal();
    let mut e = rig.engine(vec![Box::new(MediumWatch::new(&root, "sdb"))]);
    assert_eq!(
        e.run(&mut j, &|_| {}),
        Err(StageError::Paused(PauseReason::PutStickBack))
    );
    assert_eq!(j.current, Some((StageId::CopySystem, 1)));
    // A failure with the stick still in is a failure.
    let mut rig = Rig::new("stick-fail");
    let root = rig.dir.join("sysroot");
    put(&root, "sys/class/block/sdb/size", "1\n");
    rig.fail = Some((StageId::Format, 1));
    let mut j = journal();
    let mut e = rig.engine(vec![Box::new(MediumWatch::new(&root, "sdb"))]);
    assert_eq!(
        e.run(&mut j, &|_| {}),
        Err(StageError::Failed("a read failed".into()))
    );
}

#[test]
fn no_completed_stage_runs_twice() {
    // Pause at every stage boundary and at the middle of every stage, over and
    // over, each time with a brand new engine that reads the saved journal.
    let mut rig = Rig::new("twice");
    rig.units = 4;
    let root = rig.dir.join("sysroot");
    laptop(&root, 90, true);
    let flips = Rc::new(Cell::new(0u32));
    {
        let (root, flips) = (root.clone(), flips.clone());
        rig.hook = Rc::new(move |_, unit| {
            // Unplug at unit 2 of every stage (plugging in again happens below).
            if unit == 2 {
                laptop(&root, 20, false);
                flips.set(flips.get() + 1);
            }
        });
    }
    let mut pauses = 0;
    let mut j = journal();
    loop {
        let mut e = rig.engine(vec![rig.power()]);
        match e.run(&mut j, &|_| {}) {
            Ok(()) => break,
            Err(StageError::Paused(PauseReason::PlugIn)) => {
                pauses += 1;
                assert!(pauses < 100, "stuck");
                // The next process starts from the journal on disk, plugged in.
                j = InstallJournal::load(&rig.journal_path()).unwrap().unwrap();
                laptop(&root, 20, true);
            }
            Err(e) => panic!("{e:?}"),
        }
    }
    assert_eq!(j.done, ALL.to_vec());
    assert!(pauses >= ALL.len(), "paused {pauses} times");
    for id in ALL {
        let starts = rig.runs_of(id);
        // Started from the beginning once, resumed from the saved unit once,
        // and never started again after it completed.
        assert_eq!(starts, vec![0, 2], "{id:?}");
    }
    // After Finish, a further run starts nothing.
    let before = rig.runs.borrow().len();
    let mut e = rig.engine(vec![rig.power()]);
    e.run(&mut j, &|_| {}).unwrap();
    assert_eq!(rig.runs.borrow().len(), before);
}

#[test]
fn medium_watch_finds_the_stick_and_names_its_disk() {
    assert_eq!(disk_of("sdb1"), "sdb");
    assert_eq!(disk_of("sdb"), "sdb");
    assert_eq!(disk_of("vda12"), "vda");
    assert_eq!(disk_of("nvme0n1p2"), "nvme0n1");
    assert_eq!(disk_of("mmcblk0p1"), "mmcblk0");
    assert_eq!(disk_of("sr0"), "sr0");
    assert_eq!(disk_of("loop0"), "loop0");
    let mounts =
        "overlay / overlay rw 0 0\n/dev/sdb1 /cdrom iso9660 ro 0 0\n/dev/sda2 /mnt ext4 rw 0 0\n";
    assert_eq!(medium_node(mounts).as_deref(), Some("sdb"));
    assert_eq!(medium_node("overlay / overlay rw 0 0\n"), None);

    let d = tmp("medium");
    put(&d, "proc/mounts", mounts);
    put(&d, "proc/cmdline", "boot=casper quiet splash");
    put(&d, "sys/class/block/sdb/size", "1\n");
    let w = MediumWatch::detect(&d).unwrap();
    assert_eq!(w.device(), "sdb");
    assert_eq!(w.check(), None);
    std::fs::remove_dir_all(d.join("sys/class/block/sdb")).unwrap();
    assert_eq!(w.check(), Some(PauseReason::PutStickBack));
    // Put it back and it is fine again.
    put(&d, "sys/class/block/sdb/size", "1\n");
    assert_eq!(w.check(), None);
    // A session started with toram does not need the stick.
    put(&d, "proc/cmdline", "boot=casper toram quiet");
    std::fs::remove_dir_all(d.join("sys/class/block/sdb")).unwrap();
    let w = MediumWatch::detect(&d).unwrap();
    assert_eq!(w.check(), None);
    // Not a live session: nothing to watch.
    put(&d, "proc/mounts", "overlay / overlay rw 0 0\n");
    assert!(MediumWatch::detect(&d).is_none());
}

#[test]
fn medium_watch_follows_the_by_label_link_casper_mounts() {
    // Casper mounts the stick as /dev/disk/by-label/PIKKO_OS, a link to the partition node.
    let d = tmp("medium-label");
    put(&d, "dev/sdb1", "");
    std::fs::create_dir_all(d.join("dev/disk/by-label")).unwrap();
    std::os::unix::fs::symlink("../../sdb1", d.join("dev/disk/by-label/PIKKO_OS")).unwrap();
    put(
        &d,
        "proc/mounts",
        "overlay / overlay rw 0 0\n/dev/disk/by-label/PIKKO_OS /cdrom iso9660 ro 0 0\n",
    );
    put(&d, "proc/cmdline", "boot=casper quiet");
    put(&d, "sys/class/block/sdb/size", "1\n");
    let w = MediumWatch::detect(&d).unwrap();
    assert_eq!(w.device(), "sdb");
    assert_eq!(
        w.check(),
        None,
        "a present stick must not pause the install"
    );
    std::fs::remove_dir_all(d.join("sys/class/block/sdb")).unwrap();
    assert_eq!(w.check(), Some(PauseReason::PutStickBack));
}

#[test]
fn stick_policy_follows_spike_a() {
    // toram survives a pull: nothing to do.
    assert_eq!(
        stick_policy("boot=casper toram", 100, 1100),
        StickPolicy::Toram
    );
    // Plenty of free memory: copy the image in first.
    assert_eq!(
        stick_policy("boot=casper quiet", 8000, 1100),
        StickPolicy::CopyToRam
    );
    // Not enough for the image plus headroom: read the stick (pause and resume).
    assert_eq!(
        stick_policy("boot=casper quiet", 2000, 1100),
        StickPolicy::Reattach
    );
    assert_eq!(
        mem_available_mb("MemTotal: 8000000 kB\nMemAvailable:    2097152 kB\n"),
        Some(2048)
    );
    assert_eq!(mem_available_mb("MemTotal: 1 kB\n"), None);
}

#[test]
fn copy_to_ram_uses_one_fixed_cp() {
    let d = tmp("ram");
    let r = Recorder::new();
    let dst = copy_squashfs_to_ram(&r, Path::new("/cdrom/casper/filesystem.squashfs"), &d).unwrap();
    assert_eq!(dst, d.join("filesystem.squashfs"));
    let calls = r.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0][0], "cp");
    assert!(calls[0].contains(&"--reflink=never".to_string()));
}

#[test]
fn inhibit_asks_logind_to_block_sleep_idle_and_lid() {
    assert_eq!(INHIBIT_WHAT, "sleep:idle:handle-lid-switch");
    let argv = inhibit_argv();
    assert_eq!(argv[0], "systemd-inhibit");
    assert!(argv.contains(&"--what=sleep:idle:handle-lid-switch".to_string()));
    assert!(argv.contains(&"--mode=block".to_string()));
    assert_eq!(&argv[argv.len() - 2..], ["sleep", "infinity"]);
    // Nothing in the argv can come from a caller: it is the same every time.
    assert_eq!(argv, inhibit_argv());
}

fn setup_for(disk: &str) -> DiskSetup {
    let plan = PartitionPlan {
        ops: vec![
            DiskOp::SavePtable,
            DiskOp::Create {
                role: Role::Boot,
                size_mb: Some(1),
            },
        ],
        layout: Layout {
            subvols: SUBVOLS,
            boot_mb: BOOT_MB,
            region: None,
            reuse_esp: None,
        },
    };
    DiskSetup::new(disk, plan, Path::new("/tmp/pikko-guard-target"))
}

const BANNED: [&str; 6] = ["GPT", "ESP", "LUKS", "subvolume", "initramfs", "grub"];

fn assert_plain(words: &str) {
    for b in BANNED {
        assert!(
            !words.to_lowercase().contains(&b.to_lowercase()),
            "'{b}' in user words: {words}"
        );
    }
}

#[test]
fn failure_before_anything_changed_has_nothing_to_undo_and_saves_the_log() {
    let d = tmp("fail-early");
    let jp = d.join("EFI/pikko-install/journal.json");
    let mut j = journal();
    j.done = vec![StageId::Checks];
    j.current = Some((StageId::SavePtable, 0));
    let r = Recorder::new();
    let err = StageError::Failed("sfdisk failed".into());
    let rep = failure_report(
        &setup_for("/dev/loop9"),
        &r,
        &jp,
        &j,
        &err,
        &["line one".to_string(), "line two".to_string()],
    );
    assert_eq!(rep.rollback, RollbackOutcome::NothingToUndo);
    assert!(r.calls().is_empty(), "no program was started");
    let p = rep.log_on_esp.unwrap();
    assert_eq!(p, d.join("EFI/pikko-install").join(LOG_FILE));
    let text = std::fs::read_to_string(p).unwrap();
    assert!(text.contains("sfdisk failed") && text.contains("line two"));
    assert!(text.contains("Checks"));
    assert_plain(&rep.words);
    assert!(rep.words.contains("Save log"));
}

#[test]
fn after_the_bootloader_started_rollback_is_not_allowed_and_the_log_is_still_saved() {
    let d = tmp("fail-late");
    let jp = d.join("EFI/pikko-install/journal.json");
    let mut j = journal();
    j.done = ALL[..7].to_vec();
    j.current = Some((StageId::Bootloader, 1));
    let r = Recorder::new();
    let rep = failure_report(
        &setup_for("/dev/loop9"),
        &r,
        &jp,
        &j,
        &StageError::Failed("efibootmgr failed".into()),
        &[],
    );
    assert!(matches!(rep.rollback, RollbackOutcome::NotAllowed(_)));
    assert!(
        r.calls().iter().all(|c| c[0] != "sfdisk"),
        "nothing was written to the table"
    );
    assert!(rep.log_on_esp.is_some());
    assert_plain(&rep.words);
    assert!(rep.words.contains("left the drive as it is"));
}

#[test]
fn log_goes_to_any_writable_drive_the_person_picks() {
    let d = tmp("save-log");
    let j = journal();
    let p = save_log_to(
        &d,
        &j,
        &StageError::Failed("it broke".into()),
        &["a note".to_string()],
    )
    .unwrap();
    assert_eq!(p, d.join(LOG_FILE));
    assert!(std::fs::read_to_string(p).unwrap().contains("a note"));

    let mounts = "\
overlay / overlay rw 0 0
/dev/sdb1 /cdrom iso9660 ro 0 0
/dev/loop3 /snap/x squashfs ro 0 0
/dev/sdc1 /media/pikko/USBDISK vfat rw,nosuid 0 0
/dev/sdd1 /media/pikko/READONLY vfat ro 0 0
/dev/sda3 /target ext4 rw 0 0
/dev/sda4 /target/boot ext4 rw 0 0
tmpfs /run tmpfs rw 0 0
";
    assert_eq!(
        writable_drives(mounts, Path::new("/target")),
        vec![PathBuf::from("/media/pikko/USBDISK")]
    );
}

#[test]
fn logs_never_carry_a_secret_the_engine_holds() {
    // The log is built from the journal (no secrets by construction) and the
    // lines the stages wrote. Prove the journal text has no password field.
    let j = journal();
    let text = serde_json::to_string(&j).unwrap().to_lowercase();
    assert!(!text.contains("password") && !text.contains("passphrase"));
}

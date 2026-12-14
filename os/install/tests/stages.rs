use pikko_install::*;
use pikko_os_core::Recorder;
use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::rc::Rc;

const GB: u64 = 1024;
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
const PW: &str = "test-password-Zq7!";
const PP: &str = "test-passphrase-Lm3#";

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("pikko-stages-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn part(node: &str, start: u64, size: u64, kind: PartKind) -> PartFacts {
    PartFacts {
        node: node.into(),
        start_mb: start,
        size_mb: size,
        kind,
        encrypted: Encrypted::No,
    }
}

fn windows_disk() -> DiskFacts {
    DiskFacts {
        id: "nvme0n1".into(),
        name: "Samsung SSD 980".into(),
        size_mb: 300 * GB,
        table: Table::Gpt,
        partitions: vec![
            part("nvme0n1p1", 1, 260, PartKind::Esp),
            part(
                "nvme0n1p2",
                261,
                199 * GB,
                PartKind::WindowsNtfs { used_mb: 80 * GB },
            ),
            part("nvme0n1p3", 199 * GB + 261, 800, PartKind::WindowsRecovery),
        ],
        free: vec![FreeExtent {
            start_mb: 199 * GB + 1061,
            size_mb: 100 * GB,
        }],
        removable: false,
        uefi_boot: true,
    }
}

/// `sfdisk -d` text for a set of partitions (512-byte sectors).
fn dump(parts: &[PartFacts]) -> String {
    let mut s = String::from("label: gpt\ndevice: /dev/nvme0n1\nunit: sectors\n\n");
    for p in parts {
        s += &format!(
            "/dev/{} : start= {}, size= {}, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7\n",
            p.node,
            p.start_mb * 2048,
            p.size_mb * 2048
        );
    }
    s
}

fn beside() -> Mode {
    Mode::Beside {
        windows_node: "nvme0n1p2".into(),
        linux_mb: 60 * GB,
    }
}

fn originals() -> OriginalFacts {
    let d = windows_disk();
    OriginalFacts {
        disk_id: d.id.clone(),
        disk_size_mb: d.size_mb,
        ptable_dump: dump(&d.partitions),
    }
}

fn answers() -> Answers {
    Answers {
        locale: "en_US.UTF-8".into(),
        keyboard: "us".into(),
        timezone: "Asia/Kolkata".into(),
        hostname: "pikko-laptop".into(),
        login: "asha".into(),
        full_name: "Asha Rao".into(),
        picture: None,
        encrypt: false,
        drivers: false,
        testing: false,
    }
}

fn journal() -> InstallJournal {
    InstallJournal::new(beside(), originals(), answers(), 1_700_000_000)
}

#[derive(Clone, Copy, PartialEq)]
enum Do {
    Ok,
    /// Simulates a kill right before the stage's work (after the journal write).
    CrashOnce,
    /// Reports `n` units, then asks to plug in; only on its first run.
    PauseAt(u64),
}

type Runs = Rc<RefCell<Vec<(StageId, u64)>>>;

struct Fake {
    id: StageId,
    needs: &'static [SecretKind],
    what: Rc<RefCell<HashMap<StageId, Do>>>,
    runs: Runs,
}

impl Stage for Fake {
    fn id(&self) -> StageId {
        self.id
    }
    fn needs(&self, _: &InstallJournal) -> &'static [SecretKind] {
        self.needs
    }
    fn run(&self, ctx: &mut Ctx, resume_from: u64) -> Result<(), StageError> {
        // The journal on disk must already say this stage is starting.
        let on_disk = InstallJournal::load(ctx.journal_path).unwrap().unwrap();
        assert_eq!(on_disk.current.map(|c| c.0), Some(self.id));
        self.runs.borrow_mut().push((self.id, resume_from));
        let w = self.what.borrow().get(&self.id).copied().unwrap_or(Do::Ok);
        match w {
            Do::Ok => Ok(()),
            Do::CrashOnce => {
                self.what.borrow_mut().remove(&self.id);
                panic!("simulated kill");
            }
            Do::PauseAt(n) => {
                if resume_from == 0 {
                    ctx.report(n)?;
                    self.what.borrow_mut().remove(&self.id);
                    Err(StageError::Paused(PauseReason::PlugIn))
                } else {
                    Ok(())
                }
            }
        }
    }
    fn safe_point(&self) -> bool {
        true
    }
}

struct Rig {
    dir: PathBuf,
    what: Rc<RefCell<HashMap<StageId, Do>>>,
    runs: Runs,
}

impl Rig {
    fn new(name: &str) -> Rig {
        Rig {
            dir: tmp(name),
            what: Rc::default(),
            runs: Rc::default(),
        }
    }
    fn path(&self) -> PathBuf {
        self.dir.join("EFI/pikko-install/journal.json")
    }
    fn engine(&self, needs_pw_at: Option<StageId>) -> Engine {
        let stages = ALL
            .iter()
            .map(|&id| {
                Box::new(Fake {
                    id,
                    needs: if Some(id) == needs_pw_at {
                        &[SecretKind::AccountPassword]
                    } else {
                        &[]
                    },
                    what: self.what.clone(),
                    runs: self.runs.clone(),
                }) as Box<dyn Stage>
            })
            .collect();
        Engine::new(stages, Box::new(Recorder::new()), self.path())
    }
    fn count(&self, id: StageId) -> usize {
        self.runs.borrow().iter().filter(|r| r.0 == id).count()
    }
}

#[test]
fn resume_skips_completed_stages() {
    let rig = Rig::new("skip");
    let mut j = journal();
    j.done = vec![
        StageId::Checks,
        StageId::SavePtable,
        StageId::CreatePartitions,
    ];
    let mut e = rig.engine(None);
    e.run(&mut j, &|_| {}).unwrap();
    let ran: Vec<StageId> = rig.runs.borrow().iter().map(|r| r.0).collect();
    assert_eq!(ran, ALL[3..].to_vec());
    assert_eq!(j.done, ALL.to_vec());
    assert_eq!(j.current, None);
}

fn hash_of(j: &InstallJournal) -> String {
    plan_hash(j.version, &j.mode, &j.original)
}

#[test]
fn plan_hash_mismatch_refuses_resume() {
    let now = windows_disk();
    let j = journal();
    assert_eq!(j.plan_hash, hash_of(&j));
    assert_eq!(resume_verdict(&j, &now), Resume::Continue);

    // A changed mode never resumes into a different layout.
    let mut m = journal();
    m.mode = Mode::Beside {
        windows_node: "nvme0n1p2".into(),
        linux_mb: 80 * GB,
    };
    assert!(matches!(resume_verdict(&m, &now), Resume::Refuse(_)));

    // Neither do edited original facts.
    let mut o = journal();
    o.original.ptable_dump.push_str("# edited\n");
    assert!(matches!(resume_verdict(&o, &now), Resume::Refuse(_)));
    let mut o = journal();
    o.original.disk_size_mb += 1;
    assert!(matches!(resume_verdict(&o, &now), Resume::Refuse(_)));
}

#[test]
fn resume_does_not_hash_current_disk_facts() {
    // The disk already carries our two new partitions.
    let mut now = windows_disk();
    let base = now.partitions.last().unwrap().start_mb + 800;
    now.partitions.push(part(
        "nvme0n1p4",
        base,
        1024,
        PartKind::Linux { fs: "ext4".into() },
    ));
    now.partitions.push(part(
        "nvme0n1p5",
        base + 1024,
        59 * GB,
        PartKind::Linux { fs: "btrfs".into() },
    ));
    now.free.clear();
    let mut j = journal();
    j.done = vec![
        StageId::Checks,
        StageId::SavePtable,
        StageId::CreatePartitions,
    ];
    assert_eq!(resume_verdict(&j, &now), Resume::Continue);
    // Also while the create stage is mid-way.
    j.done.pop();
    j.current = Some((StageId::CreatePartitions, 1));
    assert_eq!(resume_verdict(&j, &now), Resume::Continue);
}

#[test]
fn resume_refuses_a_disk_that_is_not_the_same() {
    let j = journal();
    let mut other = windows_disk();
    other.id = "sda".into();
    assert!(matches!(resume_verdict(&j, &other), Resume::Refuse(_)));
    let mut bigger = windows_disk();
    bigger.size_mb += GB;
    assert!(matches!(resume_verdict(&j, &bigger), Resume::Refuse(_)));
}

#[test]
fn resume_refuses_when_windows_or_unplanned_partitions_differ() {
    let j = journal();
    let mut moved = windows_disk();
    moved.partitions[1].size_mb -= 1;
    let Resume::Refuse(words) = resume_verdict(&j, &moved) else {
        panic!("a changed Windows partition must refuse");
    };
    assert!(words.contains("Windows"), "{words}");

    // A partition nobody planned (nothing created yet).
    let mut extra = windows_disk();
    extra
        .partitions
        .push(part("nvme0n1p4", 199 * GB + 1061, 1024, PartKind::Other));
    assert!(matches!(resume_verdict(&j, &extra), Resume::Refuse(_)));

    // Three new partitions where two were planned, or one overlapping Windows.
    let mut done = journal();
    done.done = vec![
        StageId::Checks,
        StageId::SavePtable,
        StageId::CreatePartitions,
    ];
    let mut three = windows_disk();
    for i in 0..3 {
        three.partitions.push(part(
            &format!("nvme0n1p{}", 4 + i),
            199 * GB + 1100 + i * 2048,
            1024,
            PartKind::Other,
        ));
    }
    assert!(matches!(resume_verdict(&done, &three), Resume::Refuse(_)));
    let mut overlap = windows_disk();
    overlap
        .partitions
        .push(part("nvme0n1p4", 300, 1024, PartKind::Other));
    assert!(matches!(resume_verdict(&done, &overlap), Resume::Refuse(_)));
}

#[test]
fn resume_replace_allows_the_wipe_after_it_began() {
    let mut j = journal();
    j.mode = Mode::Replace {
        disk_id: "nvme0n1".into(),
        typed_name: "Samsung SSD 980".into(),
    };
    j.plan_hash = plan_hash(j.version, &j.mode, &j.original);
    j.done = vec![StageId::Checks, StageId::SavePtable];
    j.current = Some((StageId::CreatePartitions, 0));
    let mut now = windows_disk();
    now.partitions = vec![part("nvme0n1p1", 1, 512, PartKind::Esp)];
    assert_eq!(resume_verdict(&j, &now), Resume::Continue);
    // Before the wipe began, Windows must still be intact.
    j.current = None;
    assert!(matches!(resume_verdict(&j, &now), Resume::Refuse(_)));
}

#[test]
fn kill_at_each_stage_boundary_then_resume_completes() {
    for (k, &victim) in ALL.iter().enumerate() {
        let rig = Rig::new(&format!("kill{k}"));
        rig.what.borrow_mut().insert(victim, Do::CrashOnce);
        let mut j = journal();
        let mut e = rig.engine(None);
        let r = catch_unwind(AssertUnwindSafe(|| e.run(&mut j, &|_| {})));
        assert!(r.is_err(), "{victim:?} should have been killed");

        // A new process: only the ESP file is left.
        let mut j2 = resume_detect(std::slice::from_ref(&rig.dir)).expect("journal on the ESP");
        assert_eq!(j2.done, ALL[..k].to_vec());
        assert_eq!(j2.current.map(|c| c.0), Some(victim));
        let mut e2 = rig.engine(None);
        e2.run(&mut j2, &|_| {}).unwrap();
        assert_eq!(j2.done, ALL.to_vec());
        for (i, &id) in ALL.iter().enumerate() {
            // Done stages run once; the killed one was started twice.
            let want = if i == k { 2 } else { 1 };
            assert_eq!(rig.count(id), want, "{id:?} after kill at {victim:?}");
        }
    }
}

#[test]
fn journal_written_before_stage_starts() {
    // Fake::run asserts the on-disk journal names the stage already.
    let rig = Rig::new("before");
    let mut j = journal();
    rig.engine(None).run(&mut j, &|_| {}).unwrap();
    assert_eq!(rig.runs.borrow().len(), ALL.len());
    // Nothing half-written is left behind.
    assert!(!rig.path().with_extension("json.tmp").exists());
}

#[test]
fn no_secrets_in_install_journal() {
    let rig = Rig::new("nosecret");
    let mut j = journal();
    let mut e = rig.engine(Some(StageId::Format));
    e.secrets_mut().set(SecretKind::AccountPassword, PW.into());
    e.secrets_mut().set(SecretKind::LuksPassphrase, PP.into());
    e.run(&mut j, &|_| {}).unwrap();
    let text = std::fs::read_to_string(rig.path()).unwrap();
    let ser = serde_json::to_string(&j).unwrap();
    let logs = e.log().join("\n");
    for hay in [&text, &ser, &logs, &format!("{:?}", e.secrets_mut())] {
        assert!(!hay.contains(PW) && !hay.contains(PP), "secret leaked");
    }
    // Every file under the ESP dir, too.
    fn walk(p: &Path, out: &mut String) {
        for e in std::fs::read_dir(p).unwrap() {
            let e = e.unwrap().path();
            if e.is_dir() {
                walk(&e, out)
            } else {
                out.push_str(&String::from_utf8_lossy(&std::fs::read(&e).unwrap()));
            }
        }
    }
    let mut all = String::new();
    walk(&rig.dir, &mut all);
    assert!(!all.contains(PW) && !all.contains(PP));
}

#[test]
fn resume_asks_for_secrets_and_never_stores_them() {
    let rig = Rig::new("ask");
    rig.what
        .borrow_mut()
        .insert(StageId::Configure, Do::CrashOnce);
    let mut j = journal();
    let mut e = rig.engine(Some(StageId::Format));
    // No secret yet: pauses before the first stage that needs it, nothing runs after.
    let err = e.run(&mut j, &|_| {}).unwrap_err();
    assert_eq!(
        err,
        StageError::Paused(PauseReason::NeedSecrets(vec![SecretKind::AccountPassword]))
    );
    assert_eq!(rig.count(StageId::Format), 0);
    e.secrets_mut().set(SecretKind::AccountPassword, PW.into());
    let r = catch_unwind(AssertUnwindSafe(|| e.run(&mut j, &|_| {})));
    assert!(r.is_err());

    // Fresh engine after the kill: asks again, then completes.
    let mut j2 = resume_detect(std::slice::from_ref(&rig.dir)).unwrap();
    let mut e2 = rig.engine(Some(StageId::Format));
    assert!(!e2.secrets_mut().has(SecretKind::AccountPassword));
    // Format is already done, so its secret is no longer needed; make the
    // pending stage need one instead.
    let mut e3 = rig.engine(Some(StageId::Configure));
    let err = e3.run(&mut j2, &|_| {}).unwrap_err();
    assert!(matches!(
        err,
        StageError::Paused(PauseReason::NeedSecrets(_))
    ));
    e3.secrets_mut().set(SecretKind::AccountPassword, PW.into());
    e3.run(&mut j2, &|_| {}).unwrap();
    assert_eq!(j2.done, ALL.to_vec());
    let text = std::fs::read_to_string(rig.path()).unwrap();
    assert!(!text.contains(PW));
    drop(e2);
}

#[test]
fn secrets_debug_is_redacted() {
    let mut s = Secrets::default();
    s.set(SecretKind::LuksPassphrase, PP.into());
    assert_eq!(format!("{s:?}"), "Secrets(..)");
    assert!(s.has(SecretKind::LuksPassphrase) && !s.has(SecretKind::AccountPassword));
    assert_eq!(s.get(SecretKind::LuksPassphrase), Some(PP));
}

#[test]
fn answers_round_trip_without_secrets() {
    let a = Answers {
        picture: Some("face.png".into()),
        encrypt: true,
        drivers: false,
        testing: false,
        ..answers()
    };
    let s = serde_json::to_string(&a).unwrap();
    assert_eq!(serde_json::from_str::<Answers>(&s).unwrap(), a);
    assert!(!s.contains("password") && !s.contains("passphrase"));
    // A password field in the answers is an error, not silently kept.
    let mut v: serde_json::Value = serde_json::from_str(&s).unwrap();
    v["password"] = "x".into();
    assert!(serde_json::from_value::<Answers>(v).is_err());
    // The journal carries them whole.
    let j = journal();
    let back: InstallJournal = serde_json::from_str(&serde_json::to_string(&j).unwrap()).unwrap();
    assert_eq!(back, j);
}

#[test]
fn paused_stage_resumes_from_units() {
    let rig = Rig::new("units");
    rig.what
        .borrow_mut()
        .insert(StageId::CopySystem, Do::PauseAt(4200));
    let mut j = journal();
    let mut e = rig.engine(None);
    let seen = RefCell::new(vec![]);
    let err = e.run(&mut j, &|p| seen.borrow_mut().push(p)).unwrap_err();
    assert_eq!(err, StageError::Paused(PauseReason::PlugIn));
    assert_eq!(j.current, Some((StageId::CopySystem, 4200)));
    assert!(
        seen.borrow()
            .iter()
            .any(|p| p.stage == StageId::CopySystem && p.units_done == 4200)
    );

    let mut j2 = resume_detect(std::slice::from_ref(&rig.dir)).unwrap();
    assert_eq!(j2.current, Some((StageId::CopySystem, 4200)));
    let mut e2 = rig.engine(None);
    e2.run(&mut j2, &|_| {}).unwrap();
    let copy: Vec<u64> = rig
        .runs
        .borrow()
        .iter()
        .filter(|r| r.0 == StageId::CopySystem)
        .map(|r| r.1)
        .collect();
    assert_eq!(copy, vec![0, 4200]);
    assert_eq!(j2.done, ALL.to_vec());
}

#[test]
fn finished_journal_is_not_offered_for_resume() {
    let rig = Rig::new("finished");
    let mut j = journal();
    rig.engine(None).run(&mut j, &|_| {}).unwrap();
    assert!(resume_detect(std::slice::from_ref(&rig.dir)).is_none());
    assert!(resume_detect(&[tmp("empty")]).is_none());
}

#[test]
fn stage_order_is_exact() {
    assert_eq!(ALL.len(), 9);
    assert!(ALL.windows(2).all(|w| w[0] < w[1]));
    for id in ALL {
        assert_eq!(StageId::from_name(id.name()), Some(id));
    }
}

#[cfg(feature = "fault-injection")]
#[test]
fn real_kill_exits_137_then_resume_completes() {
    let harness = env!("CARGO_BIN_EXE_install-crash-harness");
    let dir = tmp("realkill");
    let run = |kill: Option<&str>| {
        let mut c = std::process::Command::new(harness);
        c.arg(&dir);
        match kill {
            Some(k) => c.env("PIKKO_INSTALL_KILL_AT", k),
            None => c.env_remove("PIKKO_INSTALL_KILL_AT"),
        };
        c.status().unwrap().code()
    };
    assert_eq!(run(Some("Format")), Some(137));
    let j = resume_detect(std::slice::from_ref(&dir)).unwrap();
    assert_eq!(j.done, ALL[..3].to_vec());
    assert_eq!(run(Some("CopySystem:100")), Some(137));
    let j = resume_detect(std::slice::from_ref(&dir)).unwrap();
    assert_eq!(j.current, Some((StageId::CopySystem, 100)));
    assert_eq!(run(None), Some(0));
    assert!(resume_detect(&[dir]).is_none());
}

#[test]
fn a_journal_whose_replacement_was_cut_short_is_read_from_its_finished_tmp_file() {
    // FAT is not atomic across a power cut: the rename of journal.json.tmp over journal.json can
    // leave the old file with no data (its clusters freed) while the new one is complete on disk.
    let d = tmp("tmp-fallback");
    let path = d.join("journal.json");
    let mut j = journal();
    j.done.push(StageId::Checks);
    j.save(&path).unwrap();
    let tmp_path = d.join("journal.json.tmp");
    std::fs::rename(&path, &tmp_path).unwrap(); // the finished new copy
    std::fs::write(&path, b"").unwrap(); // the old one, emptied by the cut
    let got = InstallJournal::load(&path).unwrap().unwrap();
    assert_eq!(got.done, vec![StageId::Checks]);
    // Both readable: the tmp file is the newer one (a finished rename leaves none).
    let mut newer = journal();
    newer.done = vec![StageId::Checks, StageId::SavePtable];
    newer.save(&d.join("both.json")).unwrap();
    std::fs::rename(d.join("both.json"), d.join("both.json.tmp")).unwrap();
    j.save(&d.join("old.json")).unwrap();
    std::fs::rename(d.join("old.json"), d.join("both.json")).unwrap();
    assert_eq!(
        InstallJournal::load(&d.join("both.json"))
            .unwrap()
            .unwrap()
            .done
            .len(),
        2
    );
    // Only the tmp file survived (the very first save was cut before its rename).
    std::fs::remove_file(&path).unwrap();
    assert_eq!(
        InstallJournal::load(&path).unwrap().unwrap().done,
        vec![StageId::Checks]
    );
    // Nothing at all is still "no journal"; a broken file with no tmp stays an error.
    std::fs::remove_file(&tmp_path).unwrap();
    assert!(InstallJournal::load(&path).unwrap().is_none());
    std::fs::write(&path, b"").unwrap();
    assert!(InstallJournal::load(&path).is_err());
}

struct Remount(Runs);
impl Stage for Remount {
    fn id(&self) -> StageId {
        StageId::MountTarget
    }
    fn needs(&self, _: &InstallJournal) -> &'static [SecretKind] {
        &[]
    }
    fn run(&self, _: &mut Ctx, resume_from: u64) -> Result<(), StageError> {
        self.0
            .borrow_mut()
            .push((StageId::MountTarget, resume_from));
        Ok(())
    }
    fn safe_point(&self) -> bool {
        true
    }
    fn runs_again_after_a_restart(&self) -> bool {
        true
    }
}

#[test]
fn a_done_mount_stage_runs_again_because_mounts_do_not_survive_a_restart() {
    // Power cut mid copy: MountTarget is in `done`, but after the restart nothing is mounted, so the
    // copy would find no target folder (Task 31 first Resume run).
    let rig = Rig::new("remount");
    let mut j = journal();
    j.done = vec![
        StageId::Checks,
        StageId::SavePtable,
        StageId::CreatePartitions,
        StageId::Format,
        StageId::MountTarget,
    ];
    let mut e = Engine::new(
        vec![Box::new(Remount(rig.runs.clone()))],
        Box::new(Recorder::new()),
        rig.path(),
    );
    e.run(&mut j, &|_| {}).unwrap();
    assert_eq!(rig.count(StageId::MountTarget), 1);
    assert_eq!(
        j.done
            .iter()
            .filter(|d| **d == StageId::MountTarget)
            .count(),
        1,
        "done must not list it twice"
    );
}

#[test]
fn a_journal_mount_that_went_away_stops_before_any_write() {
    // The ESP folder is a plain folder here, as after something else unmounted the ESP.
    let rig = Rig::new("gone-mount");
    let mut j = journal();
    let mut e = rig.engine(None).with_journal_mount(rig.dir.clone());
    let err = e.run(&mut j, &|_| {}).unwrap_err();
    assert!(matches!(err, StageError::Journal(_)), "{err:?}");
    assert!(rig.runs.borrow().is_empty(), "no stage ran");
    assert!(!rig.path().exists(), "nothing written to the plain folder");
}

#[test]
fn a_journal_mount_that_is_still_there_is_written() {
    // "/" is always its own mount point, so the check passes and the run is unchanged.
    let rig = Rig::new("kept-mount");
    let mut j = journal();
    let mut e = rig.engine(None).with_journal_mount(PathBuf::from("/"));
    e.run(&mut j, &|_| {}).unwrap();
    assert_eq!(j.done, ALL.to_vec());
}

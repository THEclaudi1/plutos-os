//! Task 30A: the `pikko-install` command line. Argument parsing, the stdin
//! document, exit codes and the pure choices behind `check` and `stage`.
//! Nothing here touches a disk; the binary tests only reach usage errors,
//! which are refused before any program is started.

use pikko_install::cli::{
    self, Command, Finish, ModeName, as_named, check_json, choose_disk, code_for,
    journal_may_move_to, mode_for, old_attempt_leftovers, parse_args, parse_payload,
    payload_matches, payload_matches_on, planner_refusals, rename_node, stage_before, stages_for,
    target_allowed,
};
use pikko_install::*;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command as Proc, Stdio};

const PW: &str = "pw-30A-test-never-anywhere";

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

/// Exactly what pikko-job's `payload_for` sends (os/calamares/modules/pikko-job/main.py).
fn job_payload(mode: &str, password: Option<&str>) -> String {
    let mut doc = serde_json::json!({
        "mode": mode, "linux_mb": 40960, "disk_id": "sda", "typed_name": "",
        "answers": {"locale": "en_US.UTF-8", "keyboard": "us", "timezone": "UTC",
                    "hostname": "pikko", "login": "ana", "full_name": "Ana",
                    "picture": null, "encrypt": false},
        "secrets": {}
    });
    if let Some(p) = password {
        doc["secrets"]["account_password"] = p.into();
    }
    doc.to_string()
}

#[test]
fn argv_is_fixed_and_unknown_words_are_refused() {
    assert_eq!(parse_args(&args(&["check", "--json"])), Ok(Command::Check));
    assert_eq!(parse_args(&args(&["verify-boot"])), Ok(Command::VerifyBoot));
    assert_eq!(parse_args(&args(&["resume"])), Ok(Command::Resume));
    for id in [
        "Checks",
        "SavePtable",
        "CreatePartitions",
        "Format",
        "MountTarget",
        "CopySystem",
        "Configure",
        "Bootloader",
        "Finish",
    ] {
        assert_eq!(
            parse_args(&args(&["stage", id])),
            Ok(Command::Stage {
                id: StageId::from_name(id).unwrap(),
                target: None
            }),
            "{id}"
        );
    }
    for bad in [
        &[][..],
        &["check"][..],
        &["check", "--json", "--all"][..],
        &["--help"][..],
        &["stage"][..],
        &["stage", "checks"][..],
        &["stage", "Bogus"][..],
        &["stage", "Checks", "--password", PW][..],
        &["stage", "Checks", "Format"][..],
        &["verify-boot", "/boot/efi"][..],
        &["resume", "--json"][..],
        &["sh", "-c", "true"][..],
    ] {
        assert!(parse_args(&args(bad)).is_err(), "{bad:?} must be refused");
    }
}

#[test]
fn target_only_for_mount_target() {
    assert_eq!(
        parse_args(&args(&[
            "stage",
            "MountTarget",
            "--target",
            "/tmp/calamares-root-x"
        ])),
        Ok(Command::Stage {
            id: StageId::MountTarget,
            target: Some(PathBuf::from("/tmp/calamares-root-x"))
        })
    );
    for bad in [
        &["stage", "Format", "--target", "/mnt"][..],
        &["stage", "Checks", "--target", "/mnt"][..],
        &["stage", "MountTarget", "--target"][..],
        &["stage", "MountTarget", "--target", "relative/dir"][..],
        &["stage", "MountTarget", "--target", "/"][..],
        &["stage", "MountTarget", "--target", "/mnt/../etc"][..],
        &["stage", "MountTarget", "--target", "/mnt", "--target", "/x"][..],
    ] {
        assert!(parse_args(&args(bad)).is_err(), "{bad:?} must be refused");
    }
    let mountinfo = "22 1 8:2 / / rw - ext4 /dev/sda2 rw\n\
                     90 22 8:5 / /tmp/calamares-root-x rw - btrfs /dev/sda5 rw\n\
                     91 22 8:6 / /mnt/with\\040space rw - ext4 /dev/sda6 rw\n";
    let t = PathBuf::from("/tmp/calamares-root-x");
    assert!(target_allowed(&t, ModeName::Advanced, mountinfo));
    assert!(target_allowed(
        &PathBuf::from("/mnt/with space"),
        ModeName::Advanced,
        mountinfo
    ));
    // Only Advanced takes a target, and only a mount point.
    assert!(!target_allowed(&t, ModeName::Beside, mountinfo));
    assert!(!target_allowed(&t, ModeName::Replace, mountinfo));
    assert!(!target_allowed(
        &PathBuf::from("/tmp/not-mounted"),
        ModeName::Advanced,
        mountinfo
    ));
    assert!(!target_allowed(
        &PathBuf::from("/"),
        ModeName::Advanced,
        mountinfo
    ));
}

#[test]
fn payload_refuses_unknown_keys_and_argv_secrets() {
    let mut buf = job_payload("beside", Some(PW)).into_bytes();
    let (req, secrets) = parse_payload(&mut buf).expect("the job's own document");
    assert_eq!(req.mode, ModeName::Beside);
    assert_eq!(req.linux_mb, 40960);
    assert_eq!(req.disk_id, "sda");
    assert_eq!(req.answers.login, "ana");
    assert_eq!(secrets.get(SecretKind::AccountPassword), Some(PW));
    assert!(!secrets.has(SecretKind::LuksPassphrase));

    let (req, secrets) = parse_payload(&mut job_payload("replace", None).into_bytes()).unwrap();
    assert_eq!(req.mode, ModeName::Replace);
    assert!(!secrets.has(SecretKind::AccountPassword));
    let mut luks =
        serde_json::from_str::<serde_json::Value>(&job_payload("advanced", None)).unwrap();
    luks["secrets"]["luks_passphrase"] = "lp".into();
    let (_, s) = parse_payload(&mut luks.to_string().into_bytes()).unwrap();
    assert_eq!(s.get(SecretKind::LuksPassphrase), Some("lp"));

    let base: serde_json::Value = serde_json::from_str(&job_payload("beside", None)).unwrap();
    let mut bad_docs = vec![];
    let mut v = base.clone();
    v["extra"] = 1.into();
    bad_docs.push(v);
    let mut v = base.clone();
    v["secrets"]["root_password"] = "x".into();
    bad_docs.push(v);
    let mut v = base.clone();
    v["answers"]["password"] = "x".into();
    bad_docs.push(v);
    for m in ["try", "none", "Beside", ""] {
        let mut v = base.clone();
        v["mode"] = m.into();
        bad_docs.push(v);
    }
    let mut v = base.clone();
    v.as_object_mut().unwrap().remove("answers");
    bad_docs.push(v);
    for d in bad_docs {
        assert!(
            parse_payload(&mut d.to_string().into_bytes()).is_err(),
            "{d} must be refused"
        );
    }
    assert!(parse_payload(&mut b"not json".to_vec()).is_err());
}

#[test]
fn password_never_in_output_and_buffer_wiped() {
    let mut buf = job_payload("beside", Some(PW)).into_bytes();
    let n = buf.len();
    let (req, secrets) = parse_payload(&mut buf).unwrap();
    assert_eq!(buf.len(), n);
    assert!(buf.iter().all(|b| *b == 0), "the stdin buffer is wiped");
    assert!(!format!("{req:?}").contains(PW));
    assert!(!format!("{secrets:?}").contains(PW));
    // A secret in the wrong place must not come back in the error words.
    let mut v: serde_json::Value = serde_json::from_str(&job_payload("beside", None)).unwrap();
    v["secrets"] = PW.into();
    let mut buf = v.to_string().into_bytes();
    let err = parse_payload(&mut buf).unwrap_err();
    assert!(!err.to_string().contains(PW), "{err}");
    assert!(buf.iter().all(|b| *b == 0), "wiped on error too");
    let mut v: serde_json::Value = serde_json::from_str(&job_payload("beside", None)).unwrap();
    v["linux_mb"] = PW.into();
    let err = parse_payload(&mut v.to_string().into_bytes()).unwrap_err();
    assert!(!err.to_string().contains(PW), "{err}");
}

#[test]
fn exit_codes_match_the_job() {
    // os/calamares/modules/pikko-job/main.py: EXIT_PLUG_IN, EXIT_STICK, EXIT_SECRETS = 20, 21, 22
    assert_eq!(code_for(&StageError::Paused(PauseReason::PlugIn)), 20);
    assert_eq!(code_for(&StageError::Paused(PauseReason::PutStickBack)), 21);
    assert_eq!(
        code_for(&StageError::Paused(PauseReason::NeedSecrets(vec![
            SecretKind::AccountPassword
        ]))),
        22
    );
    assert_eq!(code_for(&StageError::Failed("x".into())), 1);
    assert_eq!(code_for(&StageError::Journal("x".into())), 1);
    assert_eq!(cli::exit::DONE, 0);
    assert_eq!(cli::exit::FAILED, 1);
    assert_eq!(cli::exit::USAGE, 2);
    assert_eq!(cli::exit::REFUSED, 3);
    assert_eq!(cli::exit::PLUG_IN, 20);
    assert_eq!(cli::exit::STICK, 21);
    assert_eq!(cli::exit::SECRETS, 22);
}

fn part(node: &str, kind: PartKind) -> PartFacts {
    PartFacts {
        node: node.into(),
        start_mb: 1,
        size_mb: 100,
        kind,
        encrypted: Encrypted::No,
    }
}

fn disk(id: &str, size_mb: u64, windows: bool, removable: bool) -> DiskFacts {
    let mut partitions = vec![part(&format!("{id}1"), PartKind::Esp)];
    if windows {
        partitions.push(part(
            &format!("{id}2"),
            PartKind::WindowsNtfs { used_mb: 50 },
        ));
    }
    DiskFacts {
        id: id.into(),
        name: format!("Disk {id}"),
        size_mb,
        table: Table::Gpt,
        partitions,
        free: vec![FreeExtent {
            start_mb: 200,
            size_mb: 50 * 1024,
        }],
        removable,
        uefi_boot: true,
    }
}

#[test]
fn chosen_disk_skips_the_stick_and_removable() {
    let disks = vec![
        disk("sdb", 900_000, false, false),
        disk("sda", 200_000, true, false),
        disk("sdc", 2_000_000, true, true),
    ];
    // Windows first, even on a smaller disk; never a removable one.
    assert_eq!(choose_disk(&disks, None).unwrap().id, "sda");
    // The live medium is never chosen.
    assert_eq!(choose_disk(&disks, Some("sda")).unwrap().id, "sdb");
    // No Windows anywhere: the largest.
    let plain = vec![
        disk("sda", 100, false, false),
        disk("nvme0n1", 300, false, false),
    ];
    assert_eq!(choose_disk(&plain, None).unwrap().id, "nvme0n1");
    assert!(choose_disk(&[disk("sdc", 10, true, true)], None).is_none());
    assert!(choose_disk(&[], None).is_none());
}

#[test]
fn mode_comes_from_the_payload_and_the_disk() {
    let d = disk("sda", 200_000, true, false);
    let mut req = parse_payload(&mut job_payload("beside", None).into_bytes())
        .unwrap()
        .0;
    assert_eq!(
        mode_for(&req, &d),
        Ok(Mode::Beside {
            windows_node: "sda2".into(),
            linux_mb: 40960
        })
    );
    let no_win = disk("sda", 200_000, false, false);
    assert!(matches!(
        mode_for(&req, &no_win),
        Err(Refusal::UnsupportedLayout(_))
    ));
    req.mode = ModeName::Replace;
    req.typed_name = "Disk sda".into();
    assert_eq!(
        mode_for(&req, &d),
        Ok(Mode::Replace {
            disk_id: "sda".into(),
            typed_name: "Disk sda".into()
        })
    );
    req.mode = ModeName::Advanced;
    assert_eq!(mode_for(&req, &d), Ok(Mode::Advanced));
}

fn journal(mode: Mode, disk_id: &str) -> InstallJournal {
    InstallJournal::new(
        mode,
        OriginalFacts {
            disk_id: disk_id.into(),
            disk_size_mb: 200_000,
            ptable_dump: String::new(),
        },
        Answers {
            locale: "en_US.UTF-8".into(),
            keyboard: "us".into(),
            timezone: "UTC".into(),
            hostname: "pikko".into(),
            login: "ana".into(),
            full_name: "Ana".into(),
            picture: None,
            encrypt: false,
            drivers: false,
            testing: false,
        },
        0,
    )
}

#[test]
fn payload_must_match_the_journal() {
    let mut req = parse_payload(&mut job_payload("beside", None).into_bytes())
        .unwrap()
        .0;
    let j = journal(
        Mode::Beside {
            windows_node: "sda2".into(),
            linux_mb: 40960,
        },
        "sda",
    );
    assert!(payload_matches(&j, &req));
    // The slider is shown again on Resume: the size already on the disk wins.
    req.linux_mb = 50000;
    assert!(payload_matches(&j, &req), "the journal's own size is used");
    req.linux_mb = 40960;
    req.disk_id = "sdb".into();
    assert!(!payload_matches(&j, &req), "another disk");
    req.disk_id = "sda".into();
    req.mode = ModeName::Replace;
    assert!(!payload_matches(&j, &req), "another mode");
    let r = journal(
        Mode::Replace {
            disk_id: "sda".into(),
            typed_name: "Disk sda".into(),
        },
        "sda",
    );
    req.typed_name = "Disk sda".into();
    assert!(payload_matches(&r, &req));
    req.typed_name = "disk sda".into();
    assert!(
        !payload_matches(&r, &req),
        "the typed name must be the same"
    );
    req.mode = ModeName::Advanced;
    assert!(payload_matches(&journal(Mode::Advanced, "sda"), &req));
}

#[test]
fn stages_run_in_the_fixed_order_only() {
    use StageId::*;
    assert_eq!(
        stages_for(ModeName::Beside),
        vec![
            Checks,
            SavePtable,
            CreatePartitions,
            Format,
            MountTarget,
            CopySystem,
            Configure,
            Bootloader,
            Finish
        ]
    );
    assert_eq!(
        stages_for(ModeName::Advanced),
        vec![
            Checks,
            MountTarget,
            CopySystem,
            Configure,
            Bootloader,
            Finish
        ]
    );
    // The first stage of the mode that is not done yet, before `id`.
    assert_eq!(
        stage_before(ModeName::Beside, Format, &[Checks]),
        Some(SavePtable)
    );
    assert_eq!(
        stage_before(
            ModeName::Beside,
            Format,
            &[Checks, SavePtable, CreatePartitions]
        ),
        None
    );
    assert_eq!(
        stage_before(ModeName::Advanced, MountTarget, &[Checks]),
        None
    );
    assert_eq!(stage_before(ModeName::Beside, Checks, &[]), None);
}

#[test]
fn check_json_is_what_prep_reads() {
    let d = disk("sda", 200_000, true, false);
    let rep = CheckReport {
        refusals: vec![Refusal::BitLocker, Refusal::NeedPower { percent: Some(40) }],
        notes: vec!["a note".into()],
    };
    let v = check_json(Some(&d), &rep.refusals, &rep.notes, None);
    assert_eq!(v["refusals"][0], "BitLocker");
    assert_eq!(v["refusals"][1]["NeedPower"]["percent"], 40);
    assert_eq!(v["disk"]["id"], "sda");
    assert_eq!(
        v["disk"]["partitions"][1]["kind"]["WindowsNtfs"]["used_mb"],
        50
    );
    assert_eq!(v["disk"]["free"][0]["size_mb"], 50 * 1024);
    assert!(v["resume"].is_null());
    assert_eq!(v["notes"][0], "a note");
    let j = journal(Mode::Advanced, "sda");
    let v = check_json(None, &[], &[], Some(&j));
    assert!(v["disk"].is_null());
    assert_eq!(v["resume"]["done"], serde_json::json!([]));
    assert_eq!(v["resume"]["answers"]["login"], "ana");
    assert!(
        v["resume"].get("plan_hash").is_none(),
        "only what the screens need"
    );
}

#[test]
fn planner_refusals_say_what_beside_cannot_do() {
    let ok = disk("sda", 200_000, true, false);
    assert!(planner_refusals(&ok).is_empty());
    let mut small = ok.clone();
    small.free = vec![FreeExtent {
        start_mb: 200,
        size_mb: 1024,
    }];
    assert_eq!(
        planner_refusals(&small),
        vec![Refusal::NotEnoughSpace {
            need_mb: MIN_LINUX_MB,
            have_mb: 1024
        }]
    );
    let mut mbr = ok.clone();
    mbr.table = Table::Mbr;
    assert_eq!(planner_refusals(&mbr), vec![Refusal::NoUefiWindows]);
    // No Windows: nothing to say about Beside. BIOS: checks() already says BiosBoot.
    assert!(planner_refusals(&disk("sda", 200_000, false, false)).is_empty());
    let mut bios = ok;
    bios.uefi_boot = false;
    assert!(planner_refusals(&bios).is_empty());
}

// ------------------------------------------------------- the real binary

fn bin(argv: &[&str], stdin: &str) -> (i32, String) {
    let mut c = Proc::new(env!("CARGO_BIN_EXE_pikko-install"))
        .args(argv)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary starts");
    c.stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap_or(());
    let o = c.wait_with_output().unwrap();
    let mut out = String::from_utf8_lossy(&o.stdout).into_owned();
    out.push_str(&String::from_utf8_lossy(&o.stderr));
    (o.status.code().unwrap_or(-1), out)
}

#[test]
fn binary_usage_errors_exit_2() {
    assert_eq!(bin(&[], "").0, 2);
    assert_eq!(bin(&["install"], "").0, 2);
    assert_eq!(bin(&["stage", "Checks", "--target", "/mnt"], "").0, 2);
    let (code, out) = bin(&["stage", "Checks", "--password", PW], "");
    assert_eq!(code, 2);
    assert!(!out.contains(PW), "argv is never echoed: {out}");
    // A bad document on stdin: refused, and nothing of it is printed back.
    let mut v: serde_json::Value = serde_json::from_str(&job_payload("beside", None)).unwrap();
    v["secrets"] = PW.into();
    let (code, out) = bin(&["stage", "Checks"], &v.to_string());
    assert_eq!(code, 2);
    assert!(!out.contains(PW), "{out}");
    let (code, out) = bin(&["stage", "Checks"], "");
    assert_eq!(code, 2, "{out}");
    // The one-line JSON answer on stdout says why, in plain words.
    let line = out.lines().next().unwrap_or("");
    let j: serde_json::Value = serde_json::from_str(line).expect("one JSON line");
    assert_eq!(j["result"], "bad_request");
    assert!(j["words"].as_str().is_some_and(|w| !w.is_empty()));
}

// ------------------------------------------------- fix round 1 (review)

fn dump_of(disk: &str, parts: &[(u32, u64, u64)]) -> String {
    let mut s = format!("label: gpt\ndevice: /dev/{disk}\nunit: sectors\n\n");
    for (n, start, size) in parts {
        s += &format!("/dev/{disk}{n} : start={start}, size={size}, type=X\n");
    }
    s
}

fn at(node: &str, start_mb: u64, size_mb: u64, kind: PartKind) -> PartFacts {
    PartFacts {
        node: node.into(),
        start_mb,
        size_mb,
        kind,
        encrypted: Encrypted::No,
    }
}

fn now_with(parts: Vec<PartFacts>) -> DiskFacts {
    let mut d = disk("sda", 200_000, true, false);
    d.partitions = parts;
    d
}

/// The table as the Windows-like disk has it: ESP, C:, recovery (sectors).
fn windows_dump() -> String {
    dump_of(
        "sda",
        &[(1, 2048, 204800), (2, 206848, 409600), (3, 616448, 204800)],
    )
}

fn windows_now() -> Vec<PartFacts> {
    vec![
        at("sda1", 1, 100, PartKind::Esp),
        at("sda2", 101, 200, PartKind::WindowsNtfs { used_mb: 1 }),
        at("sda3", 301, 100, PartKind::WindowsRecovery),
    ]
}

#[test]
fn old_attempt_leftovers_are_only_partitions_it_made() {
    let region = Some(FreeExtent {
        start_mb: 401,
        size_mb: 40960,
    });
    let mut j = journal(
        Mode::Beside {
            windows_node: "sda2".into(),
            linux_mb: 40960,
        },
        "sda",
    );
    j.original.ptable_dump = windows_dump();
    // Nothing made yet, even if Windows itself changed since (the recovery entry gone).
    let mut w = windows_now();
    w.pop();
    assert!(old_attempt_leftovers(&j, &now_with(w), region, &[]).is_empty());
    assert!(old_attempt_leftovers(&j, &now_with(windows_now()), region, &[]).is_empty());
    // Our two new partitions, inside the planned region, are still there.
    let mut ours = windows_now();
    ours.push(at("sda4", 401, 1024, PartKind::Other));
    ours.push(at(
        "sda5",
        1425,
        39936,
        PartKind::Linux { fs: "btrfs".into() },
    ));
    assert_eq!(
        old_attempt_leftovers(&j, &now_with(ours), region, &[]),
        vec!["sda4".to_string(), "sda5".to_string()]
    );
    // Replace rewrote the whole table once it started: every new entry counts.
    let mut r = journal(
        Mode::Replace {
            disk_id: "sda".into(),
            typed_name: "Disk sda".into(),
        },
        "sda",
    );
    r.original.ptable_dump = windows_dump();
    assert!(old_attempt_leftovers(&r, &now_with(windows_now()), None, &[]).is_empty());
    r.done = vec![StageId::Checks, StageId::SavePtable];
    r.current = Some((StageId::CreatePartitions, 0));
    let wiped = vec![
        at("sda1", 1, 512, PartKind::Esp),
        at("sda2", 513, 1024, PartKind::Other),
    ];
    assert_eq!(
        old_attempt_leftovers(&r, &now_with(wiped), None, &[]).len(),
        2
    );
    // Advanced never made a partition of its own.
    let mut a = journal(Mode::Advanced, "sda");
    a.original.ptable_dump = windows_dump();
    let mut extra = windows_now();
    extra.push(at("sda9", 500, 10, PartKind::Other));
    assert!(old_attempt_leftovers(&a, &now_with(extra), None, &[]).is_empty());
}

#[test]
fn a_new_windows_partition_outside_the_region_never_blocks() {
    let region = Some(FreeExtent {
        start_mb: 401,
        size_mb: 40960,
    });
    let mut j = journal(
        Mode::Beside {
            windows_node: "sda2".into(),
            linux_mb: 40960,
        },
        "sda",
    );
    j.original.ptable_dump = windows_dump();
    // A Windows update added a recovery partition at the end of the disk.
    let mut w = windows_now();
    w.push(at("sda4", 150_000, 750, PartKind::WindowsRecovery));
    assert!(old_attempt_leftovers(&j, &now_with(w.clone()), region, &[]).is_empty());
    // ...even when it is an unknown kind, outside the region.
    let mut u = windows_now();
    u.push(at("sda4", 150_000, 750, PartKind::Other));
    assert!(old_attempt_leftovers(&j, &now_with(u), region, &[]).is_empty());
    // A Windows kind inside the region is Windows', not ours.
    let mut wi = windows_now();
    wi.push(at("sda4", 401, 750, PartKind::WindowsRecovery));
    assert!(old_attempt_leftovers(&j, &now_with(wi), region, &[]).is_empty());
    // One the attempt made, inside the region, does block.
    let mut ours = w;
    ours.push(at("sda5", 401, 1024, PartKind::Linux { fs: "ext4".into() }));
    assert_eq!(
        old_attempt_leftovers(&j, &now_with(ours), region, &[]),
        vec!["sda5".to_string()]
    );
    // Pikko's own name counts wherever it is, and with no region known.
    let mut named = windows_now();
    named.push(at("sda6", 120_000, 1024, PartKind::Other));
    assert_eq!(
        old_attempt_leftovers(&j, &now_with(named), None, &["sda6".to_string()]),
        vec!["sda6".to_string()]
    );
}

#[test]
fn a_disk_found_under_another_name_is_renamed_back_for_the_journal() {
    assert_eq!(rename_node("sdb1", "sdb", "sda"), "sda1");
    assert_eq!(rename_node("nvme1n1p2", "nvme1n1", "nvme0n1"), "nvme0n1p2");
    assert_eq!(rename_node("loop7p1", "loop7", "loop5"), "loop5p1");
    assert_eq!(
        rename_node("sdc1", "sdb", "sda"),
        "sdc1",
        "another disk's node is left as it is"
    );
    let mut d = disk("sdb", 200_000, true, false);
    d.partitions = vec![part("sdb1", PartKind::Esp), part("sdb2", PartKind::Other)];
    let n = as_named(&d, "sda");
    assert_eq!(n.id, "sda");
    assert_eq!(
        n.partitions
            .iter()
            .map(|p| p.node.as_str())
            .collect::<Vec<_>>(),
        vec!["sda1", "sda2"]
    );
    // The request names the disk by its name now; the journal by the old one.
    let req = parse_payload(
        &mut job_payload("beside", None)
            .replace("\"sda\"", "\"sdb\"")
            .into_bytes(),
    )
    .unwrap()
    .0;
    let j = journal(
        Mode::Beside {
            windows_node: "sda2".into(),
            linux_mb: 40960,
        },
        "sda",
    );
    assert!(
        !payload_matches(&j, &req),
        "by name alone it is another disk"
    );
    assert!(
        payload_matches_on(&j, &req, true),
        "the same disk, proven another way"
    );
    assert!(!payload_matches_on(&j, &req, false));
}

#[test]
fn unfinished_install_words_give_a_way_forward() {
    let w = Refusal::UnfinishedInstall {
        leftover_mb: 40960,
        replace_started: false,
    }
    .words();
    assert!(w.contains("40 GB"), "{w}");
    assert!(w.contains("Disk Management"), "{w}");
    assert!(w.contains("Replace"), "{w}");
    assert!(w.contains("no drive letter"), "{w}");
    assert!(w.contains("To keep Windows"), "{w}");
    // A Replace that had started: no "keep Windows", no Disk Management steps.
    let r = Refusal::UnfinishedInstall {
        leftover_mb: 40960,
        replace_started: true,
    }
    .words();
    assert!(!r.contains("To keep Windows"), "{r}");
    assert!(!r.contains("Disk Management"), "{r}");
    assert!(!r.contains("right after Windows"), "{r}");
    assert!(r.contains("Replace"), "{r}");
    let v = serde_json::to_value(Refusal::UnfinishedInstall {
        leftover_mb: 7,
        replace_started: true,
    })
    .unwrap();
    assert_eq!(v["UnfinishedInstall"]["leftover_mb"], 7);
    assert_eq!(v["UnfinishedInstall"]["replace_started"], true);
}

#[test]
fn failure_words_say_where_the_log_really_is() {
    let tmp = std::env::temp_dir().join(format!("pikko-30a-log-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let jpath = tmp.join("run/journal.json");
    let j = journal(Mode::Advanced, "sda");
    j.save(&jpath).unwrap();
    let p = PartitionPlan {
        ops: vec![DiskOp::SavePtable],
        layout: Layout {
            subvols: SUBVOLS,
            boot_mb: BOOT_MB,
            region: None,
            reuse_esp: None,
        },
    };
    let setup = DiskSetup::new("/dev/sda", p, &tmp.join("target"));
    let rec = pikko_os_core::Recorder::new();
    let err = StageError::Failed("x".into());
    let kept = failure_report_at(&setup, &rec, &jpath, &j, &err, &[], false);
    assert!(kept.log_on_esp.is_some());
    assert!(!kept.words.contains("saved on the drive"), "{}", kept.words);
    assert!(kept.words.contains("this session only"), "{}", kept.words);
    let on = failure_report(&setup, &rec, &jpath, &j, &err, &[]);
    assert!(on.words.contains("saved on the drive"), "{}", on.words);
    assert!(rec.calls().is_empty(), "nothing to undo, nothing started");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn finish_mirrors_the_finished_journal_into_the_target() {
    let tmp = std::env::temp_dir().join(format!("pikko-30a-finish-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let target = tmp.join("target");
    std::fs::create_dir_all(&target).unwrap();
    let jpath = tmp.join("esp").join(ESP_JOURNAL);
    let mut j = journal(Mode::Advanced, "sda");
    j.done = vec![
        StageId::Checks,
        StageId::MountTarget,
        StageId::CopySystem,
        StageId::Configure,
        StageId::Bootloader,
    ];
    j.save(&jpath).unwrap();
    std::fs::write(jpath.with_file_name("ptable.dump"), "label: gpt\n").unwrap();
    let mut e = Engine::new(
        vec![Box::new(Finish::new(target.clone()))],
        Box::new(pikko_os_core::Recorder::new()),
        jpath.clone(),
    );
    e.secrets_mut()
        .set(SecretKind::AccountPassword, PW.to_string());
    e.run(&mut j, &|_| {}).unwrap();
    assert!(j.is_complete());
    let copy = InstallJournal::load(&target.join("var/log/pikko-install/journal.json"))
        .unwrap()
        .expect("the journal is in the new system");
    assert!(copy.is_complete());
    assert_eq!(copy.current, None);
    assert_eq!(
        std::fs::read_to_string(target.join("var/log/pikko-install/ptable.dump")).unwrap(),
        "label: gpt\n"
    );
    for f in [
        target.join("var/log/pikko-install/journal.json"),
        jpath.clone(),
    ] {
        assert!(!std::fs::read_to_string(f).unwrap().contains(PW));
    }
    // Run again: already done, nothing changes.
    let before = std::fs::read(target.join("var/log/pikko-install/journal.json")).unwrap();
    e.run(&mut j, &|_| {}).unwrap();
    assert_eq!(
        before,
        std::fs::read(target.join("var/log/pikko-install/journal.json")).unwrap()
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

// ------------------------------------------------- fix round 3 (review)

/// A scripted `sfdisk` and friends for one loop disk now called `now`.
struct FakeDisk {
    now: String,
    /// What `sfdisk -J` lists: (number, start sector, size sector).
    entries: Vec<(u32, u64, u64)>,
    /// What `sfdisk -d` prints after the table was written back.
    dump_after: String,
    stdins: std::sync::Mutex<Vec<String>>,
    calls: std::sync::Mutex<Vec<String>>,
}

fn out(code: i32, stdout: &str) -> std::process::Output {
    use std::os::unix::process::ExitStatusExt;
    std::process::Output {
        status: std::process::ExitStatus::from_raw(code << 8),
        stdout: stdout.as_bytes().to_vec(),
        stderr: vec![],
    }
}

impl pikko_os_core::Runner for FakeDisk {
    fn run(&self, argv: &[&str]) -> std::io::Result<std::process::Output> {
        self.calls.lock().unwrap().push(argv.join(" "));
        Ok(match argv {
            ["mountpoint", ..] | ["cryptsetup", "status", ..] => out(1, ""),
            ["sfdisk", "-J", _] => {
                let parts: Vec<String> = self
                    .entries
                    .iter()
                    .map(|(n, s, z)| {
                        format!(
                            r#"{{"node":"/dev/{}p{n}","start":{s},"size":{z},"type":"X"}}"#,
                            self.now
                        )
                    })
                    .collect();
                out(
                    0,
                    &format!(
                        r#"{{"partitiontable":{{"label":"gpt","sectorsize":512,"firstlba":2048,"lastlba":90000000,"partitions":[{}]}}}}"#,
                        parts.join(",")
                    ),
                )
            }
            ["sfdisk", "-d", _] => out(0, &self.dump_after),
            _ => out(0, ""),
        })
    }
    fn run_with_stdin(&self, argv: &[&str], stdin: &[u8]) -> std::io::Result<std::process::Output> {
        self.stdins
            .lock()
            .unwrap()
            .push(String::from_utf8_lossy(stdin).into_owned());
        self.run(argv)
    }
}

fn saved_under(name: &str) -> String {
    format!(
        "label: gpt\nlabel-id: 1111-2222\ndevice: /dev/{name}\nunit: sectors\nfirst-lba: 2048\n\n\
         /dev/{name}p1 : start=2048, size=204800, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B\n\
         /dev/{name}p2 : start=206848, size=409600, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7\n\
         /dev/{name}p3 : start=86599680, size=204800, type=DE94BBA4-06D1-4D40-A16A-BFD50179D6AC\n"
    )
}

fn beside_setup(disk: &str) -> DiskSetup {
    let p = PartitionPlan {
        ops: vec![
            DiskOp::SavePtable,
            DiskOp::Create {
                role: Role::Boot,
                size_mb: Some(1024),
            },
        ],
        layout: Layout {
            subvols: SUBVOLS,
            boot_mb: BOOT_MB,
            region: None,
            reuse_esp: None,
        },
    };
    let mut s = DiskSetup::new(disk, p, &std::env::temp_dir().join("pikko-30a-no-target"));
    s.settle = vec![];
    s
}

fn after_create(name: &str) -> (InstallJournal, PathBuf) {
    let tmp = std::env::temp_dir().join(format!("pikko-30a-rb-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let jpath = tmp.join("esp").join(ESP_JOURNAL);
    let mut j = journal(
        Mode::Beside {
            windows_node: "loop0p2".into(),
            linux_mb: 40960,
        },
        "loop0",
    );
    j.original.ptable_dump = saved_under("loop0");
    j.done = vec![
        StageId::Checks,
        StageId::SavePtable,
        StageId::CreatePartitions,
        StageId::Format,
        StageId::MountTarget,
    ];
    j.current = Some((StageId::CopySystem, 0));
    j.save(&jpath).unwrap();
    std::fs::write(jpath.with_file_name("ptable.dump"), saved_under("loop0")).unwrap();
    (j, jpath)
}

#[test]
fn rollback_after_a_rename_writes_the_table_under_the_new_name_and_checks_it() {
    let (j, jpath) = after_create("ok");
    let fake = FakeDisk {
        now: "loop1".into(),
        entries: vec![
            (1, 2048, 204800),
            (2, 206848, 409600),
            (3, 86599680, 204800),
            (4, 616448, 2097152),
            (5, 2713600, 81788928),
        ],
        dump_after: saved_under("loop1"),
        stdins: Default::default(),
        calls: Default::default(),
    };
    pikko_install::disk::rollback(&beside_setup("/dev/loop1"), &fake, &jpath, &j)
        .expect("the saved table is put back and checked");
    let written = fake.stdins.lock().unwrap().join("");
    assert!(written.contains("/dev/loop1p2 : start=206848"), "{written}");
    assert!(
        !written.contains("loop0"),
        "the old name is never written: {written}"
    );
    let calls = fake.calls.lock().unwrap().join("\n");
    assert!(
        calls.contains("sfdisk --no-reread --no-tell-kernel --delete /dev/loop1 4 5"),
        "{calls}"
    );
    // The failure words say what happened.
    let err = StageError::Failed("copy failed".into());
    let rep = failure_report(&beside_setup("/dev/loop1"), &fake, &jpath, &j, &err, &[]);
    assert_eq!(rep.rollback, RollbackOutcome::RolledBack);
    assert!(
        rep.words.contains("put the drive back the way it was"),
        "{}",
        rep.words
    );
}

#[test]
fn a_rollback_that_wrote_but_could_not_be_checked_says_so() {
    let (j, jpath) = after_create("bad");
    let fake = FakeDisk {
        now: "loop1".into(),
        entries: vec![
            (1, 2048, 204800),
            (2, 206848, 409600),
            (3, 86599680, 204800),
            (4, 616448, 2097152),
        ],
        // The table read back is not the saved one.
        dump_after: saved_under("loop1").replace("size=409600", "size=409599"),
        stdins: Default::default(),
        calls: Default::default(),
    };
    let err = StageError::Failed("copy failed".into());
    let rep = failure_report(&beside_setup("/dev/loop1"), &fake, &jpath, &j, &err, &[]);
    assert!(
        matches!(rep.rollback, RollbackOutcome::Incomplete(_)),
        "{:?}",
        rep.rollback
    );
    assert!(
        !rep.words.contains("left the drive as it is"),
        "{}",
        rep.words
    );
    assert!(
        !rep.words.contains("did not remove anything"),
        "{}",
        rep.words
    );
    assert!(!rep.words.contains("the way it was"), "{}", rep.words);
    assert!(rep.words.contains("could not finish"), "{}", rep.words);
}

#[test]
fn advanced_moves_the_journal_only_onto_its_own_disks_esp() {
    let mut d = disk("sda", 200_000, true, false);
    d.partitions[0].node = "sda1".into(); // the ESP
    assert!(journal_may_move_to(&d, "/dev/sda1"));
    assert!(!journal_may_move_to(&d, "/dev/sdb1"), "another disk's ESP");
    assert!(!journal_may_move_to(&d, "/dev/sda2"), "not an ESP");
    assert!(
        !journal_may_move_to(&d, "sda1"),
        "only a /dev path from findmnt"
    );
}

// ---- Task 31 carry-ins: no silent set-aside after a busy probe, and an
// incomplete rollback stays visible to the next check.

#[test]
fn an_unfinished_journal_found_after_the_read_write_mount_is_never_set_aside_silently() {
    use pikko_install::cli::unchecked_open_install;
    let open = journal(Mode::Advanced, "sda"); // unfinished: no Finish
    let mut done = journal(Mode::Advanced, "sda");
    done.done.push(StageId::Finish);
    // The read-only look failed (busy) and saw nothing; the read-write reload sees it.
    assert!(
        unchecked_open_install(Some(&open), false).is_some(),
        "an unchecked unfinished journal stops the install"
    );
    assert!(
        unchecked_open_install(Some(&open), true).is_none(),
        "the checked one"
    );
    assert!(
        unchecked_open_install(Some(&done), false).is_none(),
        "a finished one"
    );
    assert!(unchecked_open_install(None, false).is_none(), "none at all");
}

#[test]
fn an_incomplete_rollback_keeps_its_journal_and_the_next_check_refuses_to_resume_it() {
    use pikko_install::cli::settle_after_rollback;
    let tmp = std::env::temp_dir().join(format!("pikko-31-incomplete-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let jpath = tmp.join(ESP_JOURNAL);
    let mut j = journal(Mode::Advanced, "sda");
    j.save(&jpath).unwrap();
    let now = disk("sda", 200_000, false, false);
    assert_eq!(
        resume_verdict(&j, &now),
        Resume::Continue,
        "control: it could carry on"
    );

    settle_after_rollback(&mut j, &jpath, &RollbackOutcome::Incomplete("x".into()));
    // Not set aside: the journal is still where the next check looks.
    let back = InstallJournal::load(&jpath)
        .unwrap()
        .expect("journal stays");
    assert!(back.rollback_incomplete, "marked on disk");
    assert!(
        !jpath
            .with_file_name("journal.json.rollback-incomplete")
            .exists()
    );
    assert!(
        matches!(resume_verdict(&back, &now), Resume::Refuse(_)),
        "never carries on"
    );
    // Journals written before the field existed still load.
    let text = std::fs::read_to_string(&jpath).unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v.as_object_mut().unwrap().remove("rollback_incomplete");
    std::fs::write(&jpath, v.to_string()).unwrap();
    assert!(
        !InstallJournal::load(&jpath)
            .unwrap()
            .unwrap()
            .rollback_incomplete
    );

    // A completed rollback is the one that is set aside.
    let mut j2 = journal(Mode::Advanced, "sda");
    j2.save(&jpath).unwrap();
    settle_after_rollback(&mut j2, &jpath, &RollbackOutcome::RolledBack);
    assert!(!jpath.exists());
    assert!(jpath.with_file_name("journal.json.rolled-back").exists());
    // Nothing to undo / not allowed: untouched.
    let mut j3 = journal(Mode::Advanced, "sda");
    j3.save(&jpath).unwrap();
    settle_after_rollback(&mut j3, &jpath, &RollbackOutcome::NotAllowed("x".into()));
    assert!(jpath.exists());
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn incomplete_rollback_words_give_a_next_step() {
    let (j, jpath) = after_create("incomplete-words");
    let fake = FakeDisk {
        now: "loop1".into(),
        entries: vec![
            (1, 2048, 204800),
            (2, 206848, 409600),
            (3, 86599680, 204800),
            (4, 616448, 2097152),
        ],
        dump_after: saved_under("loop1").replace("size=409600", "size=409599"),
        stdins: Default::default(),
        calls: Default::default(),
    };
    let err = StageError::Failed("copy failed".into());
    let rep = failure_report(&beside_setup("/dev/loop1"), &fake, &jpath, &j, &err, &[]);
    assert!(matches!(rep.rollback, RollbackOutcome::Incomplete(_)));
    assert!(rep.words.contains("Disk Management"), "{}", rep.words);
    assert!(rep.words.contains("Replace"), "{}", rep.words);
    assert!(
        rep.words.contains("start the installer again"),
        "{}",
        rep.words
    );
    for jargon in [
        "GPT",
        "ESP",
        "LUKS",
        "subvolume",
        "initramfs",
        "grub",
        "fsck",
    ] {
        assert!(!rep.words.contains(jargon), "{jargon}: {}", rep.words);
    }
}

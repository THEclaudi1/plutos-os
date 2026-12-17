use pikko_install::checks::{CheckContext, ReadOnly, checks, is_read_only, probe_disks};
use pikko_install::*;
use pikko_os_core::{PowerFacts, Runner};
use std::io;
use std::os::unix::process::ExitStatusExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::{ExitStatus, Output};
use std::sync::Mutex;

fn fx(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// Answers by program name and a distinguishing word; records every argv.
struct Fake {
    calls: Mutex<Vec<Vec<String>>>,
    /// (needle in the joined argv, exit code, stdout, stderr)
    rules: Vec<(String, i32, Vec<u8>, String)>,
}
impl Fake {
    fn new() -> Self {
        Fake {
            calls: Mutex::new(vec![]),
            rules: vec![],
        }
    }
    fn on(mut self, needle: &str, code: i32, out: impl Into<Vec<u8>>, err: &str) -> Self {
        self.rules
            .push((needle.into(), code, out.into(), err.into()));
        self
    }
    fn calls(&self) -> Vec<Vec<String>> {
        self.calls.lock().unwrap().clone()
    }
    fn progs(&self) -> Vec<String> {
        self.calls().iter().map(|c| c[0].clone()).collect()
    }
}
impl Runner for Fake {
    fn run(&self, argv: &[&str]) -> io::Result<Output> {
        self.calls
            .lock()
            .unwrap()
            .push(argv.iter().map(|s| s.to_string()).collect());
        let j = argv.join(" ");
        for (n, code, out, err) in self.rules.iter().rev() {
            if j.contains(n.as_str()) {
                return Ok(Output {
                    status: ExitStatus::from_raw(code << 8),
                    stdout: out.clone(),
                    stderr: err.clone().into_bytes(),
                });
            }
        }
        Ok(Output {
            status: ExitStatus::from_raw(0),
            stdout: vec![],
            stderr: vec![],
        })
    }
}

fn power_ok_ctx() -> CheckContext {
    CheckContext {
        power: PowerFacts {
            has_battery: false,
            on_ac: false,
            battery_percent: None,
        },
    }
}

fn disk() -> DiskFacts {
    DiskFacts {
        id: "nvme0n1".into(),
        name: "Samsung SSD 980".into(),
        size_mb: 512_000,
        table: Table::Gpt,
        partitions: vec![
            PartFacts {
                node: "nvme0n1p1".into(),
                start_mb: 1,
                size_mb: 260,
                kind: PartKind::Esp,
                encrypted: Encrypted::No,
            },
            PartFacts {
                node: "nvme0n1p2".into(),
                start_mb: 261,
                size_mb: 204_800,
                kind: PartKind::WindowsNtfs { used_mb: 90_000 },
                encrypted: Encrypted::No,
            },
        ],
        free: vec![],
        removable: false,
        uefi_boot: true,
    }
}

const SMART_OK: &str = r#"{"smart_status":{"passed":true}}"#;
const SMART_BAD: &str = r#"{"smart_status":{"passed":false}}"#;

fn healthy() -> Fake {
    Fake::new()
        .on("smartctl", 0, SMART_OK, "")
        .on("lspci", 0, fx("lspci-plain.txt"), "")
        .on("head -c 512", 0, fx("ntfs-boot-sector.bin"), "")
        .on("blkid", 0, "TYPE=ntfs\n", "")
}

#[test]
fn checks_never_write() {
    // Every kind of refusal path, recorded.
    let r = healthy().on("ntfs-3g.probe", 14, "", "").on(
        "ntfsresize",
        1,
        "",
        "Volume is scheduled for check.",
    );
    let rep = checks(&disk(), &r, &power_ok_ctx());
    assert!(!rep.refusals.is_empty());
    let calls = r.calls();
    assert!(calls.len() >= 5, "{calls:?}");
    for c in &calls {
        let v: Vec<&str> = c.iter().map(String::as_str).collect();
        assert!(is_read_only(&v), "not read-only: {c:?}");
    }
    // And the probes the ruling names are among them.
    assert!(
        calls
            .iter()
            .any(|c| c[0] == "ntfs-3g.probe" && c[1] == "--readwrite")
    );
    assert!(
        calls
            .iter()
            .any(|c| c[0] == "ntfsresize" && c.contains(&"--no-action".to_string()))
    );
    assert!(
        !calls
            .iter()
            .any(|c| c.iter().any(|a| a == "-f" || a == "--force"))
    );
    assert!(
        !calls.iter().any(|c| c[0] == "ntfsfix"),
        "ntfsfix is not a detector"
    );
}

#[test]
fn read_only_wrapper_panics_on_writers_and_unknown_tools() {
    let bad: &[&[&str]] = &[
        &["mkfs.ext4", "/dev/x"],
        &["mkfs.vfat", "/dev/x"],
        &["mkntfs", "/dev/x"],
        &["ntfsresize", "--size", "1G", "/dev/x"],
        &["ntfsresize", "-f", "--size", "1G", "/dev/x"],
        &[
            "ntfsresize",
            "--no-action",
            "--force",
            "--size",
            "1G",
            "/dev/x",
        ],
        &["ntfsresize", "--no-action", "-f", "--size", "1G", "/dev/x"],
        &["ntfsresize", "--info", "-f", "/dev/x"],
        &["ntfsresize", "--info", "/dev/x"],
        &[
            "ntfsresize",
            "--size",
            "1G",
            "--no-action",
            "/dev/x",
            "--force",
        ],
        &["ntfsfix", "-n", "/dev/x"],
        &["ntfsfix", "/dev/x"],
        &["sfdisk", "/dev/x"],
        &["sfdisk", "--force", "/dev/x"],
        &["ntfs-3g.probe", "--readonly", "/dev/x"],
        &["ntfs-3g", "/dev/x", "/mnt"],
        &["wipefs", "-a", "/dev/x"],
        &["dd", "if=/dev/zero", "of=/dev/x"],
    ];
    for argv in bad {
        assert!(!is_read_only(argv), "{argv:?} should not be read-only");
        let inner = Fake::new();
        let ro = ReadOnly::new(&inner);
        let r = catch_unwind(AssertUnwindSafe(|| {
            let _ = ro.run(argv);
        }));
        assert!(r.is_err(), "{argv:?} did not panic");
        assert!(inner.calls().is_empty(), "{argv:?} reached the runner");
    }
    let good: &[&[&str]] = &[
        &["smartctl", "-H", "-j", "/dev/x"],
        &["blkid", "-p", "-o", "export", "/dev/x"],
        &["lsblk", "-J", "-b", "-o", "NAME"],
        &["lspci", "-nn"],
        &["sfdisk", "-J", "/dev/x"],
        &["sfdisk", "-d", "/dev/x"],
        &["sfdisk", "-F", "/dev/x"],
        &["ntfsresize", "--no-action", "--size", "100M", "/dev/x"],
        &["ntfs-3g.probe", "--readwrite", "/dev/x"],
        &["head", "-c", "512", "/dev/x"],
    ];
    for argv in good {
        assert!(is_read_only(argv), "{argv:?} should be allowed");
    }
}

#[test]
fn bitlocker_signature_fixture_detected() {
    // blkid says nothing useful; the 512-byte boot sector carries the OEM id.
    let r = healthy().on("head -c 512", 0, fx("bitlocker-boot-sector.bin"), "");
    let rep = checks(&disk(), &r, &power_ok_ctx());
    assert!(
        rep.refusals.contains(&Refusal::BitLocker),
        "{:?}",
        rep.refusals
    );
    // No NTFS probe is attempted on a locked volume.
    assert!(!r.progs().contains(&"ntfs-3g.probe".to_string()));
}

#[test]
fn bitlocker_type_from_blkid_detected() {
    let r = healthy().on("blkid", 0, "TYPE=BitLocker\n", "");
    let rep = checks(&disk(), &r, &power_ok_ctx());
    assert!(rep.refusals.contains(&Refusal::BitLocker));
}

#[test]
fn rst_fixture_detected() {
    let r = healthy().on("lspci", 0, fx("lspci-rst.txt"), "");
    let rep = checks(&disk(), &r, &power_ok_ctx());
    assert!(
        rep.refusals.contains(&Refusal::IntelRst),
        "{:?}",
        rep.refusals
    );
    // A non-Intel RAID controller is not RST.
    let rep = checks(&disk(), &healthy(), &power_ok_ctx());
    assert!(!rep.refusals.contains(&Refusal::IntelRst));
}

#[test]
fn hibernated_ntfs_refused_with_start_windows_steps() {
    let r = healthy().on(
        "ntfs-3g.probe",
        14,
        "",
        "Windows is hibernated, refused to mount.",
    );
    let rep = checks(&disk(), &r, &power_ok_ctx());
    assert_eq!(rep.refusals, vec![Refusal::WindowsHibernated]);
    let w = rep.refusals[0].words();
    assert!(w.contains("Windows") && w.contains("Restart"), "{w}");
    assert!(w.contains("Nothing was changed"));
}

#[test]
fn marked_for_check_is_always_refused_with_start_windows_steps() {
    // ntfsresize --no-action without -f is the detector (spike D).
    let r = healthy().on(
        "ntfsresize",
        1,
        "",
        "Volume is scheduled for check.\nRun chkdsk /f",
    );
    let rep = checks(&disk(), &r, &power_ok_ctx());
    assert_eq!(rep.refusals, vec![Refusal::WindowsMarkedForCheck]);
    let w = rep.refusals[0].words();
    assert!(w.contains("Start Windows once"), "{w}");
    assert!(w.contains("shut it down fully"), "{w}");
    assert!(w.contains("not Sleep"), "{w}");
    // No exception for any journal: checks() has no journal input at all, and
    // never offers a forced resize.
    assert!(!r.calls().iter().any(|c| c.iter().any(|a| a == "-f")));
    // A resize that fails for another reason is not "marked".
    let r = healthy().on("ntfsresize", 1, "", "something else broke");
    let rep = checks(&disk(), &r, &power_ok_ctx());
    assert!(!rep.refusals.contains(&Refusal::WindowsMarkedForCheck));
}

#[test]
fn volume_that_cannot_be_opened_needs_windows_too() {
    let r = healthy().on("ntfs-3g.probe", 18, "", "");
    let rep = checks(&disk(), &r, &power_ok_ctx());
    assert_eq!(rep.refusals, vec![Refusal::WindowsMarkedForCheck]);
}

#[test]
fn smart_failing_stops_before_anything() {
    let r = healthy().on("smartctl", 8, SMART_BAD, "");
    let rep = checks(&disk(), &r, &power_ok_ctx());
    assert_eq!(rep.refusals, vec![Refusal::DiskErrors]);
    assert_eq!(
        r.progs(),
        // the read-only sector-size query comes first, then SMART; nothing else
        vec!["lsblk".to_string(), "smartctl".to_string()],
        "nothing else may run"
    );
}

#[test]
fn smartctl_missing_or_silent_is_not_a_failing_drive() {
    // Exit 127 and no output (a tool that is not there) is only a note.
    let r = healthy().on("smartctl", 127, "", "");
    let rep = checks(&disk(), &r, &power_ok_ctx());
    assert!(rep.refusals.is_empty(), "{:?}", rep.refusals);
    assert!(rep.notes.iter().any(|n| n.contains("SMART")));
    // The exit-status bit inside smartctl's own JSON still counts.
    let r = healthy().on("smartctl", 8, r#"{"smartctl":{"exit_status":8}}"#, "");
    let rep = checks(&disk(), &r, &power_ok_ctx());
    assert_eq!(rep.refusals, vec![Refusal::DiskErrors]);
}

#[test]
fn power_rule_is_the_shared_one() {
    let low = CheckContext {
        power: PowerFacts {
            has_battery: true,
            on_ac: false,
            battery_percent: Some(40),
        },
    };
    let rep = checks(&disk(), &healthy(), &low);
    assert!(
        rep.refusals
            .contains(&Refusal::NeedPower { percent: Some(40) })
    );
    for p in [
        PowerFacts {
            has_battery: true,
            on_ac: true,
            battery_percent: Some(10),
        },
        PowerFacts {
            has_battery: true,
            on_ac: false,
            battery_percent: Some(51),
        },
    ] {
        let rep = checks(&disk(), &healthy(), &CheckContext { power: p });
        assert!(rep.refusals.is_empty(), "{:?}", rep.refusals);
    }
    let exactly50 = PowerFacts {
        has_battery: true,
        on_ac: false,
        battery_percent: Some(50),
    };
    let rep = checks(&disk(), &healthy(), &CheckContext { power: exactly50 });
    assert!(
        rep.refusals
            .contains(&Refusal::NeedPower { percent: Some(50) })
    );
}

#[test]
fn no_battery_counts_as_power() {
    let rep = checks(&disk(), &healthy(), &power_ok_ctx());
    assert!(rep.refusals.is_empty(), "{:?}", rep.refusals);
}

#[test]
fn bios_boot_reports_bios_boot_first() {
    let mut d = disk();
    d.uefi_boot = false;
    let low = CheckContext {
        power: PowerFacts {
            has_battery: true,
            on_ac: false,
            battery_percent: Some(5),
        },
    };
    let r = healthy().on("lspci", 0, fx("lspci-rst.txt"), "");
    let rep = checks(&d, &r, &low);
    assert_eq!(rep.refusals[0], Refusal::BiosBoot);
    assert!(rep.refusals.len() >= 3, "{:?}", rep.refusals);
}

#[test]
fn free_extents_are_read_from_sfdisk_f() {
    let r = Fake::new()
        .on("lsblk", 0, fx("lsblk.json"), "")
        .on("sfdisk -J", 0, fx("sfdisk-J.json"), "")
        .on("sfdisk -F", 0, fx("sfdisk-free.txt"), "")
        .on("blkid", 0, "TYPE=ntfs\n", "");
    let disks = probe_disks(&r).unwrap();
    let d = disks.iter().find(|d| d.id == "nvme0n1").expect("nvme disk");
    assert_eq!(d.name, "Samsung SSD 980 500 GB");
    assert_eq!(d.size_mb, 512_000);
    assert_eq!(d.table, Table::Gpt);
    // 626688 sectors * 512 = 306 MiB start; 209088512 sectors = 102094 MiB.
    assert_eq!(d.free.len(), 2);
    assert_eq!(
        d.free[1],
        FreeExtent {
            start_mb: 306,
            size_mb: 102_094
        }
    );
    assert_eq!(d.partitions.len(), 3);
    assert_eq!(d.partitions[0].kind, PartKind::Esp);
    assert!(matches!(d.partitions[1].kind, PartKind::WindowsNtfs { .. }));
    assert_eq!(d.partitions[2].kind, PartKind::WindowsRecovery);
    assert_eq!(d.partitions[1].start_mb, 261);
    // The USB stick is listed and marked removable; loop and rom are not disks.
    assert!(disks.iter().any(|d| d.id == "sda" && d.removable));
    assert!(
        !disks
            .iter()
            .any(|d| d.id.starts_with("loop") || d.id == "sr0")
    );
    for c in r.calls() {
        let v: Vec<&str> = c.iter().map(String::as_str).collect();
        assert!(is_read_only(&v), "{c:?}");
    }
}

#[test]
fn a_4kn_drive_is_refused_at_the_checks_stage() {
    let r = healthy().on("LOG-SEC", 0, "4096\n", "");
    let rep = checks(&disk(), &r, &power_ok_ctx());
    assert_eq!(rep.refusals.len(), 1, "{:?}", rep.refusals);
    match &rep.refusals[0] {
        Refusal::UnsupportedLayout(w) => assert!(w.contains("4096-byte sectors"), "{w}"),
        other => panic!("wrong refusal: {other:?}"),
    }
    assert!(
        !r.progs().contains(&"ntfs-3g.probe".to_string()),
        "nothing else may run after the sector refusal"
    );
}

#[test]
fn a_512_byte_drive_passes_the_sector_check() {
    let r = healthy().on("LOG-SEC", 0, "512\n", "");
    let rep = checks(&disk(), &r, &power_ok_ctx());
    assert!(
        !rep.refusals
            .iter()
            .any(|f| matches!(f, Refusal::UnsupportedLayout(_))),
        "{:?}",
        rep.refusals
    );
}

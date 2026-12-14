use pikko_install::*;

const GB: u64 = 1024;

fn part(node: &str, start: u64, size: u64, kind: PartKind) -> PartFacts {
    PartFacts {
        node: node.into(),
        start_mb: start,
        size_mb: size,
        kind,
        encrypted: Encrypted::No,
    }
}

/// A Windows disk as Windows' own shrink leaves it: ESP, MSR-less, C:, recovery,
/// then free space at the end.
fn windows_disk(free_gb: u64) -> DiskFacts {
    let mut free = vec![];
    if free_gb > 0 {
        free.push(FreeExtent {
            start_mb: 199 * GB + 261 + 800,
            size_mb: free_gb * GB,
        });
    }
    DiskFacts {
        id: "nvme0n1".into(),
        name: "Samsung SSD 980".into(),
        size_mb: 200 * GB + free_gb * GB,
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
        free,
        removable: false,
        uefi_boot: true,
    }
}

fn beside(mb: u64) -> Mode {
    Mode::Beside {
        windows_node: "nvme0n1p2".into(),
        linux_mb: mb,
    }
}

fn replace(name: &str) -> Mode {
    Mode::Replace {
        disk_id: "nvme0n1".into(),
        typed_name: name.into(),
    }
}

#[test]
fn beside_never_touches_esp_format_or_windows_boot_files() {
    let p = plan(&beside(60 * GB), &windows_disk(80)).unwrap();
    assert!(!p.ops.contains(&DiskOp::Format { role: Role::Esp }));
    assert!(!p.ops.iter().any(|o| matches!(
        o,
        DiskOp::Create {
            role: Role::Esp,
            ..
        }
    )));
    assert!(!p.ops.contains(&DiskOp::WipeDisk));
    assert_eq!(p.layout.reuse_esp.as_deref(), Some("nvme0n1p1"));
}

#[test]
fn beside_creates_only_in_existing_free_space_and_never_resizes() {
    let disk = windows_disk(80);
    let p = plan(&beside(60 * GB), &disk).unwrap();
    // Only these op kinds can appear; none names or changes an existing partition.
    for op in &p.ops {
        assert!(matches!(
            op,
            DiskOp::SavePtable
                | DiskOp::Create {
                    role: Role::Boot | Role::Root,
                    ..
                }
                | DiskOp::Format {
                    role: Role::Boot | Role::Root
                }
        ));
    }
    assert_eq!(p.ops[0], DiskOp::SavePtable);
    let region = p.layout.region.expect("beside has a region");
    assert!(disk.free.iter().any(|f| region.start_mb >= f.start_mb
        && region.start_mb + region.size_mb <= f.start_mb + f.size_mb));
    let created: u64 = p
        .ops
        .iter()
        .map(|o| match o {
            DiskOp::Create {
                size_mb: Some(s), ..
            } => *s,
            DiskOp::Create { size_mb: None, .. } => panic!("beside sizes are explicit"),
            _ => 0,
        })
        .sum();
    assert_eq!(created, 60 * GB);
    assert!(created <= region.size_mb);
    // Creates come before formats.
    let last_create = p
        .ops
        .iter()
        .rposition(|o| matches!(o, DiskOp::Create { .. }))
        .unwrap();
    let first_format = p
        .ops
        .iter()
        .position(|o| matches!(o, DiskOp::Format { .. }))
        .unwrap();
    assert!(last_create < first_format);
}

#[test]
fn beside_does_not_use_space_inside_windows_even_if_mostly_empty() {
    // 150 GB of unused NTFS must not count; only the 20 GB free extent does.
    let r = plan(&beside(60 * GB), &windows_disk(20)).unwrap_err();
    assert_eq!(
        r,
        Refusal::NotEnoughSpace {
            need_mb: 60 * GB,
            have_mb: 20 * GB
        }
    );
}

#[test]
fn not_enough_free_space_gives_shrink_steps_and_offers_replace() {
    let disk = windows_disk(0);
    let r = plan(&beside(60 * GB), &disk).unwrap_err();
    assert_eq!(
        r,
        Refusal::NotEnoughSpace {
            need_mb: 60 * GB,
            have_mb: 0
        }
    );
    let w = r.words();
    assert!(w.contains("Windows"), "{w}");
    assert!(w.contains("assistant"), "{w}");
    assert!(w.contains("Replace"), "{w}");
    assert!(plan(&replace("Samsung SSD 980"), &disk).is_ok());
}

#[test]
fn space_split_over_two_extents_does_not_add_up() {
    let mut disk = windows_disk(0);
    disk.free = vec![
        FreeExtent {
            start_mb: 200 * GB,
            size_mb: 30 * GB,
        },
        FreeExtent {
            start_mb: 240 * GB,
            size_mb: 30 * GB,
        },
    ];
    disk.size_mb = 280 * GB;
    let r = plan(&beside(50 * GB), &disk).unwrap_err();
    assert_eq!(
        r,
        Refusal::NotEnoughSpace {
            need_mb: 50 * GB,
            have_mb: 30 * GB
        }
    );
}

#[test]
fn replace_needs_exact_typed_name() {
    let disk = windows_disk(0);
    for bad in [
        "samsung ssd 980",
        "Samsung SSD 980 ",
        " Samsung SSD 980",
        "",
        "Samsung SSD",
    ] {
        assert_eq!(
            plan(&replace(bad), &disk).unwrap_err(),
            Refusal::DiskNameMismatch,
            "{bad:?}"
        );
    }
    let p = plan(&replace("Samsung SSD 980"), &disk).unwrap();
    assert_eq!(p.ops[0], DiskOp::SavePtable);
    assert!(p.ops.contains(&DiskOp::WipeDisk));
    assert!(p.ops.contains(&DiskOp::Create {
        role: Role::Esp,
        size_mb: Some(ESP_MB)
    }));
    assert!(p.ops.contains(&DiskOp::Create {
        role: Role::Root,
        size_mb: None
    }));
    assert_eq!(p.layout.reuse_esp, None);
}

#[test]
fn replace_refuses_the_wrong_disk() {
    let m = Mode::Replace {
        disk_id: "sda".into(),
        typed_name: "Samsung SSD 980".into(),
    };
    assert!(matches!(
        plan(&m, &windows_disk(0)),
        Err(Refusal::UnsupportedLayout(_))
    ));
}

#[test]
fn bitlocker_refuses_with_steps() {
    let mut disk = windows_disk(80);
    disk.partitions[1].encrypted = Encrypted::BitLocker;
    let r = plan(&beside(60 * GB), &disk).unwrap_err();
    assert_eq!(r, Refusal::BitLocker);
    assert!(r.words().contains("suspend"), "{}", r.words());
    assert!(r.words().contains("Windows"));
}

#[test]
fn mbr_windows_is_not_offered_beside() {
    let mut disk = windows_disk(80);
    disk.table = Table::Mbr;
    let r = plan(&beside(60 * GB), &disk).unwrap_err();
    assert_eq!(r, Refusal::NoUefiWindows);
    assert!(plan(&replace("Samsung SSD 980"), &disk).is_ok());
    assert!(plan(&Mode::Advanced, &disk).is_ok());
}

#[test]
fn bios_boot_refuses_every_mode_in_plain_words() {
    let mut disk = windows_disk(80);
    disk.uefi_boot = false;
    for m in [beside(60 * GB), replace("Samsung SSD 980"), Mode::Advanced] {
        let r = plan(&m, &disk).unwrap_err();
        assert_eq!(r, Refusal::BiosBoot);
        assert!(r.words().contains("still try"), "{}", r.words());
    }
}

#[test]
fn below_min_linux_refused() {
    let r = plan(&beside(MIN_LINUX_MB - 1), &windows_disk(80)).unwrap_err();
    assert!(matches!(r, Refusal::NotEnoughSpace { need_mb, .. } if need_mb == MIN_LINUX_MB));
    let tiny = DiskFacts {
        size_mb: 20 * GB,
        free: vec![],
        partitions: vec![],
        ..windows_disk(0)
    };
    assert!(matches!(
        plan(&replace("Samsung SSD 980"), &tiny),
        Err(Refusal::NotEnoughSpace { .. })
    ));
}

#[test]
fn plan_is_deterministic() {
    let d = windows_disk(80);
    let a = plan(&beside(60 * GB), &d).unwrap();
    let b = plan(&beside(60 * GB), &d).unwrap();
    assert_eq!(a, b);
    assert_eq!(serde_json_free_debug(&a), serde_json_free_debug(&b));
}

fn serde_json_free_debug<T: std::fmt::Debug>(t: &T) -> String {
    format!("{t:?}")
}

#[test]
fn windows_recovery_partition_is_left_alone() {
    // Recovery sits after C:; our space is the extent after it, and no op can
    // name it, move it or delete it.
    let disk = windows_disk(80);
    let p = plan(&beside(60 * GB), &disk).unwrap();
    let region = p.layout.region.unwrap();
    for part in &disk.partitions {
        let (s, e) = (part.start_mb, part.start_mb + part.size_mb);
        assert!(
            region.start_mb >= e || region.start_mb + region.size_mb <= s,
            "overlaps {}",
            part.node
        );
    }
    assert!(!p.ops.iter().any(|o| matches!(o, DiskOp::WipeDisk)));
}

#[test]
fn layout_has_the_eight_r3_subvolumes() {
    assert_eq!(SUBVOLS.len(), 8);
    assert!(SUBVOLS.contains(&"@snapd") && SUBVOLS.contains(&"@varsnap"));
    let p = plan(&beside(60 * GB), &windows_disk(80)).unwrap();
    assert_eq!(p.layout.subvols, SUBVOLS);
    assert_eq!(p.layout.boot_mb, BOOT_MB);
}

#[test]
fn beside_with_no_esp_is_unsupported() {
    let mut disk = windows_disk(80);
    disk.partitions.remove(0);
    assert!(matches!(
        plan(&beside(60 * GB), &disk),
        Err(Refusal::UnsupportedLayout(_))
    ));
}

#[test]
fn beside_picks_the_smallest_extent_that_fits() {
    let mut disk = windows_disk(0);
    disk.free = vec![
        FreeExtent {
            start_mb: 200 * GB,
            size_mb: 120 * GB,
        },
        FreeExtent {
            start_mb: 400 * GB,
            size_mb: 70 * GB,
        },
    ];
    disk.size_mb = 470 * GB;
    let p = plan(&beside(60 * GB), &disk).unwrap();
    assert_eq!(p.layout.region.unwrap().start_mb, 400 * GB);
}

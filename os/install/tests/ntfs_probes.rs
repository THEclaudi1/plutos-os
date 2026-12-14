//! Needs real ntfs-3g tools and mkntfs images, so it only runs from
//! `os/install/tests/t_checks.sh` inside the OS rig (`--ignored`). Proves, with
//! the real programs, that the two NTFS probes of Ruling P25 leave an image
//! byte-identical, and that `checks` sees the right state of each image.
//! PIKKO_NTFS_IMAGES is a directory holding clean.img, hib.img and marked.img.

use pikko_install::*;
use pikko_os_core::{PowerFacts, Runner, SystemRunner};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

fn sha(p: &std::path::Path) -> String {
    Sha256::digest(std::fs::read(p).unwrap())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn disk_of(img: &str) -> DiskFacts {
    DiskFacts {
        id: "pikko-test-image".into(),
        name: "image".into(),
        size_mb: 64,
        table: Table::Gpt,
        partitions: vec![PartFacts {
            node: img.into(), // an absolute path is used as is
            start_mb: 1,
            size_mb: 32,
            kind: PartKind::WindowsNtfs { used_mb: 1 },
            encrypted: Encrypted::No,
        }],
        free: vec![],
        removable: false,
        uefi_boot: true,
    }
}

#[test]
#[ignore = "needs mkntfs images; run by os/install/tests/t_checks.sh"]
fn ntfs_probes_leave_images_byte_identical() {
    let dir = PathBuf::from(std::env::var("PIKKO_NTFS_IMAGES").expect("PIKKO_NTFS_IMAGES"));
    let ctx = CheckContext {
        power: PowerFacts {
            has_battery: false,
            on_ac: false,
            battery_percent: None,
        },
    };
    let ro = ReadOnly::new(&SystemRunner);
    let cases = [
        ("clean.img", vec![]),
        ("hib.img", vec![Refusal::WindowsHibernated]),
        ("marked.img", vec![Refusal::WindowsMarkedForCheck]),
    ];
    for (name, want) in cases {
        let p = dir.join(name);
        let path = p.to_str().unwrap();
        let before = sha(&p);
        // Each probe on its own, with the exact argv the ruling allows.
        let rw = ro.run(&["ntfs-3g.probe", "--readwrite", path]).unwrap();
        assert_eq!(
            sha(&p),
            before,
            "{name}: ntfs-3g.probe --readwrite changed the image"
        );
        let rs = ro
            .run(&["ntfsresize", "--no-action", "--size", "32M", path])
            .unwrap();
        assert_eq!(
            sha(&p),
            before,
            "{name}: ntfsresize --no-action changed the image"
        );
        eprintln!(
            "{name}: probe exit {:?}, resize dry-run exit {:?}",
            rw.status.code(),
            rs.status.code()
        );
        // And the whole check.
        let rep = checks(&disk_of(path), &SystemRunner, &ctx);
        assert_eq!(sha(&p), before, "{name}: checks() changed the image");
        eprintln!("{name}: refusals {:?} notes {:?}", rep.refusals, rep.notes);
        assert_eq!(rep.refusals, want, "{name}: notes {:?}", rep.notes);
    }
}

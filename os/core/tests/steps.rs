use pikko_os_core::*;
use std::collections::BTreeSet;
use std::path::PathBuf;

fn facts(gdm: bool, sessions: &[&str]) -> SystemFacts {
    SystemFacts {
        os_id: "ubuntu".into(),
        version_id: "26.04".into(),
        display_manager: if gdm { Some("gdm3".into()) } else { None },
        installed: BTreeSet::new(),
        free_mb_root: 10_000,
        power: PowerFacts {
            has_battery: false,
            on_ac: false,
            battery_percent: None,
        },
        root_fstype: "ext4".into(),
        dpkg_locked: false,
        apt_working: true,
        existing_journal: None,
        in_gnome_session: true,
        session_files: sessions.iter().map(|s| s.to_string()).collect(),
    }
}

fn all_sessions() -> Vec<String> {
    diverted_sessions().iter().map(|s| s.to_string()).collect()
}

fn full() -> SystemFacts {
    let mut f = facts(true, &[]);
    f.session_files = all_sessions().into_iter().collect();
    f
}

fn root() -> Target {
    Target::Root(PathBuf::from("/mnt/target"))
}

fn every_step() -> Vec<Step> {
    let mut v = plan(Profile::Converted, &full());
    v.push(Step::SnapshotTaken { id: "1".into() });
    v
}

#[test]
fn plan_order_is_dm_then_sessions_then_boot_theme() {
    let p = plan(Profile::Converted, &full());
    assert_eq!(
        p[0],
        Step::UnitDisable {
            unit: "gdm.service".into(),
            was_enabled: true
        }
    );
    assert_eq!(
        p[1],
        Step::UnitEnable {
            unit: "greetd.service".into()
        }
    );
    let n = diverted_sessions().len();
    assert_eq!(n, 10);
    for (i, path) in diverted_sessions().iter().enumerate() {
        assert_eq!(
            p[2 + i],
            Step::Divert {
                path: path.to_string()
            }
        );
    }
    assert_eq!(p[2 + n], Step::BootTheme);
    assert_eq!(p.len(), 3 + n);
}

#[test]
fn every_step_has_an_undo_argv() {
    for s in every_step() {
        if matches!(s, Step::SnapshotTaken { .. }) {
            continue;
        }
        for t in [Target::Host, root()] {
            assert!(!argv(&s, Direction::Apply, &t).is_empty(), "{s:?} apply");
            assert!(!argv(&s, Direction::Undo, &t).is_empty(), "{s:?} undo");
        }
    }
}

#[test]
fn argv_never_contains_shell_metacharacters_or_home_paths() {
    for s in every_step() {
        for t in [Target::Host, root()] {
            for d in [Direction::Apply, Direction::Undo] {
                for a in argv(&s, d, &t).iter().flatten() {
                    assert!(
                        !a.contains(['"', ';', '|', '&', '$', '~']) || a.is_empty(),
                        "{a}"
                    );
                    assert!(!a.contains("/home"), "{a}");
                }
            }
        }
    }
}

#[test]
fn absent_session_files_are_not_planned() {
    let f = facts(
        true,
        &[
            "/usr/share/xsessions/ubuntu.desktop",
            "/etc/not-in-the-list.desktop",
        ],
    );
    let p = plan(Profile::Converted, &f);
    let d: Vec<_> = p
        .iter()
        .filter(|s| matches!(s, Step::Divert { .. }))
        .collect();
    assert_eq!(
        d,
        vec![&Step::Divert {
            path: "/usr/share/xsessions/ubuntu.desktop".into()
        }]
    );
}

#[test]
fn gdm_is_disabled_only_if_enabled() {
    let p = plan(Profile::Converted, &facts(false, &[]));
    assert!(!p.iter().any(|s| matches!(s, Step::UnitDisable { .. })));
    assert!(p.contains(&Step::UnitEnable {
        unit: "greetd.service".into()
    }));
}

#[test]
fn image_profile_has_greetd_and_boot_theme_but_no_gnome_steps() {
    let p = plan(Profile::Image, &full());
    assert_eq!(
        p,
        vec![
            Step::UnitEnable {
                unit: "greetd.service".into()
            },
            Step::BootTheme
        ]
    );
}

#[test]
fn root_target_makes_every_argv_name_its_root() {
    let r = "/mnt/target";
    for s in every_step() {
        if matches!(s, Step::SnapshotTaken { .. }) {
            continue;
        }
        for d in [Direction::Apply, Direction::Undo] {
            for cmd in argv(&s, d, &root()) {
                let named = cmd.iter().any(|a| a == &format!("--root={r}"))
                    || cmd.windows(2).any(|w| w[0] == "--instdir" && w[1] == r)
                    || (cmd[0] == "chroot" && cmd[1] == r);
                assert!(named, "{cmd:?}");
                // Absolute arguments must be under the root, the step's own
                // path (resolved by --instdir) or the helper inside the chroot.
                for a in cmd.iter().skip(1) {
                    if a.starts_with('/') && !a.starts_with(r) {
                        let ok = a == "/usr/sbin/pikko-boot-theme"
                            || diverted_sessions()
                                .iter()
                                .any(|p| a == p || *a == format!("{p}.pikko-diverted"));
                        assert!(ok, "{a} escapes {r}: {cmd:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn host_argv_is_the_documented_fixed_list() {
    let s = Step::Divert {
        path: "/usr/share/xsessions/ubuntu.desktop".into(),
    };
    assert_eq!(
        argv(&s, Direction::Apply, &Target::Host),
        vec![vec![
            "dpkg-divert",
            "--local",
            "--rename",
            "--divert",
            "/usr/share/xsessions/ubuntu.desktop.pikko-diverted",
            "--add",
            "/usr/share/xsessions/ubuntu.desktop",
        ]]
    );
    assert_eq!(
        argv(&Step::BootTheme, Direction::Undo, &Target::Host),
        vec![vec!["/usr/sbin/pikko-boot-theme", "disable"]]
    );
}

#[test]
fn boot_theme_is_the_only_boot_file_writer() {
    for s in every_step() {
        for t in [Target::Host, root()] {
            for d in [Direction::Apply, Direction::Undo] {
                for a in argv(&s, d, &t).iter().flatten() {
                    for bad in [
                        "update-grub",
                        "update-initramfs",
                        "update-alternatives",
                        "/etc/default/grub.d",
                    ] {
                        assert!(!a.contains(bad), "{a}");
                    }
                }
            }
        }
    }
}

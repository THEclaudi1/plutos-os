//! The conversion catalog: what changes, as typed reversible steps, and the
//! fixed argv each step runs. No step edits Plymouth, initramfs or GRUB files
//! itself; `BootTheme` calls SP3's `pikko-boot-theme`, whose `disable` is its
//! undo (R15).

use crate::journal::Profile;
use crate::preflight::SystemFacts;
use crate::tools::Target;
use serde::{Deserialize, Serialize};

const SESSIONS: &str = include_str!("../data/diverted-sessions.list");
const BOOT_THEME: &str = "/usr/sbin/pikko-boot-theme";
const DIVERT_SUFFIX: &str = ".pikko-diverted";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Step {
    Divert { path: String },
    UnitDisable { unit: String, was_enabled: bool },
    UnitEnable { unit: String },
    BootTheme,
    SnapshotTaken { id: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Apply,
    Undo,
}

/// The session files Pikko diverts (data, one absolute path per line).
pub fn diverted_sessions() -> Vec<&'static str> {
    SESSIONS
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

/// The steps of the image profile (no facts needed: the image is built from
/// known packages). Used by `pikko-image-steps`.
pub fn plan_image() -> Vec<Step> {
    vec![
        Step::UnitEnable {
            unit: "greetd.service".into(),
        },
        Step::BootTheme,
    ]
}

/// The steps for a profile, in order. `SnapshotTaken` is added by the runner.
pub fn plan(profile: Profile, f: &SystemFacts) -> Vec<Step> {
    let greetd = Step::UnitEnable {
        unit: "greetd.service".into(),
    };
    match profile {
        Profile::Image => plan_image(),
        Profile::Converted => {
            let mut v = Vec::new();
            if matches!(f.display_manager.as_deref(), Some("gdm3" | "gdm")) {
                v.push(Step::UnitDisable {
                    unit: "gdm.service".into(),
                    was_enabled: true,
                });
            }
            v.push(greetd);
            for p in diverted_sessions() {
                if f.session_files.contains(p) {
                    v.push(Step::Divert { path: p.into() });
                }
            }
            v.push(Step::BootTheme);
            v
        }
    }
}

fn owned(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// The fixed argv lists for a step. An empty list means the runner owns it
/// (`SnapshotTaken`) or there is nothing to do (undoing a disable of a unit
/// that was not enabled).
pub fn argv(step: &Step, direction: Direction, target: &Target) -> Vec<Vec<String>> {
    let root = target.path().map(|p| p.to_string_lossy().into_owned());
    let apply = direction == Direction::Apply;
    match step {
        Step::SnapshotTaken { .. } => vec![],
        Step::Divert { path } => {
            let diverted = format!("{path}{DIVERT_SUFFIX}");
            let mut c = vec!["dpkg-divert".to_string()];
            if let Some(r) = &root {
                c.extend(owned(&["--admindir"]));
                c.push(format!("{r}/var/lib/dpkg"));
                c.push("--instdir".into());
                c.push(r.clone());
            }
            c.extend(owned(&["--local", "--rename"]));
            if apply {
                c.extend(owned(&["--divert"]));
                c.push(diverted);
                c.push("--add".into());
            } else {
                c.push("--remove".into());
            }
            c.push(path.clone());
            vec![c]
        }
        Step::UnitDisable { unit, was_enabled } => {
            if !apply && !was_enabled {
                return vec![];
            }
            vec![systemctl(
                &root,
                if apply { "disable" } else { "enable" },
                unit,
            )]
        }
        Step::UnitEnable { unit } => {
            vec![systemctl(
                &root,
                if apply { "enable" } else { "disable" },
                unit,
            )]
        }
        Step::BootTheme => {
            let verb = if apply { "enable" } else { "disable" };
            let mut c = Vec::new();
            if let Some(r) = &root {
                c.push("chroot".to_string());
                c.push(r.clone());
            }
            c.push(BOOT_THEME.to_string());
            c.push(verb.to_string());
            vec![c]
        }
    }
}

fn systemctl(root: &Option<String>, verb: &str, unit: &str) -> Vec<String> {
    let mut c = vec!["systemctl".to_string()];
    if let Some(r) = root {
        c.push(format!("--root={r}"));
    }
    c.push(verb.into());
    c.push(unit.into());
    c
}

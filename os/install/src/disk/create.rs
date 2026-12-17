//! `CreatePartitions`: our partitions, only inside a free extent that exists on
//! the disk right now. Existing entries are never changed, moved or deleted.
//! Idempotent by observation (R13): what is already there is not made again.

use super::*;
use crate::journal::InstallJournal;
use crate::plan::{BOOT_MB, DiskOp, ESP_MB, Role};
use crate::refusal::Refusal;
use crate::secrets::SecretKind;
use crate::stages::{Ctx, Stage, StageError, StageId};

pub struct CreatePartitions(pub DiskSetup);

pub(super) struct Want {
    pub(super) role: Role,
    pub(super) start: Option<u64>,
    pub(super) size: Option<u64>,
}

fn typ(role: Role) -> &'static str {
    if role == Role::Esp {
        ESP_TYPE
    } else {
        LINUX_TYPE
    }
}

pub(super) fn wants(setup: &DiskSetup) -> Vec<Want> {
    let mut cursor = setup.plan.layout.region.map(|r| r.start_mb * MIB_SECTORS);
    let mut out = vec![];
    for op in &setup.plan.ops {
        if let DiskOp::Create { role, size_mb } = op {
            let size = size_mb.map(|m| m * MIB_SECTORS);
            out.push(Want {
                role: *role,
                start: cursor,
                size,
            });
            if let (Some(c), Some(s)) = (cursor, size) {
                cursor = Some(c + s);
            }
        }
    }
    out
}

fn present(t: &TableView, w: &Want) -> bool {
    t.entries.iter().any(|e| {
        e.name == role_name(w.role)
            && w.start.is_none_or(|s| e.start == s)
            && w.size.is_none_or(|s| e.size == s)
    })
}

fn script_line(w: &Want) -> String {
    let mut parts = vec![];
    if let Some(s) = w.start {
        parts.push(format!("start={s}"));
    }
    if let Some(s) = w.size {
        parts.push(format!("size={s}"));
    }
    parts.push(format!("type={}", typ(w.role)));
    parts.push(format!("name=\"{}\"", role_name(w.role)));
    parts.join(", ")
}

fn not_enough(need_mb: u64, t: &TableView) -> StageError {
    let have_mb = t
        .gaps()
        .iter()
        .map(|g| g.1 / MIB_SECTORS)
        .max()
        .unwrap_or(0);
    fail(Refusal::NotEnoughSpace { need_mb, have_mb }.words())
}

impl Stage for CreatePartitions {
    fn id(&self) -> StageId {
        StageId::CreatePartitions
    }

    fn needs(&self, _: &InstallJournal) -> &'static [SecretKind] {
        &[]
    }

    fn run(&self, ctx: &mut Ctx, _resume_from: u64) -> Result<(), StageError> {
        let setup = &self.0;
        if setup.advanced() {
            // Calamares's own partition module did this; nothing of ours to do.
            return Ok(());
        }
        let disk = setup.disk.as_str();
        let before = read_table_for(ctx.runner, disk, setup.replace())?;
        let wants = wants(setup);
        if !setup.replace() {
            // Beside: a pikko-* partition that is not one of ours from this plan belongs to
            // another Pikko install on the drive; it must never be formatted or reused.
            if let Some(e) = before.entries.iter().find(|e| {
                e.name.starts_with("pikko-")
                    && !wants.iter().any(|w| {
                        e.name == role_name(w.role) && w.start.is_none_or(|s| e.start == s)
                    })
            }) {
                return Err(fail(
                    Refusal::UnsupportedLayout(format!(
                        "another Plutos OS install is already on this drive (partition {}), so \
                         Install beside would not be safe",
                        e.number
                    ))
                    .words(),
                ));
            }
        }
        let missing: Vec<&Want> = wants.iter().filter(|w| !present(&before, w)).collect();
        if missing.is_empty() {
            ctx.log("the planned partitions are already on the drive");
            // A stopped run may have written the table without telling the kernel.
            setup.settle(ctx.runner)?;
            return Ok(());
        }
        if setup.replace() {
            // Replace: the whole table is made new (the typed-name check was
            // done by the plan). Idempotent: our three named entries mean done.
            let mut script = String::from("label: gpt\n");
            for w in &wants {
                let size = match w.role {
                    Role::Esp => Some(ESP_MB * MIB_SECTORS),
                    Role::Boot => Some(BOOT_MB * MIB_SECTORS),
                    Role::Root => None,
                };
                script += &script_line(&Want {
                    role: w.role,
                    start: None,
                    size,
                });
                script.push('\n');
            }
            run_ok(
                ctx.runner,
                &["sfdisk", "--no-reread", "--no-tell-kernel", disk],
                Some(script.as_bytes()),
            )?;
        } else {
            // Beside: every missing partition must lie wholly inside one free gap.
            let gaps = before.gaps();
            for w in &missing {
                let (Some(s), Some(z)) = (w.start, w.size) else {
                    return Err(fail("the plan has a partition with no place"));
                };
                if !gaps.iter().any(|g| s >= g.0 && s + z <= g.0 + g.1) {
                    let need = setup
                        .plan
                        .layout
                        .region
                        .map_or(z / MIB_SECTORS, |r| r.size_mb);
                    return Err(not_enough(need, &before));
                }
            }
            let script: String = missing.iter().map(|w| script_line(w) + "\n").collect();
            run_ok(
                ctx.runner,
                &[
                    "sfdisk",
                    "--append",
                    "--no-reread",
                    "--no-tell-kernel",
                    disk,
                ],
                Some(script.as_bytes()),
            )?;
        }
        ctx.report(1)?;
        setup.settle(ctx.runner)?;
        // Check what we did: ours are there; for Beside nothing else moved.
        let after = read_table(ctx.runner, disk)?;
        if !wants.iter().all(|w| present(&after, w)) {
            return Err(fail(
                "the new partitions are not on the drive after writing",
            ));
        }
        if !setup.replace()
            && !before
                .entries
                .iter()
                .all(|b| after.entries.iter().any(|a| a == b))
        {
            return Err(fail(
                "an existing partition entry changed while ours were added; stopping",
            ));
        }
        Ok(())
    }

    fn safe_point(&self) -> bool {
        true
    }
}

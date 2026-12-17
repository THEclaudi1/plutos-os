//! `Format`: ext4 for /boot, optional LUKS2 under btrfs, the eight R3
//! subvolumes. The reused Windows ESP is never formatted; only Replace makes one.

use super::*;
use crate::journal::InstallJournal;
use crate::plan::{DiskOp, Role, SUBVOLS};
use crate::secrets::SecretKind;
use crate::stages::{Ctx, Stage, StageError, StageId};

pub struct Format(pub DiskSetup);

const NEEDS_LUKS: &[SecretKind] = &[SecretKind::LuksPassphrase];

pub(super) fn luks_needs(j: &InstallJournal) -> &'static [SecretKind] {
    if j.answers.encrypt { NEEDS_LUKS } else { &[] }
}

pub(super) fn passphrase<'a>(ctx: &'a Ctx) -> Result<&'a str, StageError> {
    ctx.secrets.get(SecretKind::LuksPassphrase).ok_or_else(|| {
        StageError::Paused(crate::stages::PauseReason::NeedSecrets(NEEDS_LUKS.to_vec()))
    })
}

/// `cryptsetup open` with the passphrase on stdin.
pub(super) fn open_luks(setup: &DiskSetup, ctx: &Ctx, dev: &str) -> Result<(), StageError> {
    if luks_active(setup, ctx.runner) {
        return Ok(());
    }
    let pw = passphrase(ctx)?;
    run_ok(
        ctx.runner,
        &[
            "cryptsetup",
            "open",
            "--type",
            "luks2",
            "--key-file",
            "-",
            dev,
            &setup.luks_name,
        ],
        Some(pw.as_bytes()),
    )?;
    Ok(())
}

impl Stage for Format {
    fn id(&self) -> StageId {
        StageId::Format
    }

    fn needs(&self, j: &InstallJournal) -> &'static [SecretKind] {
        luks_needs(j)
    }

    fn run(&self, ctx: &mut Ctx, resume_from: u64) -> Result<(), StageError> {
        let setup = &self.0;
        if setup.advanced() {
            return Ok(());
        }
        let table = read_table(ctx.runner, &setup.disk)?;
        let roles: Vec<Role> = setup
            .plan
            .ops
            .iter()
            .filter_map(|o| match o {
                DiskOp::Format { role } => Some(*role),
                _ => None,
            })
            .collect();
        // The kernel must know the new partitions before anything is formatted.
        let nodes = roles
            .iter()
            .map(|r| role_dev(setup, &table, *r))
            .collect::<Result<Vec<_>, _>>()?;
        setup.require_nodes(&nodes)?;
        for (i, role) in roles.iter().enumerate() {
            let unit = i as u64 + 1;
            if unit <= resume_from {
                continue;
            }
            let dev = role_dev(setup, &table, *role)?;
            match role {
                Role::Esp => {
                    run_ok(
                        ctx.runner,
                        &["mkfs.vfat", "-F", "32", "-n", "PIKKOESP", &dev],
                        None,
                    )?;
                }
                Role::Boot => {
                    run_ok(
                        ctx.runner,
                        &["mkfs.ext4", "-q", "-F", "-L", "pikko-boot", &dev],
                        None,
                    )?;
                }
                Role::Root => self.format_root(ctx, &dev)?,
            }
            ctx.report(unit)?;
        }
        Ok(())
    }

    fn safe_point(&self) -> bool {
        true
    }
}

impl Format {
    fn format_root(&self, ctx: &mut Ctx, dev: &str) -> Result<(), StageError> {
        let setup = &self.0;
        let fs_dev = if ctx.journal.answers.encrypt {
            let pw = passphrase(ctx)?.to_string();
            if luks_active(setup, ctx.runner) {
                run_ok(ctx.runner, &["cryptsetup", "close", &setup.luks_name], None)?;
            }
            run_ok(
                ctx.runner,
                &[
                    "cryptsetup",
                    "luksFormat",
                    "--type",
                    "luks2",
                    "--batch-mode",
                    "--key-file",
                    "-",
                    dev,
                ],
                Some(pw.as_bytes()),
            )?;
            open_luks(setup, ctx, dev)?;
            setup.mapper()
        } else {
            dev.to_string()
        };
        run_ok(
            ctx.runner,
            &["mkfs.btrfs", "-q", "-f", "-L", "pikko-root", &fs_dev],
            None,
        )?;
        let top = setup.top_dir.to_string_lossy().into_owned();
        std::fs::create_dir_all(&setup.top_dir)
            .map_err(|e| fail(format!("no scratch folder: {e}")))?;
        run_ok(ctx.runner, &["mount", &fs_dev, &top], None)?;
        let made: Result<(), StageError> = SUBVOLS.iter().try_for_each(|sv| {
            run_ok(
                ctx.runner,
                &["btrfs", "-q", "subvolume", "create", &format!("{top}/{sv}")],
                None,
            )
            .map(|_| ())
        });
        run_ok(ctx.runner, &["umount", &top], None)?;
        made
    }
}

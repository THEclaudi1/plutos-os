//! `MountTarget`: the target layout under one folder, opening LUKS again on
//! Resume. The folder is the fixed `/target`, or Calamares's `rootMountPoint`
//! (passed as `--target`) for Advanced. Never `/`.

use super::format::{luks_needs, open_luks};
use super::*;
use crate::journal::InstallJournal;
use crate::plan::{Role, SUBVOLS};
use crate::secrets::SecretKind;
use crate::stages::{Ctx, Stage, StageError, StageId};

pub struct MountTarget(pub DiskSetup);

/// Where each subvolume goes (R3, same as `os/docker/disk.sh`).
pub fn subvol_mountpoint(sv: &str) -> Option<&'static str> {
    Some(match sv {
        "@" => "/",
        "@home" => "/home",
        "@log" => "/var/log",
        "@flatpak" => "/var/lib/flatpak",
        "@snapshots" => "/.snapshots",
        "@roots" => "/.pikko-roots",
        "@snapd" => "/var/lib/snapd",
        "@varsnap" => "/var/snap",
        _ => return None,
    })
}

impl Stage for MountTarget {
    fn id(&self) -> StageId {
        StageId::MountTarget
    }

    fn needs(&self, j: &InstallJournal) -> &'static [SecretKind] {
        luks_needs(j)
    }

    fn run(&self, ctx: &mut Ctx, _resume_from: u64) -> Result<(), StageError> {
        let setup = &self.0;
        let target = setup.target.to_string_lossy().into_owned();
        // Nothing is ever mounted over the running system.
        if !setup.target.is_absolute()
            || setup.target.components().count() < 2
            || setup
                .target
                .components()
                .any(|c| c == std::path::Component::ParentDir)
        {
            return Err(fail(
                "the target folder must be an absolute folder below /, never / itself",
            ));
        }
        if setup.advanced() {
            ctx.log("Advanced: the partitions were mounted by the partition module");
            return Ok(());
        }
        let table = read_table(ctx.runner, &setup.disk)?;
        let root_part = role_dev(setup, &table, Role::Root)?;
        let root = if ctx.journal.answers.encrypt {
            open_luks(setup, ctx, &root_part)?;
            setup.mapper()
        } else {
            root_part
        };
        let mount =
            |ctx: &Ctx, dev: &str, dir: &str, opts: Option<&str>| -> Result<(), StageError> {
                if is_mounted(ctx.runner, dir) {
                    return Ok(());
                }
                std::fs::create_dir_all(dir)
                    .map_err(|e| fail(format!("cannot make {dir}: {e}")))?;
                match opts {
                    Some(o) => run_ok(ctx.runner, &["mount", "-o", o, dev, dir], None),
                    None => run_ok(ctx.runner, &["mount", dev, dir], None),
                }
                .map(|_| ())
            };
        mount(ctx, &root, &target, Some("subvol=@"))?;
        for sv in SUBVOLS.iter().filter(|s| **s != "@") {
            let mp = subvol_mountpoint(sv).ok_or_else(|| fail("unknown subvolume"))?;
            mount(
                ctx,
                &root,
                &format!("{target}{mp}"),
                Some(&format!("subvol={sv}")),
            )?;
        }
        let boot = role_dev(setup, &table, Role::Boot)?;
        mount(ctx, &boot, &format!("{target}/boot"), None)?;
        let esp = role_dev(setup, &table, Role::Esp)?;
        mount(ctx, &esp, &format!("{target}/boot/efi"), None)?;
        Ok(())
    }

    fn safe_point(&self) -> bool {
        true
    }

    /// Mounts (and the opened LUKS volume) are gone after a restart; every mount here is skipped
    /// when it is already there, so running it again is harmless.
    fn runs_again_after_a_restart(&self) -> bool {
        true
    }
}

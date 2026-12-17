//! The `Bootloader` stage (UEFI only, R2: there is no `grub-pc` path and no
//! BIOS-boot partition): signed shim and GRUB onto the ESP under `/EFI/pikko/`,
//! Pikko's own menu, and one new firmware entry placed first in the boot order.
//!
//! Hard rules, pinned by tests:
//! - no existing firmware entry is ever deleted, renamed or edited, and nothing
//!   under `/EFI/Microsoft/` is written; `/EFI/BOOT/` (the fallback path some firmware
//!   boots when its entries are lost) is written only in Replace mode, where the ESP is
//!   new, and never beside Windows, which owns it there;
//! - the menu is ours: no `os-prober`, no `update-grub`; Windows is an explicit
//!   entry that chain-loads the loader found on the ESP;
//! - the stage is repeatable: a resumed run finds our entry and adds nothing.
//!
//! The tools run from the live system against the mounted target (the live
//! image carries the same signed shim and GRUB packages), so no chroot is
//! needed and nothing here can run inside a half-copied system.

pub mod efi;
pub mod grub;

use crate::disk::{fail, run_ok};
use crate::journal::InstallJournal;
use crate::plan::Mode;
use crate::secrets::SecretKind;
use crate::stages::{Ctx, Stage, StageError, StageId};
use crate::system::{Mount, check_target, parse_mounts};
use efi::{PIKKO_LABEL, find_ci};
use pikko_os_core::Runner;
use std::path::{Path, PathBuf};

pub struct Bootloader {
    pub target: PathBuf,
    /// Added to the kernel command line (tests add the serial console).
    pub extra_cmdline: String,
}

impl Bootloader {
    pub fn new(target: PathBuf) -> Bootloader {
        Bootloader {
            target,
            extra_cmdline: String::new(),
        }
    }

    fn t(&self, rel: &str) -> PathBuf {
        self.target.join(rel)
    }

    fn mounts(&self, r: &dyn Runner) -> Result<Vec<Mount>, StageError> {
        let t = self.target.to_string_lossy().into_owned();
        let o = run_ok(
            r,
            &[
                "findmnt",
                "-rn",
                "-o",
                "TARGET,SOURCE,FSTYPE,OPTIONS",
                "--submounts",
                &t,
            ],
            None,
        )?;
        Ok(parse_mounts(&String::from_utf8_lossy(&o.stdout), &t))
    }

    fn uuid(r: &dyn Runner, dev: &str) -> Result<String, StageError> {
        let o = run_ok(r, &["blkid", "-o", "value", "-s", "UUID", dev], None)?;
        let u = String::from_utf8_lossy(&o.stdout).trim().to_string();
        if u.is_empty() || !u.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(fail(
                "a partition has no UUID, so the boot menu cannot name it",
            ));
        }
        Ok(u)
    }

    /// Unit 1: signed shim and GRUB onto the ESP. Never `--removable` (that
    /// would write `/EFI/BOOT/` even beside Windows; Replace mode copies the files itself,
    /// see `install_fallback`) and never touches the firmware (`--no-nvram`).
    pub fn install_files(&self, r: &dyn Runner) -> Result<(), StageError> {
        check_target(&self.target)?;
        let boot = self.t("boot");
        let esp = self.t("boot/efi");
        let boot_s = boot.to_string_lossy().into_owned();
        let esp_s = esp.to_string_lossy().into_owned();
        // Whatever else is on the ESP must come out of grub-install as it went in.
        let guard = efi::EspGuard::snapshot(&esp)
            .map_err(|e| fail(format!("cannot read the EFI system partition: {e}")))?;
        run_ok(
            r,
            &[
                "grub-install",
                "--target=x86_64-efi",
                &format!("--efi-directory={esp_s}"),
                &format!("--boot-directory={boot_s}"),
                "--bootloader-id=pikko",
                "--uefi-secure-boot",
                "--no-nvram",
                "--no-floppy",
            ],
            None,
        )?;
        guard.check_and_restore(&esp).map_err(fail)?;
        for f in ["shimx64.efi", "grubx64.efi"] {
            if find_ci(&esp, &format!("EFI/pikko/{f}")).is_none() {
                return Err(fail(format!(
                    "grub-install did not put {f} on the EFI system partition"
                )));
            }
        }
        Ok(())
    }

    /// Unit 2: the menu, the ESP stub and the `grubenv` (kept if it exists).
    pub fn write_menu(&self, r: &dyn Runner) -> Result<(), StageError> {
        check_target(&self.target)?;
        let ms = self.mounts(r)?;
        let root = ms
            .iter()
            .find(|m| m.at == "/")
            .ok_or_else(|| fail("the target is not mounted, so the boot menu cannot be written"))?;
        let boot = ms.iter().find(|m| m.at == "/boot");
        let esp_m = ms
            .iter()
            .find(|m| m.at == "/boot/efi")
            .ok_or_else(|| fail("the EFI system partition is not mounted in the target"))?;
        let boot_dev = boot.map_or(root.dev.as_str(), |b| b.dev.as_str());
        let boot_dir = self.t("boot");
        let (kernel, initrd) = grub::find_kernel(&boot_dir)
            .ok_or_else(|| fail("the new system has no kernel with an initramfs in /boot"))?;
        // The menu boots `@` from /boot/roots/@ (the folder pikko-snapup copies and checks);
        // the flat /boot/vmlinuz-<ver> stays where apt keeps it.
        grub::install_root_kernel(&boot_dir, &kernel, &initrd)
            .map_err(|e| fail(format!("cannot set up the kernel folder in /boot: {e}")))?;
        let esp_dir = self.t("boot/efi");
        let windows = find_ci(&esp_dir, efi::WINDOWS_LOADER).is_some();
        let params = grub::MenuParams {
            boot_uuid: Self::uuid(r, boot_dev)?,
            root_uuid: Self::uuid(r, &root.dev)?,
            boot_separate: boot.is_some(),
            btrfs_root: root.fstype == "btrfs",
            extra_cmdline: self.extra_cmdline.clone(),
            windows_esp_uuid: if windows {
                Some(Self::uuid(r, &esp_m.dev)?)
            } else {
                None
            },
        };
        let grub_dir = self.t("boot/grub");
        crate::disk::write_atomic(&grub_dir.join("grub.cfg"), &grub::grub_cfg(&params))
            .map_err(|e| fail(format!("cannot write the boot menu: {e}")))?;
        let stub_dir = find_ci(&esp_dir, "EFI/pikko")
            .ok_or_else(|| fail("there is no /EFI/pikko on the EFI system partition"))?;
        crate::disk::write_atomic(
            &stub_dir.join("grub.cfg"),
            &grub::esp_stub(&params.boot_uuid),
        )
        .map_err(|e| fail(format!("cannot write the ESP menu stub: {e}")))?;
        // grub-install already made the environment block; keep any state in it.
        let env = grub_dir.join("grubenv");
        let env_s = env.to_string_lossy().into_owned();
        if !env.exists() {
            run_ok(r, &["grub-editenv", &env_s, "create"], None)?;
        }
        let list = run_ok(r, &["grub-editenv", &env_s, "list"], None)?;
        if !String::from_utf8_lossy(&list.stdout)
            .lines()
            .any(|l| l.starts_with("good_root="))
        {
            run_ok(r, &["grub-editenv", &env_s, "set", "good_root=@"], None)?;
        }
        Ok(())
    }

    /// Replace mode only (the ESP is new): the same signed shim, GRUB and menu stub at
    /// `/EFI/BOOT/BOOTX64.EFI`, so a machine whose firmware lost its entries (or ignores
    /// them) still starts Pikko. shim loads `grubx64.efi` and GRUB reads `grub.cfg` from its
    /// own folder, so those travel with it. Never called beside Windows.
    pub fn install_fallback(&self, r: &dyn Runner) -> Result<(), StageError> {
        check_target(&self.target)?;
        let ms = self.mounts(r)?;
        let root = ms.iter().find(|m| m.at == "/").ok_or_else(|| {
            fail("the target is not mounted, so the fallback boot file cannot be written")
        })?;
        let boot_dev = ms
            .iter()
            .find(|m| m.at == "/boot")
            .map_or(root.dev.as_str(), |b| b.dev.as_str());
        let boot_uuid = Self::uuid(r, boot_dev)?;
        let esp = self.t("boot/efi");
        let from = find_ci(&esp, "EFI/pikko")
            .ok_or_else(|| fail("there is no /EFI/pikko on the EFI system partition"))?;
        let efi_dir = find_ci(&esp, "EFI")
            .ok_or_else(|| fail("there is no /EFI on the EFI system partition"))?;
        let to = efi_dir.join("BOOT");
        std::fs::create_dir_all(&to).map_err(|e| fail(format!("cannot make /EFI/BOOT: {e}")))?;
        let copy = |src: &str, dst: &str, must: bool| -> Result<(), StageError> {
            let Some(s) = find_ci(&from, src) else {
                return if must {
                    Err(fail(format!("{src} is missing from /EFI/pikko")))
                } else {
                    Ok(())
                };
            };
            let tmp = to.join(format!(".{dst}.tmp"));
            std::fs::copy(&s, &tmp)
                .and_then(|_| std::fs::rename(&tmp, to.join(dst)))
                .map_err(|e| fail(format!("cannot write /EFI/BOOT/{dst}: {e}")))
        };
        copy("shimx64.efi", "BOOTX64.EFI", true)?;
        copy("grubx64.efi", "grubx64.efi", true)?;
        copy("mmx64.efi", "mmx64.efi", false)?;
        crate::disk::write_atomic(&to.join("grub.cfg"), &grub::esp_stub(&boot_uuid))
            .map_err(|e| fail(format!("cannot write the fallback menu stub: {e}")))
    }

    /// Unit 3: our firmware entry, first in the boot order, and the proof that
    /// everything that was there is still there.
    pub fn register_firmware(&self, beside: bool, r: &dyn Runner) -> Result<(), StageError> {
        let ms = self.mounts(r)?;
        let esp_m = ms
            .iter()
            .find(|m| m.at == "/boot/efi")
            .ok_or_else(|| fail("the EFI system partition is not mounted in the target"))?;
        register_on(&esp_m.dev, Some(&self.t("boot/efi")), beside, r)
    }
}

/// The firmware work for the ESP on `esp_dev`. With `esp_dir` (the ESP,
/// mounted) and `beside`, also asserts Windows' loader is still on it and that
/// a Windows firmware entry that was there before is still there.
pub fn register_on(
    esp_dev: &str,
    esp_dir: Option<&Path>,
    beside: bool,
    r: &dyn Runner,
) -> Result<(), StageError> {
    let (disk, part) = split_partition(esp_dev)
        .ok_or_else(|| fail("cannot tell which drive and partition the ESP is"))?;
    let (before, after) = efi::register(r, &disk, part, efi::PIKKO_LOADER).map_err(fail)?;
    if beside {
        match esp_dir {
            Some(dir) => {
                efi::verify_windows(dir, Some(&after), before.windows().is_some()).map_err(fail)?
            }
            None if before.windows().is_some() && after.windows().is_none() => {
                return Err(fail("the firmware no longer lists Windows Boot Manager"));
            }
            None => {}
        }
    }
    Ok(())
}

/// `/dev/nvme0n1p1` -> (`/dev/nvme0n1`, 1); `/dev/sda1` -> (`/dev/sda`, 1).
pub fn split_partition(dev: &str) -> Option<(String, u32)> {
    let digits: String = dev
        .chars()
        .rev()
        .take_while(char::is_ascii_digit)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let part: u32 = digits.parse().ok()?;
    let stem = &dev[..dev.len() - digits.len()];
    let disk = match stem.strip_suffix('p') {
        Some(d) if d.chars().last().is_some_and(|c| c.is_ascii_digit()) => d,
        _ => stem,
    };
    (!disk.is_empty()).then(|| (disk.to_string(), part))
}

impl Stage for Bootloader {
    fn id(&self) -> StageId {
        StageId::Bootloader
    }

    fn needs(&self, _: &InstallJournal) -> &'static [SecretKind] {
        &[]
    }

    fn run(&self, ctx: &mut Ctx, resume_from: u64) -> Result<(), StageError> {
        let beside = matches!(ctx.journal.mode, Mode::Beside { .. });
        if resume_from < 1 {
            self.install_files(ctx.runner)?;
            ctx.report(1)?;
        }
        if resume_from < 2 {
            self.write_menu(ctx.runner)?;
            if !beside {
                self.install_fallback(ctx.runner)?;
            }
            ctx.report(2)?;
        }
        if resume_from < 3 {
            self.register_firmware(beside, ctx.runner)?;
            ctx.report(3)?;
        }
        ctx.log(format!(
            "boot loader set up; firmware entry \"{PIKKO_LABEL}\" is first"
        ));
        Ok(())
    }

    fn safe_point(&self) -> bool {
        false
    }
}

/// `pikko-install verify-boot`: Windows' loader is still on the ESP and the
/// firmware still lists Windows Boot Manager.
pub fn verify_boot(esp: &Path, r: &dyn Runner) -> Result<(), String> {
    let state = efi::read_state(r)?;
    efi::verify_windows(esp, Some(&state), true)
}

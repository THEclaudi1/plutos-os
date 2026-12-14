# Spike C result: A/B snapshot roots with a try-once boot and automatic fallback

Measured by `os/docker/os-run.sh --privileged --both os/spikes/c-btrfs-ab/run.sh` on a GitHub Actions
amd64 runner (QEMU TCG, UEFI, `QEMU_ALLOW_KVM=0`). Image files and QEMU only. RED run (no `assemble.sh`):
46552034010. First all-green run: 46560533551 (`SPIKE C OK`). The two reruns the plan asks for are listed
in the Task 5 report.

**Headline: the hypothesis of rulings R3 and R4 holds. A prepared snapshot root in `@roots`, updated in a
chroot against a staging `/boot`, boots with `rootflags=subvol=@roots/<name>`; the try-once variables live
in a `grubenv` on the shared ext4 `/boot`; a root that panics twice is replaced by the last good root without
anyone touching anything; a power cut in the middle of an update leaves the old root booting; snapper still
works after the switch. The fallback is reliable for roots that fail before or while starting (panic). A root that
starts and then hangs is NOT covered; see "Left open".**

## Keys for Tasks 26, 28, 39-41

```
DISK_ASSEMBLY=docker
ROOT_FLAGS=root=UUID=<btrfs uuid> rootflags=subvol=@roots/<name> rw   (root "@": rootflags=subvol=@)
GRUBENV=good_root next_root tries fell_back (+ prev_good_root); max 2 tries; fragment below
CHROOT_BINDS=/dev (rbind) /proc /sys /run (rbind, carries resolv.conf) /boot (a STAGING copy, never the real /boot); update-grub, update-grub2, grub-install replaced by a logging no-op
KERNEL_KEEP=/boot/roots/<name>/ per bootable root; apt only ever sees a staging copy; the finished files are copied in under a temporary name and renamed
SNAPPER_AFTER_SWITCH=ok
STALE_RULE=sha256 of /var/lib/dpkg/status taken at snapshot time (<name>.meta); stale when it differs from the running root's now
```

### DISK_ASSEMBLY=docker
Step 0 (`disk_probe` in `os/docker/disk.sh`) creates a 300 MB loop file, `mkfs.btrfs`, mounts it, creates a
subvolume and a snapshot. On the GitHub runner (kernel `7.0.0-1018-aws`, btrfs-progs 6.17.1) in the build
role under `--privileged` it works, so `docker` is the answer and the QEMU-guest assembly path is **not built**.
What it took (all inside `disk.sh`, hidden from later tasks):

- loop device nodes are missing in a container's `/dev`: `/dev/loop0..255` and `/dev/loop-control` are created
  with `mknod` first;
- partition nodes (`/dev/loopXpN`) never appear without udev, so each partition gets its own loop device with
  `losetup -o START --sizelimit SIZE`, offsets read from `sfdisk -J`;
- the image must be a plain file (`disk__plain_file` refuses block devices and links).

The Mac's Docker VM kernel was not tried (the rules forbid local Docker); on the Mac `disk_probe` would answer
for itself and `disk_make_image` refuses with a clear message if the answer is `guest`.

`disk_make_image PATH LAYOUT.json` makes GPT: ESP (FAT32, 256 MiB), `/boot` ext4 (1 GiB), btrfs root with the eight
R3 subvolumes (`@ @home @log @flatpak @snapshots @roots @snapd @varsnap`). `disk_mount_target DIR [PATH]` mounts
them all under DIR (`@` at DIR, `@snapshots` at `/.snapshots`, `@roots` at `/.pikko-roots`, `/boot`, `/boot/efi`);
`disk_umount_target` and `disk_uuid KEY` complete it. Assembling the disk takes about 2 s; the rootfs about 30 s.

### ROOT_FLAGS
Kernel command line of a snapshot root (measured):

```
BOOT_IMAGE=/roots/A/vmlinuz root=UUID=<btrfs fs uuid> rootflags=subvol=@roots/A rw console=tty0 console=ttyS0,115200 panic=5 pikko.root=A
```

The running system then reports `FSROOT=/@roots/A` and mount options `subvolid=264,subvol=/@roots/A`. The path in
`subvol=` is from the btrfs top level. `/etc/fstab` has **no** `subvol=` on the `/` line (the kernel command line
chooses the root, so one fstab serves every snapshot); every other subvolume is mounted by its `subvol=` in the
fstab, including `@roots` at `/.pikko-roots` and `@snapshots` at `/.snapshots` (mounting the parent `@roots` from
inside a root that lives in it works). `pikko.root=<name>` is only a label for logs and for `/proc/cmdline`
parsing. The initramfs (Ubuntu `initramfs-tools`, `MODULES=most`) has `btrfs.ko`; no extra work was needed.

### GRUBENV
State is a `grubenv` file at `/boot/grub/grubenv` on the ext4 `/boot` (GRUB can write to ext4, not to btrfs). Edited in
the running system with `grub-editenv`, and by GRUB itself with `save_env`:

| variable | meaning |
|---|---|
| `good_root` | the last root that confirmed its own boot: `@` or the name of a snapshot in `@roots` |
| `prev_good_root` | the good root before that (kept for "go back") |
| `next_root` | a prepared root to try; unset when nothing is pending |
| `tries` | unset, `1` or `2`: how many times `next_root` has been started without a confirm |
| `fell_back` | set by GRUB when `next_root` used up its two tries; names the root that failed |

Flow (all measured): an update writes `next_root` **last**, after the snapshot is updated, its kernel files are in
place and everything is synced; a confirm (`good_root=<this root>`, `unset next_root tries fell_back`) is run by the
booted root. The `grub.cfg` fragment (`os/spikes/c-btrfs-ab/grub.cfg.in`, installed as `/boot/grub/grub.cfg` after
`@BOOT_UUID@` and `@ROOT_UUID@` are filled in; the ESP's `EFI/BOOT/grub.cfg` is a 2-line stub: `search --fs-uuid --set=boot
<boot uuid>`, `configfile ($boot)/grub/grub.cfg`):

```
set timeout=0
search --no-floppy --fs-uuid --set=boot @BOOT_UUID@
set root=$boot
set envfile=($boot)/grub/grubenv
load_env -f $envfile
if [ -z "$good_root" ]; then set good_root=@; fi
set boot_root=$good_root
if [ -n "$next_root" ]; then
  if [ -z "$tries" ]; then
    set tries=1; set boot_root=$next_root; save_env -f $envfile tries
  elif [ "$tries" = 1 ]; then
    set tries=2; set boot_root=$next_root; save_env -f $envfile tries
  else
    set fell_back=$next_root; set next_root=; set tries=
    save_env -f $envfile fell_back next_root tries
  fi
fi
if [ "$boot_root" = "@" ]; then set subvol="@"; else set subvol="@roots/$boot_root"; fi
set kdir=/roots/$boot_root
menuentry "Pikko ($boot_root)" --id pikko {
  linux $kdir/vmlinuz root=UUID=@ROOT_UUID@ rootflags=subvol=$subvol rw console=tty0 console=ttyS0,115200 panic=5 pikko.root=$boot_root
  initrd $kdir/initrd.img
}
```

GRUB has no arithmetic, so the counter is a three-way test on `tries` (unset, 1, 2). **Two tries, not one**: with the
plan's "break boot, `panic=5`" case, the log shows B started twice, two kernel panics (two automatic resets, five
seconds apart), and the third start is the previous good root, which reports `fell_back=B`. A try-once with a single
try would also work (drop the `1` branch); two tolerates one unlucky start. `panic=5` on the kernel command line
(without it a panic hangs forever and GRUB never gets control back) is what makes the reset automatic.

### CHROOT_BINDS
`spike-guest prepare` runs every command of the update in a private mount namespace
(`unshare -m --propagation private`, so the mounts disappear with the process, even after a crash):

```
mount --rbind /dev   $ROOT/dev
mount -t proc proc   $ROOT/proc
mount -t sysfs sysfs $ROOT/sys
mount --rbind /run   $ROOT/run            # resolv.conf is a link into /run/systemd/resolve, so this is also the DNS bind
mount --bind  STAGE  $ROOT/boot           # a staging copy of this root's /boot/roots/<name>/, NOT the shared /boot
mount --bind  blocked $ROOT/usr/sbin/{update-grub,update-grub2,grub-install}   # only if the file exists
```

**Must not run inside a snapshot update: `grub-install` and `update-grub`** (they write the shared `/boot/grub` and the
ESP). The replacement prints `SPK-BLOCKED <name>` to `/run/pikko-spike-blocked.log` and exits 0. Measured: the test
package's postinst calls `update-grub`; the log shows one blocked call and `/boot/grub/grub.cfg` has the same sha256
afterwards. Also measured: Ubuntu's own kernel hook `/etc/kernel/postinst.d/zz-update-grub` (and `postrm.d`) runs
`update-grub` only `if [ -e /boot/grub/grub.cfg ]`, which the staging `/boot` never has, so a kernel upgrade inside the
chroot cannot rewrite the menu even without the stub; the stub is the second lock. `/boot/efi` is not mounted inside, so
nothing in the chroot can reach the ESP. Task 40 should keep both locks.

### KERNEL_KEEP
Problem: every root's `/boot` is the same ext4 partition, and a kernel package's `postrm` deletes
`/boot/vmlinuz-<old>`, which an older root may still need. Solution tested here: **kernel files are not shared by name.**
Every bootable root has its own directory `/boot/roots/<name>/` (`vmlinuz-<ver>`, `initrd.img-<ver>`, `config-<ver>`,
`System.map-<ver>`, plus `vmlinuz` and `initrd.img` links to the newest), and `grub.cfg` boots exactly that directory. An
update never lets apt touch the real `/boot`: it copies the running root's directory to a staging directory, binds it at
`/boot` in the chroot, lets `dpkg` and `update-initramfs -u -k all` work there, then copies the result to
`/boot/roots/.tmp-<name>` and renames it to `/boot/roots/<name>`. Measured: after the update of A, `@`'s directory has
the same checksum as before (`kdir_@` unchanged), A has its own, and the broken root B got its own too. Pruning is the
inverse: when a root's subvolume is deleted, delete `/boot/roots/<name>` (the cut update of C left none, because the
rename never happened, and `prepare D` removed C's subvolume and files). Each kernel directory is about 62 MB on this
kernel (17 MB kernel, 45 MB initramfs), so the 1 GiB `/boot` holds roughly ten roots; Task 40 must cap the number of
kept roots or the install must size `/boot` to match. The installer has to do the same for `@` (`/boot/roots/@`), as this
spike's assembly does.

### SNAPPER_AFTER_SWITCH=ok
After booting into A (an `@roots` snapshot, `@snapshots` mounted at `/.snapshots`, config `root` with `SUBVOLUME="/"`),
the exact calls agentd's `undo.rs` makes work through the normal D-Bus service: `snapper create --print-number
--description …` (snapshots 1 and 2), then a file is created, `snapper undochange 1..2` removes it. The `--no-dbus`
fallback in the script was not needed (`snapper_cmd=snapper`). Notes for Task 26/28: the snapper config is written by
hand (template `/usr/share/snapper/config-templates/default`, `SUBVOLUME="/"`, `/etc/default/snapper` with
`SNAPPER_CONFIGS="root"`), because `snapper create-config` would try to create `/.snapshots` itself and `@snapshots` is
already mounted there; the snapper timers (`snapper-timeline`, `-cleanup`, `-boot`) are masked in the spike so nothing
changes snapshots behind a test, which is a product decision for Task 42.

### STALE_RULE
`prepare` records `dpkg_status_sha256=<sha256 of /var/lib/dpkg/status of the running root>` next to the snapshot
(`/.pikko-roots/<name>.meta`). A prepared snapshot is stale when the running root's `/var/lib/dpkg/status` has a different
sha256 now (measured: `stale=no` right after the snapshot, `stale=yes` after one package was installed in the running
root). Stale means: discard and prepare again before the next restart, otherwise the switch would silently drop the
packages installed in between. One file, one hash, no walk of the tree. What this does not see: changes outside dpkg
(files in `/etc` edited by hand are in the snapshot or lost the same way a rollback loses them; `/home`, `/var/log`,
`@flatpak`, `@snapd`, `@varsnap` are separate subvolumes shared by every root).

## What was proven (run.sh, in order)

1. Boot `@` (UEFI, removable-path shim and signed grub from the ESP, no NVRAM). Prepare A: snapshot of `@`, marker package
   bumped in a chroot, initramfs rebuilt in staging, `next_root=A` written last. `@` unchanged (marker `OLD-ROOT`, same
   `dpkg/status` sha256, same kernel checksum). Reboot: `root=A`, marker `UPDATED-ROOT`, `FSROOT=/@roots/A`, `tries=1`.
2. Confirm: `good_root=A`, `next_root`, `tries`, `fell_back` cleared, `snapup/confirmed=A`.
3. Snapper checks (above). Snapshot B with a valid but empty initramfs (no `/init`), `next_root=B`. Reboot: exactly two
   `Kernel panic - not syncing: VFS: Unable to mount root fs`, exactly two kernel command lines with `pikko.root=B`, then
   `root=A` with `fell_back=B`, `next_root` and `tries` cleared. Confirm clears `fell_back`.
4. `touch /run/pikko-spike-slow`, start `prepare C` (its postinst waits), **`qemu_hard_kill` while the package
   is half configured in C's chroot**. Next boot: `root=A` (old root), `next_root` empty, `snapup/confirmed=A`,
   `snapup/prepared` absent, `C.incomplete` present, no btrfs errors in the kernel log. `prepare D` removes C's
   leftovers first (`cleaned_incomplete=C`), then works.
5. Staleness of D as above.

## Host timings (GitHub amd64 runner, TCG)
`rootfs` 28 s, `disk assembly` 2 s, boot of `@` to the serial shell 48-61 s, `prepare` (snapshot, dpkg, initramfs) 50-55 s,
boot of A 60 s, boot after the cut 48 s. A whole run is about 12 minutes including the Docker image build. The Mac was not
used.

## Left open (for Tasks 26, 28, 39-41, and the founder)
- **A root that starts and hangs** (no panic, no confirm) is not recovered by this mechanism: nothing resets the machine.
  Task 41 needs a confirm deadline (a watchdog: `RuntimeWatchdogSec` in systemd, plus a timer that reboots when
  `next_root` is still set some minutes after boot, or the hardware watchdog). Measured here are panics only; a root that
  boots to a login and gets reset by the user counts as a try the same way.
- **Secure Boot was not on.** Boots used OVMF without Secure Boot. The files are the signed chain from the rootfs
  (`shimx64.efi.signed` as `BOOTX64.EFI`, `grubx64.efi.signed`) and the removable path worked; Spike A showed the same chain
  under Secure Boot from an ISO. `save_env` and the kernel the stack loads under Secure Boot are not measured here.
  `grub-install` was not used: the signed files and a stub `grub.cfg` were copied; Task 28 must decide between that and
  `grub-install --uefi-secure-boot --removable`.
- **No encrypted root.** LUKS2 under the btrfs is not tried; the mechanics above do not change (`root=` becomes the mapper
  device, `rootflags=subvol=` stays), but the initramfs of every snapshot needs the unlock hook.
- **Kernel flavour.** The rootfs used `linux-image-virtual` (the same `generic` kernel image, without the 700 MB firmware
  set) to keep the run short; `linux-generic` would only change sizes (initramfs, `/boot/roots/<name>` is larger).
- GRUB's own `echo` lines do not reach the serial console under this OVMF (the test reads the kernel command lines instead).
- The `guest` assembly path is not built; it was not needed on the runner. `disk.sh` says so if a kernel ever answers `guest`.
- `confirm` here is a command the test sends; the automatic boot-confirmation service (and its conditions: the greeter
  reached, `systemctl is-system-running`, the shell up) is Task 41.
- The kernel in the spike never changes version between roots, so "new kernel in the new root" is shown by the directory
  mechanism, not by an actual version bump.

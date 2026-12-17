# Spike A result: casper image build

Measured by `os/docker/os-run.sh --privileged --both os/spikes/a-casper/boot-test.sh` on a GitHub
Actions amd64 runner (4 CPUs, QEMU in software emulation: `QEMU_ALLOW_KVM=0` although `/dev/kvm` was present).
Image files and QEMU only. Green runs: 46347347054 and 46351298137 (identical outcome; numbers below are
from the second unless noted). RED run (no `build.sh`): 46317583462. Run 46317919191 hung in the trim stage
(see "Problems found") and was cancelled by the 300-minute limit; fixed in `0b40955`.

**Headline: the signed chain boots. UEFI + Secure Boot, UEFI without it, and legacy BIOS all reach
`PIKKO LIVE READY` from a USB-storage device, and `mokutil --sb-state` says `SecureBoot enabled` in the
Secure Boot run. No snapd. The spike ISO is 1,193,177,088 bytes (806,822,912 under the 2 GB gate).**

## Keys for Tasks 17-19, 28, 29

```
BUILD_TOOL=mmdebstrap
ISO_LAYOUT=casper/vmlinuz casper/initrd casper/filesystem.squashfs (+ filesystem.size, filesystem.manifest), .disk/info, boot/grub/grub.cfg, boot/grub/i386-pc/*, EFI/boot/grub.cfg
SQUASHFS_COMP=xz, block 1M (1,077,006,336 bytes for the spike set)
KERNEL=linux-generic (7.0.0-14.14)
STICK_PULL=toram survives; without toram the session dies and reattach does not recover it
CMDLINE=boot=casper quiet splash panic=10 (production); live user created by casper: pikko (uid 1000)
HOST_TIMINGS=see table; Mac not measured (disk rule)
TRIM_SAVINGS=see table
```

### BUILD_TOOL
`mmdebstrap`, in the build role (linux/amd64, `--privileged`, native, no qemu-user, no binfmt):

```
mmdebstrap --mode=root --variant=minbase --arch=amd64 --components=main,universe \
  --include=ubuntu-minimal,casper,linux-generic,shim-signed,grub-efi-amd64-signed,grub-pc-bin,systemd-oomd,systemd-zram-generator,mokutil \
  resolute ROOT http://archive.ubuntu.com/ubuntu
```

`mokutil` is test-only (the ready unit prints `mokutil --sb-state`); it is not part of the product set. Suite is
`resolute`. Rootfs build took 46-55 s; the unpacked rootfs is 1,344,114,546 bytes. Notes for Task 17:

- mmdebstrap hands apt a `cat >&16` hook and the rig's `/bin/sh` is dash, which rejects fd 16. `build.sh`
  makes `/bin/sh` bash inside the throwaway container only. Task 17 should either do the same or run
  mmdebstrap with `bash` as `/bin/sh`.
- `build.sh` also carries a container-only `tar` shim that installs itself only if GNU tar fails a self-test
  (it fails under amd64 emulation on an Apple-silicon Docker host; never on a native amd64 host, and it did not
  install on the runner).
- `debootstrap` was not tried; mmdebstrap works, so it is the tool.

### ISO_LAYOUT
Paths in the ISO: `casper/vmlinuz`, `casper/initrd`, `casper/filesystem.squashfs`, `.disk/info`,
`boot/grub/grub.cfg`, `boot/grub/i386-pc/` (modules + `eltorito.img`), and a 16 MiB FAT appended partition
(GPT type EF00 via `-appended_part_as_gpt`) holding `EFI/boot/bootx64.efi` (= `shimx64.efi.signed`),
`EFI/boot/grubx64.efi` (= `grubx64.efi.signed` from `grub-efi-amd64-signed`), `EFI/boot/mmx64.efi`, and a
3-line `grub.cfg` stub (`search --file /.disk/info`, `set prefix=($root)/boot/grub`, `configfile`).
Secure Boot chain: shim-signed, grub-efi-amd64-signed, then the Canonical-signed `linux-generic` kernel
(the guest log shows Canonical's Secure Boot signing certificates loaded). BIOS: `grub-mkimage -O i386-pc-eltorito`
from `grub-pc-bin` plus `boot_hybrid.img` as the MBR. The command:

```
xorriso -as mkisofs -r -V PIKKO_SPIKE -J -joliet-long -o pikko-spike.iso \
  --grub2-mbr /usr/lib/grub/i386-pc/boot_hybrid.img -partition_offset 16 \
  -append_partition 2 0xef efi.img -appended_part_as_gpt -c boot.catalog \
  -b boot/grub/i386-pc/eltorito.img -no-emul-boot -boot-load-size 4 -boot-info-table --grub2-boot-info \
  -eltorito-alt-boot -e --interval:appended_partition_2:all:: -no-emul-boot ISODIR
```

All three boots used the ISO as a **USB-storage disk** (qemu-xhci), not a CD. The grub.cfg has two entries:
a serial-console test line (what was booted) and the production line (**not booted** in this spike; same
kernel, same initrd, only `quiet splash` instead of the console options).

### SQUASHFS_COMP
Spike package set, same rootfs, measured table (bytes, seconds on the runner):

| compressor | bytes | seconds |
|---|---|---|
| xz, 1M blocks (chosen) | 1,077,006,336 | 90 |
| zstd -19, 1M | 1,085,009,920 | 66 |
| xz, 256K | 1,087,533,056 | 72 |
| zstd -19, 256K | 1,096,073,216 | 60 |
| zstd -3, 128K | 1,125,425,152 | 1 |

xz 1M is smallest, only 0.7% below zstd-19 1M, which decompresses faster. The booted ISO used xz 1M.
**Extrapolation against the 2,000,000,000-byte gate.** ISO = squashfs + kernel (17 MB) + initrd (79 MB) + EFI
image (16 MB) = squashfs + 116 MB. The spike set is 1,193,177,088 bytes, so the room left for **everything the
real image adds** (labwc, the shell and its WebKitGTK, Calamares, OnlyOffice, Mozilla Firefox, the Pikko
packages, fonts, drivers) is **806,822,912 bytes**, before trims. The trims in the table below are worth up
to about 112 MB more (docs, man, info 105 MB; the locales add only about 7 MB on top). The full set cannot be measured here
(its packages do not exist yet); the real number comes from Task 17's floor build. What the spike does say is
that the base alone is 54% of the gate, and that `usr/lib/firmware` is 709,690,285 bytes of the rootfs
(already compressed files, so no squashfs setting shrinks it): the firmware set is the single largest block.

### KERNEL
`linux-generic` (7.0.0-14.14, installed by the spike set). `apt-cache policy` after `apt-get update` shows
`linux-generic-hwe-26.04` and `linux-image-generic-hwe-26.04` also installable in resolute at the same
version 7.0.0-14.14; `-hwe-26.04-edge` variants exist. There is no separate HWE kernel yet, so the HWE
meta-package only adds `linux-image-fb-generic-hwe-26.04` and costs **+112,427,008 bytes** squashed. Decision:
`linux-generic`. How HWE would be chosen on the ISO: install `linux-generic-hwe-26.04` in the rootfs
instead; `casper/vmlinuz` and `casper/initrd` are copied from the rootfs `/boot/vmlinuz` and `/boot/initrd.img`
symlinks (the ISO has no kernel choice of its own).

### STICK_PULL
Boot medium removed with QMP `device_del` on the USB disk (id `usb0`), 45 s watched, then the same drive
re-added with `device_add`, 45 s watched. A heartbeat service drops caches and reads one file from the live
image every 3 s and prints `ok` or `FAIL` on the serial console.

| boot | after the pull | after the reattach |
|---|---|---|
| UEFI+SB, UEFI, BIOS, direct kernel without `toram` | every read fails (`SQUASHFS error: Unable to read metadata cache entry`; 441-506 `FAIL` heartbeats in 45 s, 0 `ok`) | still failing, 0 `ok`: the guest does not recover |
| direct kernel with `toram` | 0 failures, heartbeats keep `ok` | `ok` (8 of 8) |

`STICK_PULL=toram`: only `toram` keeps a live session alive when the medium disappears, and reattaching
does **not** rescue a session that has no `toram` (the loop device is backed by a gone device; the same QMP
`device_add` brought back a new device that the old mount does not use). Caveats: the pull happened before
the first heartbeat in every run (`heartbeats_before_pull=0`, the unit starts a few seconds after READY), so
"was `ok` before the pull" is shown by the READY boot, not by a heartbeat count; and the `toram` cases were
booted with kernel and initrd handed to QEMU (the ISO was still the USB disk and grub was not involved).
**Which one the installer uses (Task 29) is the plan's call; the measurement says:** plain boot (`none`) means
a pulled stick kills the session, so the installer's "pause with plain words, then Resume from the journal
after booting the stick again" is the only safe path; `toram` would let a session survive but needs RAM for the
whole 1.08 GB squashfs (about 1.1 GB plus the overlay), which matters on the 8 GB reference laptop only a little
but on 4 GB machines a lot. Recommendation: default to `none` plus Pause/Resume; offer `toram` as a boot-menu
entry ("Run from memory, then you can remove the stick").

### CMDLINE
Production: `boot=casper quiet splash panic=10`. Test (what was booted): `boot=casper console=tty0
console=ttyS0,115200 panic=10`; `toram` appended for the toram case. Casper created the live user `pikko`
(uid 1000, home `/home/pikko`, GECOS "Live session user"), the hostname is `pikko`; `/etc/casper.conf` still
says `USERNAME="ubuntu"`, so the name comes from the flavour casper reads out of `/.disk/info`
("Pikko OS spike A (casper)" gives `pikko`); that is observed, not separately proven. The root of the live
session is `/cow overlay` over the loop-mounted `/cdrom/casper/filesystem.squashfs`.

### HOST_TIMINGS
| item | Mac (Apple silicon, Docker) | GitHub amd64 runner (4 CPUs, TCG) |
|---|---|---|
| rootfs (mmdebstrap) | not measured | 46 s (55 s first green run) |
| squashfs table (5 compressors) | not measured | about 290 s |
| ISO assembly | not measured | 1-2 s |
| build phase total, incl. trim measurements | not measured | 890 s (965 s first green run) |
| boot to READY: UEFI+SB / UEFI / BIOS | not measured | 97 / 96 / 99 s (129 / 127 / 132 s first green run) |
| boot to READY: no toram / toram | not measured | 90 / 98 s (125 / 142 s first green run) |
| whole `--both` run | not measured | about 40 minutes wall clock including the image build |

The Mac was not used: its disk is nearly full and the rules for this track forbid Docker, QEMU or image
builds there. Run-to-run spread on the runner is up to 40%.

### TRIM_SAVINGS
Measured on the spike set with the chosen xz 1M squashfs (base 1,077,006,336 bytes). Order is Task 17's list.

| trim step | squashfs bytes saved |
|---|---|
| compressor and block size (xz 1M vs the others) | 8,003,584 vs zstd-19 1M; 10,526,720 vs xz 256K; 19,066,880 vs zstd-19 256K (the table above) |
| exclude `usr/share/doc`, `man`, `info` | 105,447,424 |
| also exclude locales except `en*` (upper bound; the installer's real list will keep some) | 112,168,960 in total versus base (so about 6.7 MB beyond docs/man/info), see note |
| `linux-generic` instead of the HWE kernel | 112,427,008 (already the choice; HWE would cost this much) |
| drop `fwupd` | 55,349,248 (fwupd is **not** in the spike set; this is what adding it costs) |

Note on locales: the locale cut as measured removes docs, man, info **and** the locales in one pass
(`TRIM_locales_too_bytes_saved_vs_base` is cumulative), so the locales alone are about 6.7 MB; the rule is
cheap to apply but gains little. Docs, man and info are the large documentation win. Firmware is the one
big block no listed step touches (709,690,285 bytes uncompressed in the rootfs).

## Other checks
- **No snapd.** `dpkg -s snapd`: not installed. `apt-get -s install <spike set>` mentions snapd 0 times.
  `apt-get -s install snapd` printed no `Inst` lines in the image because mmdebstrap leaves no apt lists;
  that was not re-checked after an `apt-get update`, so "snapd installs later" is not shown by this spike.
- Signed files present in the rootfs: `shimx64.efi.signed` (alternatives link), `grubx64.efi.signed`,
  `mmx64.efi`.
- The guest reports `systemctl is-system-running` = `starting` when READY is printed (the unit runs early).
- `/etc/machine-id` and `/etc/fstab` are emptied in the rootfs.

## Problems found while running (so Task 17 does not repeat them)
1. **mksquashfs over a mounted chroot hangs.** The first full run (46317919191) copied the rootfs, bind-mounted
   `/proc` and `/dev`, installed packages, then squashed the copy **while still mounted**; mksquashfs walked
   `/proc` and `/dev` and the run sat until the 300-minute limit cancelled it. Fix (`0b40955`): unmount before
   measuring, and the trim stage can no longer stop the boots. Rule for Task 17: never squash a tree with
   `/proc`, `/sys` or `/dev` mounted in it.
2. The dash/`fd 16` and Apple-silicon `tar` problems above.
3. The runner log of a long run is unavailable until the run ends, and the `gh` rate limit can break the
   waiting script; use the printed run URL.

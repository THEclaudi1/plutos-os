#!/usr/bin/env bash
# Spike C assembly (plan Task 5), build role only (linux/amd64, --privileged):
#   rootfs (mmdebstrap, the Task 3 recipe) -> disk IMAGE FILE (ESP, ext4 /boot, btrfs with the R3
#   subvolumes) -> rootfs copied into @ -> GRUB on the removable path (no NVRAM) with the try-once
#   fragment. run.sh calls this; it never touches a real disk (disk.sh refuses anything but a
#   plain file). Results go to $WORK/assemble-results.txt (KEY=value) and $WORK/checks.txt.
set -euo pipefail

[ "${OS_ROLE:-}" = build ] || { echo "FAIL: run through os/docker/os-run.sh (build role)" >&2; exit 1; }
[ "$(dpkg --print-architecture)" = amd64 ] || { echo "FAIL: build role is not amd64" >&2; exit 1; }

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
WORK="${C_WORK:-/work/c-btrfs-ab}"
ROOT="${C_ROOT:-/src/os/target/c-btrfs-ab/rootfs}" # on the per-role docker volume, not the host mount
TARGET="${C_TARGET:-/mnt/pikko-target}"
MIRROR="${C_MIRROR:-http://archive.ubuntu.com/ubuntu}"
SUITE="${C_SUITE:-resolute}"
DISK="$WORK/disk.img"
RES="$WORK/assemble-results.txt"
CHK="$WORK/checks.txt"
# Task 3's recipe with the kernel meta-package that does not drag in 700 MB of firmware: the kernel
# flavour (generic) is the same, so the boot mechanics are the same.
SET="ubuntu-minimal linux-image-virtual initramfs-tools btrfs-progs e2fsprogs dosfstools snapper grub-common shim-signed grub-efi-amd64-signed systemd-sysv dbus cpio kmod"
now() { date +%s; }
log() { echo "[c-btrfs-ab $(date +%H:%M:%S)] $*" >&2; }
die() { echo "FAIL: $*" >&2; exit 1; }
res() { echo "$*" >>"$RES"; }

# mmdebstrap hands apt a "cat >&16" hook; the rig's /bin/sh is dash, which rejects fd 16. Inside this
# throwaway container only, make /bin/sh bash (RESULT.md of spike A, problem 2).
[ "$(readlink -f /bin/sh)" != /usr/bin/bash ] && ln -sf /usr/bin/bash /bin/sh

# shellcheck source=/dev/null
. "$HERE/../../docker/disk.sh"

mkdir -p "$WORK" "$(dirname "$ROOT")"
: >"$RES"
: >"$CHK"

# ---- step 0: can this kernel assemble a btrfs disk, or does it need a guest? ----------------------
DISK_ASSEMBLY="$(disk_probe)"
export DISK_ASSEMBLY
res "DISK_ASSEMBLY=$DISK_ASSEMBLY"
log "DISK_ASSEMBLY=$DISK_ASSEMBLY (uname -r $(uname -r), btrfs-progs $(btrfs --version | head -n 1))"
[ "$DISK_ASSEMBLY" = docker ] || die "DISK_ASSEMBLY=guest: the guest-side assembly is not built in this spike (see RESULT.md)"

# ---- test-double packages (the "marker package version bump") --------------------------------------
build_deb() { # NAME VERSION FILE-CONTENT [POSTINST-BODY]
  local d
  d="$(mktemp -d)"
  mkdir -p "$d/DEBIAN" "$d/etc"
  cat >"$d/DEBIAN/control" <<EOF
Package: $1
Version: $2
Architecture: all
Maintainer: pikko spike <spike@invalid>
Description: spike C test double
EOF
  [ "$1" = pikko-marker ] && printf '%s\n' "$3" >"$d/etc/pikko-marker"
  if [ -n "${4:-}" ]; then
    printf '#!/bin/sh\nset -e\n%s\n' "$4" >"$d/DEBIAN/postinst"
    chmod 755 "$d/DEBIAN/postinst"
  fi
  dpkg-deb --build "$d" "$WORK/debs/$1_$2_all.deb" >/dev/null
  rm -rf "$d"
}
mkdir -p "$WORK/debs"
build_deb pikko-marker 1 OLD-ROOT
# v2: what an update does inside the snapshot. It calls update-grub (which must be blocked in the
# chroot) and, when /run/pikko-spike-slow exists, stops here for a while so the host can cut the power.
# shellcheck disable=SC2016
build_deb pikko-marker 2 UPDATED-ROOT 'echo "SPK-POSTINST-RUNNING"
update-grub || true
if [ -e /run/pikko-spike-slow ]; then sleep 300; fi
echo "SPK-POSTINST-DONE"'
build_deb pikko-staletest 1 x

# ---- rootfs ---------------------------------------------------------------------------------------
t0="$(now)"
rm -rf "$ROOT"
log "mmdebstrap $SUITE"
mmdebstrap --mode=root --variant=minbase --arch=amd64 --components=main,universe \
  --include="${SET// /,}" \
  --customize-hook='chroot "$1" update-initramfs -u -k all' \
  "$SUITE" "$ROOT" "$MIRROR"
res "ROOTFS_SECONDS=$(($(now) - t0))"
res "ROOTFS_BYTES=$(du -sxb --exclude=boot "$ROOT" | cut -f1)"

# ---- guest files --------------------------------------------------------------------------------------
install -d "$ROOT/usr/local/sbin" "$ROOT/usr/local/lib/pikko-spike" "$ROOT/var/lib/pikko-spike" \
  "$ROOT/etc/systemd/system/multi-user.target.wants" "$ROOT/etc/systemd/system/serial-getty@ttyS0.service.d"
install -m 755 "$HERE/guest/spike-guest" "$ROOT/usr/local/sbin/spike-guest"
cat >"$ROOT/usr/local/lib/pikko-spike/blocked" <<'U'
#!/bin/sh
# Stands in for update-grub and grub-install inside the update chroot (bind-mounted over them).
echo "SPK-BLOCKED $(basename "$0") $*" >>/run/pikko-spike-blocked.log
exit 0
U
chmod 755 "$ROOT/usr/local/lib/pikko-spike/blocked"
cp "$WORK/debs/pikko-marker_2_all.deb" "$WORK/debs/pikko-staletest_1_all.deb" "$ROOT/var/lib/pikko-spike/"
cp "$WORK/debs/pikko-marker_1_all.deb" "$ROOT/tmp/"
chroot "$ROOT" dpkg -i /tmp/pikko-marker_1_all.deb >/dev/null
rm -f "$ROOT/tmp/pikko-marker_1_all.deb"

cat >"$ROOT/usr/local/sbin/pikko-boot-report" <<'U'
#!/bin/sh
root="$(sed -n 's/.*pikko\.root=\([^ ]*\).*/\1/p' /proc/cmdline)"
echo "PIKKO BOOT root=$root marker=$(cat /etc/pikko-marker) fsroot=$(findmnt -no FSROOT /) fell_back=$(grub-editenv /boot/grub/grubenv list 2>/dev/null | sed -n 's/^fell_back=//p')" >/dev/console 2>&1
U
chmod 755 "$ROOT/usr/local/sbin/pikko-boot-report"
cat >"$ROOT/etc/systemd/system/pikko-boot-report.service" <<'U'
[Unit]
Description=Pikko spike: say which root booted
RequiresMountsFor=/boot
[Service]
Type=oneshot
ExecStart=/usr/local/sbin/pikko-boot-report
[Install]
WantedBy=multi-user.target
U
ln -sf /etc/systemd/system/pikko-boot-report.service "$ROOT/etc/systemd/system/multi-user.target.wants/pikko-boot-report.service"
# Serial console shell for the test driver (a throwaway test image: root logs in on ttyS0 by itself).
cat >"$ROOT/etc/systemd/system/serial-getty@ttyS0.service.d/autologin.conf" <<'U'
[Service]
ExecStart=
ExecStart=-/sbin/agetty --autologin root --noclear %I $TERM
U
cat >"$ROOT/root/.profile" <<'U'
if [ "$(tty)" = /dev/ttyS0 ] && [ -z "$SPK_INNER" ]; then
  export SPK_INNER=1 PS1= HISTFILE=/dev/null TERM=dumb
  stty -echo
  echo SPK-SHELL-READY
  exec bash --noediting --norc -i
fi
U
echo pikko-spike >"$ROOT/etc/hostname"
: >"$ROOT/etc/machine-id"
# Nothing may run on its own and change snapshots or packages behind the test's back.
for u in snapper-timeline.timer snapper-cleanup.timer snapper-boot.timer apt-daily.timer apt-daily-upgrade.timer \
  man-db.timer e2scrub_all.timer fstrim.timer motd-news.timer; do
  ln -sf /dev/null "$ROOT/etc/systemd/system/$u"
done
# snapper config for the root, written by hand (create-config wants to create /.snapshots itself;
# here @snapshots is a separate subvolume mounted there).
mkdir -p "$ROOT/etc/snapper/configs"
if [ -e "$ROOT/usr/share/snapper/config-templates/default" ]; then
  sed 's|^SUBVOLUME=.*|SUBVOLUME="/"|; s|^FSTYPE=.*|FSTYPE="btrfs"|' \
    "$ROOT/usr/share/snapper/config-templates/default" >"$ROOT/etc/snapper/configs/root"
else
  die "no snapper config template in the rootfs"
fi
mkdir -p "$ROOT/etc/default"
echo 'SNAPPER_CONFIGS="root"' >"$ROOT/etc/default/snapper"

# ---- facts for RESULT.md --------------------------------------------------------------------------------
{
  echo "== kernel files in the rootfs /boot =="
  ls -l "$ROOT/boot"
  echo "== initramfs has btrfs? =="
  chroot "$ROOT" sh -c 'lsinitramfs /boot/initrd.img-*' | grep -E 'btrfs|virtio_blk' | head -n 8 || true
  echo "== kernel hooks that call update-grub =="
  grep -l 'update-grub' "$ROOT"/etc/kernel/postinst.d/* "$ROOT"/etc/kernel/postrm.d/* 2>/dev/null || true
  head -n 30 "$ROOT/etc/kernel/postinst.d/zz-update-grub" 2>/dev/null || echo "(no zz-update-grub hook)"
  echo "== signed boot files =="
  ls -l "$ROOT"/usr/lib/shim/ "$ROOT"/usr/lib/grub/x86_64-efi-signed/ 2>&1
  echo "== snapper config =="
  grep -E '^(SUBVOLUME|FSTYPE)' "$ROOT/etc/snapper/configs/root"
  echo "== btrfs-progs, snapper, grub-common versions =="
  chroot "$ROOT" dpkg-query -W btrfs-progs snapper grub-common grub-efi-amd64-signed shim-signed
} >>"$CHK" 2>&1
KVER="$(basename "$(ls "$ROOT"/boot/vmlinuz-* | sort -V | tail -n 1)" | sed 's/^vmlinuz-//')"
[ -n "$KVER" ] || die "no kernel in the rootfs"
[ "$(chroot "$ROOT" lsinitramfs "/boot/initrd.img-$KVER" | grep -c 'kernel/fs/btrfs/btrfs.ko')" -ge 1 ] || die "the initramfs has no btrfs module"
res "KERNEL_VERSION=$KVER"

# ---- the disk ------------------------------------------------------------------------------------------
cat >"$WORK/layout.json" <<'J'
{"size":"6G","esp_mib":256,"boot_mib":1024,
 "subvolumes":["@","@home","@log","@flatpak","@snapshots","@roots","@snapd","@varsnap"]}
J
t0="$(now)"
rm -f "$DISK" "$DISK.uuids" "$DISK.loops" "$DISK.layout.json"
disk_make_image "$DISK" "$WORK/layout.json"
ESP_UUID="$(disk_uuid ESP_UUID)"
BOOT_UUID="$(disk_uuid BOOT_UUID)"
ROOT_UUID="$(disk_uuid ROOT_UUID)"
rm -rf "$TARGET"
disk_mount_target "$TARGET"
cleanup() { disk_umount_target "$TARGET" || true; }
trap cleanup EXIT

# Kernel files live in the shared /boot, one directory per bootable root: /boot/roots/<name>/.
install -d "$TARGET/boot/roots/@" "$TARGET/boot/grub"
cp -a "$ROOT"/boot/vmlinuz-"$KVER" "$ROOT"/boot/initrd.img-"$KVER" "$TARGET/boot/roots/@/"
for f in config System.map; do
  [ ! -e "$ROOT/boot/$f-$KVER" ] || cp -a "$ROOT/boot/$f-$KVER" "$TARGET/boot/roots/@/"
done
ln -sfn "vmlinuz-$KVER" "$TARGET/boot/roots/@/vmlinuz"
ln -sfn "initrd.img-$KVER" "$TARGET/boot/roots/@/initrd.img"
# Everything else (not /boot, which the rootfs keeps empty from here on) goes into @.
tar -C "$ROOT" --exclude='./boot/*' -cf - . | tar -C "$TARGET" -xpf -

cat >"$TARGET/etc/fstab" <<F
# root: the subvolume comes from rootflags= on the kernel command line, so one fstab serves every root
UUID=$ROOT_UUID /                btrfs defaults 0 0
UUID=$ROOT_UUID /home            btrfs subvol=@home 0 0
UUID=$ROOT_UUID /var/log         btrfs subvol=@log 0 0
UUID=$ROOT_UUID /var/lib/flatpak btrfs subvol=@flatpak 0 0
UUID=$ROOT_UUID /.snapshots      btrfs subvol=@snapshots 0 0
UUID=$ROOT_UUID /.pikko-roots    btrfs subvol=@roots 0 0
UUID=$ROOT_UUID /var/lib/snapd   btrfs subvol=@snapd 0 0
UUID=$ROOT_UUID /var/snap        btrfs subvol=@varsnap 0 0
UUID=$BOOT_UUID /boot            ext4  defaults 0 2
UUID=$ESP_UUID  /boot/efi        vfat  umask=0077 0 1
F
chmod 750 "$TARGET/.snapshots"

# GRUB on the removable path, no NVRAM: signed shim as BOOTX64.EFI, signed grub next to it, a stub
# grub.cfg on the ESP that finds /boot by UUID and hands over to /boot/grub/grub.cfg.
ESP="$TARGET/boot/efi"
install -d "$ESP/EFI/BOOT"
cp "$ROOT/usr/lib/shim/shimx64.efi.signed" "$ESP/EFI/BOOT/BOOTX64.EFI"
cp "$ROOT/usr/lib/shim/mmx64.efi" "$ESP/EFI/BOOT/mmx64.efi"
cp "$ROOT/usr/lib/grub/x86_64-efi-signed/grubx64.efi.signed" "$ESP/EFI/BOOT/grubx64.efi"
cat >"$ESP/EFI/BOOT/grub.cfg" <<S
search --no-floppy --fs-uuid --set=boot $BOOT_UUID
configfile (\$boot)/grub/grub.cfg
S
sed "s/@BOOT_UUID@/$BOOT_UUID/; s/@ROOT_UUID@/$ROOT_UUID/" "$HERE/grub.cfg.in" >"$TARGET/boot/grub/grub.cfg"
grub-editenv "$TARGET/boot/grub/grubenv" create
grub-editenv "$TARGET/boot/grub/grubenv" set good_root=@
grub-editenv "$TARGET/boot/grub/grubenv" list >>"$CHK"
cat "$TARGET/boot/grub/grub.cfg" >>"$CHK"
res "UUIDS=esp,boot,root recorded in disk.img.uuids"
res "ASSEMBLE_DISK_SECONDS=$(($(now) - t0))"

{
  echo "== subvolumes =="
  btrfs subvolume list "$TARGET"
  echo "== df =="
  df -h "$TARGET" "$TARGET/boot" "$TARGET/boot/efi" | cat
  echo "== /boot/roots =="
  ls -lR "$TARGET/boot/roots" | head -n 20
} >>"$CHK" 2>&1
trap - EXIT
cleanup
rm -rf "$ROOT"
ls -l "$DISK" >>"$CHK"
log "disk image ready: $DISK"

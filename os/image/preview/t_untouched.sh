#!/usr/bin/env bash
# TEMPORARY (live preview; Task 19 Part A's t_live_untouched.sh takes over): boots the preview
# with two fake internal disks and proves the live session leaves them alone.
#   os/docker/os-run.sh --privileged --both os/image/preview/t_untouched.sh ISO
#   os/docker/os-run.sh --role run bash os/image/preview/t_untouched.sh run ISO negative OLD_INITRD
# Fake disks, each GPT with an ext4 partition left dirty (needs_recovery set, so even a
# read-only mount replays the journal and writes) and a Linux swap partition:
#   scsi disk (virtio-scsi, /dev/sda: before the USB stick, and the name casper's swap step
#   matches) and nvme disk (nvme0n1: first in /sys/block order).
# The ISO is a read-only USB stick. QEMU boots the ISO's own kernel and initrd with the
# default menu entry's command line plus a serial console; a test-only unit, handed in
# through an SMBIOS credential (nothing in the image), prints /proc/swaps, the computer's
# disks in /proc/mounts and the kernel's swap and ext4 lines once the session is up.
# Pass: both disks byte-identical (sha256 before and after), no swap partition in
# /proc/swaps, no mount of them, and the Pikko session up (screenshot).
# "negative OLD_INITRD" boots an older initrd without the medium pin (the preview1 one):
# it must find the disks touched, or the test cannot tell.
set -euo pipefail
PHASE="${1:?phase}"
ISO="${2:?ISO}"
MODE="${3:-positive}"
OLD_INITRD="${4:-}"
W=/work/untouched
mkdir -p "$W"
log() { echo "[untouched $(date +%H:%M:%S)] $*"; }

make_disk() { # IMG
  local img="$1" lo1 lo2
  rm -f "$img"
  truncate -s 256M "$img"
  printf 'label: gpt\nstart=2048, size=327680, type=0FC63DAF-8483-4772-8E79-3D69D8477DE4\nstart=331776, type=0657FD6D-A4AB-43C4-84E5-0933C84B4F4F\n' | sfdisk -q "$img"
  lo1="$(losetup --find --show --offset $((2048 * 512)) --sizelimit $((327680 * 512)) "$img")"
  mkfs.ext4 -q -F -L PCDATA "$lo1"
  mkdir -p "$W/mnt"
  mount "$lo1" "$W/mnt"
  echo "a file on the computer's own disk" >"$W/mnt/precious.txt"
  umount "$W/mnt"
  debugfs -w -R "feature needs_recovery" "$lo1" >/dev/null 2>&1
  dumpe2fs -h "$lo1" 2>/dev/null | grep -q 'needs_recovery' || { echo "FAIL: could not leave the ext4 dirty" >&2; exit 1; }
  losetup -d "$lo1"
  lo2="$(losetup --find --show --offset $((331776 * 512)) "$img")"
  mkswap -q -L PCSWAP "$lo2"
  losetup -d "$lo2"
}

if [ "$PHASE" = build ]; then
  [ "${OS_ROLE:-}" = build ] || { echo "build phase: build role" >&2; exit 1; }
  make_disk "$W/pristine-scsi.img"
  make_disk "$W/pristine-nvme.img"
  osirrox -indev "$ISO" -extract /casper/vmlinuz "$W/vmlinuz" -extract /casper/initrd "$W/initrd" \
    -extract /boot/grub/grub.cfg "$W/grub.cfg" >/dev/null 2>&1
  log "fake disks and the ISO's kernel, initrd and grub.cfg are ready"
  exit 0
fi
[ "$PHASE" = run ] || { echo "phase is build or run" >&2; exit 2; }
[ "${OS_ROLE:-}" = run ] || { echo "run phase: run role" >&2; exit 1; }

# The default entry's command line, as the menu has it.
CMD="$(awk '/^[[:space:]]*linux /{ $1=""; $2=""; sub(/^ +/, ""); sub(/ ---$/, ""); print; exit }' "$W/grub.cfg")"
INITRD="$W/initrd"
if [ "$MODE" = negative ]; then
  [ -s "$OLD_INITRD" ] || { echo "negative needs OLD_INITRD" >&2; exit 2; }
  INITRD="$OLD_INITRD"
  # What preview1 booted: Task 3's line, no medium pin, no swap guards.
  CMD="boot=casper quiet splash panic=10"
fi
log "mode $MODE, command line: $CMD"
cp "$W/pristine-scsi.img" "$W/scsi.img"
cp "$W/pristine-nvme.img" "$W/nvme.img"
before="$(sha256sum "$W/scsi.img" "$W/nvme.img" | awk '{ print $1 }' | tr '\n' ' ')"

UNIT='[Unit]
Description=Plutos test report (test only, handed in by the QEMU command line)
After=multi-user.target
[Service]
Type=oneshot
ExecStart=/bin/sh -c "sleep 120; { echo PIKKO TEST SWAPS BEGIN; cat /proc/swaps; echo PIKKO TEST SWAPS END; echo PIKKO TEST MOUNTS BEGIN; grep -E \"^/dev/(sd|nvme|vd)\" /proc/mounts; echo PIKKO TEST MOUNTS END; echo PIKKO TEST KERNEL BEGIN; dmesg | grep -E \"Adding .*swap|EXT4-fs \\\\((sda|nvme)\"; echo PIKKO TEST KERNEL END; echo PIKKO TEST MEDIUM BEGIN; grep -E \" /cdrom \" /proc/mounts; ls -l /dev/disk/by-label/; echo PIKKO TEST MEDIUM END; echo PIKKO TEST SESSION BEGIN; ps -eo user,comm | grep -E \"pikko|labwc\"; echo PIKKO TEST SESSION END; echo PIKKO TEST REPORT END; } >/dev/ttyS0 2>&1"
'
CRED="io.systemd.credential.binary:systemd.extra-unit.pikko-test-report.service=$(printf '%s' "$UNIT" | base64 -w0)"

export QEMU_OUT="$W/qemu-$MODE" QEMU_SMP="${QEMU_SMP:-4}" QEMU_USB_SNAPSHOT=1
# shellcheck source=os/docker/qemu.sh
. /src/os/docker/qemu.sh
rm -rf "$QEMU_OUT"
trap 'qemu_stop' EXIT
qemu_start --name untouched --uefi --mem 4096 --scsi-disk "$W/scsi.img" --nvme-disk "$W/nvme.img" \
  --usb-disk "$ISO" --smbios "type=11,value=$CRED" \
  --kernel "$W/vmlinuz" --initrd "$INITRD" \
  --append "$CMD console=tty0 console=ttyS0,115200 systemd.wants=pikko-test-report.service"
t0="$(date +%s)"
if ! qemu_serial_wait 'PIKKO TEST REPORT END' 1500; then
  qemu_screenshot "$W/$MODE-timeout.png" || true
  tail -n 40 "$QEMU_OUT/serial-untouched.log"
  echo "UNTOUCHED: no report from the guest"
  exit 1
fi
log "report after $(($(date +%s) - t0)) s"
qemu_screenshot "$W/$MODE-desktop.png" || true
qemu_stop
trap - EXIT
after="$(sha256sum "$W/scsi.img" "$W/nvme.img" | awk '{ print $1 }' | tr '\n' ' ')"
rep="$(tr -d '\r' <"$QEMU_OUT/serial-untouched.log" | sed -n '/PIKKO TEST SWAPS BEGIN/,/PIKKO TEST REPORT END/p')"
echo "$rep"
echo "sha256 before: $before"
echo "sha256 after:  $after"
touched=""
[ "$before" = "$after" ] || touched="$touched disk-bytes-changed"
echo "$rep" | sed -n '/SWAPS BEGIN/,/SWAPS END/p' | grep -Eq '^/dev/(sd|nvme|vd)' && touched="$touched swap-on-a-disk"
echo "$rep" | sed -n '/MOUNTS BEGIN/,/MOUNTS END/p' | grep -Eq '^/dev/(sda|nvme)' && touched="$touched disk-mounted"
echo "$rep" | sed -n '/KERNEL BEGIN/,/KERNEL END/p' | grep -Eq 'swap on /dev/(sd|nvme)|EXT4-fs \((sda|nvme)' && touched="$touched kernel-saw-swap-or-ext4"
session="no"
echo "$rep" | sed -n '/SESSION BEGIN/,/SESSION END/p' | grep -q 'pikko-shell' && session="yes"
rm -f "$W/scsi.img" "$W/nvme.img"
if [ "$MODE" = negative ]; then
  if [ -n "$touched" ]; then echo "UNTOUCHED NEGATIVE CONTROL OK: the old initrd touched the disks:$touched"; exit 0; fi
  echo "UNTOUCHED NEGATIVE CONTROL FAILED: the test saw nothing even with the old initrd"
  exit 1
fi
[ -z "$touched" ] || { echo "UNTOUCHED FAILED:$touched"; exit 1; }
[ "$session" = yes ] || { echo "UNTOUCHED FAILED: the Plutos shell was not running"; exit 1; }
echo "UNTOUCHED OK: both disks byte-identical, no swap or mount on them, Plutos session up"

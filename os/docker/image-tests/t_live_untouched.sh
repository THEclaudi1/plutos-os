#!/usr/bin/env bash
# Image test, the untouched-disk guarantee (plan Task 19 Part A, booted half; QEMU, never a real disk):
#   os/docker/os-run.sh --privileged --both os/docker/image-tests/t_live_untouched.sh [ISO]
# ISO defaults to the newest /work/image-tests/pikko-os-*.iso, which run.sh deletes at the end
# unless IMAGE_TESTS_REUSE=1 is set (inside the container):
#   os/docker/os-run.sh --privileged env IMAGE_TESTS_REUSE=1 os/docker/image-tests/run.sh t_size
# Boots the stub ISO (the ISO's own kernel and initrd with the default menu entry's command
# line plus a serial console; the ISO is a read-only USB stick, UEFI) with two fake internal
# disks attached:
#   - Task 1's Windows-like GPT disk (ESP, NTFS C:, NTFS Recovery) on virtio-scsi: /dev/sda,
#     before the stick and the name casper's swap step matches;
#   - a disk on nvme0n1 with an ext4 partition left dirty (needs_recovery, so even a read-only
#     mount replays the journal and writes) and a Linux swap partition.
# After PIKKO LIVE READY, a test-only unit (handed in by an SMBIOS credential; nothing is added
# to the image) runs `pikko-hwcheck --json` (the real disk probes: lsblk, smartctl, signatures)
# and reports over serial: /proc/mounts, swapon --show, udev's verdict on the disks, kernel
# lines. Then the guest powers off cleanly. Pass:
#   - no entry for either disk in /proc/mounts; no swap on a disk (only in-memory zram, which
#     the image ships on purpose, may appear in swapon --show);
#   - udev marked the disks' partitions UDISKS_IGNORE=1 (the rule applies in the real boot);
#   - the hardware check printed its JSON and exited 0;
#   - after power-off both disk images have the sha256 they had before the boot.
# Negative control, in this same script (second boot of the same ISO and disks): the kernel
# argument PIKKO_TEST_MOUNT_DISK=1 makes the test unit mount the NTFS partition read-write,
# touch a file and swapon the swap partition. The same checks must then FAIL (each of the
# three: mounted, swap on a disk, bytes changed). If any does not, this script fails, so the
# guarantee is never "proven" by a test that cannot detect a violation.
set -euo pipefail
PHASE="${1:?phase}"
ISO="${2:-}"
[ -n "$ISO" ] || ISO="$(ls -t /work/image-tests/pikko-os-*.iso 2>/dev/null | head -n 1 || true)"
[ -s "$ISO" ] || { echo "no ISO: pass one, or keep run.sh's with IMAGE_TESTS_REUSE=1" >&2; exit 2; }
W=/work/live-untouched
mkdir -p "$W"
log() { echo "[live-untouched $(date +%H:%M:%S)] $*"; }

make_swap_disk() { # IMG
  local img="$1" lo1 lo2
  rm -f "$img"
  truncate -s 256M "$img"
  printf 'label: gpt\nstart=2048, size=327680, type=0FC63DAF-8483-4772-8E79-3D69D8477DE4\nstart=331776, size=131072, type=0657FD6D-A4AB-43C4-84E5-0933C84B4F4F\n' | sfdisk -q "$img"
  lo1="$(losetup --find --show --offset $((2048 * 512)) --sizelimit $((327680 * 512)) "$img")"
  mkfs.ext4 -q -F -L PCDATA "$lo1"
  mkdir -p "$W/mnt"
  mount "$lo1" "$W/mnt"
  echo "a file on the computer's own disk" >"$W/mnt/precious.txt"
  umount "$W/mnt"
  debugfs -w -R "feature needs_recovery" "$lo1" >/dev/null 2>&1
  dumpe2fs -h "$lo1" 2>/dev/null | grep -q 'needs_recovery' || { echo "FAIL: could not leave the ext4 dirty" >&2; exit 1; }
  losetup -d "$lo1"
  lo2="$(losetup --find --show --offset $((331776 * 512)) --sizelimit $((131072 * 512)) "$img")"
  mkswap -q -L PCSWAP "$lo2"
  losetup -d "$lo2"
}

if [ "$PHASE" = build ]; then
  [ "${OS_ROLE:-}" = build ] || { echo "build phase: build role" >&2; exit 1; }
  bash /src/os/docker/make-windows-like-disk.sh "$W/pristine-windows.img" >/dev/null
  make_swap_disk "$W/pristine-nvme.img"
  osirrox -indev "$ISO" -extract /casper/vmlinuz "$W/vmlinuz" -extract /casper/initrd "$W/initrd" \
    -extract /boot/grub/grub.cfg "$W/grub.cfg" >/dev/null 2>&1
  log "fake disks and the ISO's kernel, initrd and grub.cfg are ready"
  exit 0
fi
[ "$PHASE" = run ] || { echo "phase is build or run" >&2; exit 2; }
[ "${OS_ROLE:-}" = run ] || { echo "run phase: run role" >&2; exit 1; }

CMD="$(awk '/^[[:space:]]*linux /{ $1=""; $2=""; sub(/^ +/, ""); sub(/ ---$/, ""); print; exit }' "$W/grub.cfg")"
[ -n "$CMD" ] || { echo "FAIL: no boot line in the ISO's grub.cfg" >&2; exit 1; }

# The test unit and its script (credentials; nothing is added to the image).
# The script collects everything in a file and prints it on /dev/console once, after the serial
# getty has started: a getty hangs up the tty when it opens it, which would cut off a
# long-running writer (found when the first report never arrived).
SCRIPT='R=/run/pikko-test-report.txt
{
echo PIKKO TEST HWCHECK BEGIN
pikko-hwcheck --json
echo "PIKKO TEST HWCHECK EXIT $?"
echo PIKKO TEST HWCHECK END
if grep -q PIKKO_TEST_MOUNT_DISK=1 /proc/cmdline; then
  mkdir -p /mnt/pc
  mount -t ntfs3 /dev/sda2 /mnt/pc || mount -t ntfs-3g /dev/sda2 /mnt/pc
  touch /mnt/pc/touched-by-the-test
  sync
  swapon /dev/nvme0n1p2
fi
udevadm settle --timeout=60
sleep 10
echo PIKKO TEST MOUNTS BEGIN
grep -E "^/dev/(sd|nvme|vd)" /proc/mounts
echo PIKKO TEST MOUNTS END
echo PIKKO TEST SWAPS BEGIN
swapon --show --noheadings
echo PIKKO TEST SWAPS END
echo PIKKO TEST UDEV BEGIN
for d in /dev/sda2 /dev/sda3 /dev/nvme0n1p1 /dev/nvme0n1p2; do echo "$d $(udevadm info -q property "$d" | grep -E "^UDISKS_IGNORE=" | tr "\n" " ")"; done
echo PIKKO TEST UDEV END
echo PIKKO TEST KERNEL BEGIN
dmesg | grep -E "Adding .*swap|EXT4-fs \((sda|nvme)|ntfs3.*sda"
echo PIKKO TEST KERNEL END
echo PIKKO TEST REPORT END
} >"$R" 2>&1
i=0
while ! systemctl is-active --quiet serial-getty@ttyS0.service && [ "$i" -lt 60 ]; do sleep 1; i=$((i + 1)); done
sleep 3
cat "$R" >/dev/console
sync
systemctl poweroff'
UNIT='[Unit]
Description=Plutos test report (test only, handed in by the QEMU command line)
After=multi-user.target pikko-live-ready.service
[Service]
Type=oneshot
ExecStart=/bin/sh /run/credentials/@system/pikko.test.script
'
b64() { printf '%s' "$1" | base64 -w0; }
CRED1="io.systemd.credential.binary:systemd.extra-unit.pikko-test-report.service=$(b64 "$UNIT")"
CRED2="io.systemd.credential.binary:pikko.test.script=$(b64 "$SCRIPT")"

export QEMU_OUT="$W/qemu" QEMU_SMP="${QEMU_SMP:-4}" QEMU_USB_SNAPSHOT=1
# shellcheck source=os/docker/qemu.sh
. /src/os/docker/qemu.sh

# boot MODE -> sets $before $after $rep
boot() {
  local mode="$1" extra=""
  [ "$mode" = negative ] && extra=" PIKKO_TEST_MOUNT_DISK=1"
  cp "$W/pristine-windows.img" "$W/windows.img"
  cp "$W/pristine-nvme.img" "$W/nvme.img"
  before="$(sha256sum "$W/windows.img" "$W/nvme.img" | awk '{ print $1 }' | tr '\n' ' ')"
  rm -rf "$QEMU_OUT"
  trap 'qemu_stop' EXIT
  qemu_start --name "$mode" --uefi --mem 4096 --scsi-disk "$W/windows.img" --nvme-disk "$W/nvme.img" \
    --usb-disk "$ISO" --smbios "type=11,value=$CRED1" --smbios "type=11,value=$CRED2" \
    --kernel "$W/vmlinuz" --initrd "$W/initrd" \
    --append "$CMD console=tty0 console=ttyS0,115200 noprompt systemd.wants=pikko-test-report.service$extra"
  local t0
  t0="$(date +%s)"
  qemu_serial_wait 'PIKKO LIVE READY' 1200 || { tail -n 40 "$QEMU_OUT/serial-$mode.log"; echo "FAIL: PIKKO LIVE READY never appeared ($mode)"; exit 1; }
  log "$mode: PIKKO LIVE READY after $(($(date +%s) - t0)) s"
  qemu_serial_wait 'PIKKO TEST REPORT END' 900 || { tail -n 40 "$QEMU_OUT/serial-$mode.log"; echo "FAIL: no report from the guest ($mode)"; exit 1; }
  # Clean power-off: the unit ends with systemctl poweroff (noprompt: casper does not ask to
  # remove the medium); wait for QEMU to exit by itself.
  local n=0
  while kill -0 "$_QEMU_PID" 2>/dev/null && [ "$n" -lt 240 ]; do sleep 1; n=$((n + 1)); done
  kill -0 "$_QEMU_PID" 2>/dev/null && log "$mode: guest did not power off in 240 s; stopping QEMU"
  qemu_stop
  trap - EXIT
  after="$(sha256sum "$W/windows.img" "$W/nvme.img" | awk '{ print $1 }' | tr '\n' ' ')"
  rep="$(tr -d '\r' <"$QEMU_OUT/serial-$mode.log" | sed -n '/PIKKO TEST HWCHECK BEGIN/,/PIKKO TEST REPORT END/p')"
  cp "$QEMU_OUT/serial-$mode.log" "$W/serial-$mode.log"
}

# violations: sets $touched from $rep, $before, $after
violations() {
  touched=""
  [ "$before" = "$after" ] || touched="$touched disk-bytes-changed"
  echo "$rep" | sed -n '/MOUNTS BEGIN/,/MOUNTS END/p' | grep -Eq '^/dev/(sd[a]|nvme)' && touched="$touched disk-mounted"
  # Anything but zram in swapon --show is swap on a disk.
  echo "$rep" | sed -n '/SWAPS BEGIN/,/SWAPS END/p' | grep -E '^/dev/' | grep -vq '^/dev/zram' && touched="$touched swap-on-a-disk"
  echo "$rep" | sed -n '/KERNEL BEGIN/,/KERNEL END/p' | grep -Eq 'swap on /dev/(sd|nvme)|EXT4-fs \((sda|nvme)' && touched="$touched kernel-saw-swap-or-ext4"
  return 0
}

fail=0
log "ISO $ISO"
log "positive boot: just the live system and the hardware check"
boot positive
echo "$rep"
echo "sha256 before: $before"
echo "sha256 after:  $after"
violations
[ -z "$touched" ] || { echo "FAIL positive:$touched"; fail=1; }
echo "$rep" | sed -n '/HWCHECK BEGIN/,/HWCHECK END/p' | grep -q '^[[{]' || { echo "FAIL positive: pikko-hwcheck --json printed no JSON"; fail=1; }
echo "$rep" | grep -q 'HWCHECK EXIT 0$' || { echo "FAIL positive: pikko-hwcheck --json did not exit 0"; fail=1; }
for d in sda2 sda3 nvme0n1p1 nvme0n1p2; do
  echo "$rep" | sed -n '/UDEV BEGIN/,/UDEV END/p' | grep -q "^/dev/$d .*UDISKS_IGNORE=1" || { echo "FAIL positive: udev did not mark /dev/$d UDISKS_IGNORE=1"; fail=1; }
done

log "negative control: PIKKO_TEST_MOUNT_DISK=1 must be detected"
boot negative
echo "$rep" | sed -n '/MOUNTS BEGIN/,/REPORT END/p'
echo "sha256 before: $before"
echo "sha256 after:  $after"
violations
for v in disk-bytes-changed disk-mounted swap-on-a-disk; do
  case " $touched " in *" $v "*) ;; *) echo "FAIL negative control: the checks did not see $v"; fail=1 ;; esac
done
log "negative control saw:$touched"
rm -f "$W/windows.img" "$W/nvme.img"
if [ "$fail" = 0 ]; then
  echo "LIVE UNTOUCHED OK: both disks byte-identical after a live boot with the hardware check, no mount or disk swap; the negative control was detected"
  exit 0
fi
echo "LIVE UNTOUCHED FAILED"
exit 1

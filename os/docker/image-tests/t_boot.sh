#!/usr/bin/env bash
# Image boot test (plan Task 18): the stub ISO boots under UEFI with Secure Boot on and
# reaches the PIKKO LIVE READY unit (shipped by pikko-os-image) on the serial console.
#   os/docker/os-run.sh --privileged --both os/docker/image-tests/t_boot.sh [ISO]
#   image_boots_uefi_secure_boot_to_live_ready
# build phase (build role): uses ISO (argument, or the newest /work/image-tests/pikko-os-*.iso);
#   with none, builds the floor ISO with --stub-pikko (as image-tests/run.sh does), into
#   /work/boot-tests/iso. Never touches a real disk: image files only.
# run phase (run role, QEMU TCG, UEFI + Secure Boot with Microsoft's keys in OVMF, the ISO as a
#   snapshot-mode USB stick so it is never written): the ISO's own GRUB menu is driven by key
#   presses to "More ways to start" > "text console on the serial port (for tests)" (the entry
#   whose last console is the serial port), then the test waits for PIKKO LIVE READY.
set -uo pipefail
PHASE="${1:?phase: build or run (use os-run.sh --both)}"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OS="$(cd "$HERE/../.." && pwd)"
W=/work/boot-tests
VERSION="${PIKKO_VERSION:-0.0.0~dev}"
log() { echo "[t_boot $(date +%H:%M:%S)] $*" >&2; }

if [ "$PHASE" = build ]; then
  [ "${OS_ROLE:-}" = build ] || { echo "FAIL: build phase runs in the build role (os-run.sh --privileged --both)" >&2; exit 1; }
  mkdir -p "$W"
  ISO="${2:-}"
  [ -n "$ISO" ] || ISO="$(ls -t /work/image-tests/pikko-os-*.iso 2>/dev/null | head -n 1 || true)"
  if [ -z "$ISO" ] || [ ! -s "$ISO" ]; then
    T="/src/os/target/image-tests/boot"
    rm -rf "$T" "$W/iso"
    mkdir -p "$T" "$W/iso"
    bash "$OS/image/build-iso.sh" --prepare-rig || { echo "FAIL: --prepare-rig"; exit 1; }
    log "stubs, SP6 debs and the floor ISO (trim step 1)"
    STUB_VERSION="$VERSION" bash "$OS/docker/stubs/build-stubs.sh" "$T/stubs" >&2 || { echo "FAIL: stubs"; exit 1; }
    PIKKO_VERSION="$VERSION" bash "$OS/packaging/build-debs.sh" --arch amd64 "$T/debs" >&2 || { echo "FAIL: build-debs.sh"; exit 1; }
    bash "$OS/image/build-iso.sh" --stub-pikko --out "$W/iso" --version "$VERSION" --trim-upto 1 \
      --sp6-debs "$T/debs" --stub-debs "$T/stubs" >&2 || { echo "FAIL: build-iso.sh"; exit 1; }
    ISO="$W/iso/pikko-os-$VERSION-amd64.iso"
  fi
  [ -s "$ISO" ] || { echo "FAIL: no ISO to boot" >&2; exit 1; }
  echo "$ISO" >"$W/iso-path"
  log "ISO to boot: $ISO"
  exit 0
fi

[ "$PHASE" = run ] || { echo "phase is build or run" >&2; exit 2; }
[ "${OS_ROLE:-}" = run ] || { echo "FAIL: run phase runs in the run role" >&2; exit 1; }
ISO="$(cat "$W/iso-path" 2>/dev/null || true)"
[ -s "$ISO" ] || { echo "FAIL: no ISO (the build phase did not leave one)" >&2; exit 1; }

export QEMU_OUT="$W/qemu" QEMU_SMP="${QEMU_SMP:-2}" QEMU_USB_SNAPSHOT=1
# shellcheck source=os/docker/qemu.sh
. "$OS/docker/qemu.sh"
rm -rf "$QEMU_OUT"
trap 'qemu_stop' EXIT

key() { _qmp "{\"execute\":\"send-key\",\"arguments\":{\"keys\":[{\"type\":\"qcode\",\"data\":\"$1\"}]}}" >/dev/null; }

qemu_start --name boot --secureboot --mem 4096 --usb-disk "$ISO" || { echo "FAIL image_boots_uefi_secure_boot_to_live_ready: QEMU did not start"; exit 1; }
t0="$(date +%s)"

# GRUB counts down 5 s, and a key press stops the count. "up" on the first entry changes
# nothing, so pressing it every 2 s for GRACE seconds holds the menu still, whenever the
# firmware and shim hand over to GRUB.
GRACE="${T_BOOT_GRUB_WAIT:-90}"
while [ $(($(date +%s) - t0)) -lt "$GRACE" ]; do key up; sleep 2; done
# "More ways to start" is the last entry of the menu, and "text console on the serial port
# (for tests)" the last of its submenu: the one whose last console= is ttyS0, so
# /dev/console (where PIKKO LIVE READY is written) is the serial port. End jumps to the
# last entry, whatever the count (GRUB doesn't wrap; counted "down"s landed on basic graphics).
for k in end ret end ret; do key "$k"; sleep 2; done

if qemu_serial_wait 'PIKKO LIVE READY' "${T_BOOT_TIMEOUT:-1500}"; then
  echo "image_boots_uefi_secure_boot_to_live_ready: ok ($(($(date +%s) - t0)) s)"
  echo "IMAGE BOOT TEST OK"
  exit 0
fi
tail -n 40 "$QEMU_OUT/serial-boot.log" >&2
qemu_screenshot "$QEMU_OUT/last.png" || true
echo "FAIL image_boots_uefi_secure_boot_to_live_ready: PIKKO LIVE READY never appeared on serial"
echo "IMAGE BOOT TEST RED"
exit 1

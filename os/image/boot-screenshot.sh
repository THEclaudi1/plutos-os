#!/usr/bin/env bash
# Boots an ISO as a USB stick under QEMU (TCG, UEFI with Secure Boot, snapshot mode so the
# ISO is never written) with its own default menu entry, and saves screenshots of what the
# screen shows (the greeter, when the image's session is up). Run role only:
#   os/docker/os-run.sh --role run bash os/image/boot-screenshot.sh ISO OUT_DIR
# OUT_DIR gets shot-<seconds>.png every SHOT_EVERY seconds (default 60) up to SHOT_MAX
# (default 900), and greeter.png, a copy of the last one. It never fails the build because a
# screenshot is missing from the first minutes; it fails if there is no screenshot at all.
set -euo pipefail
[ "${OS_ROLE:-}" = run ] || { echo "boot-screenshot: run role only" >&2; exit 1; }
ISO="${1:?usage: boot-screenshot.sh ISO OUT_DIR}"
OUT="${2:?usage: boot-screenshot.sh ISO OUT_DIR}"
[ -s "$ISO" ] || { echo "boot-screenshot: no ISO at $ISO" >&2; exit 1; }
mkdir -p "$OUT"
export QEMU_OUT="$OUT/qemu" QEMU_SMP="${QEMU_SMP:-2}" QEMU_USB_SNAPSHOT=1
# shellcheck source=os/docker/qemu.sh
. "$(cd "$(dirname "$0")/.." && pwd)/docker/qemu.sh"
rm -rf "$QEMU_OUT"
rm -f "$OUT"/shot-*.png "$OUT/greeter.png"
trap 'qemu_stop' EXIT
qemu_start --name shots --secureboot --mem 4096 --usb-disk "$ISO"
t0="$(date +%s)"
every="${SHOT_EVERY:-60}" max="${SHOT_MAX:-900}" n=0
while [ $(($(date +%s) - t0)) -lt "$max" ]; do
  sleep "$every"
  kill -0 "$_QEMU_PID" 2>/dev/null || { echo "boot-screenshot: qemu exited"; break; }
  f="$OUT/shot-$(printf '%05d' $(($(date +%s) - t0))).png"
  if qemu_screenshot "$f"; then n=$((n + 1)); cp "$f" "$OUT/greeter.png"; fi
done
[ "$n" -gt 0 ] || { echo "boot-screenshot: no screenshot was taken" >&2; exit 1; }
echo "boot-screenshot: $n screenshots in $OUT"

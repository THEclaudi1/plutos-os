#!/usr/bin/env bash
# TEMPORARY (live preview): boots the preview ISO as a USB stick under QEMU (TCG, UEFI
# with OVMF, 4 GB) and takes a screenshot every SMOKE_EVERY seconds, up to SMOKE_MAX.
# Run role only (native QEMU):
#   os/docker/os-run.sh --role run bash os/image/preview/smoke.sh /work/iso/pikko-os-V-amd64.iso
# Screenshots land in $QEMU_OUT (default /work/smoke) as shot-<seconds>.png. The ISO is
# never written (QEMU_USB_SNAPSHOT=1). Stops early when /work/smoke/stop exists.
set -euo pipefail
[ "${OS_ROLE:-}" = run ] || { echo "smoke: run role only" >&2; exit 1; }
ISO="${1:?usage: smoke.sh ISO}"
[ -s "$ISO" ] || { echo "smoke: no ISO at $ISO" >&2; exit 1; }
export QEMU_OUT="${QEMU_OUT:-/work/smoke}"
export QEMU_SMP="${QEMU_SMP:-4}"
export QEMU_USB_SNAPSHOT=1
EVERY="${SMOKE_EVERY:-120}"
MAX="${SMOKE_MAX:-7200}"
# shellcheck source=os/docker/qemu.sh
. /src/os/docker/qemu.sh
mkdir -p "$QEMU_OUT"
rm -f "$QEMU_OUT"/shot-*.png "$QEMU_OUT/stop" "$QEMU_OUT/smoke.OVMF_VARS.fd"
trap 'qemu_stop' EXIT
qemu_start --name smoke --uefi --mem 4096 --usb-disk "$ISO"
t0="$(date +%s)"
echo "smoke: started, smp=$QEMU_SMP, screenshot every ${EVERY}s"
shots=(15 45 90)
while :; do
  el=$(($(date +%s) - t0))
  [ "$el" -lt "$MAX" ] || break
  [ -e "$QEMU_OUT/stop" ] && break
  kill -0 "$_QEMU_PID" 2>/dev/null || { echo "smoke: qemu exited at ${el}s"; break; }
  next="$EVERY"
  if [ "${#shots[@]}" -gt 0 ]; then
    next="${shots[0]}"
    shots=("${shots[@]:1}")
    [ "$el" -lt "$next" ] && sleep $((next - el))
  else
    sleep "$EVERY"
  fi
  el=$(($(date +%s) - t0))
  f="$QEMU_OUT/shot-$(printf '%05d' "$el").png"
  if qemu_screenshot "$f"; then echo "smoke: screenshot at ${el}s: $f"; else echo "smoke: screenshot failed at ${el}s"; fi
done
echo "smoke: done after $(($(date +%s) - t0))s"

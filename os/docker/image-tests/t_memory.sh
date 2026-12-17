#!/usr/bin/env bash
# Whole-system memory report (plan Task 46): boots the ISO in QEMU with an 8 GB guest, waits for
# PIKKO LIVE READY, lets it sit idle for 120 s, then reads /proc/meminfo over the serial console
# and prints the figure (MemTotal - MemAvailable, the same sum as pikko-mem --gate system=<MB>).
#   os/docker/os-run.sh --privileged --both os/docker/image-tests/t_memory.sh [ISO]
# CI only REPORTS the number. The gate (system=1024) is enforced on the reference laptop (Task 47),
# so this test passes whatever the figure is, and fails only when it could not be measured.
# Never touches a real disk: image files only, the ISO is attached as a snapshot-mode USB stick.
set -uo pipefail
PHASE="${1:?phase: build or run (use os-run.sh --both)}"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OS="$(cd "$HERE/../.." && pwd)"
W=/work/boot-tests
IDLE="${T_MEMORY_IDLE:-120}"
log() { echo "[t_memory $(date +%H:%M:%S)] $*" >&2; }

if [ "$PHASE" = build ]; then
  # The boot test's build phase leaves the ISO path in $W/iso-path.
  bash "$HERE/t_boot.sh" build "${2:-}"
  exit $?
fi

[ "$PHASE" = run ] || { echo "phase is build or run" >&2; exit 2; }
[ "${OS_ROLE:-}" = run ] || { echo "FAIL: run phase runs in the run role" >&2; exit 1; }
ISO="$(cat "$W/iso-path" 2>/dev/null || true)"
[ -s "$ISO" ] || { echo "FAIL: no ISO (the build phase did not leave one)" >&2; exit 1; }

export QEMU_OUT="$W/qemu-mem" QEMU_SMP="${QEMU_SMP:-2}" QEMU_USB_SNAPSHOT=1
# shellcheck source=os/docker/qemu.sh
. "$OS/docker/qemu.sh"
rm -rf "$QEMU_OUT"
trap 'qemu_stop' EXIT

key() { _qmp "{\"execute\":\"send-key\",\"arguments\":{\"keys\":[{\"type\":\"qcode\",\"data\":\"$1\"}]}}" >/dev/null; }

qemu_start --name mem --secureboot --mem 8192 --usb-disk "$ISO" || { echo "FAIL system_memory_reported: QEMU did not start"; exit 1; }
t0="$(date +%s)"
GRACE="${T_BOOT_GRUB_WAIT:-90}"
while [ $(($(date +%s) - t0)) -lt "$GRACE" ]; do key up; sleep 2; done
# "More ways to start" is the last entry of the menu, and "text console on the serial port
# (for tests)" the last of its submenu: the one whose last console= is ttyS0, so
# /dev/console (where PIKKO LIVE READY is written) is the serial port. End jumps to the
# last entry, whatever the count (GRUB doesn't wrap; counted "down"s landed on basic graphics).
for k in end ret end ret; do key "$k"; sleep 2; done

qemu_serial_wait 'PIKKO LIVE READY' "${T_BOOT_TIMEOUT:-1500}" || {
  tail -n 40 "$QEMU_OUT/serial-mem.log" >&2
  echo "FAIL system_memory_reported: PIKKO LIVE READY never appeared on serial"
  exit 1
}
log "idle for ${IDLE} s"
sleep "$IDLE"

# The serial console has a login prompt: sign in as the live user, which has no password
# (os/image/preview/greetd-live-preview.toml). An empty answer covers a Password: prompt.
serial_tail() { tr -d '\r' <"$QEMU_OUT/serial-mem.log" 2>/dev/null | tail -c 400; }
qemu_serial_send ""
sleep 2
if serial_tail | grep -q 'login: *$'; then
  log "signing in on the serial console as the live user"
  qemu_serial_send "pikko"
  for _ in $(seq 1 20); do
    serial_tail | grep -qiE 'password: *$' && { qemu_serial_send ""; break; }
    serial_tail | grep -qE '[$#] *$' && break
    sleep 1
  done
  for _ in $(seq 1 30); do serial_tail | grep -qE '[$#] *$' && break; sleep 1; done
fi

# Marker lines so the answer can be told from the console's own echo of the command.
qemu_serial_send "awk '/^MemTotal:/{t=\$2} /^MemAvailable:/{a=\$2} END{ if (t && a) print \"MEMGATE-USED-MB \" int((t-a)/1024+0.5); else print \"MEMGATE-USED-MB none\" }' /proc/meminfo"
used=""
for _ in $(seq 1 30); do
  used="$(grep -ao 'MEMGATE-USED-MB [0-9]*' "$QEMU_OUT/serial-mem.log" 2>/dev/null | tail -n 1 | awk '{print $2}')"
  [ -n "$used" ] && break
  sleep 1
done
if [ -z "$used" ]; then
  tail -n 20 "$QEMU_OUT/serial-mem.log" >&2
  echo "FAIL system_memory_reported: could not read /proc/meminfo over the serial console"
  exit 1
fi
echo "system_memory_reported: whole system ${used} MB after ${IDLE} s idle (8 GB guest; the 1024 MB gate is enforced on the reference laptop)"
echo "MEMORY REPORT OK"
exit 0

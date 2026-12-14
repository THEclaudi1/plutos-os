#!/usr/bin/env bash
# Spike A boot test (plan Task 3). One script, both phases:
#   os/docker/os-run.sh --privileged --both os/spikes/a-casper/boot-test.sh
# build phase (amd64 role): runs build.sh, which writes the spike ISO to /work/a-casper.
# run phase (native role, QEMU TCG): boots that ISO from a USB-storage disk three ways,
#   1. UEFI + Secure Boot (OVMF secure-boot vars)   2. UEFI without it   3. legacy BIOS
# and asserts the serial console shows 'PIKKO LIVE READY' (a unit in the spike rootfs).
# The Secure Boot run also asserts `mokutil --sb-state` says enabled. After each boot the USB
# disk is pulled with qemu_usb_remove and the serial log is recorded. Two more boots, with
# and without `toram` (kernel and initrd handed to QEMU directly), say what a pulled stick does.
# Image files and QEMU only: nothing here touches a real disk.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
WORK="${A_WORK:-/work/a-casper}"
ISO="$WORK/pikko-spike.iso"
OUT="$WORK/boot"
READY_TIMEOUT="${READY_TIMEOUT:-600}"
PHASE="${1:-}"
die() { echo "FAIL: $*" >&2; exit 1; }
now() { date +%s; }

phase_build() {
  [ "${OS_ROLE:-}" = build ] || die "run through os/docker/os-run.sh (build role)"
  mkdir -p "$WORK"
  bash "$HERE/build.sh"
  [ -s "$ISO" ] || die "no spike ISO at $ISO"
}

# Lines the guest printed after the first 'PIKKO LIVE READY' (used for the pull record).
after_ready() { sed -n '/PIKKO LIVE READY/,$p' "$OUT/serial-$1.log" | tr -d '\r'; }

pull_probe() { # NAME : pull the stick, wait, record heartbeats, reattach, wait, record
  local n="$1" f="$OUT/pull-$1.txt" b a1 a2
  b="$(grep -ac 'PIKKO HB' "$OUT/serial-$n.log" || true)"
  : >"$f"
  echo "heartbeats_before_pull=$b" >>"$f"
  qemu_usb_remove usb0
  echo "pulled_at=$(now)" >>"$f"
  sleep 45
  a1="$(grep -ac 'PIKKO HB' "$OUT/serial-$n.log" || true)"
  {
    echo "heartbeats_45s_after_pull=$((a1 - b))"
    echo "fail_lines_after_pull=$(sed -n '/PIKKO HB/,$p' "$OUT/serial-$n.log" | grep -ac 'PIKKO HB .* FAIL' || true)"
    echo "--- serial log tail after pull ---"
    tail -n 25 "$OUT/serial-$n.log" | tr -d '\r'
  } >>"$f"
  # Put the same medium back (QMP device_add on the same drive) and see whether it recovers.
  b="$a1"
  _qmp '{"execute":"device_add","arguments":{"driver":"usb-storage","bus":"xhci.0","drive":"usbd0","id":"usb0"}}' >/dev/null || true
  sleep 45
  a2="$(grep -ac 'PIKKO HB' "$OUT/serial-$n.log" || true)"
  {
    echo "heartbeats_45s_after_reattach=$((a2 - b))"
    echo "ok_after_reattach=$(tail -n 8 "$OUT/serial-$n.log" | grep -ac 'PIKKO HB .* ok' || true)"
    echo "--- serial log tail after reattach ---"
    tail -n 12 "$OUT/serial-$n.log" | tr -d '\r'
  } >>"$f"
}

boot_case() { # NAME SB(0|1) flags... ; sets T_<NAME>
  local name="$1" sb="$2" t0 t1
  shift 2
  rm -f "$OUT/$name.OVMF_VARS.fd"
  t0="$(now)"
  qemu_start --name "$name" --usb-disk "$ISO" --mem 2048 "$@"
  if ! qemu_serial_wait 'PIKKO LIVE READY' "$READY_TIMEOUT"; then
    tail -n 40 "$OUT/serial-$name.log" >&2 || true
    qemu_hard_kill
    die "$name: no 'PIKKO LIVE READY' within ${READY_TIMEOUT}s"
  fi
  t1="$(now)"
  echo "boot_${name}_seconds=$((t1 - t0))" >>"$OUT/timings.txt"
  sleep 3
  if [ "$sb" = 1 ]; then
    grep -aq 'SecureBoot enabled' "$OUT/serial-$name.log" \
      || { tail -n 30 "$OUT/serial-$name.log" >&2; qemu_hard_kill; die "$name: mokutil does not say SecureBoot enabled"; }
  fi
  after_ready "$name" | head -n 12 >"$OUT/ready-$name.txt"
  pull_probe "$name"
  qemu_stop
  echo "PASS: $name"
}

direct_case() { # NAME APPEND : kernel+initrd direct, ISO on USB, pull test (toram or not)
  local name="$1" append="$2" t0
  t0="$(now)"
  qemu_start --name "$name" --usb-disk "$ISO" --mem 3072 \
    --kernel "$WORK/vmlinuz" --initrd "$WORK/initrd" --append "$append"
  if ! qemu_serial_wait 'PIKKO LIVE READY' "$READY_TIMEOUT"; then
    tail -n 40 "$OUT/serial-$name.log" >&2 || true
    qemu_hard_kill
    die "$name: no 'PIKKO LIVE READY' within ${READY_TIMEOUT}s"
  fi
  echo "boot_${name}_seconds=$(($(now) - t0))" >>"$OUT/timings.txt"
  sleep 3
  pull_probe "$name"
  qemu_stop
  echo "PASS: $name (booted; pull record in $OUT/pull-$name.txt)"
}

# Everything RESULT.md is written from, printed so the CI log carries it.
dump_results() {
  local f
  echo "=================== SPIKE A RESULTS ==================="
  for f in "$WORK/build-results.txt" "$WORK/squash-table.txt" "$WORK/checks.txt" "$WORK/kernel-policy.txt" \
    "$OUT/timings.txt" "$OUT"/ready-*.txt "$OUT"/pull-*.txt; do
    [ -e "$f" ] || continue
    echo "----- $f"
    cat "$f"
  done
  ls -l "$WORK"/*.iso 2>/dev/null || true
  echo "----- host: $(uname -m), $(nproc) cpus, kvm=$([ -e /dev/kvm ] && echo present || echo absent), QEMU_ALLOW_KVM=${QEMU_ALLOW_KVM:-0}"
  for f in "$OUT"/serial-*.log; do
    [ -e "$f" ] || continue
    echo "----- guest facts from $f"
    # shellcheck disable=SC2016
    tr -d '\r' <"$f" | sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' | grep -a -E '^PIKKO (CMDLINE|EFI|SB|ROOT|LOOP|USER|SYSTEMD):|Secure Boot|secureboot|Linux version' | sort -u | cut -c1-300
  done
}

phase_run() {
  [ "${OS_ROLE:-}" = run ] || die "run through os/docker/os-run.sh (run role)"
  # shellcheck source=/dev/null
  . "$HERE/../../docker/qemu.sh"
  [ -s "$ISO" ] || die "no spike ISO at $ISO (the build phase did not produce one)"
  rm -rf "$OUT"
  mkdir -p "$OUT"
  export QEMU_OUT="$OUT"
  trap dump_results EXIT
  : >"$OUT/timings.txt"
  boot_case sb 1 --secureboot
  boot_case uefi 0 --uefi
  boot_case bios 0 --bios
  local cmd="boot=casper console=tty0 console=ttyS0,115200 panic=10"
  direct_case notoram "$cmd"
  direct_case toram "$cmd toram"
  echo "ALL BOOTS PASSED"
  cat "$OUT/timings.txt"
}

case "$PHASE" in
  build) phase_build ;;
  run) phase_run ;;
  *) die "usage: boot-test.sh build|run (use os/docker/os-run.sh --privileged --both)" ;;
esac

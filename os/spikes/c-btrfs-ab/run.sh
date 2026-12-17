#!/usr/bin/env bash
# Spike C (plan Task 5): btrfs A/B snapshot roots with a try-once boot and automatic fallback.
#   os/docker/os-run.sh --privileged --both os/spikes/c-btrfs-ab/run.sh
# build phase (amd64 role, privileged): assemble.sh makes a disk IMAGE FILE (ESP, ext4 /boot, btrfs
#   with the R3 subvolumes), installs a rootfs and GRUB on the removable path (no NVRAM).
# run phase (native role, QEMU UEFI, TCG): boots it and checks, over the serial console:
#   1. boot @, make root snapshot A in @roots, update it in a chroot, write the try-once
#      variables, reboot: A boots with UPDATED-ROOT and @ is unchanged;
#   2. boot-confirm A: the try-once variables are cleared;
#   3. snapshot B that cannot boot (empty initramfs, panic=5): two automatic resets later the
#      previous good root is running again and says it fell back;
#   4. power cut (qemu_hard_kill) in the middle of a chroot update: the next boot is the old
#      root and /var/lib/pikko/snapup holds no confirmed update for the cut one;
#   5. snapper create / undochange work after the switch into an @roots snapshot.
# Image files and QEMU only: nothing here touches a real disk. Expected last line: SPIKE C OK.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
WORK="${C_WORK:-/work/c-btrfs-ab}"
DISK="$WORK/disk.img"
OUT="$WORK/run"
BOOT_TIMEOUT="${BOOT_TIMEOUT:-900}"
PHASE="${1:-}"
die() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "PASS: $*"; }
now() { date +%s; }

phase_build() {
  [ "${OS_ROLE:-}" = build ] || die "run through os/docker/os-run.sh (build role)"
  mkdir -p "$WORK"
  bash "$HERE/assemble.sh"
  [ -s "$DISK" ] || die "no disk image at $DISK"
}

# ---- guest control over the serial console -----------------------------------------------------
NAME=""
IMG=""
GX=0
logf() { echo "$OUT/serial-$NAME.log"; }
shell_count() { grep -ac 'SPK-SHELL-READY' "$(logf)" 2>/dev/null || true; }
panic_count() { grep -ac 'Kernel panic - not syncing' "$(logf)" 2>/dev/null || true; }

wait_shell() { # N : until the guest's serial shell has said ready N times in this log
  local n="$1" end
  end=$(($(now) + BOOT_TIMEOUT))
  while [ "$(shell_count)" -lt "$n" ]; do
    [ "$(now)" -lt "$end" ] || { tail -n 40 "$(logf)" >&2; die "$NAME: serial shell not ready (#$n) within ${BOOT_TIMEOUT}s"; }
    sleep 2
  done
}

start_guest() { # NAME : boot the disk image (UEFI, removable path), wait for the serial shell
  NAME="$1"
  qemu_start --name "$NAME" --uefi --disk "$IMG" --mem 2048
  wait_shell 1
}

# gx CMD [TIMEOUT_S] : run CMD in the guest shell, return its exit status. Output stays in the log.
gx() {
  local cmd="$1" to="${2:-600}" tag rc
  GX=$((GX + 1))
  tag="$GX"
  qemu_serial_send "$cmd; echo \"SPK-END-$tag-rc\$?\"" >/dev/null
  qemu_serial_wait "SPK-END-$tag-rc[0-9]" "$to" || { tail -n 40 "$(logf)" >&2; die "guest command timed out: $cmd"; }
  rc="$(grep -ao "SPK-END-$tag-rc[0-9]*" "$(logf)" | tail -n 1 | sed 's/.*rc//')"
  return "${rc:-255}"
}

gv() { # KEY : last 'SPK: KEY=value' in this guest's log
  grep -a "SPK: $1=" "$(logf)" | tail -n 1 | sed "s/^.*SPK: $1=//" | tr -d '\r' || true
}

expect() { # KEY VALUE [WHAT]
  local got
  got="$(gv "$1")"
  [ "$got" = "$2" ] || die "${3:-$1}: expected '$2', guest said '$got'"
  pass "${3:-$1}=$2"
}

reboot_guest() { # clean reboot from the guest, wait for the next shell
  local n
  n="$(shell_count)"
  qemu_serial_send 'sync; systemctl reboot' >/dev/null
  wait_shell $((n + 1))
}

dump_results() {
  echo "=================== SPIKE C RESULTS ==================="
  [ -e "$WORK/assemble-results.txt" ] && { echo "----- assemble-results.txt"; cat "$WORK/assemble-results.txt"; }
  [ -e "$WORK/checks.txt" ] && { echo "----- checks.txt"; cat "$WORK/checks.txt"; }
  [ -e "$OUT/timings.txt" ] && { echo "----- timings.txt"; cat "$OUT/timings.txt"; }
  local f
  for f in "$OUT"/serial-*.log; do
    [ -e "$f" ] || continue
    echo "----- guest facts from $f"
    tr -d '\r' <"$f" | grep -a -E '^SPK: |^PIKKO BOOT|Kernel command line|Kernel panic - not syncing|Linux version' | cut -c1-300
  done
}

phase_run() {
  [ "${OS_ROLE:-}" = run ] || die "run through os/docker/os-run.sh (run role)"
  # shellcheck source=/dev/null
  . "$HERE/../../docker/qemu.sh"
  [ -s "$DISK" ] || die "no disk image at $DISK (the build phase did not produce one)"
  rm -rf "$OUT"
  mkdir -p "$OUT"
  export QEMU_OUT="$OUT" QEMU_ALLOW_REBOOT=1
  trap dump_results EXIT
  : >"$OUT/timings.txt"
  IMG="$WORK/run.img"
  rm -f "$IMG"
  cp --sparse=always "$DISK" "$IMG"
  local t0 at_sha k_at

  # ---- boot @ ------------------------------------------------------------------------------
  t0="$(now)"
  start_guest g1
  echo "boot_g1_seconds=$(($(now) - t0))" >>"$OUT/timings.txt"
  gx 'spike-guest report'
  expect root @ "first boot root"
  expect marker OLD-ROOT "@ marker"
  expect fsroot /@ "@ is the subvolume mounted at /"
  expect snapshots_mount '/@snapshots' "@snapshots mounted at /.snapshots"
  expect env_good_root @ "grubenv good_root"
  at_sha="$(gv dpkg_sha)"
  k_at="$(gv kdir_@)"
  [ -n "$at_sha" ] && [ -n "$k_at" ] || die "no baseline from @"

  # ---- 1. prepare A, reboot into it ------------------------------------------------------------
  t0="$(now)"
  gx 'spike-guest prepare A' 1800 || die "prepare A failed"
  echo "prepare_A_seconds=$(($(now) - t0))" >>"$OUT/timings.txt"
  expect prepared A "prepared snapshot"
  [ "$(gv blocked_update_grub)" -ge 1 ] || die "update-grub inside the chroot was not blocked"
  pass "update-grub inside the chroot was blocked, not run"
  expect grubcfg_unchanged yes "grub.cfg untouched by the update"
  gx 'spike-guest report'
  expect env_next_root A "try-once variable set"
  expect kdir_@ "$k_at" "@ kernel directory unchanged by the update"
  [ -n "$(gv kdir_A)" ] || die "no kernel directory for A"
  pass "A has its own kernel directory"
  gx 'spike-guest stale-check A'
  expect stale_A no "fresh prepared snapshot is not stale"
  t0="$(now)"
  reboot_guest
  echo "boot_A_seconds=$(($(now) - t0))" >>"$OUT/timings.txt"
  gx 'spike-guest report'
  expect root A "booted the prepared snapshot"
  expect marker UPDATED-ROOT "A marker"
  expect fsroot /@roots/A "A is the subvolume mounted at /"
  expect env_next_root A "still pending before the confirm"
  expect env_tries 1 "first try recorded by grub"
  expect snapshots_mount '/@snapshots' "@snapshots mounted at /.snapshots in A"
  gx 'spike-guest inspect-at'
  expect at_marker OLD-ROOT "@ marker unchanged"
  expect at_dpkg_sha "$at_sha" "@ package state unchanged"

  # ---- 2. confirm ------------------------------------------------------------------------------
  gx 'spike-guest confirm'
  gx 'spike-guest report'
  expect env_good_root A "grubenv good_root after confirm"
  expect env_next_root "" "try-once cleared"
  expect env_tries "" "tries cleared"
  expect env_fell_back "" "fallback variable cleared"
  expect snapup_confirmed A "snapup confirmed"

  # ---- 5 (early, A is a snapshot root now). snapper after the switch ------------------------------
  gx 'spike-guest snapper-check' 600 || true
  expect snapper_after_switch ok "snapper after switching into an @roots snapshot"

  # ---- 3. a snapshot that cannot boot ------------------------------------------------------------
  gx 'spike-guest break B'
  gx 'spike-guest report'
  expect env_next_root B "try-once variable points at the broken root"
  local n
  n="$(shell_count)"
  qemu_serial_send 'sync; systemctl reboot' >/dev/null
  local end
  end=$(($(now) + BOOT_TIMEOUT))
  while [ "$(panic_count)" -lt 2 ]; do
    [ "$(now)" -lt "$end" ] || { tail -n 40 "$(logf)" >&2; die "B did not panic twice"; }
    sleep 2
  done
  wait_shell $((n + 1))
  [ "$(panic_count)" = 2 ] || die "expected exactly 2 panics, saw $(panic_count)"
  [ "$(grep -ac 'Kernel command line:.*pikko.root=B' "$(logf)")" = 2 ] || die "B was not tried exactly twice"
  pass "B tried twice, two kernel panics, two automatic resets"
  gx 'spike-guest report'
  expect root A "previous good root is running again"
  expect env_fell_back B "grub says it fell back from B"
  expect env_next_root "" "try-once cleared by the fallback"
  expect env_tries "" "tries cleared by the fallback"
  gx 'spike-guest confirm'
  gx 'spike-guest report'
  expect env_fell_back "" "fallback variable cleared by the confirm"

  # ---- 4. power cut in the middle of a chroot update ----------------------------------------------
  gx 'touch /run/pikko-spike-slow'
  local seen
  seen="$(grep -ac 'SPK-POSTINST-RUNNING' "$(logf)" || true)"
  qemu_serial_send 'spike-guest prepare C' >/dev/null
  end=$(($(now) + BOOT_TIMEOUT))
  while [ "$(grep -ac 'SPK-POSTINST-RUNNING' "$(logf)" || true)" -le "$seen" ]; do
    [ "$(now)" -lt "$end" ] || { tail -n 40 "$(logf)" >&2; die "update of C never reached the slow step"; }
    sleep 1
  done
  qemu_hard_kill
  pass "hard kill during the chroot update of C"
  t0="$(now)"
  start_guest g2
  echo "boot_after_cut_seconds=$(($(now) - t0))" >>"$OUT/timings.txt"
  gx 'spike-guest report'
  expect root A "after the power cut the old root boots"
  expect env_next_root "" "no try-once variable after the cut"
  expect snapup_confirmed A "no confirmed update for C"
  expect snapup_prepared none "nothing prepared for C"
  expect incomplete_C yes "C is marked incomplete"
  expect btrfs_errors 0 "no btrfs errors in the kernel log after the cut"
  gx 'spike-guest prepare D' 1800 || die "prepare D failed"
  expect cleaned_incomplete C "the next prepare removes the cut snapshot"
  expect prepared D "prepared D"
  gx 'spike-guest stale-check D'
  expect stale_D no "D is fresh"
  gx 'spike-guest touch-dpkg'
  gx 'spike-guest stale-check D'
  expect stale_D yes "D is stale once the running root's package state changed"

  qemu_stop
  echo "SPIKE C OK"
}

case "$PHASE" in
  build) phase_build ;;
  run) phase_run ;;
  *) die "usage: run.sh build|run (use os/docker/os-run.sh --privileged --both)" ;;
esac

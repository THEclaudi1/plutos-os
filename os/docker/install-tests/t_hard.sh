#!/usr/bin/env bash
# Task 29: installer hard cases (power, sleep, stick, failure). Image files and QEMU only:
#   os/docker/os-run.sh --privileged --both os/docker/install-tests/t_hard.sh
#   unplugged_below_50_pauses_at_next_safe_point, no_battery_never_pauses,
#   no_completed_stage_runs_twice            (Rust, tests/guard.rs; fake power_supply tree)
#   inhibit_blocks_sleep_idle_and_lid        (build role: a python-dbusmock logind records `what`)
#   failure_before_bootloader_rolls_back_and_saves_log   (build role: loop disk, real sfdisk)
#   stick_removed_pauses_and_resume_skips_done_stages    (run role: QEMU, the stick is hot-unplugged
#       with QMP device_del, then the machine boots again and resumes from the journal)
# Differences from the plan's wording, on purpose (see the task report): the guest is the rig's tiny
# initramfs, not the Task 17 ISO (the kernel has no usb-storage driver; the "stick" is a virtio disk
# behind a PCIe root port, which is removed the same way), and the journal disk is ext4, not an ESP.
set -uo pipefail
PHASE="${1:?phase: build or run (use os-run.sh --both)}"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OSDIR="$(cd "$HERE/../.." && pwd)"
WORK="${HARD_WORK:-/work/hard-tests}"
FAILS=0
ok() { echo "$1: ok${2:+ ($2)}"; }
bad() { echo "FAIL $1: $2"; FAILS=$((FAILS + 1)); }
log() { echo "[t_hard $(date +%H:%M:%S)] $*"; }
UNITS=12
UNIT_MS=1000

# ---------------------------------------------------------------- inhibit (inner, on a private bus)
inhibit_inner() {
  IW="$(mktemp -d)"
  trap 'kill "${MOCK:-0}" 2>/dev/null; rm -rf "$IW"' EXIT
  export DBUS_SYSTEM_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS"   # logind lives on the "system" bus
  python3 -m dbusmock --template logind >"$IW/mock.log" 2>&1 &
  MOCK=$!
  local i
  for i in $(seq 1 50); do
    busctl --user status org.freedesktop.login1 >/dev/null 2>&1 && break
    sleep 0.2
  done
  busctl --user status org.freedesktop.login1 >/dev/null 2>&1 || { echo "FAIL inhibit: the logind mock did not start"; cat "$IW/mock.log"; exit 1; }
  calls() { busctl --user --json=short call org.freedesktop.login1 /org/freedesktop/login1 org.freedesktop.DBus.Mock GetCalls; }
  "$HARN_GUARD" inhibit --secs 4 >"$IW/h.out" 2>&1 &
  local H=$!
  for i in $(seq 1 50); do grep -q "INHIBIT HELD" "$IW/h.out" && break; sleep 0.2; done
  grep -q "INHIBIT HELD" "$IW/h.out" || { cat "$IW/h.out"; echo "FAIL inhibit_blocks_sleep_idle_and_lid: the harness did not get the lock"; exit 1; }
  local c; c="$(calls)"
  echo "$c" | head -c 600; echo
  if grep -q '"Inhibit"' <<<"$c" && grep -qF 'sleep:idle:handle-lid-switch' <<<"$c" && grep -qF '"block"' <<<"$c"; then
    echo "inhibit_blocks_sleep_idle_and_lid: ok (logind got what=sleep:idle:handle-lid-switch, mode=block)"
  else
    echo "FAIL inhibit_blocks_sleep_idle_and_lid: the mock saw no Inhibit with the right what/mode"
    exit 1
  fi
  # held for the whole run: the lock process is alive while the harness runs ...
  pgrep -f "sleep infinity" >/dev/null && echo "inhibit_lock_process_alive_while_held: ok" || { echo "FAIL inhibit_lock_process_alive_while_held: no lock process"; exit 1; }
  wait "$H"; local rc=$?
  grep -q "INHIBIT STILL HELD" "$IW/h.out" && [ "$rc" = 0 ] && echo "inhibit_held_for_whole_run: ok" || { echo "FAIL inhibit_held_for_whole_run: rc=$rc"; exit 1; }
  # ... and gone when the installer's handle is dropped.
  sleep 0.5
  pgrep -f "sleep infinity" >/dev/null && { echo "FAIL inhibit_released_on_drop: lock process still there"; exit 1; } || echo "inhibit_released_on_drop: ok"
}

if [ "${1:-}" = inhibit-inner ]; then inhibit_inner; exit $?; fi

phase_build() {
  [ "${OS_ROLE:-}" = build ] || { echo "FAIL: run through os/docker/os-run.sh --privileged --both (build role first)" >&2; exit 1; }
  # shellcheck source=/dev/null
  . "$HERE/lib.sh"
  trap 'it_cleanup; cleanup_loop' EXIT
  cleanup_loop() { :; }
  HARN_GUARD=/src/os/target/debug/install-guard-harness
  export HARN_GUARD
  rm -rf "$WORK"
  mkdir -p "$WORK"

  log "unit tests and binaries"
  cd /src/os || exit 1
  if cargo test -p pikko-install --test guard --test stages >"$WORK/unit.log" 2>&1; then
    grep -E "test result" "$WORK/unit.log"
    for t in unplugged_below_50_pauses_at_next_safe_point no_battery_never_pauses no_completed_stage_runs_twice; do
      grep -q "test $t ... ok" "$WORK/unit.log" && ok "$t" "tests/guard.rs" || bad "$t" "not run or failed"
    done
  else
    tail -40 "$WORK/unit.log"
    bad unit_tests "cargo test failed"
  fi
  cargo build -p pikko-install --features fault-injection --bin install-disk-harness --bin install-guard-harness 2>&1 | tail -3
  [ -x "$HARNESS" ] && [ -x "$HARN_GUARD" ] || { echo "HARD TESTS RED: a harness is missing"; exit 1; }

  # ---- the sleep lock, against a logind mock
  log "inhibit (python-dbusmock logind)"
  command -v dbus-run-session >/dev/null || { echo "FAIL: dbus-run-session missing in the rig"; exit 1; }
  local out
  out="$(HARN_GUARD="$HARN_GUARD" dbus-run-session -- bash "$HERE/t_hard.sh" inhibit-inner 2>&1)"
  echo "$out" | grep -v '^{' | tail -8
  grep -q "^inhibit_blocks_sleep_idle_and_lid: ok" <<<"$out" || bad inhibit_blocks_sleep_idle_and_lid "see above"
  grep -q "^inhibit_held_for_whole_run: ok" <<<"$out" || bad inhibit_held_for_whole_run "see above"
  grep -q "^inhibit_released_on_drop: ok" <<<"$out" || bad inhibit_released_on_drop "see above"

  # ---- a failed install before the bootloader: rolled back, log saved
  log "failure report on a loop disk"
  it_setup failure || exit 1
  local saved c_before re_before esp_before rc
  saved="$(table)"; c_before="$(part_sha 2)"; re_before="$(part_sha 3)"; esp_before="$(esp_win_sha)"
  : >"$W/argv.log"
  out="$(harness run "${RUNARGS[@]}" --fail-copy --argv-log "$W/argv.log" 2>&1)"; rc=$?
  echo "$out" | tail -2
  [ "$rc" = 3 ] && grep -q "the copy failed" <<<"$out" && ok copy_fails_as_planned || bad copy_fails_as_planned "rc=$rc"
  [ "$(table | grep -c "^DISK[p0-9]* :")" = 5 ] && ok table_has_ours || bad table_has_ours "not five entries"
  : >"$W/argv2.log"
  out="$(harness failure --argv-log "$W/argv2.log" --settle "partx -d --nr 4:9 $IT_LOOP" 2>&1)"; rc=$?
  echo "$out" | tail -4
  [ "$rc" = 0 ] && grep -q "^FAILURE rollback=RolledBack" <<<"$out" && ok failure_report_rolls_back || bad failure_report_rolls_back "rc=$rc"
  eq partition_dump_equals_saved "$saved" "$(table)"
  eq ntfs_c_sha256_identical "$c_before" "$(part_sha 2)"
  eq recovery_sha256_identical "$re_before" "$(part_sha 3)"
  eq esp_windows_files_identical "$esp_before" "$(esp_win_sha)"
  mountpoint -q "$W/target" && bad target_unmounted "still mounted" || ok target_unmounted
  local logf="$W/esp/EFI/pikko-install/install-log.txt"
  if [ -s "$logf" ] && grep -q "the copy failed" "$logf" && grep -q "CreatePartitions" "$logf"; then
    ok log_saved_on_the_esp "$(wc -c <"$logf") bytes"
  else bad log_saved_on_the_esp "no log at $logf"; fi
  grep -q "^FAILURE log=$logf\$" <<<"$out" && ok report_names_the_log || bad report_names_the_log "path not in the report"
  if grep -E "^FAILURE words=" <<<"$out" | grep -qiE "GPT|ESP|LUKS|subvolume|initramfs|grub|fsck"; then bad words_are_plain "jargon in the words"; else ok words_are_plain; fi
  grep -q "put the drive back" <<<"$out" && grep -q 'Save log' <<<"$out" && ok words_say_what_happened_and_offer_save_log || bad words_say_what_happened_and_offer_save_log "missing"
  if grep -Eq "ntfs" "$W/argv.log" "$W/argv2.log"; then bad no_ntfs_program_started "found"; else ok no_ntfs_program_started; fi
  umount -R "$W/target" 2>/dev/null
  it_cleanup_one "$W"

  # ---- the guest for the stick test: a tiny initramfs + a small ext4 disk for the journal
  log "guest for the stick test"
  local D="$WORK/initrd"
  mkdir -p "$D"/{bin,sbin,dev,proc,sys,tmp,esp,lib,usr/lib}
  cp /opt/pikko-test/busybox "$D/bin/busybox"
  "$D/bin/busybox" --list | while read -r a; do [ "$a" = busybox ] || ln -sf busybox "$D/bin/$a" 2>/dev/null || true; done
  cp "$HARN_GUARD" "$D/bin/install-guard-harness"
  strip "$D/bin/install-guard-harness" 2>/dev/null || true
  local lib
  ldd "$D/bin/install-guard-harness" | awk '/=> \//{print $3} /^[[:space:]]*\/lib/{print $1}' | while read -r lib; do
    mkdir -p "$D$(dirname "$lib")"
    cp -L "$lib" "$D$lib"
  done
  cat >"$D/init" <<INIT
#!/bin/busybox sh
export PATH=/bin:/sbin
mount -t devtmpfs dev /dev
mount -t proc proc /proc
mount -t sysfs sys /sys
exec >/dev/console 2>&1
i=0; while [ ! -b /dev/vda ] && [ "\$i" -lt 100 ]; do sleep 0.2; i=\$((i + 1)); done
i=0; while [ ! -b /dev/vdb ] && [ "\$i" -lt 100 ]; do sleep 0.2; i=\$((i + 1)); done
echo "PIKKO T GUEST BOOTED stick=\$([ -b /dev/vdb ] && echo present || echo absent)"
mount -t ext4 /dev/vda /esp || { echo "PIKKO T NO JOURNAL DISK"; poweroff -f; }
install-guard-harness guarded-run --esp /esp --medium vdb --units $UNITS --unit-ms $UNIT_MS
rc=\$?
echo "PIKKO T EXIT \$rc"
echo "PIKKO T BEGIN RUNS"; cat /esp/runs.log; echo "PIKKO T END RUNS"
sync
umount /esp
echo "PIKKO T GUEST DONE"
poweroff -f
INIT
  chmod 755 "$D/init"
  (cd "$D" && find . | cpio -o -H newc --quiet | gzip -1) >"$WORK/initrd.gz"
  cp /opt/pikko-test/vmlinuz "$WORK/vmlinuz"
  truncate -s 32M "$WORK/journal.img"
  mke2fs -q -t ext4 -F "$WORK/journal.img" || bad journal_disk "mke2fs failed"
  truncate -s 16M "$WORK/stick.img"
  printf 'PIKKO LIVE STICK (stand-in for the ISO)' | dd of="$WORK/stick.img" conv=notrunc status=none
  rm -rf "$D"
  trap - EXIT
  it_cleanup
  if [ "$FAILS" = 0 ]; then echo "HARD TESTS (build phase) OK"; else echo "HARD TESTS RED (build phase): $FAILS failed"; exit 1; fi
}

section() { # LOG NAME
  tr -d '\r' <"$1" | sed -n "/PIKKO T BEGIN $2\$/,/PIKKO T END $2\$/p" | sed '1d;$d'
}

phase_run() {
  [ "${OS_ROLE:-}" = run ] || { echo "FAIL: run phase needs the run role" >&2; exit 1; }
  # shellcheck source=/dev/null
  . "$OSDIR/docker/qemu.sh"
  for f in journal.img stick.img vmlinuz initrd.gz; do [ -s "$WORK/$f" ] || { echo "FAIL: run the build phase first ($f)" >&2; exit 1; }; done
  export QEMU_OUT="$WORK/qemu"
  rm -rf "$QEMU_OUT"
  mkdir -p "$QEMU_OUT"
  local S="$QEMU_OUT/serial-stick.log" N=stick
  local start=(--disk "$WORK/journal.img" --stick-disk "$WORK/stick.img" --kernel "$WORK/vmlinuz" --initrd "$WORK/initrd.gz"
    --append "console=ttyS0,115200 panic=-1" --mem 512)

  # ---- boot 1: the stick is pulled in the middle of CreatePartitions
  log "boot 1: install starts, the stick is pulled"
  qemu_start --name $N --uefi "${start[@]}" || exit 1
  if ! qemu_serial_wait 'PIKKO T UNIT CreatePartitions 1' 600; then tail -20 "$S"; qemu_hard_kill; echo "HARD TESTS RED: boot 1 never reached CreatePartitions"; exit 1; fi
  grep -q "PIKKO T GUEST BOOTED stick=present" "$S" && ok stick_present_before_the_pull || bad stick_present_before_the_pull "guest saw no stick"
  qemu_usb_remove stick0
  if ! qemu_serial_wait 'PIKKO T GUEST DONE' 300; then tail -20 "$S"; qemu_hard_kill; echo "HARD TESTS RED: boot 1 did not pause"; exit 1; fi
  qemu_stop
  cp "$S" "$QEMU_OUT/boot1.log"
  local b1; b1="$(tr -d '\r' <"$QEMU_OUT/boot1.log")"
  grep -q "^PIKKO T PAUSED PutStickBack" <<<"$b1" && ok stick_removed_pauses "Paused(PutStickBack)" || bad stick_removed_pauses "no PAUSED PutStickBack"
  grep -q "^PIKKO T EXIT 3" <<<"$b1" && ok pause_exit_code_3 || bad pause_exit_code_3 "not exit 3"
  grep -q "^PIKKO T STAGE Format " <<<"$b1" && bad pause_stops_before_next_stage "Format started after the pull" || ok pause_stops_before_next_stage
  local paused_unit
  paused_unit="$(grep -o '^PIKKO T UNIT CreatePartitions [0-9]*' <<<"$b1" | tail -1 | awk '{print $5}')"
  [ "${paused_unit:-0}" -ge 1 ] && [ "${paused_unit:-0}" -lt "$UNITS" ] && ok paused_in_the_middle_of_the_stage "after unit $paused_unit of $UNITS" || bad paused_in_the_middle_of_the_stage "unit ${paused_unit:-none}"
  section "$QEMU_OUT/boot1.log" RUNS >"$QEMU_OUT/runs1.txt"
  [ "$(cat "$QEMU_OUT/runs1.txt")" = "$(printf 'Checks 0\nSavePtable 0\nCreatePartitions 0')" ] && ok first_boot_started_three_stages || bad first_boot_started_three_stages "$(tr '\n' '|' <"$QEMU_OUT/runs1.txt")"

  # ---- boot 2: the stick is back, the machine boots again and resumes from the journal
  log "boot 2: boot again with the stick, resume"
  qemu_start --name $N --uefi "${start[@]}" || exit 1
  if ! qemu_serial_wait 'PIKKO T GUEST DONE' 600; then tail -20 "$S"; qemu_hard_kill; echo "HARD TESTS RED: boot 2 did not finish"; exit 1; fi
  qemu_stop
  cp "$S" "$QEMU_OUT/boot2.log"
  local b2; b2="$(tr -d '\r' <"$QEMU_OUT/boot2.log")"
  grep -q "^PIKKO T RESUMING done=Checks,SavePtable\$" <<<"$b2" && ok resume_found_the_journal "done=Checks,SavePtable" || bad resume_found_the_journal "$(grep 'PIKKO T RESUMING\|PIKKO T FRESH' <<<"$b2")"
  grep -q "^PIKKO T RUN OK" <<<"$b2" && ok resume_finishes_the_install || bad resume_finishes_the_install "no RUN OK"
  section "$QEMU_OUT/boot2.log" RUNS >"$QEMU_OUT/runs2.txt"
  # the log is on the journal disk, so it holds both boots
  local want
  want="$(printf 'Checks 0\nSavePtable 0\nCreatePartitions 0\nCreatePartitions %s\nFormat 0' "$paused_unit")"
  [ "$(cat "$QEMU_OUT/runs2.txt")" = "$want" ] && ok resume_skips_done_stages_and_continues_the_paused_one "$(tr '\n' ',' <"$QEMU_OUT/runs2.txt")" || bad resume_skips_done_stages_and_continues_the_paused_one "got $(tr '\n' '|' <"$QEMU_OUT/runs2.txt"), wanted $(tr '\n' '|' <<<"$want")"
  [ "$(grep -c '^Checks ' "$QEMU_OUT/runs2.txt")" = 1 ] && [ "$(grep -c '^SavePtable ' "$QEMU_OUT/runs2.txt")" = 1 ] && ok no_completed_stage_runs_twice_after_the_stick_pull || bad no_completed_stage_runs_twice_after_the_stick_pull "a done stage started again"
  grep -q "^PIKKO T STAGE CreatePartitions from $paused_unit" <<<"$b2" && ok paused_stage_resumes_from_its_saved_unit || bad paused_stage_resumes_from_its_saved_unit "wrong start unit"

  if [ "$FAILS" = 0 ]; then echo "HARD TESTS OK"; else echo "HARD TESTS RED: $FAILS failed"; exit 1; fi
}

case "$PHASE" in
  build) phase_build ;;
  run) phase_run ;;
  *) echo "usage: t_hard.sh build|run (use os-run.sh --privileged --both)" >&2; exit 2 ;;
esac

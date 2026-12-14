#!/usr/bin/env bash
# Task 31: the installer end to end, in QEMU, on the Windows-like disk. Image files only: no real disk.
#   os/docker/os-run.sh --privileged --both os/docker/install-tests/t_e2e.sh [ISO]
# ISO defaults to the newest /work/image-tests/pikko-os-*.iso (keep it with IMAGE_TESTS_REUSE=1, see
# os/docker/image-tests/run.sh). Slow (QEMU TCG): nightly and on tags, not every push.
#
# build phase (build role): checks the scripts, takes the ISO's kernel and initrd, makes the
#   Windows-like disk built as Windows' own shrink leaves it (41 GiB free after C:), and one with no free space.
# run phase (run role): boots the ISO (a read-only USB stick, UEFI; legacy BIOS for one run) with the
#   disk on virtio-scsi and a test unit handed in as an SMBIOS credential (nothing is added to the image):
#   e2e-guest.sh plays the Calamares job shim with the real /usr/bin/pikko-install.
#   1. bios_live_boot_refuses_install_in_plain_words: SeaBIOS, PIKKO LIVE READY, check says BiosBoot, no
#      install mode runs, disk byte-identical.
#   2. no_free_space_changes_nothing_and_offers_replace: Install beside is refused with the shrink-in-Windows
#      steps, the planner accepts Replace, disk byte-identical.
#   3. A clean Install beside, then reboot: GRUB lists Pikko and Windows, Pikko reaches a login prompt on the
#      serial console (a greeter needs a screen), the stub Windows boots from the menu.
#   4. Power cuts (qemu_hard_kill) during partition creation, at half of the copy and just before the
#      bootloader; each time the ISO is booted again and the install Resumes (the password is asked again,
#      through the test hook on stdin) to the same final state as the clean run.
#   After EVERY run: Windows' partitions and files are byte-identical, the ESP's Windows files and
#   Windows' firmware entry are there, and the test password is in no file of the ESP, the journal, the
#   target, the logs or the serial log (R11).
# Prints INSTALLER E2E OK only when every check passed. The test password is a throwaway fixture.
set -uo pipefail
PHASE="${1:?phase: build or run (use os-run.sh --both)}"
ISO="${2:-}"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OSDIR="$(cd "$HERE/../.." && pwd)"
W="${E2E_WORK:-/work/e2e}"
PW="e2e-fixture-Zk4q-not-a-real-password"
FAILS=0
OKS=()
BADS=()
ok() { echo "$1: ok${2:+ ($2)}"; OKS+=("$1"); }
bad() { echo "FAIL $1: $2"; FAILS=$((FAILS + 1)); BADS+=("$1"); }
# req NAME PREFIX...: the plan's named test = every check whose name starts with a prefix passed, and
# at least one did for each prefix.
req() {
  local name="$1" p n found failed=0
  shift
  for p in "$@"; do
    found=0
    for n in ${OKS[@]+"${OKS[@]}"}; do [[ $n == "$p"* ]] && found=1; done
    for n in ${BADS[@]+"${BADS[@]}"}; do [[ $n == "$p"* ]] && found=0 && failed=1; done
    [ "$found" = 1 ] || failed=1
  done
  if [ "$failed" = 0 ]; then echo "$name: ok"; else echo "FAIL $name: a check behind it failed or did not run"; FAILS=$((FAILS + 1)); fi
}
eq() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "differs: '$2' vs '$3'"; fi; }
log() { echo "[t_e2e $(date +%H:%M:%S)] $*"; }
GUEST="$HERE/e2e-guest.sh"

# ------------------------------------------------------------------------------- build phase
phase_build() {
  [ "${OS_ROLE:-}" = build ] || { echo "FAIL: run through os/docker/os-run.sh --privileged --both (build role first)" >&2; exit 1; }
  [ -n "$ISO" ] || ISO="$(ls -t /work/image-tests/pikko-os-*.iso 2>/dev/null | head -n 1 || true)"
  [ -s "$ISO" ] || { echo "INSTALLER E2E RED: no ISO. Pass one, or build the floor ISO and keep it: os-run.sh --privileged env IMAGE_TESTS_REUSE=1 os/docker/image-tests/run.sh t_size" >&2; exit 2; }
  rm -rf "$W"
  mkdir -p "$W"
  printf '%s\n' "$ISO" >"$W/iso-path"
  shellcheck -S warning "$GUEST" "$HERE/t_e2e.sh" && ok scripts_pass_shellcheck || bad scripts_pass_shellcheck "shellcheck"
  osirrox -indev "$ISO" -extract /casper/vmlinuz "$W/vmlinuz" -extract /casper/initrd "$W/initrd" \
    -extract /boot/grub/grub.cfg "$W/grub.cfg" >/dev/null 2>&1
  [ -s "$W/vmlinuz" ] && [ -s "$W/initrd" ] && [ -s "$W/grub.cfg" ] || { echo "INSTALLER E2E RED: the ISO has no kernel, initrd or grub.cfg"; exit 1; }
  # Windows-like disk as Windows' own "Shrink Volume" leaves it: 41 GiB free right after C: (more than
  # the 40 GiB Pikko needs), and one with no free space at all.
  bash "$OSDIR/docker/make-windows-like-disk.sh" --free-mb 41984 "$W/pristine-free.img" >/dev/null || { echo "INSTALLER E2E RED: no disk image"; exit 1; }
  bash "$OSDIR/docker/make-windows-like-disk.sh" --free-mb 0 --pad-mb 45000 "$W/pristine-nofree.img" >/dev/null || { echo "INSTALLER E2E RED: no disk image"; exit 1; }
  # The shrink steps and Replace are in the screen's words too.
  grep -q 'Disk Management' "$OSDIR/calamares/copy/screens.toml" && grep -q 'Replace' "$OSDIR/calamares/copy/screens.toml" && ok not_enough_space_screen_has_the_steps || bad not_enough_space_screen_has_the_steps "screens.toml"
  if [ "$FAILS" = 0 ]; then echo "E2E (build phase) OK"; else echo "INSTALLER E2E RED (build phase): $FAILS failed"; exit 1; fi
}

# -------------------------------------------------------------------------------- run phase
SERIAL=""
# part_range IMG N -> "start size" (sectors) of the N-th table entry
part_range() {
  sfdisk -d "$1" | awk -v n="$2" '/: start=/ { i++; if (i == n) { gsub(/[,=]/, " "); for (k = 1; k <= NF; k++) { if ($k == "start") s = $(k + 1); if ($k == "size") z = $(k + 1) } print s, z } }'
}
part_sha() { # IMG N
  local s z
  read -r s z < <(part_range "$1" "$2")
  dd if="$1" bs=512 skip="$s" count="$z" status=none | sha256sum | cut -d' ' -f1
}
# table_fp IMG: start, size, type and name of every entry (the random uuids and the label id are left out)
table_fp() {
  sfdisk -d "$1" | grep ': start=' | sed -E 's/^[^:]*: //; s/, uuid=[^,]*//; s/uuid=[^,]*, //'
}
esp_win_hash() { # IMG
  local s z t="$W/espcopy"
  read -r s z < <(part_range "$1" 1)
  rm -rf "$t"
  mkdir -p "$t"
  MTOOLS_SKIP_CHECK=1 mcopy -s -n -i "$1@@$((s * 512))" ::EFI/Microsoft "$t/" 2>/dev/null
  (cd "$t/Microsoft" 2>/dev/null && find . -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum | cut -d' ' -f1)
}

# check_after TAG IMG PRISTINE: Windows is untouched after this run (every run, power cuts included).
check_after() {
  local tag="$1" img="$2" pr="$3" n s z
  for n in 2 3; do
    eq "windows_partition_${n}_hash_unchanged_after_$tag" "$(part_sha "$pr" "$n")" "$(part_sha "$img" "$n")"
  done
  # The original entries are all still in the table, unchanged.
  if [ "$(table_fp "$pr" | head -n 3)" = "$(table_fp "$img" | head -n 3)" ]; then ok "original_table_entries_unchanged_after_$tag"; else bad "original_table_entries_unchanged_after_$tag" "entries 1-3 differ"; fi
  # The files of C: by name against the generator's list (read straight from the NTFS volume).
  read -r s z < <(part_range "$img" 2)
  dd if="$img" bs=512 skip="$s" count="$z" of="$W/c.img" status=none
  local f h bad_files=""
  while read -r h f; do
    [ "$(ntfscat -f "$W/c.img" "$f" 2>/dev/null | sha256sum | cut -d' ' -f1)" = "$h" ] || bad_files="$bad_files $f"
  done <"$pr.sha256"
  rm -f "$W/c.img"
  [ -z "$bad_files" ] && ok "windows_files_hash_unchanged_after_$tag" || bad "windows_files_hash_unchanged_after_$tag" "changed:$bad_files"
  eq "esp_windows_entries_present_after_$tag" "$(esp_win_hash "$pr")" "$(esp_win_hash "$img")"
  # R11: the password is in nothing the ESP holds (raw look at the whole start-up partition).
  read -r s z < <(part_range "$img" 1)
  if dd if="$img" bs=512 skip="$s" count="$z" status=none | grep -aqF -- "$PW"; then bad "no_password_on_the_esp_after_$tag" "found"; else ok "no_password_on_the_esp_after_$tag"; fi
}

save_log() { cp "$SERIAL" "$W/logs/$1.log" 2>/dev/null || true; }
no_password_in_serial() { # TAG
  if grep -aqF -- "$PW" "$W/logs/$1.log"; then bad "no_password_in_the_serial_log_$1" "found"; else ok "no_password_in_the_serial_log_$1"; fi
}

# boot_live TAG DISK EXTRA_ARGS [bios]: boots the ISO's kernel (USB stick, snapshot) with the test unit.
boot_live() {
  local tag="$1" disk="$2" extra="$3" fw="${4:-uefi}"
  qemu_start --name vm "--$fw" --mem 4096 --scsi-disk "$disk" --usb-disk "$ISO" \
    --smbios "type=11,value=$CRED_UNIT" --smbios "type=11,value=$CRED_SCRIPT" --smbios "type=11,value=$CRED_PW" \
    --kernel "$W/vmlinuz" --initrd "$W/initrd" \
    --append "$CMD console=tty0 console=ttyS0,115200 noprompt systemd.wants=pikko-e2e.service $extra" || return 1
  SERIAL="$QEMU_OUT/serial-vm.log"
  qemu_serial_wait 'PIKKO LIVE READY' 1800 || { tail -n 30 "$SERIAL"; save_log "$tag"; qemu_hard_kill; bad "live_ready_$tag" "no PIKKO LIVE READY"; return 1; }
  ok "live_ready_$tag"
}
# wait_done TAG SCEN TIMEOUT: the guest says DONE and powers off.
wait_done() {
  local tag="$1" scen="$2" t="$3" n=0
  if ! qemu_serial_wait "PIKKO E2E DONE $scen" "$t"; then
    tail -n 40 "$SERIAL"; save_log "$tag"; qemu_hard_kill; bad "guest_finished_$tag" "no DONE marker"; return 1
  fi
  while kill -0 "$_QEMU_PID" 2>/dev/null && [ "$n" -lt 300 ]; do sleep 1; n=$((n + 1)); done
  qemu_stop
  save_log "$tag"
  tr -d '\r' <"$W/logs/$tag.log" >"$W/logs/$tag.txt"
  return 0
}
# the guest's lines of a run (|| true: a reader that quits early, as grep -q does, must not make the
# pipe fail under pipefail)
g() { grep -a '^PIKKO E2E ' "$W/logs/$1.txt" || true; }

new_disk() { # PRISTINE -> $W/d.img with fresh firmware variables
  rm -f "$W/d.img" "$QEMU_OUT/vm.OVMF_VARS.fd"
  cp --sparse=always "$1" "$W/d.img"
}

# ---------------------------------------------------------------------- scenario 1 and 2
scenario_bios() {
  log "1. legacy BIOS live boot"
  local pr="$W/pristine-free.img"
  new_disk "$pr"
  local before; before="$(sha256sum "$W/d.img" | cut -d' ' -f1)"
  boot_live bios "$W/d.img" "pikko_e2e=bios" bios || return
  wait_done bios bios 900 || return
  g bios | grep -q 'START scen=bios .* efi=absent' && ok bios_boot_has_no_efi || bad bios_boot_has_no_efi "$(g bios | head -2)"
  g bios | grep '^PIKKO E2E CHECK ' | grep -q '"BiosBoot"' && ok bios_live_boot_reports_bios_boot || bad bios_live_boot_reports_bios_boot "no BiosBoot in check --json"
  for m in beside replace advanced; do
    g bios | grep -q "^PIKKO E2E MODE $m rc=3" && ok "bios_refuses_install_mode_$m" || bad "bios_refuses_install_mode_$m" "$(g bios | grep "MODE $m")"
  done
  g bios | grep '^PIKKO E2E LINE ' | grep -q "older way" && ok bios_live_boot_refuses_install_in_plain_words || bad bios_live_boot_refuses_install_in_plain_words "words"
  g bios | grep -q 'JOURNAL-IN-RUN no' && ok no_install_mode_runs || bad no_install_mode_runs "a journal was made"
  # The live session's wired network (the VM's default NIC): up by itself, with working names.
  local net; net="$(grep -ao 'PIKKO E2E NET .*' "$W/logs/bios.txt" | head -n 1)"
  case "$net" in *"eth=ethernet:connected "*) ok live_ethernet_connects_by_itself ;; *) bad live_ethernet_connects_by_itself "$net" ;; esac
  case "$net" in *" ip4=10.0.2."*) ok live_ethernet_gets_an_address ;; *) bad live_ethernet_gets_an_address "$net" ;; esac
  case "$net" in *" resolved=active resolvconf=ok "*) ok live_name_resolver_runs ;; *) bad live_name_resolver_runs "$net" ;; esac
  case "$net" in *" gateway=10.0.2.2 "*) ok live_names_resolve ;; *) bad live_names_resolve "$net" ;; esac
  local bt; bt="$(grep -ao 'PIKKO E2E BT .*' "$W/logs/bios.txt" | head -n 1)"
  case "$bt" in *"service=enabled bluez=yes"*) ok live_bluetooth_service_is_ready ;; *) bad live_bluetooth_service_is_ready "$bt" ;; esac
  case "$net" in *" external=yes"*) log "live: an internet name resolved too" ;; *) log "live: no internet name resolved (the rig may have no internet; not a failure)" ;; esac
  eq bios_disk_byte_identical "$before" "$(sha256sum "$W/d.img" | cut -d' ' -f1)"
  check_after bios "$W/d.img" "$pr"
  no_password_in_serial bios
  rm -f "$W/d.img"
}

scenario_nofree() {
  log "2. a disk with no free space"
  local pr="$W/pristine-nofree.img"
  new_disk "$pr"
  local before; before="$(sha256sum "$W/d.img" | cut -d' ' -f1)"
  boot_live nofree "$W/d.img" "pikko_e2e=nofree" || return
  wait_done nofree nofree 900 || return
  g nofree | grep '^PIKKO E2E CHECK ' | grep -q 'NotEnoughSpace' && ok check_reports_not_enough_space || bad check_reports_not_enough_space "$(g nofree | grep CHECK | head -c 400)"
  g nofree | grep -q '^PIKKO E2E MODE beside rc=3' && ok beside_refused || bad beside_refused "$(g nofree | grep 'MODE beside')"
  g nofree | grep '^PIKKO E2E LINE ' | head -n 1 | grep -q 'Disk Management' && g nofree | grep '^PIKKO E2E LINE ' | head -n 1 | grep -q 'Shrink Volume' && ok beside_shows_the_shrink_in_windows_steps || bad beside_shows_the_shrink_in_windows_steps "words"
  g nofree | grep '^PIKKO E2E LINE ' | head -n 1 | grep -q 'Replace' && ok beside_offers_replace || bad beside_offers_replace "words"
  g nofree | grep -q '^PIKKO E2E MODE replace rc=0' && ok replace_is_accepted_by_the_planner || bad replace_is_accepted_by_the_planner "$(g nofree | grep 'MODE replace')"
  eq no_free_space_changes_nothing "$before" "$(sha256sum "$W/d.img" | cut -d' ' -f1)"
  check_after nofree "$W/d.img" "$pr"
  no_password_in_serial nofree
  rm -f "$W/d.img"
}

# ---------------------------------------------------------------------- installs
# After a finished install: the facts printed by the guest, saved for the comparison with the clean run.
expect_finished() { # TAG
  local t="$1"
  g "$t" | grep -q '^PIKKO E2E STAGE Finish rc=0' && ok "install_finished_$t" || { bad "install_finished_$t" "$(g "$t" | grep -E 'FAIL|STAGE|LOG|ERR' | tail -n 8)"; return 1; }
  g "$t" | grep -q '^PIKKO E2E VERIFYBOOT rc=0' && ok "windows_boot_manager_intact_in_guest_$t" || bad "windows_boot_manager_intact_in_guest_$t" "$(g "$t" | grep VERIFYBOOT)"
  g "$t" | grep -E '^PIKKO E2E FW windows=[1-9] pikko=[1-9]' >/dev/null && ok "firmware_lists_windows_and_pikko_$t" || bad "firmware_lists_windows_and_pikko_$t" "$(g "$t" | grep ' FW ')"
  g "$t" | grep -q '^PIKKO E2E PWGREP files=\[\] journalctl=0 dmesg=0' && ok "no_password_in_target_esp_journal_or_logs_$t" || bad "no_password_in_target_esp_journal_or_logs_$t" "$(g "$t" | grep PWGREP)"
  no_password_in_serial "$t"
  return 0
}
fingerprint() { g "$1" | grep -E '^PIKKO E2E (TREE|ESPWIN) ' | sort; }

boots_to_login() { # TAG: boot the installed disk, GRUB lists Plutos and Windows, Plutos reaches a login prompt
  local tag="$1"
  qemu_start --name vm --uefi --mem 2048 --scsi-disk "$W/d.img" || { bad "installed_boots_$tag" "qemu"; return 1; }
  SERIAL="$QEMU_OUT/serial-vm.log"
  if qemu_serial_wait 'Plutos recovery' 600; then
    grep -a 'Plutos OS' "$SERIAL" >/dev/null && grep -a 'Windows' "$SERIAL" >/dev/null && ok "grub_lists_pikko_and_windows_$tag" || bad "grub_lists_pikko_and_windows_$tag" "menu lines"
  else
    bad "grub_lists_pikko_and_windows_$tag" "no menu on the serial console"
  fi
  if qemu_serial_wait 'pikko-e2e login:' 2400; then ok "pikko_reaches_a_login_prompt_$tag"; else tail -n 30 "$SERIAL"; bad "pikko_reaches_a_login_prompt_$tag" "no login prompt"; fi
  save_log "boot-$tag"
  no_password_in_serial "boot-$tag"
  qemu_stop
}

stub_windows_boots_from_the_menu() {
  qemu_start --name vm --uefi --mem 2048 --scsi-disk "$W/d.img" || { bad stub_windows_boots_from_the_menu "qemu"; return 1; }
  SERIAL="$QEMU_OUT/serial-vm.log"
  if qemu_serial_wait 'Plutos recovery' 600; then
    qemu_serial_send $'\e[B' # Down once: from "Plutos OS" to "Windows", then Enter
    if qemu_serial_wait 'WINDOWS STUB BOOTED' 300; then ok stub_windows_boots_from_the_menu; else tail -n 20 "$SERIAL"; bad stub_windows_boots_from_the_menu "stub did not boot"; fi
  else
    bad stub_windows_boots_from_the_menu "no menu on the serial console"
  fi
  save_log boot-windows
  qemu_stop
}

scenario_clean() {
  log "3. a clean Install beside"
  local pr="$W/pristine-free.img"
  new_disk "$pr"
  boot_live clean "$W/d.img" "pikko_e2e=install pikko_e2e_cut=none" || return
  wait_done clean install 21600 || return
  expect_finished clean || { check_after clean "$W/d.img" "$pr"; return; }
  fingerprint clean >"$W/fp-clean.txt"
  table_fp "$W/d.img" >"$W/table-clean.txt"
  # Windows' three partitions (the ESP is shared) plus Pikko's own two: boot and root.
  if [ "$(wc -l <"$W/table-clean.txt" | tr -d ' ')" = 5 ] && grep -q 'name="pikko-boot"' "$W/table-clean.txt" && grep -q 'name="pikko-root"' "$W/table-clean.txt"; then
    ok clean_install_made_pikko_boot_and_root_partitions
  else
    bad clean_install_made_pikko_boot_and_root_partitions "$(wc -l <"$W/table-clean.txt") entries"
  fi
  check_after clean "$W/d.img" "$pr"
  boots_to_login clean
  stub_windows_boots_from_the_menu
  check_after clean_reboots "$W/d.img" "$pr"
  rm -f "$W/d.img"
}

# power_cut NAME CUT EXPECTED_DONE: pull the power at CUT, boot the ISO again, Resume, compare.
scenario_cut() {
  local name="$1" cut="$2" done_list="$3" pr="$W/pristine-free.img"
  log "4. power cut: $name"
  new_disk "$pr"
  boot_live "cut-$name" "$W/d.img" "pikko_e2e=install pikko_e2e_cut=$cut" || return
  if ! qemu_serial_wait "PIKKO E2E CUTPOINT $cut" 21600; then
    tail -n 30 "$SERIAL"; save_log "cut-$name"; qemu_hard_kill; bad "cutpoint_reached_$name" "never reached the $cut point"; rm -f "$W/d.img"; return
  fi
  ok "cutpoint_reached_$name"
  sleep 2
  qemu_hard_kill # the power cut
  save_log "cut-$name"
  tr -d '\r' <"$W/logs/cut-$name.log" >"$W/logs/cut-$name.txt"
  no_password_in_serial "cut-$name"
  # what the cut left on the ESP (the journal holds no password), for diagnosing a failed Resume
  { sfdisk -d "$W/d.img" | grep ': start='; read -r es _ < <(part_range "$W/d.img" 1); MTOOLS_SKIP_CHECK=1 mdir -/ -i "$W/d.img@@$((es * 512))" ::EFI 2>&1; MTOOLS_SKIP_CHECK=1 mcopy -n -i "$W/d.img@@$((es * 512))" ::EFI/pikko-install/journal.json - 2>&1 | head -c 4000; dd if="$W/d.img" of="$W/esp-cut.img" bs=512 skip="$es" count=204800 status=none; fsck.vfat -n "$W/esp-cut.img" 2>&1 | head -n 40; rm -f "$W/esp-cut.img"; } >"$W/logs/cut-$name.esp.txt" 2>&1
  check_after "cut_$name" "$W/d.img" "$pr"
  # boot the ISO again and Resume
  boot_live "resume-$name" "$W/d.img" "pikko_e2e=install pikko_e2e_cut=$cut pikko_e2e_resume=1" || { rm -f "$W/d.img"; return; }
  wait_done "resume-$name" install 21600 || { rm -f "$W/d.img"; return; }
  g "resume-$name" | grep -q "CHECK-RESUME done=$done_list refusals=" && ok "resume_is_found_with_the_right_done_stages_$name" || bad "resume_is_found_with_the_right_done_stages_$name" "$(g "resume-$name" | grep -E 'CHECK-RESUME|RESUME rc' | head -n 3)"
  g "resume-$name" | grep -q 'RESUME rc=0 .*"verdict":"continue"' && ok "resume_verdict_continue_$name" || bad "resume_verdict_continue_$name" "$(g "resume-$name" | grep 'RESUME rc')"
  case "$cut" in
    partitions | copy)
      g "resume-$name" | grep -q '^PIKKO E2E STAGE Configure rc=22' && g "resume-$name" | grep -q '^PIKKO E2E ASKED-AGAIN rc=22' \
        && ok "resume_after_power_cut_asks_password_again_and_stores_nothing_$name" \
        || bad "resume_after_power_cut_asks_password_again_and_stores_nothing_$name" "$(g "resume-$name" | grep -E 'Configure|ASKED')"
      ;;
    *)
      g "resume-$name" | grep -q '^PIKKO E2E STAGE Finish rc=0' && ok "resume_given_the_password_again_$name" || bad "resume_given_the_password_again_$name" "no finish"
      ;;
  esac
  expect_finished "resume-$name" || { check_after "resume_$name" "$W/d.img" "$pr"; rm -f "$W/d.img"; return; }
  eq "resume_reaches_the_same_final_state_tree_$name" "$(cat "$W/fp-clean.txt" 2>/dev/null)" "$(fingerprint "resume-$name")"
  eq "resume_reaches_the_same_final_state_table_$name" "$(cat "$W/table-clean.txt" 2>/dev/null)" "$(table_fp "$W/d.img")"
  check_after "resume_$name" "$W/d.img" "$pr"
  boots_to_login "resume-$name"
  check_after "resume_${name}_reboots" "$W/d.img" "$pr"
  rm -f "$W/d.img"
}

phase_run() {
  [ "${OS_ROLE:-}" = run ] || { echo "FAIL: the run phase needs the run role" >&2; exit 1; }
  [ -s "$W/iso-path" ] || { echo "FAIL: run the build phase first" >&2; exit 1; }
  ISO="$(cat "$W/iso-path")"
  [ -s "$ISO" ] || { echo "FAIL: the ISO $ISO is gone" >&2; exit 1; }
  # shellcheck source=/dev/null
  . "$OSDIR/docker/qemu.sh"
  export QEMU_OUT="$W/qemu" QEMU_SMP="${QEMU_SMP:-4}" QEMU_USB_SNAPSHOT=1
  rm -rf "$QEMU_OUT" "$W/logs"
  mkdir -p "$QEMU_OUT" "$W/logs"
  trap 'qemu_hard_kill' EXIT
  CMD="$(awk '/^[[:space:]]*linux /{ $1=""; $2=""; sub(/^ +/, ""); sub(/ ---$/, ""); print; exit }' "$W/grub.cfg")"
  [ -n "$CMD" ] || { echo "FAIL: no boot line in the ISO's grub.cfg" >&2; exit 1; }
  local b64u unit
  unit='[Unit]
Description=Plutos installer end-to-end test driver (test only, handed in by the QEMU command line)
After=multi-user.target pikko-live-ready.service
[Service]
Type=oneshot
TimeoutStartSec=infinity
ExecStart=/bin/sh -c "gzip -dc </run/credentials/@system/pikko.e2e.script >/run/pikko-e2e.sh && exec /bin/bash /run/pikko-e2e.sh"
'
  b64u="$(printf '%s' "$unit" | base64 -w0)"
  CRED_UNIT="io.systemd.credential.binary:systemd.extra-unit.pikko-e2e.service=$b64u"
  CRED_SCRIPT="io.systemd.credential.binary:pikko.e2e.script=$(gzip -9c "$GUEST" | base64 -w0)"
  CRED_PW="io.systemd.credential.binary:pikko.e2e.password=$(printf '%s' "$PW" | base64 -w0)"
  log "ISO $ISO"
  # E2E_ONLY="clean" (debugging only) runs just the named scenarios and never prints OK.
  [ -n "${E2E_ONLY:-}" ] || E2E_ONLY="$(cat /work/e2e-only 2>/dev/null || true)"
  want() { [ -z "${E2E_ONLY:-}" ] || [[ " $E2E_ONLY " == *" $1 "* ]]; }
  want bios && scenario_bios
  want nofree && scenario_nofree
  want clean && scenario_clean
  want partitions && scenario_cut partitions partitions "Checks,SavePtable"
  want copy && scenario_cut copy copy "Checks,SavePtable,CreatePartitions,Format,MountTarget"
  want bootloader && scenario_cut bootloader bootloader "Checks,SavePtable,CreatePartitions,Format,MountTarget,CopySystem,Configure"
  if [ -n "${E2E_ONLY:-}" ]; then echo "INSTALLER E2E PARTIAL (E2E_ONLY=$E2E_ONLY): $FAILS failed, not a pass"; exit 1; fi
  rm -rf "$W/espcopy"
  req no_free_space_changes_nothing_and_offers_replace no_free_space_changes_nothing beside_refused beside_shows_the_shrink beside_offers_replace replace_is_accepted
  req windows_files_hash_unchanged_after_every_run windows_files_hash_unchanged_after_bios windows_files_hash_unchanged_after_nofree windows_files_hash_unchanged_after_clean windows_files_hash_unchanged_after_cut_ windows_files_hash_unchanged_after_resume_
  req esp_windows_entries_present_after_every_run esp_windows_entries_present_after_bios esp_windows_entries_present_after_nofree esp_windows_entries_present_after_clean esp_windows_entries_present_after_cut_ esp_windows_entries_present_after_resume_
  req resume_after_power_cut_asks_password_again_and_stores_nothing resume_after_power_cut_asks_password_again_and_stores_nothing_ no_password_in_target_esp_journal_or_logs_ no_password_on_the_esp_after_resume no_password_in_the_serial_log_
  req bios_live_boot_refuses_install_in_plain_words bios_live_boot_refuses_install_in_plain_words bios_live_boot_reports_bios_boot no_install_mode_runs
  if [ "$FAILS" = 0 ]; then echo "INSTALLER E2E OK"; else echo "INSTALLER E2E RED: $FAILS failed"; exit 1; fi
}

case "$PHASE" in
  build) phase_build ;;
  run) phase_run ;;
  *) echo "usage: t_e2e.sh build|run [ISO] (use os-run.sh --privileged --both)" >&2; exit 2 ;;
esac

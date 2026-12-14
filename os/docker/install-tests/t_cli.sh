#!/usr/bin/env bash
# Task 30A: the real `pikko-install` against loop disks (build role, --privileged, loop images
# and image files only; the binary is a fault-injection build whose test root keeps it to the
# loop devices named here):
#   os/docker/os-run.sh --privileged os/docker/install-tests/run.sh t_cli
#   contract_with_the_job (os/calamares/tests/t_contract.py), check_json_reports_refusals_on_mkntfs_images,
#   check_never_writes, bios_check_refuses_every_mode, refusals_are_plain_and_change_nothing,
#   stages_in_order_on_a_loop_disk, kill_then_resume_skips_done_stages,
#   stage_without_password_exits_22_then_completes, password_not_in_journal_esp_or_logs,
#   windows_untouched_by_the_whole_run, replace_moves_the_journal_onto_its_new_esp,
#   advanced_takes_only_a_mounted_target, refusal_shows_the_planners_own_words,
#   refused_replace_leaves_an_unfinished_beside_byte_identical, refused_request_never_sets_the_dirty_flag,
#   unfinished_install_is_never_a_silent_dead_end (Replace way out, and the keep-Windows way out),
#   rollback_after_rename_restores_the_table_exactly, guard_refusal_leaves_the_esp_byte_identical
set -uo pipefail
[ "${OS_ROLE:-}" = build ] || { echo "FAIL: run through os/docker/os-run.sh --privileged (build role)" >&2; exit 1; }
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
BIN=/src/os/target/debug/pikko-install
CONTRACT="$OSDIR/calamares/tests/t_contract.py"
CACHE=/src/os/target/install-cache
PW="cli-fixture-password-Rt5%"   # throwaway fixture, never a real secret
R="$IT_WORK/cli-root"            # the test root: /run, /target, /cdrom and /sys/firmware/efi live here
LOG="$IT_WORK/cli-logs"
DISKS=""
SETTLE=""

(cd /src/os && cargo build -p pikko-install --features fault-injection --bin pikko-install 2>&1 | tail -2)
[ -x "$BIN" ] || { echo "FAIL: $BIN was not built"; exit 1; }

cli() { PIKKO_INSTALL_TEST_ROOT="$R" PIKKO_INSTALL_TEST_DISKS="$DISKS" PIKKO_INSTALL_TEST_SETTLE="$SETTLE" "$BIN" "$@"; }
drive() { # CHOICE-FILE [--password-file F] [--show] [--capture F] STAGE...
  local c="$1"
  shift
  PIKKO_INSTALL_BIN="$BIN" PIKKO_INSTALL_TEST_ROOT="$R" PIKKO_INSTALL_TEST_DISKS="$DISKS" \
    PIKKO_INSTALL_TEST_SETTLE="$SETTLE" python3 -B "$CONTRACT" drive --choice "$c" "$@" | tee -a "$LOG/drive.log"
}
choice() { # FILE MODE LINUX_MB DISK_ID TYPED_NAME [TARGET]
  printf '[pikko]\nmode=%s\nlinux_mb=%s\ndisk_id=%s\ntyped_name=%s\n' "$2" "$3" "$4" "$5" >"$1"
  [ -z "${6:-}" ] || printf 'target=%s\n' "$6" >>"$1"
}
codes() { grep '^STAGE ' | awk '{print $2"="$3}' | tr '\n' ' ' | sed 's/ $//'; }
kinds() { jq -c '[.refusals[] | if type == "string" then . else keys[0] end]'; }
# FAT32 keeps Linux's "mounted read-write, not cleanly unmounted" flag at byte 0x41 of the
# boot sector; a read-only mount never sets it.
dirty_byte() { od -An -tu1 -j65 -N1 "${IT_LOOP}p1" | tr -d ' '; }
esp_files_sha() { (cd "$1" && find . -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum | cut -d' ' -f1); }
CAP="$LOG/bin-output.log"   # all stdout and stderr of every run that was given the password
state() { echo "$R/run/pikko-install"; }

reset_root() { # [uefi]
  cli_unmount
  rm -rf "$R"
  mkdir -p "$R/cdrom/casper" "$R/target"
  [ "${1:-uefi}" = uefi ] && mkdir -p "$R/sys/firmware/efi"
  [ -n "${SQ:-}" ] && ln -sf "$SQ" "$R/cdrom/casper/filesystem.squashfs"
  return 0
}
cli_unmount() {
  [ -d "$R" ] || return 0
  umount -R "$R/target" 2>/dev/null || umount -R -l "$R/target" 2>/dev/null || true
  for m in run/pikko-install/top run/pikko-install/esp run/pikko-install/probe-esp; do
    umount "$R/$m" 2>/dev/null || true
  done
}
# cli_disk NAME FREE_MB: a Windows-like image on a loop device. Sets W IMG IT_LOOP L DISKS SETTLE.
cli_disk() {
  W="$IT_WORK/$1"
  IMG="$W/disk.img"
  it_cleanup_one "$W"
  mkdir -p "$W"
  bash "$OSDIR/docker/make-windows-like-disk.sh" --free-mb "$2" "$IMG" >/dev/null || { bad "$1" "image not made"; return 1; }
  it_loop_nodes
  IT_LOOP="$(losetup -f --show -P "$IMG")" || { bad "$1" "no loop device"; return 1; }
  case "$IT_LOOP" in /dev/loop*) ;; *) bad "$1" "not a loop device"; return 1 ;; esac
  sleep 1
  # --fresh: an earlier test may have left nodes of this loop number with other minors
  bash "$HERE_IT/mknod-parts.sh" --fresh "$IT_LOOP"
  [ -b "${IT_LOOP}p2" ] || { bad "$1" "no partition nodes for the loop device"; return 1; }
  L="$(basename "$IT_LOOP")"
  DISKS="$L"
  SETTLE="partx -u $IT_LOOP;partx -a $IT_LOOP;bash $HERE_IT/mknod-parts.sh --fresh $IT_LOOP"
}
# reattach: the same image under ANOTHER loop number, as a restart with a stick in can make
# the kernel call sda sdb. Sets IT_LOOP L DISKS SETTLE to the new name.
reattach() {
  local old="$IT_LOOP" k dev
  losetup -d "$old" || { bad reattach "could not detach $old"; return 1; }
  rm -f "$old"p[0-9]*
  it_loop_nodes
  for k in $(seq 0 31); do
    dev="/dev/loop$k"
    [ "$dev" = "$old" ] && continue
    losetup "$dev" >/dev/null 2>&1 && continue
    losetup -P "$dev" "$IMG" 2>/dev/null && break
    dev=""
  done
  [ -n "$dev" ] && [ "$dev" != "$old" ] || { bad reattach "no other loop device"; return 1; }
  IT_LOOP="$dev"
  sleep 1
  bash "$HERE_IT/mknod-parts.sh" --fresh "$IT_LOOP"
  OLD_L="$(basename "$old")"
  L="$(basename "$IT_LOOP")"
  DISKS="$L"
  SETTLE="partx -u $IT_LOOP;partx -a $IT_LOOP;bash $HERE_IT/mknod-parts.sh --fresh $IT_LOOP"
}
cli_disk_done() { cli_unmount; [ -n "${W:-}" ] && it_cleanup_one "$W"; W=""; }
win_esp_sha() { # hash of Windows' files on the ESP, through a read-only mount of p1
  local m="$IT_WORK/espro" h
  mkdir -p "$m"
  mount -o ro "${IT_LOOP}p1" "$m" || { echo none; return; }
  h="$(cd "$m" && find EFI/Microsoft -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum | cut -d' ' -f1)"
  umount "$m"
  echo "$h"
}
cleanup_all() { cli_disk_done; rm -rf "$R" "$LOG"; }
trap cleanup_all EXIT
mkdir -p "$LOG"
: >"$LOG/drive.log"

# ---- the image CopySystem and Configure use: Task 27's cached test system, or a small one
SQ="$CACHE/filesystem-v2.squashfs"
if [ ! -s "$SQ" ]; then
  SQ="$CACHE/cli-rootfs.squashfs"
  if [ ! -s "$SQ" ]; then
    echo "[t_cli] building a small test system (cached after the first run)"
    mkdir -p "$CACHE"
    bash "$OSDIR/image/build-iso.sh" --prepare-rig >/dev/null 2>&1
    rr="$CACHE/cli-rootfs"
    rm -rf "$rr"
    mmdebstrap --mode=root --variant=minbase --arch=amd64 --components=main,universe \
      --include=snapper,initramfs-tools,btrfs-progs resolute "$rr" http://archive.ubuntu.com/ubuntu >/dev/null 2>&1 &&
      mkdir -p "$rr/lib/modules/6.99.0-pikko" "$rr/boot" && : >"$rr/boot/vmlinuz-6.99.0-pikko" &&
      echo stale-initrd >"$rr/boot/initrd.img-6.99.0-pikko" &&
      mksquashfs "$rr" "$SQ" -noappend -no-progress -quiet >/dev/null 2>&1 || rm -f "$SQ"
    rm -rf "$rr"
  fi
fi
[ -s "$SQ" ] || { bad image "no test system image for CopySystem"; it_done t_cli; exit 1; }

# ---- contract_with_the_job: pikko-job's and prep.py's own code against the real binary
mkdir -p "$IT_WORK/empty-root"
if PIKKO_INSTALL_BIN="$BIN" PIKKO_INSTALL_TEST_ROOT="$IT_WORK/empty-root" python3 -B "$CONTRACT" >"$LOG/contract.log" 2>&1; then
  ok contract_with_the_job "$(grep -E '^Ran ' "$LOG/contract.log")"
else
  bad contract_with_the_job "$(tail -n 15 "$LOG/contract.log")"
fi
[ -z "$(ls -A "$IT_WORK/empty-root")" ] && ok contract_wrote_nothing || bad contract_wrote_nothing "$(ls -A "$IT_WORK/empty-root")"

# ---- check --json on small disks with real NTFS states (no room beside Windows)
reset_root
cli_disk small 0 || exit 1
s0="$(sha256sum "$IT_LOOP" | cut -d' ' -f1)"
out="$(cli check --json)"; rc=$?
echo "$out" >"$LOG/check-clean.json"
[ "$rc" = 0 ] && ok check_exits_0 || bad check_exits_0 "rc=$rc"
[ "$(echo "$out" | jq -r .disk.id)" = "$L" ] && ok check_names_the_loop_disk || bad check_names_the_loop_disk "$(echo "$out" | jq -c .disk.id)"
eq check_clean_no_room_says_not_enough_space '["NotEnoughSpace"]' "$(echo "$out" | kinds)"
[ "$(echo "$out" | jq -c .resume)" = null ] && ok check_no_resume || bad check_no_resume "$(echo "$out" | jq -c .resume)"
eq check_never_writes "$s0" "$(sha256sum "$IT_LOOP" | cut -d' ' -f1)"
[ ! -e "$(state)/esp/EFI" ] && ok check_mounts_nothing_rw || bad check_mounts_nothing_rw "an ESP is mounted"
# prep.py turns it into the screens
out_prep="$(cd "$IT_WORK" && python3 -B "$OSDIR/calamares/modules/pikko-preflight/prep.py" --out "$IT_WORK/prep" --check-json "$LOG/check-clean.json" && jq -c '[.soft[].id, .beside_enabled]' "$IT_WORK/prep/prep.json")"
eq prep_reads_check_json '["not_enough_space",false]' "$out_prep"
# hibernated Windows
{ printf 'hibr'; head -c 100000 /dev/zero; } >"$W/hib.bin"
ntfscp -f "${IT_LOOP}p2" "$W/hib.bin" hiberfil.sys >/dev/null 2>&1
s1="$(sha256sum "$IT_LOOP" | cut -d' ' -f1)"
out="$(cli check --json)"
echo "$out" | kinds | grep -q '"WindowsHibernated"' && ok check_reports_hibernated || bad check_reports_hibernated "$(echo "$out" | kinds)"
eq check_never_writes_hibernated "$s1" "$(sha256sum "$IT_LOOP" | cut -d' ' -f1)"
# the stage refuses it too, in plain words, and changes nothing
choice "$W/choice" beside 40960 "$L" ""
res="$(drive "$W/choice" --show Checks)"
echo "$res" | grep -q '^STAGE Checks 3$' && ok stage_checks_refuses_hibernated || bad stage_checks_refuses_hibernated "$res"
echo "$res" | grep '^LINE' | grep -q '"refusal": "WindowsHibernated"' && ok refusal_is_the_planners || bad refusal_is_the_planners "$res"
if echo "$res" | grep -qx 'SCREEN Windows is only half asleep' && echo "$res" | grep -q '^BODY Windows was put to sleep deeply (hibernation or fast startup)'; then
  ok refusal_shows_the_planners_own_words
else
  bad refusal_shows_the_planners_own_words "$res"
fi
eq refused_stage_changes_nothing "$s1" "$(sha256sum "$IT_LOOP" | cut -d' ' -f1)"
cli_disk_done
# marked for a Windows check (what a completed ntfsresize leaves)
reset_root
cli_disk marked 0 || exit 1
ntfsresize --force --size 150M "${IT_LOOP}p2" </dev/null >/dev/null 2>&1
s2="$(sha256sum "$IT_LOOP" | cut -d' ' -f1)"
out="$(cli check --json)"
echo "$out" | kinds | grep -q '"WindowsMarkedForCheck"' && ok check_reports_marked_for_check || bad check_reports_marked_for_check "$(echo "$out" | kinds)"
eq check_never_writes_marked "$s2" "$(sha256sum "$IT_LOOP" | cut -d' ' -f1)"
[ "$IT_FAILS" = 0 ] && ok check_json_reports_refusals_on_mkntfs_images "no room, hibernated, marked for check"
# legacy BIOS: every mode refused
reset_root bios
out="$(cli check --json)"
[ "$(echo "$out" | kinds | jq -r '.[0]')" = BiosBoot ] && ok bios_check_reports_bios_first || bad bios_check_reports_bios_first "$(echo "$out" | kinds)"
for m in beside replace advanced; do
  choice "$W/choice" "$m" 40960 "$L" "$L"
  res="$(drive "$W/choice" --show Checks)"
  if echo "$res" | grep -q '^STAGE Checks 3$' && echo "$res" | grep -q '"refusal": "BiosBoot"'; then ok "bios_refuses_$m"; else bad "bios_refuses_$m" "$res"; fi
done
eq bios_changes_nothing "$s2" "$(sha256sum "$IT_LOOP" | cut -d' ' -f1)"
cli_disk_done

# ---- Install beside on a loop disk with room, with a power cut during CreatePartitions
reset_root
cli_disk beside 41984 || exit 1
c2="$(part_sha 2)"; c3="$(part_sha 3)"; e0="$(win_esp_sha)"; old0="$(old_entries)"
printf '%s' "$PW" >"$W/pw"
choice "$W/choice" beside 40960 "$L" ""
eq order_is_enforced "STAGE Format 3" "$(drive "$W/choice" Format | grep '^STAGE')"
eq stages_checks_saveptable "Checks=0 SavePtable=0" "$(drive "$W/choice" --password-file "$W/pw" --capture "$CAP" Checks SavePtable | codes)"
J="$(state)/esp/EFI/pikko-install"
[ -s "$J/journal.json" ] && ok journal_on_windows_esp || bad journal_on_windows_esp "no journal at $J"
dump0="$(sha256sum "$J/ptable.dump" | cut -d' ' -f1)"
res="$(PIKKO_INSTALL_KILL_AT=CreatePartitions drive "$W/choice" --password-file "$W/pw" --capture "$CAP" CreatePartitions)"
echo "$res" | grep -q '^STAGE CreatePartitions 137$' && ok power_cut_during_create_partitions || bad power_cut_during_create_partitions "$res"
# the computer restarts: /run is gone, nothing is mounted, and the disk has ANOTHER kernel name
cli_unmount
rm -rf "$(state)"
reattach || exit 1
echo "renamed $OLD_L -> $L"
choice "$W/choice" beside 40960 "$L" ""
out="$(cli resume)"; rc=$?
echo "$out" >"$LOG/resume.json"
if [ "$rc" = 0 ] && [ "$(echo "$out" | jq -c '[.done, .verdict, .mode]')" = '[["Checks","SavePtable"],"continue","beside"]' ]; then
  ok resume_finds_the_journal_after_restart
else
  bad resume_finds_the_journal_after_restart "rc=$rc $out"
fi
eq check_offers_resume '["Checks","SavePtable"]' "$(cli check --json | jq -c .resume.done)"
[ ! -e "$(state)/esp/EFI" ] && ok resume_and_check_leave_nothing_mounted || bad resume_and_check_leave_nothing_mounted "the ESP stayed mounted"
# An unfinished Beside is on the ESP. A Replace with a wrong name, or for another disk, is
# refused and changes not one byte of that ESP (no set-aside, no dirty flag).
p1a="$(sha256sum "${IT_LOOP}p1" | cut -d' ' -f1)"; dirty_a="$(dirty_byte)"
choice "$W/replace-bad" replace 0 "$L" "${L^^}"
r1="$(drive "$W/replace-bad" --password-file "$W/pw" --capture "$CAP" Checks)"
choice "$W/replace-other" replace 0 loop999 loop999
r2="$(drive "$W/replace-other" --password-file "$W/pw" --capture "$CAP" Checks)"
if echo "$r1" | grep -q '^STAGE Checks 3$' && echo "$r2" | grep -q '^STAGE Checks 3$'; then ok refused_replace_is_refused; else bad refused_replace_is_refused "$r1 / $r2"; fi
eq refused_replace_leaves_an_unfinished_beside_byte_identical "$p1a" "$(sha256sum "${IT_LOOP}p1" | cut -d' ' -f1)"
eq refused_request_never_sets_the_dirty_flag "$dirty_a" "$(dirty_byte)"
if mountpoint -q "$(state)/esp"; then
  findmnt -n -o OPTIONS "$(state)/esp" | grep -qE '(^|,)ro(,|$)' && ok refused_request_keeps_the_esp_read_only || bad refused_request_keeps_the_esp_read_only "$(findmnt -n -o OPTIONS "$(state)/esp")"
fi
res="$(drive "$W/choice" --password-file "$W/pw" --capture "$CAP" --show Checks SavePtable CreatePartitions Format MountTarget CopySystem)"
if [ -s "$J/journal.json" ] && ! compgen -G "$J/journal.json.*" >/dev/null && [ "$(jq -r .original.disk_id "$J/journal.json")" = "$OLD_L" ]; then
  ok beside_after_a_name_change_resumes_and_sets_nothing_aside
else
  bad beside_after_a_name_change_resumes_and_sets_nothing_aside "$(ls "$J"; jq -r .original.disk_id "$J/journal.json")"
fi
eq stages_in_order_on_a_loop_disk "Checks=0 SavePtable=0 CreatePartitions=0 Format=0 MountTarget=0 CopySystem=0" "$(echo "$res" | codes)"
eq kill_then_resume_skips_done_stages '"skipped" "skipped" "done"' "$(echo "$res" | grep '^LINE' | head -3 | sed 's/^LINE //' | jq -r '.result' | sed 's/.*/"&"/' | tr '\n' ' ' | sed 's/ $//')"
eq saved_table_not_saved_again "$dump0" "$(sha256sum "$J/ptable.dump" | cut -d' ' -f1)"
eq journal_done_once_each '["Checks","SavePtable","CreatePartitions","Format","MountTarget","CopySystem"]' "$(jq -c .done "$J/journal.json")"
[ "$(blkid -o value -s TYPE "${IT_LOOP}p4")" = ext4 ] && ok boot_is_ext4 || bad boot_is_ext4 no
[ "$(blkid -o value -s TYPE "${IT_LOOP}p5")" = btrfs ] && ok root_is_btrfs || bad root_is_btrfs no
mountpoint -q "$R/target/boot/efi" && ok target_mounted || bad target_mounted no
[ -e "$R/target/usr/bin" ] || [ -e "$R/target/bin" ] && ok system_copied || bad system_copied "no /usr/bin in the target"
# Configure without the password: 22, the job's needs-secrets screen; then with it: done
res="$(drive "$W/choice" Configure)"
eq stage_without_password_exits_22 "STAGE Configure 22" "$(echo "$res" | grep '^STAGE')"
eq job_shows_needs_secrets "SCREEN Your password is needed again" "$(echo "$res" | grep '^SCREEN')"
res="$(drive "$W/choice" --password-file "$W/pw" --capture "$CAP" Configure)"
eq stage_without_password_exits_22_then_completes "STAGE Configure 0" "$(echo "$res" | grep '^STAGE')"
grep -q '^tester:' "$R/target/etc/passwd" && ok account_made_by_pikko_install || bad account_made_by_pikko_install "no tester in the target's passwd"
# Same boot, the ESP mounted read-write by the running install: refused Replaces change no file.
fa="$(esp_files_sha "$J")"
drive "$W/replace-bad" --password-file "$W/pw" --capture "$CAP" Checks >/dev/null
drive "$W/replace-other" --password-file "$W/pw" --capture "$CAP" Checks >/dev/null
eq refused_replace_same_boot_changes_no_file "$fa" "$(esp_files_sha "$J")"
[ -s "$CAP" ] && ok stderr_and_stdout_were_captured "$(wc -l <"$CAP") lines" || bad stderr_and_stdout_were_captured "nothing captured"
# the password: nowhere in the ESP, the journal, /run, the target or what was printed (stdout and stderr)
hits="$( { grep -rlF -- "$PW" "$J" "$(state)" "$LOG" 2>/dev/null; grep -rlF --exclude-dir=proc --exclude-dir=sys --exclude-dir=dev -- "$PW" "$R/target" 2>/dev/null; } | grep -v "^$W/pw$" | head -n 5)"
eq password_not_in_journal_esp_or_logs "" "$hits"
# Windows: its partitions, its ESP files and the old table entries, untouched
cli_unmount
eq windows_c_untouched "$c2" "$(part_sha 2)"
eq windows_recovery_untouched "$c3" "$(part_sha 3)"
eq windows_esp_files_untouched "$e0" "$(win_esp_sha)"
eq old_entries_untouched "$old0" "$(old_entries)"
cli_disk_done

# ---- Replace: refusals first (nothing changes), then the journal moves onto the new ESP
reset_root
cli_disk replace 41984 || exit 1
t0="$(table)"
choice "$W/choice" replace 0 "$L" "${L^^}"   # a wrong capital
res="$(drive "$W/choice" --show Checks)"
if echo "$res" | grep -q '^STAGE Checks 3$' && echo "$res" | grep -q '"refusal": "DiskNameMismatch"'; then ok replace_needs_the_exact_name; else bad replace_needs_the_exact_name "$res"; fi
choice "$W/choice" replace 0 loop999 loop999
eq another_disk_is_refused "STAGE Checks 3" "$(drive "$W/choice" Checks | grep '^STAGE')"
choice "$W/choice" replace 0 "$L" "$L"
eq later_stage_before_checks_is_refused "STAGE MountTarget 3" "$(drive "$W/choice" MountTarget | grep '^STAGE')"
eq refusals_are_plain_and_change_nothing "$t0" "$(table)"
eq replace_first_stages "Checks=0 SavePtable=0 CreatePartitions=0" "$(drive "$W/choice" Checks SavePtable CreatePartitions | codes)"
[ -s "$(state)/journal.json" ] && ! mountpoint -q "$(state)/esp" && ok replace_journal_in_run_until_format || bad replace_journal_in_run_until_format "$(ls "$(state)")"
eq replace_format_and_mount "Format=0 MountTarget=0" "$(drive "$W/choice" Format MountTarget | codes)"
if [ ! -e "$(state)/journal.json" ] && [ -s "$(state)/esp/EFI/pikko-install/journal.json" ] && [ -s "$(state)/esp/EFI/pikko-install/ptable.dump" ]; then
  ok replace_moves_the_journal_onto_its_new_esp
else
  bad replace_moves_the_journal_onto_its_new_esp "$(ls -R "$(state)" | head -n 20)"
fi
[ "$(blkid -o value -s PARTLABEL "${IT_LOOP}p1")" = pikko-esp ] && ok replace_made_its_esp || bad replace_made_its_esp "$(blkid "${IT_LOOP}p1")"
cli_disk_done

# ---- an unfinished install that cannot carry on is never a silent dead end
deadend() { # NAME: an unfinished Beside with its partitions made, then Windows' table changes, then a restart
  reset_root
  cli_disk "$1" 41984 || return 1
  printf '%s' "$PW" >"$W/pw"
  choice "$W/choice" beside 40960 "$L" ""
  local res
  res="$(drive "$W/choice" --password-file "$W/pw" --capture "$CAP" --show Checks SavePtable CreatePartitions)"
  [ "$(echo "$res" | codes)" = "Checks=0 SavePtable=0 CreatePartitions=0" ] || { bad "$1" "setup stages: $res"; return 1; }
  cli_unmount
  rm -rf "$(state)"
  reattach || return 1   # the journal names the disk by its old name from here on
  choice "$W/choice" beside 40960 "$L" ""
  sfdisk --no-reread --no-tell-kernel --delete "$IT_LOOP" 3 >/dev/null 2>&1   # the recovery entry goes
}
deadend deadend || exit 1
out="$(cli check --json)"
echo "$out" >"$LOG/check-deadend.json"
echo "$out" | kinds | grep -q '"UnfinishedInstall"' && ok check_reports_the_unfinished_install || bad check_reports_the_unfinished_install "$(echo "$out" | kinds)"
[ "$(echo "$out" | jq -c .resume)" = null ] && ok no_resume_offered_for_it || bad no_resume_offered_for_it "$(echo "$out" | jq -c .resume)"
eq prep_offers_replace_not_beside '["unfinished_install",true,false]' "$(cd "$IT_WORK" && python3 -B "$OSDIR/calamares/modules/pikko-preflight/prep.py" --out "$IT_WORK/prep2" --check-json "$LOG/check-deadend.json" && jq -c '[(.soft[] | select(.id == "unfinished_install") | .id), .install_enabled, .beside_enabled]' "$IT_WORK/prep2/prep.json")"
out="$(cli resume)"; rc=$?
[ "$rc" = 3 ] && echo "$out" | jq -e '.leftover_mb > 0' >/dev/null && ok resume_says_why_not || bad resume_says_why_not "rc=$rc $out"
t1="$(table)"; p1b="$(sha256sum "${IT_LOOP}p1" | cut -d' ' -f1)"
res="$(drive "$W/choice" --password-file "$W/pw" --capture "$CAP" Checks)"
if echo "$res" | grep -q '^STAGE Checks 3$' && echo "$res" | grep -qx 'SCREEN An earlier install did not finish' && echo "$res" | grep -q '^BODY .*Disk Management.*Replace'; then
  ok beside_over_leftovers_is_refused_with_a_way_forward
else
  bad beside_over_leftovers_is_refused_with_a_way_forward "$res"
fi
eq leftover_refusal_changes_nothing "$t1 $p1b" "$(table) $(sha256sum "${IT_LOOP}p1" | cut -d' ' -f1)"
# way out 1: Replace, with the exact name, sets the old attempt aside and starts
choice "$W/replace" replace 0 "$L" "$L"
eq replace_is_the_way_out "Checks=0" "$(drive "$W/replace" --password-file "$W/pw" --capture "$CAP" Checks | codes)"
espm="$IT_WORK/espro"; mkdir -p "$espm"
mount -o ro "${IT_LOOP}p1" "$espm" && {
  [ -s "$espm/EFI/pikko-install/journal.json.replaced" ] && [ ! -e "$espm/EFI/pikko-install/journal.json" ] && ok old_attempt_set_aside_not_deleted || bad old_attempt_set_aside_not_deleted "$(ls "$espm/EFI/pikko-install")"
  umount "$espm"
}
cli_disk_done
# way out 2: keep Windows, remove the leftovers in Windows' Disk Management, start again
deadend deadend2 || exit 1
sfdisk --no-reread --no-tell-kernel --delete "$IT_LOOP" 4 5 >/dev/null 2>&1   # what Disk Management does
# ...and a Windows update adds a recovery partition, outside the space Pikko had planned into
# (that space starts right after C: at 301 MiB and is 40960 MiB long).
echo "start=$(((301 + 41000) * 2048)), size=$((500 * 2048)), type=DE94BBA4-06D1-4D40-A16A-BFD50179D6AC" |
  sfdisk --append --no-reread --no-tell-kernel "$IT_LOOP" >/dev/null 2>&1 || bad recovery_added "sfdisk"
out="$(cli check --json)"
if ! echo "$out" | kinds | grep -q UnfinishedInstall && echo "$out" | jq -e '.notes | any(test("set aside"))' >/dev/null; then ok check_says_it_will_be_set_aside; else bad check_says_it_will_be_set_aside "$out"; fi
eq a_new_windows_partition_outside_the_region_never_blocks "[]" "$(echo "$out" | kinds | jq -c 'map(select(. == "UnfinishedInstall"))')"
eq keep_windows_is_the_way_out "Checks=0" "$(drive "$W/choice" --password-file "$W/pw" --capture "$CAP" Checks | codes)"
J2="$(state)/esp/EFI/pikko-install"
[ -s "$J2/journal.json.abandoned" ] && [ "$(jq -c .done "$J2/journal.json")" = '["Checks"]' ] && ok unfinished_install_is_never_a_silent_dead_end || bad unfinished_install_is_never_a_silent_dead_end "$(ls "$J2")"
# negative control for the dirty-flag check: a read-write mount does set it
cli_unmount
d0="$(dirty_byte)"; mount "${IT_LOOP}p1" "$espm" && { d1="$(dirty_byte)"; umount "$espm"; }
[ "$d0" != "${d1:-$d0}" ] && ok dirty_flag_check_can_fail "$d0 -> $d1 on a read-write mount" || bad dirty_flag_check_can_fail "byte $d0 did not change on a read-write mount"
cli_disk_done

# ---- a failure after a disk name change: the rollback puts the saved table back exactly
reset_root
cli_disk rbrename 41984 || exit 1
t_orig="$(table | sha256sum | cut -d' ' -f1)"
printf '%s' "$PW" >"$W/pw"
choice "$W/choice" beside 40960 "$L" ""
eq rbrename_first_stages "Checks=0 SavePtable=0 CreatePartitions=0 Format=0" "$(drive "$W/choice" --password-file "$W/pw" --capture "$CAP" Checks SavePtable CreatePartitions Format | codes)"
cli_unmount
rm -rf "$(state)"
reattach || exit 1
echo "renamed $OLD_L -> $L (rollback)"
choice "$W/choice" beside 40960 "$L" ""
rm -f "$R/cdrom/casper/filesystem.squashfs"   # the copy fails: the stick's image is gone
res="$(drive "$W/choice" --password-file "$W/pw" --capture "$CAP" Checks SavePtable CreatePartitions Format MountTarget CopySystem)"
echo "$res" | grep -q '^STAGE CopySystem 1$' && ok failure_after_rename_fails_the_copy || bad failure_after_rename_fails_the_copy "$res"
echo "$res" | grep -q '^BODY .*put the drive back the way it was' && ok failure_words_are_true_after_rename || bad failure_words_are_true_after_rename "$res"
eq rollback_after_rename_restores_the_table_exactly "$t_orig" "$(table | sha256sum | cut -d' ' -f1)"
cli_unmount
mount -o ro "${IT_LOOP}p1" "$IT_WORK/espro" && {
  [ -s "$IT_WORK/espro/EFI/pikko-install/journal.json.rolled-back" ] && [ ! -e "$IT_WORK/espro/EFI/pikko-install/journal.json" ] && ok rolled_back_journal_is_set_aside || bad rolled_back_journal_is_set_aside "$(ls "$IT_WORK/espro/EFI/pikko-install")"
  umount "$IT_WORK/espro"
}
out="$(cli check --json)"
if [ "$(echo "$out" | jq -c .resume)" = null ] && ! echo "$out" | kinds | grep -q UnfinishedInstall; then ok no_loop_after_a_rollback; else bad no_loop_after_a_rollback "$out"; fi
cli_disk_done

# ---- start(): a refusal of the last guard changes nothing (no set-aside, no read-write mount)
reset_root
cli_disk guardB 41984 || exit 1
WB="$W"; LOOPB="$IT_LOOP"; LB="$L"; SETTLEB="$SETTLE"
printf '%s' "$PW" >"$WB/pw"
choice "$WB/choice" beside 40960 "$LB" ""
eq guard_b_beside_started "Checks=0 SavePtable=0" "$(drive "$WB/choice" --password-file "$WB/pw" --capture "$CAP" Checks SavePtable | codes)"
cli_unmount
rm -rf "$(state)"
cli_disk guardA 41984 || exit 1
WA="$W"
choice "$WA/choice" replace 0 "$L" "$L"
eq guard_a_replace_started "Checks=0" "$(drive "$WA/choice" --password-file "$WB/pw" --capture "$CAP" Checks | codes)"
W="$WB"; IT_LOOP="$LOOPB"; L="$LB"; DISKS="$LB"; SETTLE="$SETTLEB"
pb="$(sha256sum "${IT_LOOP}p1" | cut -d' ' -f1)"; db="$(dirty_byte)"
choice "$WB/replace" replace 0 "$L" "$L"
res="$(drive "$WB/replace" --password-file "$WB/pw" --capture "$CAP" Checks)"
if echo "$res" | grep -q '^STAGE Checks 3$' && echo "$res" | grep -q '^BODY .*did not finish'; then ok guard_refuses_an_unchecked_open_install; else bad guard_refuses_an_unchecked_open_install "$res"; fi
eq guard_refusal_leaves_the_esp_byte_identical "$pb" "$(sha256sum "${IT_LOOP}p1" | cut -d' ' -f1)"
eq guard_refusal_keeps_the_dirty_byte "$db" "$(dirty_byte)"
cli_unmount
it_cleanup_one "$WA"
cli_disk_done

# ---- Advanced: only a mounted target, and our disk stages are not part of it
reset_root
cli_disk advanced 41984 || exit 1
T="$IT_WORK/calamares-root"
mkdir -p "$T"
choice "$W/choice" advanced 0 "$L" "" "$T"
eq advanced_checks "Checks=0" "$(drive "$W/choice" Checks | codes)"
eq advanced_has_no_save_ptable "STAGE SavePtable 3" "$(drive "$W/choice" SavePtable | grep '^STAGE')"
eq advanced_refuses_an_unmounted_target "STAGE MountTarget 2" "$(drive "$W/choice" MountTarget | grep '^STAGE')"
mount -t tmpfs none "$T"
eq advanced_takes_only_a_mounted_target "STAGE MountTarget 0" "$(drive "$W/choice" MountTarget | grep '^STAGE')"
[ "$(jq -r .target "$(state)/install-facts.json")" = "$T" ] && ok advanced_remembers_the_target || bad advanced_remembers_the_target "$(cat "$(state)/install-facts.json" 2>/dev/null | head -c 300)"
umount "$T"
cli_disk_done

it_done t_cli

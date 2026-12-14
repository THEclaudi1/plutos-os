#!/usr/bin/env bash
# Task 26: rollback_restores_table (fail at CopySystem), kill_during_create_partitions_then_resume_or_rollback
set -uo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
trap it_cleanup EXIT

# ---- fail at CopySystem, roll back
it_setup rollback || exit 1
saved="$(table)"; c_before="$(part_sha 2)"; re_before="$(part_sha 3)"; esp_before="$(esp_win_sha)"
: >"$W/argv.log"
out="$(harness run "${RUNARGS[@]}" --fail-copy --argv-log "$W/argv.log" 2>&1)"; rc=$?
echo "$out" | tail -2
[ "$rc" = 3 ] && grep -q "the copy failed" <<<"$out" && ok copy_fails_as_planned || bad copy_fails_as_planned "rc=$rc"
[ "$(table | grep -c "^DISK[p0-9]* :")" = 5 ] && ok table_has_ours || bad table_has_ours "not five entries"
: >"$W/argv2.log"
out="$(harness rollback --argv-log "$W/argv2.log" --settle "partx -d --nr 4:9 $IT_LOOP" 2>&1)"; rc=$?
echo "$out" | tail -2
[ "$rc" = 0 ] && grep -q "ROLLBACK OK" <<<"$out" && ok rollback_runs || bad rollback_runs "rc=$rc"
eq partition_dump_equals_saved "$saved" "$(table)"
eq ntfs_c_sha256_identical "$c_before" "$(part_sha 2)"
eq recovery_sha256_identical "$re_before" "$(part_sha 3)"
eq esp_windows_files_identical "$esp_before" "$(esp_win_sha)"
mountpoint -q "$W/target" && bad target_unmounted "still mounted" || ok target_unmounted
if grep -Eq "ntfs" "$W/argv.log" "$W/argv2.log"; then bad no_ntfs_program_started "found"; else ok no_ntfs_program_started; fi
umount -R "$W/target" 2>/dev/null
it_cleanup_one "$W"

# ---- power cut after the table was written but before CreatePartitions was marked done
it_setup killed || exit 1
saved="$(table)"; c_before="$(part_sha 2)"; re_before="$(part_sha 3)"; esp_before="$(esp_win_sha)"
: >"$W/argv.log"
PIKKO_INSTALL_KILL_AT=CreatePartitions:1 harness run "${RUNARGS[@]}" --argv-log "$W/argv.log" >/dev/null 2>&1; rc=$?
[ "$rc" = 137 ] && ok power_cut_at_create_partitions || bad power_cut_at_create_partitions "rc=$rc"
[ "$(table | grep -c "^DISK[p0-9]* :")" = 5 ] && ok table_written_before_the_cut || bad table_written_before_the_cut "no"
eq windows_c_unchanged_after_cut "$c_before" "$(part_sha 2)"
eq windows_re_unchanged_after_cut "$re_before" "$(part_sha 3)"
grep -q '"current"' "$W/esp/EFI/pikko-install/journal.json" && ok journal_says_where_it_stopped || bad journal_says_where_it_stopped "no current"
# resume: completes by observation, no second write of the table
: >"$W/argv2.log"
out="$(harness run "${RUNARGS[@]}" --argv-log "$W/argv2.log" 2>&1)"; rc=$?
echo "$out" | tail -2
[ "$rc" = 0 ] && grep -q "RUN OK" <<<"$out" && ok resume_completes || bad resume_completes "rc=$rc"
if grep -q -- "--append" "$W/argv2.log"; then bad resume_does_not_write_table_again "append again"; else ok resume_does_not_write_table_again; fi
eq windows_c_unchanged_after_resume "$c_before" "$(part_sha 2)"
eq windows_re_unchanged_after_resume "$re_before" "$(part_sha 3)"
eq esp_windows_files_after_resume "$esp_before" "$(esp_win_sha)"
umount -R "$W/target" 2>/dev/null
it_cleanup_one "$W"

# ---- power cut at the very start of the stage (nothing written), then rollback
it_setup killed-early || exit 1
saved="$(table)"; c_before="$(part_sha 2)"
: >"$W/argv.log"
PIKKO_INSTALL_KILL_AT=CreatePartitions harness run "${RUNARGS[@]}" --argv-log "$W/argv.log" >/dev/null 2>&1; rc=$?
[ "$rc" = 137 ] && ok power_cut_before_create || bad power_cut_before_create "rc=$rc"
eq table_untouched_by_early_cut "$saved" "$(table)"
# and a cut after the write, then rollback instead of resume
: >"$W/argv.log"
PIKKO_INSTALL_KILL_AT=CreatePartitions:1 harness run "${RUNARGS[@]}" --argv-log "$W/argv.log" >/dev/null 2>&1; rc=$?
[ "$rc" = 137 ] && ok power_cut_after_write || bad power_cut_after_write "rc=$rc"
out="$(harness rollback --argv-log "$W/argv2.log" --settle "partx -d --nr 4:9 $IT_LOOP" 2>&1)"; rc=$?
[ "$rc" = 0 ] && ok rollback_after_cut || bad rollback_after_cut "rc=$rc $out"
eq rollback_restores_saved_dump "$saved" "$(table)"
eq ntfs_c_sha256_identical_after_rollback "$c_before" "$(part_sha 2)"
it_done t_rollback

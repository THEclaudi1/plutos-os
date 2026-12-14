#!/usr/bin/env bash
# Task 26: the installer never resizes NTFS or edits existing entries (build role, --privileged).
#   installer_never_runs_ntfsresize_or_edits_existing_entries
#   create_refuses_when_free_space_is_not_enough
set -uo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
trap it_cleanup EXIT

# ---- full run on a disk with free space after C:
it_setup no-resize || exit 1
c_before="$(part_sha 2)"; re_before="$(part_sha 3)"; esp_before="$(esp_win_sha)"; old_before="$(old_entries)"
[ "$(wc -l <<<"$old_before")" = 3 ] || bad setup "expected three existing entries"
: >"$W/argv.log"
out="$(harness run "${RUNARGS[@]}" --argv-log "$W/argv.log" 2>&1)"; rc=$?
echo "$out" | tail -3
[ "$rc" = 0 ] && grep -q "RUN OK" <<<"$out" && ok run_completes || bad run_completes "rc=$rc"
if grep -Eq "ntfs|mkntfs" "$W/argv.log"; then bad no_ntfs_program_started "$(grep -E 'ntfs' "$W/argv.log" | head -3)"; else ok no_ntfs_program_started; fi
if grep -E "^sfdisk" "$W/argv.log" | grep -Eq -- "--delete| -N |--force| -f |--part-label|--move-data"; then bad no_edit_forms "$(grep -E '^sfdisk' "$W/argv.log" | head -3)"; else ok no_edit_forms; fi
eq existing_entries_identical "$old_before" "$(old_entries)"
eq ntfs_c_sha256_identical "$c_before" "$(part_sha 2)"
eq recovery_sha256_identical "$re_before" "$(part_sha 3)"
eq esp_windows_files_identical "$esp_before" "$(esp_win_sha)"
n="$(sfdisk -d "$IT_LOOP" | grep -c "^${IT_LOOP}p[0-9] :")"
[ "$n" = 5 ] && ok two_new_partitions || bad two_new_partitions "now $n entries"
umount -R "$W/target" 2>/dev/null || true
it_cleanup_one "$W"

# ---- the disk has less free space than was planned: the stage refuses, nothing changes
it_setup no-space 10240 || exit 1
c_before="$(part_sha 2)"; table_before="$(table)"; esp_before="$(esp_win_sha)"
: >"$W/argv.log"
out="$(harness run "${RUNARGS[@]}" --claim-free-mb "$FREE_MB" --argv-log "$W/argv.log" 2>&1)"; rc=$?
echo "$out" | tail -2
[ "$rc" = 3 ] && grep -q "enough free space" <<<"$out" && ok refuses_not_enough_space || bad refuses_not_enough_space "rc=$rc"
if grep -q -- "--append" "$W/argv.log"; then bad nothing_written "sfdisk --append was started"; else ok nothing_written; fi
eq table_unchanged "$table_before" "$(table)"
eq ntfs_c_sha256_identical_after_refusal "$c_before" "$(part_sha 2)"
eq esp_windows_files_identical_after_refusal "$esp_before" "$(esp_win_sha)"
it_done t_no_resize

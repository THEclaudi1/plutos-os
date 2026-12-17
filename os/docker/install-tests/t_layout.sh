#!/usr/bin/env bash
# Task 26: layout_has_r3_subvolumes_and_esp_unformatted, luks_passphrase_never_in_argv_or_journal
set -uo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
trap it_cleanup EXIT

it_setup layout || exit 1
esp_before="$(esp_win_sha)"; esp_uuid="$(blkid -o value -s UUID "${IT_LOOP}p1")"; esp_label="$(blkid -o value -s LABEL "${IT_LOOP}p1")"
: >"$W/argv.log"
out="$(harness run "${RUNARGS[@]}" --argv-log "$W/argv.log" 2>&1)"; rc=$?
echo "$out" | tail -2
[ "$rc" = 0 ] && ok run_completes || bad run_completes "rc=$rc"
eq esp_windows_files_hash_equal "$esp_before" "$(esp_win_sha)"
eq esp_not_reformatted "$esp_uuid/$esp_label" "$(blkid -o value -s UUID "${IT_LOOP}p1")/$(blkid -o value -s LABEL "${IT_LOOP}p1")"
grep -q "mkfs.vfat" "$W/argv.log" && bad esp_unformatted "mkfs.vfat was started" || ok esp_unformatted
[ "$(blkid -o value -s TYPE "${IT_LOOP}p4")" = ext4 ] && ok boot_is_ext4 || bad boot_is_ext4 "no"
[ "$(blkid -o value -s TYPE "${IT_LOOP}p5")" = btrfs ] && ok root_is_btrfs || bad root_is_btrfs "no"
# the eight subvolumes of R3, seen through the mounted target
subs="$(btrfs subvolume list "$W/target" | awk '{print $NF}' | sort | tr '\n' ' ')"
want="@ @flatpak @home @log @roots @snapd @snapshots @varsnap "
eq eight_subvolumes "$want" "$subs"
for mp in "" /home /var/log /var/lib/flatpak /.snapshots /.pikko-roots /var/lib/snapd /var/snap /boot /boot/efi; do
  mountpoint -q "$W/target$mp" && ok "mounted ${mp:-/}" || bad "mounted ${mp:-/}" "not a mount point"
done
[ "$(findmnt -n -o FSTYPE "$W/target/boot")" = ext4 ] && ok boot_mount_is_ext4 || bad boot_mount_is_ext4 no
[ -e "$W/target/boot/efi/EFI/Microsoft/Boot/bootmgfw.efi" ] && ok windows_loader_visible_in_target || bad windows_loader_visible_in_target no
umount -R "$W/target" 2>/dev/null
it_cleanup_one "$W"

# ---- encrypted: the passphrase only ever goes down a pipe
it_setup luks || exit 1
mkdir -p /dev/mapper
dm_minor="$(awk '$2=="device-mapper"{print $1}' /proc/misc 2>/dev/null)"
[ -e /dev/mapper/control ] || { [ -n "$dm_minor" ] && mknod -m600 /dev/mapper/control c 10 "$dm_minor"; }
if [ ! -e /dev/mapper/control ]; then
  bad luks_run "the Docker VM kernel has no device-mapper, so the encrypted run could not be made"
else
  printf '%s' "$IT_PASS" >"$W/pass"
  : >"$W/argv.log"
  out="$(harness run "${RUNARGS[@]}" --encrypt --secret-file "$W/pass" --argv-log "$W/argv.log" 2>&1)"; rc=$?
  echo "$out" | tail -2
  [ "$rc" = 0 ] && ok luks_run_completes || bad luks_run_completes "rc=$rc"
  rm -f "$W/pass"
  if grep -qF "$IT_PASS" "$W/argv.log"; then bad passphrase_not_in_argv "found"; else ok passphrase_not_in_argv; fi
  grep -q "cryptsetup luksFormat --type luks2" "$W/argv.log" && ok luks2_format || bad luks2_format "no luksFormat --type luks2 in argv"
  hits="$(grep -rlF "$IT_PASS" "$W/esp" 2>/dev/null | wc -l)"
  eq passphrase_not_in_journal_or_esp 0 "$hits"
  [ "$(blkid -o value -s TYPE "${IT_LOOP}p5")" = crypto_LUKS ] && ok root_is_luks || bad root_is_luks no
  cryptsetup luksDump "${IT_LOOP}p5" 2>/dev/null | grep -q "^Version:.*2" && ok luks_version_2 || bad luks_version_2 no
  mountpoint -q "$W/target" && ok target_mounted_through_mapper || bad target_mounted_through_mapper no
  [ "$(findmnt -n -o SOURCE "$W/target" | head -1 | sed 's/\[.*//')" = /dev/mapper/pikko-root ] && ok root_on_mapper || bad root_on_mapper "$(findmnt -n -o SOURCE "$W/target")"
fi
it_done t_layout

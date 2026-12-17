#!/usr/bin/env bash
# Task 27: copy and configure stages with the real programs (build role, --privileged,
# loop images only):
#   os/docker/os-run.sh --privileged os/docker/install-tests/t_configure.sh
#   copy_equals_plain_unsquashfs, copy_interrupted_at_half_then_resume_has_identical_tree,
#   fstab_uses_uuids_and_r3_options, crypttab_absent_when_not_encrypted,
#   no_password_text_anywhere_in_target_or_logs, network_connections_keep_mode_0600,
#   snapper_root_config_exists_after_configure, password_reaches_chpasswd_only_on_stdin,
#   account_is_created_by_pikko_not_calamares, configure_after_resume_with_new_password_succeeds
# The image is a small Ubuntu rootfs (mmdebstrap minbase + snapper + initramfs-tools, cached
# in the rig volume) with a test payload; the squashfs of the Task 17 floor ISO is not needed.
set -uo pipefail
[ "${OS_ROLE:-}" = build ] || { echo "FAIL: run through os/docker/os-run.sh --privileged (build role)" >&2; exit 1; }
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
trap it_cleanup EXIT
CACHE=/src/os/target/install-cache
SYSH=/src/os/target/debug/install-system-harness
SQ="$CACHE/filesystem-v2.squashfs"
PW1="first-password-Hk3#fixture"   # throwaway fixtures, never real secrets
PW2="second-password-Vp9&fixture"
PSK="THROWAWAY-PSK-fixture-77"

if [ ! -x "$SYSH" ] || [ ! -x "$HARNESS" ]; then
  (cd /src/os && cargo build -p pikko-install --features fault-injection \
    --bin install-disk-harness --bin install-system-harness 2>&1 | tail -3)
fi
[ -x "$SYSH" ] || { echo "FAIL: install-system-harness is missing"; exit 1; }

# ---- the image: a small real system plus a payload that is awkward to copy
build_image() {
  [ -s "$SQ" ] && return 0
  echo "[t_configure] building the test image (cached after the first run)"
  mkdir -p "$CACHE"
  bash "$OSDIR/image/build-iso.sh" --prepare-rig || return 1
  local r="$CACHE/rootfs"
  rm -rf "$r"
  mmdebstrap --mode=root --variant=minbase --arch=amd64 --components=main,universe \
    --include=snapper,initramfs-tools,btrfs-progs resolute "$r" http://archive.ubuntu.com/ubuntu >&2 || return 1
  # A kernel name for update-initramfs to work on (the real image has a real kernel).
  mkdir -p "$r/lib/modules/6.99.0-pikko" "$r/boot"
  : >"$r/boot/vmlinuz-6.99.0-pikko"
  # The real image ships an initrd, which update-initramfs -u then rebuilds for the new machine.
  echo stale-initrd >"$r/boot/initrd.img-6.99.0-pikko"
  chroot "$r" depmod 6.99.0-pikko 2>/dev/null || true
  local p="$r/usr/share/pikko-test" i
  mkdir -p "$p/dir with space" "$p/emptydir" "$p/mode1777"
  chmod 0700 "$p/emptydir"; chmod 1777 "$p/mode1777"
  for i in 1 2 3 4 5; do head -c 8M /dev/urandom >"$p/blob$i"; done
  head -c 5000 /dev/urandom >"$p/dir with space/a *b?.bin"
  echo hello >"$p/small"; ln "$p/small" "$p/small.hard"; chmod 4755 "$p/small"
  ln -s "dir with space" "$p/link"
  chmod 0600 "$p/blob2"; chown 1234:5678 "$p/blob3"
  mknod "$p/null.dev" c 1 3; mkfifo "$p/fifo"
  mksquashfs "$r" "$SQ" -noappend -no-progress -quiet >&2 || return 1
  rm -rf "$r"
}

# A tree's identity without times: path, type, mode, owner, link text, file hashes.
tree_hash() {
  (cd "$1" && {
    find . -xdev -printf '%p|%y|%m|%U|%G|%l\n' | sort
    find . -xdev -type f -print0 | sort -z | xargs -0 sha256sum
  } | sha256sum | cut -d' ' -f1)
}

build_image || { bad image "the test image could not be built"; it_done t_configure; exit 1; }
echo "image: $(du -m "$SQ" | cut -f1) MB"

# ---- copy: same tree as a plain unsquashfs, also after a stop at half
CW="$IT_WORK/copy"
rm -rf "$CW"; mkdir -p "$CW"
unsquashfs -f -d "$CW/clean" "$SQ" >/dev/null 2>&1
clean="$(tree_hash "$CW/clean")"
total_b="$(unsquashfs -llnumeric "$SQ" | awk '$1 ~ /^-/ {s += $3} END {print s}')"
half=$((total_b / 2 / 1048576))
last_file="$(unsquashfs -llnumeric "$SQ" | awk '$1 ~ /^-/ {print}' | tail -1 | sed -E 's/^.* [0-9]{4}-[0-9]{2}-[0-9]{2} [0-9:]{5} squashfs-root\///')"

mkdir -p "$CW/full"
: >"$CW/argv.log"
"$SYSH" run --stages copy --journal "$CW/full.json" --target "$CW/full" --squashfs "$SQ" --work "$CW/w1" \
  --chunk-mb 8 --argv-log "$CW/argv.log" >"$CW/full.out" 2>&1; rc=$?
[ "$rc" = 0 ] && ok copy_runs || bad copy_runs "rc=$rc: $(tail -2 "$CW/full.out")"
eq copy_equals_plain_unsquashfs "$clean" "$(tree_hash "$CW/full")"

mkdir -p "$CW/half"
PIKKO_INSTALL_KILL_AT="CopySystem:$half" "$SYSH" run --stages copy --journal "$CW/half.json" --target "$CW/half" \
  --squashfs "$SQ" --work "$CW/w2" --chunk-mb 8 --argv-log "$CW/argv.log" >"$CW/half1.out" 2>&1; rc=$?
[ "$rc" = 137 ] && ok stopped_at_half "rc=137, >= ${half} of $((total_b / 1048576)) MB" || bad stopped_at_half "rc=$rc"
[ ! -e "$CW/half/$last_file" ] && ok copy_was_partial || bad copy_was_partial "the last file was already there"
# A write torn by the power cut: a half-written file of a part that had not finished.
printf 'torn' >"$CW/half/$last_file"
[ "$(tree_hash "$CW/half")" != "$clean" ] && ok partial_tree_differs || bad partial_tree_differs "same"
"$SYSH" run --stages copy --journal "$CW/half.json" --target "$CW/half" --squashfs "$SQ" --work "$CW/w2" \
  --chunk-mb 8 --argv-log "$CW/argv.log" >"$CW/half2.out" 2>&1; rc=$?
[ "$rc" = 0 ] && ok resume_completes || bad resume_completes "rc=$rc: $(tail -2 "$CW/half2.out")"
eq copy_interrupted_at_half_then_resume_has_identical_tree "$clean" "$(tree_hash "$CW/half")"
rm -rf "$CW"

# ---- the whole path on the R3 layout: partitions, copy, configure, a stop, a resume
it_setup cfg || exit 1
: >"$W/argv.log"
out="$(harness run "${RUNARGS[@]}" --argv-log "$W/argv.log" 2>&1)"; rc=$?
[ "$rc" = 0 ] && ok disk_stages_run || bad disk_stages_run "rc=$rc $(echo "$out" | tail -2)"
mkdir -p "$W/live-nm" "$W/spybin"
printf '[connection]\nid=Home\ntype=wifi\n[wifi-security]\npsk=%s\n' "$PSK" >"$W/live-nm/Home.nmconnection"
printf '[connection]\nid=Cafe\ntype=wifi\n' >"$W/live-nm/Cafe.nmconnection"
chmod 0644 "$W/live-nm/Cafe.nmconnection"; chmod 0600 "$W/live-nm/Home.nmconnection"
# A look at what the account step's child and its parent hold: argv, environment, open files.
cat >"$W/spybin/chroot" <<'SPY'
#!/bin/bash
if printf '%s\n' "$@" | grep -qx chpasswd; then
  {
    echo "ARGV: $*"
    echo "PARENT_CMDLINE: $(tr '\0' ' ' </proc/$PPID/cmdline)"
    echo "PARENT_ENV:"; tr '\0' '\n' </proc/$PPID/environ
    echo "SELF_ENV:"; env
    echo "PARENT_FDS:"; ls -l /proc/$PPID/fd
    echo "SELF_FDS:"; ls -l /proc/$$/fd
  } >>"$SPY_LOG"
fi
exec "$REAL_CHROOT" "$@"
SPY
chmod 755 "$W/spybin/chroot"
REAL_CHROOT="$(command -v chroot)"; export REAL_CHROOT
JOURNAL="$W/esp/EFI/pikko-install/journal.json"
sysrun() { # PASSWORD [env...] : copy and configure
  local pw="$1"
  shift
  printf '%s' "$pw" | env "$@" PATH="$W/spybin:$PATH" SPY_LOG="$W/spy.log" "$SYSH" run --stages both \
    --journal "$JOURNAL" --target "$W/target" --squashfs "$SQ" --work "$W/copywork" --chunk-mb 16 \
    --nm-source "$W/live-nm" --password-stdin --argv-log "$W/argv.log"
}
: >"$W/spy.log"
sysrun "$PW1" PIKKO_INSTALL_KILL_AT=Configure:2 >"$W/run1.out" 2>&1; rc=$?
[ "$rc" = 137 ] && ok stopped_inside_configure || bad stopped_inside_configure "rc=$rc: $(tail -3 "$W/run1.out")"
grep -q '^tester:' "$W/target/etc/passwd" && bad account_not_yet_made "the account existed before its step" || ok account_not_yet_made
sysrun "$PW2" >"$W/run2.out" 2>&1; rc=$?
cat "$W/run2.out" | tail -3
[ "$rc" = 0 ] && grep -q "RUN OK" "$W/run2.out" && ok configure_after_resume_runs || bad configure_after_resume_runs "rc=$rc"

# the account and its password: the new one, set by Pikko's chroot useradd/chpasswd
hash="$(awk -F: '$1=="tester"{print $2}' "$W/target/etc/shadow")"
crypt_of() { perl -e 'print crypt($ARGV[0],$ARGV[1])' "$1" "$hash"; }
[ -n "$hash" ] && [ "$(crypt_of "$PW2")" = "$hash" ] && ok configure_after_resume_with_new_password_succeeds || bad configure_after_resume_with_new_password_succeeds "the shadow hash does not match the new password"
[ -n "$hash" ] && [ "$(crypt_of "$PW1")" != "$hash" ] && ok old_password_not_set || bad old_password_not_set "old password matches"
grep -qE '^chroot [^ ]+ useradd ' "$W/argv.log" && ok account_is_created_by_pikko_not_calamares "chroot useradd from pikko-install" || bad account_is_created_by_pikko_not_calamares "no chroot useradd in argv"
[ -d "$W/target/home/tester" ] && ok home_made || bad home_made "no /home/tester"

# the password only on stdin
grep -qF -e "$PW1" -e "$PW2" "$W/argv.log" && bad password_not_in_argv "found" || ok password_not_in_argv
grep -qF -e "$PW1" -e "$PW2" "$W/spy.log" && bad password_not_in_argv_env_or_open_files "found in the spy log" || ok password_not_in_argv_env_or_open_files
grep -q '^SELF_FDS:' "$W/spy.log" && ok spy_ran || bad spy_ran "the spy saw no chpasswd start"
awk '/^SELF_FDS:/{f=1;next} f && / 0 -> /{print}' "$W/spy.log" | grep -q 'pipe:' && ok chpasswd_stdin_is_a_pipe || bad chpasswd_stdin_is_a_pipe "stdin is not a pipe"
awk '/^PARENT_FDS:/{f=1;next} /^SELF_FDS:/{f=0} f' "$W/spy.log" | grep -E ' -> /' | grep -vE ' -> /(dev|proc|src|work|tmp)[/ ]|-> /dev/null' | head -3 >"$W/oddfds"
echo "open files of pikko-install besides dev/proc/src/work/tmp: $(wc -l <"$W/oddfds")"

# fstab by UUID with the R3 options
fs="$W/target/etc/fstab"
uuid_of() { blkid -o value -s UUID "$1"; }
grep -v '^#' "$fs" | awk 'NF' >"$W/fstab.lines"
[ "$(wc -l <"$W/fstab.lines")" = 10 ] && ok fstab_has_ten_lines || bad fstab_has_ten_lines "$(wc -l <"$W/fstab.lines")"
grep -q '/dev/' "$fs" && bad fstab_uses_uuids "a device path is in fstab" || ok fstab_uses_uuids
awk '$1 !~ /^UUID=/' "$W/fstab.lines" | grep -q . && bad fstab_all_lines_by_uuid "a line is not by UUID" || ok fstab_all_lines_by_uuid
root_uuid="$(uuid_of "${IT_LOOP}p5")"; boot_uuid="$(uuid_of "${IT_LOOP}p4")"; esp_uuid="$(uuid_of "${IT_LOOP}p1")"
grep -qx "UUID=$root_uuid / btrfs defaults 0 0" "$W/fstab.lines" && ok fstab_root_uuid || bad fstab_root_uuid "$(grep ' / ' "$W/fstab.lines")"
for pair in /home:@home /var/log:@log /var/lib/flatpak:@flatpak /.snapshots:@snapshots /.pikko-roots:@roots /var/lib/snapd:@snapd /var/snap:@varsnap; do
  grep -qx "UUID=$root_uuid ${pair%%:*} btrfs subvol=${pair##*:} 0 0" "$W/fstab.lines" && ok "fstab_r3_${pair##*:}" || bad "fstab_r3_${pair##*:}" "missing"
done
grep -qx "UUID=$boot_uuid /boot ext4 defaults 0 2" "$W/fstab.lines" && ok fstab_boot || bad fstab_boot "no"
grep -qx "UUID=$esp_uuid /boot/efi vfat umask=0077 0 1" "$W/fstab.lines" && ok fstab_esp_reused_uuid || bad fstab_esp_reused_uuid "no"
[ ! -e "$W/target/etc/crypttab" ] && ok crypttab_absent_when_not_encrypted || bad crypttab_absent_when_not_encrypted "present"

# names, locale, keyboard, time zone, markers
eq hostname pikko "$(cat "$W/target/etc/hostname")"
grep -q '^LANG=en_US.UTF-8' "$W/target/etc/default/locale" && ok locale || bad locale no
grep -q 'XKBLAYOUT="us"' "$W/target/etc/default/keyboard" && ok keyboard || bad keyboard no
eq timezone UTC "$(cat "$W/target/etc/timezone")"
[ "$(readlink "$W/target/etc/localtime")" = /usr/share/zoneinfo/UTC ] && ok localtime_link || bad localtime_link "$(readlink "$W/target/etc/localtime")"
[ -f "$W/target/etc/pikko/first-run" ] && ok first_run_marker || bad first_run_marker no
[ -f "$W/target/var/lib/pikko/snapup/enabled" ] && ok snapup_marker_on_r3_btrfs || bad snapup_marker_on_r3_btrfs no

# network connections: mode 0600, root, bytes as they were
nm="$W/target/etc/NetworkManager/system-connections"
for f in Home Cafe; do
  [ "$(stat -c '%a %u:%g' "$nm/$f.nmconnection")" = "600 0:0" ] && ok "network_connection_${f}_mode_0600" || bad "network_connection_${f}_mode_0600" "$(stat -c '%a %u:%g' "$nm/$f.nmconnection" 2>&1)"
  cmp -s "$W/live-nm/$f.nmconnection" "$nm/$f.nmconnection" && ok "network_connection_${f}_unchanged" || bad "network_connection_${f}_unchanged" differs
done
grep -qF "$PSK" "$W/argv.log" "$W/run1.out" "$W/run2.out" && bad wifi_secret_not_read_by_pikko "found in argv or logs" || ok wifi_secret_not_read_by_pikko

# snapper: config exists, the R3 layout is untouched, no nested .snapshots made
[ -f "$W/target/etc/snapper/configs/root" ] && ok snapper_root_config_exists_after_configure || bad snapper_root_config_exists_after_configure "no /etc/snapper/configs/root"
grep -q '^SUBVOLUME="/"' "$W/target/etc/snapper/configs/root" && ok snapper_config_is_for_root || bad snapper_config_is_for_root "no"
grep -q 'create-config' "$W/argv.log" && bad snapper_config_not_made_by_create_config "create-config ran on the R3 layout" || ok snapper_config_not_made_by_create_config
grep -qx 'SNAPPER_CONFIGS="root"' "$W/target/etc/default/snapper" && ok snapper_default_lists_root || bad snapper_default_lists_root "no"
subs="$(btrfs subvolume list "$W/target" | awk '{print $NF}' | sort | tr '\n' ' ')"
eq still_eight_subvolumes "@ @flatpak @home @log @roots @snapd @snapshots @varsnap " "$subs"
mountpoint -q "$W/target/.snapshots" && ok snapshots_still_mounted || bad snapshots_still_mounted "no"
# update-initramfs ran in the new system, and no bind mounts were left behind
grep -q 'update-initramfs -u -k all' "$W/argv.log" && ok update_initramfs_started || bad update_initramfs_started "no"
[ -s "$W/target/boot/initrd.img-6.99.0-pikko" ] && ! grep -q '^stale-initrd$' "$W/target/boot/initrd.img-6.99.0-pikko" && ok initrd_rebuilt_in_boot || bad initrd_rebuilt_in_boot "the initrd in /boot is missing or still the image's placeholder"
mountpoint -q "$W/target/proc" && bad chroot_mounts_released "/proc is still mounted" || ok chroot_mounts_released
# the live system's own /dev, /proc and /sys were not unmounted by the clean-up
mountpoint -q /proc && mountpoint -q /dev && ok live_mounts_intact || bad live_mounts_intact "no"

# no password text anywhere in the target or in any log
hits="$(grep -rlF -e "$PW1" -e "$PW2" --exclude-dir=proc --exclude-dir=sys --exclude-dir=dev "$W/target" 2>/dev/null | wc -l)"
eq no_password_text_in_target "0" "$hits"
hits="$(grep -rlF -e "$PW1" -e "$PW2" "$W/esp" "$W/argv.log" "$W/run1.out" "$W/run2.out" "$W/spy.log" 2>/dev/null | wc -l)"
eq no_password_text_in_logs_journal_or_esp "0" "$hits"
umount -R "$W/target" 2>/dev/null
it_cleanup_one "$W"
rm -rf "$IT_WORK/copy"
it_done t_configure

#!/usr/bin/env bash
# Task 28: the bootloader stage and pikko-bootctl, with the real programs (grub-install,
# efibootmgr on OVMF's variable store, GRUB, a stub Windows loader), image files only:
#   os/docker/os-run.sh --privileged --both os/docker/install-tests/t_boot.sh
#   windows_boot_manager_never_removed, restart_into_windows_sets_bootnext_once,
#   menu_lists_pikko_windows_recovery, bootctl_rejects_unknown_subcommands
# build phase (build role): the unit tests, a small Windows-like disk with our two partitions,
#   the real grub-install and menu on it, the ESP before/after, a test initramfs.
# run phase (run role, QEMU TCG, UEFI, one persistent OVMF variable store):
#   boot 1  -kernel/-initrd as the "live system": makes a Windows entry and another entry in
#           the firmware, runs the firmware step of the stage, shows `efibootmgr -v` before
#           and after (only additions allowed), runs the step twice (one entry), verify-boot;
#   boot 2  from the disk: the firmware starts our shim, GRUB shows our menu and starts the
#           test system; pikko-bootctl status / restart-into-windows --no-reboot; restart;
#   boot 3  the firmware honours BootNext: the stub Windows loader prints WINDOWS STUB BOOTED;
#   boot 4  from the disk again: BootNext is gone (once only), status says next=none.
# The guest is a tiny initramfs (busybox, efibootmgr, the harness, pikko-bootctl): the kernel
# has virtio-blk and efivarfs built in, so no module files are needed.
set -uo pipefail
PHASE="${1:?phase: build or run (use os-run.sh --both)}"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OSDIR="$(cd "$HERE/../.." && pwd)"
WORK="${BOOT_WORK:-/work/boot-tests}"
FAILS=0
ok() { echo "$1: ok${2:+ ($2)}"; }
bad() { echo "FAIL $1: $2"; FAILS=$((FAILS + 1)); }
log() { echo "[t_boot $(date +%H:%M:%S)] $*"; }

KVER=7.0.0-99-pikkotest # a name find_kernel can sort; the file is the rig's known kernel
GUEST_CMD="console=ttyS0,115200"

phase_build() {
  [ "${OS_ROLE:-}" = build ] || { echo "FAIL: run through os/docker/os-run.sh --privileged --both (build role first)" >&2; exit 1; }
  IT_WORK=/src/os/target/install-tests/boot
  IMG="$IT_WORK/disk.img"
  T="$IT_WORK/target"
  LOOP=""
  HARN=/src/os/target/debug/install-boot-harness
  BCTL=/src/os/target/debug/pikko-bootctl
  cleanup() {
    umount -R "$T" 2>/dev/null || umount -R -l "$T" 2>/dev/null || true
    [ -z "$LOOP" ] || losetup -d "$LOOP" 2>/dev/null || true
  }
  trap cleanup EXIT
  rm -rf "$IT_WORK" "$WORK"
  mkdir -p "$IT_WORK" "$T" "$WORK"

  log "unit tests and binaries"
  cd /src/os || exit 1
  if cargo test -p pikko-install --test boot -p pikko-bootctl >"$IT_WORK/unit.log" 2>&1; then
    grep -E "test result" "$IT_WORK/unit.log"
    ok unit_tests
  else
    tail -30 "$IT_WORK/unit.log"
    bad unit_tests "cargo test failed"
  fi
  cargo build -p pikko-install --features fault-injection --bin install-boot-harness 2>&1 | tail -2
  cargo build -p pikko-bootctl 2>&1 | tail -2
  [ -x "$HARN" ] && [ -x "$BCTL" ] || { echo "BOOT TESTS RED: the harness or pikko-bootctl is missing"; exit 1; }

  # ---- bootctl_rejects_unknown_subcommands, with the real binary and a spy efibootmgr
  mkdir -p "$IT_WORK/spy"
  printf '#!/bin/sh\necho "$@" >>%s/spy.log\nexit 0\n' "$IT_WORK" >"$IT_WORK/spy/efibootmgr"
  cp "$IT_WORK/spy/efibootmgr" "$IT_WORK/spy/grub-reboot"
  cp "$IT_WORK/spy/efibootmgr" "$IT_WORK/spy/systemctl"
  chmod +x "$IT_WORK"/spy/*
  : >"$IT_WORK/spy.log"
  local bad_args rc all_rejected=1
  for bad_args in "" "frobnicate" "restart-into-windows --now" "restart-into-windows 0001" "status --bootnext" "--help" "efibootmgr -B"; do
    # shellcheck disable=SC2086
    PATH="$IT_WORK/spy:$PATH" "$BCTL" $bad_args >/dev/null 2>&1
    rc=$?
    [ "$rc" = 2 ] || { all_rejected=0; bad bootctl_rejects_unknown_subcommands "'$bad_args' gave exit $rc"; }
  done
  if [ -s "$IT_WORK/spy.log" ]; then
    all_rejected=0
    bad bootctl_rejects_unknown_subcommands "a program was started for a bad subcommand"
  fi
  [ "$all_rejected" = 1 ] && ok bootctl_rejects_unknown_subcommands

  # ---- the disk: Windows-like (ESP, C:, 400 MiB free, Recovery) plus our boot and root
  log "disk image"
  bash "$OSDIR/docker/make-windows-like-disk.sh" --free-mb 400 "$IMG" >/dev/null || { echo "BOOT TESTS RED: no image"; exit 1; }
  printf 'start=616448, size=327680, type=0FC63DAF-8483-4772-8E79-3D69D8478F99, name="pikko-boot"\nstart=944128, size=491520, type=0FC63DAF-8483-4772-8E79-3D69D8478F99, name="pikko-root"\n' |
    sfdisk --quiet --append "$IMG" || { echo "BOOT TESTS RED: could not add partitions"; exit 1; }
  [ -e /dev/loop-control ] || mknod -m660 /dev/loop-control c 10 237 2>/dev/null || true
  local i
  for i in $(seq 0 31); do [ -e "/dev/loop$i" ] || mknod -m660 "/dev/loop$i" b 7 "$i" 2>/dev/null || true; done
  LOOP="$(losetup -f --show -P "$IMG")" || { echo "BOOT TESTS RED: no loop device"; exit 1; }
  case "$LOOP" in /dev/loop*) ;; *) echo "BOOT TESTS RED: not a loop device"; exit 1 ;; esac
  sleep 1
  bash "$HERE/mknod-parts.sh" "$LOOP"
  mkfs.ext4 -q -F -L pikko-boot "${LOOP}p4"
  mkfs.btrfs -q -f -L pikko-root "${LOOP}p5"
  mkdir -p "$IT_WORK/top"
  mount "${LOOP}p5" "$IT_WORK/top" && btrfs subvolume create "$IT_WORK/top/@" >/dev/null && umount "$IT_WORK/top"
  mount -o subvol=@ "${LOOP}p5" "$T" || { echo "BOOT TESTS RED: root not mounted"; exit 1; }
  mkdir -p "$T/boot" && mount "${LOOP}p4" "$T/boot"
  mkdir -p "$T/boot/efi" && mount "${LOOP}p1" "$T/boot/efi"
  local esp="$T/boot/efi"
  esp_hash() { (cd "$esp" && find EFI/Microsoft -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum | cut -d' ' -f1); }
  esp_list() { (cd "$esp" && find . -type f | sort); }
  # a fallback loader somebody else already put there: must come out unchanged
  mkdir -p "$esp/EFI/BOOT"
  printf 'some other loader that was already on the ESP' >"$esp/EFI/BOOT/BOOTX64.EFI"
  local win_before list_before
  win_before="$(esp_hash)"
  list_before="$(esp_list)"
  [ -e "$esp/EFI/Microsoft/Boot/bootmgfw.efi" ] || { bad setup "no Windows loader on the ESP"; }

  # ---- unit 1 of the stage: the real grub-install
  log "grub-install (the stage's files unit)"
  : >"$IT_WORK/argv.log"
  local out
  out="$("$HARN" files --target "$T" --argv-log "$IT_WORK/argv.log" 2>&1)"; rc=$?
  echo "$out" | tail -3
  [ "$rc" = 0 ] && ok grub_install_runs || bad grub_install_runs "rc=$rc"
  for f in shimx64.efi grubx64.efi; do
    [ -s "$esp/EFI/pikko/$f" ] && ok "esp_has_$f" || bad "esp_has_$f" "missing under /EFI/pikko"
  done
  [ "$(sha256sum <"$esp/EFI/pikko/shimx64.efi" | cut -c1-64)" = "$(sha256sum </usr/lib/shim/shimx64.efi.signed | cut -c1-64)" ] \
    && ok shim_is_the_signed_one || bad shim_is_the_signed_one "not shimx64.efi.signed"
  [ "$(cat "$esp/EFI/BOOT/BOOTX64.EFI")" = "some other loader that was already on the ESP" ] \
    && ok existing_fallback_loader_untouched || bad existing_fallback_loader_untouched "grub-install changed /EFI/BOOT/BOOTX64.EFI"
  grep -q "efibootmgr" "$IT_WORK/argv.log" && bad grub_install_leaves_firmware_alone "efibootmgr ran" || ok grub_install_leaves_firmware_alone

  # ---- the test system: the rig's kernel and a tiny initramfs, in the target's /boot
  log "test initramfs"
  local D="$IT_WORK/initrd"
  rm -rf "$D"
  mkdir -p "$D"/{bin,sbin,dev,proc,sys,tmp,esp,lib,usr/lib}
  cp /opt/pikko-test/busybox "$D/bin/busybox"
  "$D/bin/busybox" --list | while read -r a; do [ "$a" = busybox ] || ln -sf busybox "$D/bin/$a" 2>/dev/null || true; done
  cp /usr/bin/efibootmgr "$D/sbin/efibootmgr"
  cp "$HARN" "$D/bin/install-boot-harness"
  cp "$BCTL" "$D/bin/pikko-bootctl"
  strip "$D/bin/install-boot-harness" "$D/bin/pikko-bootctl" 2>/dev/null || true
  local bin lib
  for bin in "$D/sbin/efibootmgr" "$D/bin/install-boot-harness" "$D/bin/pikko-bootctl"; do
    ldd "$bin" | awk '/=> \//{print $3} /^[[:space:]]*\/lib/{print $1}' | while read -r lib; do
      mkdir -p "$D$(dirname "$lib")"
      cp -L "$lib" "$D$lib"
    done
  done
  # the Windows folder as the ESP has it now, for verify-boot (the guest has no vfat driver)
  mkdir -p "$D/esp/EFI"
  cp -r "$esp/EFI/Microsoft" "$D/esp/EFI/Microsoft"
  cat >"$D/init" <<'INIT'
#!/bin/busybox sh
export PATH=/bin:/sbin
mount -t devtmpfs dev /dev
mount -t proc proc /proc
mount -t sysfs sys /sys
exec >/dev/console 2>&1
mount -t efivarfs efivarfs /sys/firmware/efi/efivars || echo "PIKKO T NO EFIVARFS"
i=0; while [ ! -b /dev/vda ] && [ "$i" -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
mode="$(sed -n 's/.*pikko\.test=\([a-z]*\).*/\1/p' /proc/cmdline)"
prod="$(cat /sys/class/dmi/id/product_name 2>/dev/null)"
section() { echo "PIKKO T BEGIN $1"; }
endsec() { echo "PIKKO T END $1"; }
esp_hash() { (cd /esp && find EFI/Microsoft -type f | sort | xargs sha256sum | sha256sum | cut -c1-64); }
echo "PIKKO T GUEST mode=$mode product=$prod"
case "$mode:$prod" in
  live:*)
    # a computer that already has Windows (and another system) in its firmware list
    efibootmgr --create --disk /dev/vda --part 1 --label "Other OS" --loader '\EFI\other\other.efi' >/dev/null
    efibootmgr --create --disk /dev/vda --part 1 --label "Windows Boot Manager" --loader '\EFI\Microsoft\Boot\bootmgfw.efi' >/dev/null
    section BEFORE; efibootmgr -v; endsec BEFORE
    h1="$(esp_hash)"
    install-boot-harness firmware --esp-dev /dev/vda1 --esp-dir /esp --beside --argv-log /tmp/argv.log
    section AFTER; efibootmgr -v; endsec AFTER
    install-boot-harness firmware --esp-dev /dev/vda1 --esp-dir /esp --beside --argv-log /tmp/argv.log
    section AGAIN; efibootmgr -v; endsec AGAIN
    install-boot-harness verify-boot --esp-dir /esp --argv-log /tmp/argv.log
    [ "$h1" = "$(esp_hash)" ] && echo "PIKKO T ESP SAME" || echo "PIKKO T ESP CHANGED"
    section ARGV; cat /tmp/argv.log; endsec ARGV
    echo "PIKKO T LIVE DONE"
    poweroff -f
    ;;
  installed:PIKKOBOOT2)
    echo "PIKKO T CURRENT $(efibootmgr | sed -n 's/^BootCurrent: //p')"
    section STATUS0; pikko-bootctl status --json; endsec STATUS0
    pikko-bootctl status; echo "PIKKO T PLAIN EXIT $?"
    pikko-bootctl frobnicate >/dev/null 2>&1; echo "PIKKO T BAD EXIT $?"
    pikko-bootctl restart-into-windows --no-reboot; echo "PIKKO T RESTART EXIT $?"
    section STATUS1; pikko-bootctl status --json; endsec STATUS1
    echo "PIKKO T BOOT2 DONE"
    sync
    reboot -f
    ;;
  installed:PIKKOBOOT4)
    section STATUS2; pikko-bootctl status --json; endsec STATUS2
    echo "PIKKO T BOOT4 DONE"
    poweroff -f
    ;;
  *) echo "PIKKO T UNKNOWN MODE"; poweroff -f ;;
esac
exec sleep 3600
INIT
  chmod 755 "$D/init"
  (cd "$D" && find . | cpio -o -H newc --quiet | gzip -1) >"$IT_WORK/initrd.gz"
  cp /opt/pikko-test/vmlinuz "$T/boot/vmlinuz-$KVER"
  cp "$IT_WORK/initrd.gz" "$T/boot/initrd.img-$KVER"

  # ---- unit 2: the menu
  log "menu (the stage's menu unit)"
  out="$("$HARN" menu --target "$T" --argv-log "$IT_WORK/argv.log" --extra-cmdline "$GUEST_CMD pikko.test=installed" 2>&1)"; rc=$?
  echo "$out" | tail -3
  [ "$rc" = 0 ] && ok menu_written || bad menu_written "rc=$rc"
  local cfg="$T/boot/grub/grub.cfg"
  grub-script-check "$cfg" && ok menu_is_valid_grub_script || bad menu_is_valid_grub_script "grub-script-check failed"
  local want fails_before_menu="$FAILS"
  for want in 'menuentry "Plutos OS"' 'menuentry "Windows"' 'chainloader /EFI/Microsoft/Boot/bootmgfw.efi' 'menuentry "Plutos recovery"' 'systemd.unit=pikko-recovery.target' '--id fallback'; do
    grep -qF -- "$want" "$cfg" || bad menu_lists_pikko_windows_recovery "no '$want'"
  done
  if grep -Eq "os-prober|update-grub|grub-mkconfig" "$IT_WORK/argv.log"; then
    bad menu_lists_pikko_windows_recovery "os-prober or update-grub ran"
  elif [ "$FAILS" = "$fails_before_menu" ]; then
    ok menu_lists_pikko_windows_recovery
  fi
  [ "$(grep -c 'menuentry "' "$cfg")" = 4 ] && ok four_entries_pikko_windows_recovery_fallback || bad four_entries_pikko_windows_recovery_fallback "$(grep -c 'menuentry "' "$cfg")"
  grep -q "root=UUID=$(blkid -o value -s UUID "${LOOP}p5")" "$cfg" && ok root_by_uuid || bad root_by_uuid "wrong uuid"
  grep -q "rootflags=subvol=@" "$cfg" && ok btrfs_root_flags || bad btrfs_root_flags "no rootflags"
  grep -q "set good_root=@\|good_root=@" "$T/boot/grub/grubenv" && ok grubenv_has_good_root || bad grubenv_has_good_root "no good_root"
  # the ESP stub points at the /boot menu
  grep -q "configfile (\$boot)/grub/grub.cfg" "$esp/EFI/pikko/grub.cfg" && ok esp_stub || bad esp_stub "stub wrong"

  # ---- the ESP: Windows' files byte-identical, only additions under /EFI/pikko
  [ "$win_before" = "$(esp_hash)" ] && ok esp_windows_files_hash_equal || bad esp_windows_files_hash_equal "Windows' folder changed"
  local added removed
  removed="$(comm -23 <(printf '%s\n' "$list_before") <(esp_list))"
  added="$(comm -13 <(printf '%s\n' "$list_before") <(esp_list) | grep -Evc '^\./EFI/(pikko|BOOT)/')"
  echo "ESP additions: $(comm -13 <(printf '%s\n' "$list_before") <(esp_list) | tr '\n' ' ')"
  [ -z "$removed" ] && [ "$added" = 0 ] && ok esp_files_only_additions_under_efi_pikko_or_boot || bad esp_files_only_additions_under_efi_pikko_or_boot "removed: $removed; added elsewhere: $added"

  sync
  umount -R "$T"
  losetup -d "$LOOP"; LOOP=""
  cp --sparse=always "$IMG" "$WORK/disk.img"
  cp /opt/pikko-test/vmlinuz "$WORK/vmlinuz"
  cp "$IT_WORK/initrd.gz" "$WORK/initrd.gz"
  rm -rf "$IT_WORK"
  trap - EXIT
  if [ "$FAILS" = 0 ]; then echo "BOOT TESTS (build phase) OK"; else echo "BOOT TESTS RED (build phase): $FAILS failed"; exit 1; fi
}

# The lines of a serial log between two markers, without carriage returns.
section() { # LOG NAME
  tr -d '\r' <"$1" | sed -n "/PIKKO T BEGIN $2\$/,/PIKKO T END $2\$/p" | sed '1d;$d'
}

phase_run() {
  [ "${OS_ROLE:-}" = run ] || { echo "FAIL: run phase needs the run role" >&2; exit 1; }
  # shellcheck source=/dev/null
  . "$OSDIR/docker/qemu.sh"
  for f in disk.img vmlinuz initrd.gz; do [ -s "$WORK/$f" ] || { echo "FAIL: run the build phase first ($f)" >&2; exit 1; }; done
  export QEMU_OUT="$WORK/qemu"
  rm -rf "$QEMU_OUT"
  mkdir -p "$QEMU_OUT"
  local S="$QEMU_OUT/serial-boot.log" N=boot

  # ---- boot 1: the live system
  log "boot 1: firmware step as the live system"
  qemu_start --name $N --uefi --disk "$WORK/disk.img" --kernel "$WORK/vmlinuz" --initrd "$WORK/initrd.gz" \
    --append "console=ttyS0,115200 panic=-1 pikko.test=live" --mem 1024 --smbios "type=1,product=PIKKOLIVE" || exit 1
  if ! qemu_serial_wait 'PIKKO T LIVE DONE' 900; then tail -30 "$S"; qemu_hard_kill; echo "BOOT TESTS RED: boot 1 did not finish"; exit 1; fi
  qemu_stop
  cp "$S" "$QEMU_OUT/boot1.log"
  section "$QEMU_OUT/boot1.log" BEFORE >"$QEMU_OUT/before.txt"
  section "$QEMU_OUT/boot1.log" AFTER >"$QEMU_OUT/after.txt"
  section "$QEMU_OUT/boot1.log" AGAIN >"$QEMU_OUT/again.txt"
  section "$QEMU_OUT/boot1.log" ARGV >"$QEMU_OUT/argv.txt"
  local n_before n_after
  n_before="$(grep -cE '^Boot[0-9A-F]{4}' "$QEMU_OUT/before.txt")"
  [ "$n_before" -ge 3 ] && ok setup_has_windows_and_other_entries "$n_before entries before" || bad setup_has_windows_and_other_entries "only $n_before entries"
  grep -q "Windows Boot Manager" "$QEMU_OUT/before.txt" || bad setup_has_windows_and_other_entries "no Windows entry before"

  # every Boot#### line before is in after, unchanged; BootOrder keeps the old order; one new entry first
  local missing=""
  while IFS= read -r line; do
    grep -qxF -- "$line" "$QEMU_OUT/after.txt" || missing="$missing|$line"
  done < <(grep -E '^Boot[0-9A-F]{4}' "$QEMU_OUT/before.txt")
  [ -z "$missing" ] && ok every_previous_entry_still_present || bad windows_boot_manager_never_removed "gone or changed: $missing"
  n_after="$(grep -cE '^Boot[0-9A-F]{4}' "$QEMU_OUT/after.txt")"
  [ "$n_after" = $((n_before + 1)) ] && ok exactly_one_entry_added || bad windows_boot_manager_never_removed "entries $n_before -> $n_after"
  grep -E '^Boot[0-9A-F]{4}' "$QEMU_OUT/after.txt" | grep -v -xFf <(grep -E '^Boot[0-9A-F]{4}' "$QEMU_OUT/before.txt") | grep -q "Plutos OS" \
    && ok the_added_entry_is_pikko_os || bad windows_boot_manager_never_removed "the added entry is not Plutos OS"
  order() { sed -n 's/^BootOrder: //p' "$1" | tr -d ' ' | tr ',' '\n'; }
  local old_order new_first kept
  old_order="$(order "$QEMU_OUT/before.txt")"
  new_first="$(order "$QEMU_OUT/after.txt" | head -n 1)"
  kept="$(order "$QEMU_OUT/after.txt" | grep -xFf <(printf '%s\n' "$old_order"))"
  [ "$kept" = "$old_order" ] && ok old_boot_order_kept || bad windows_boot_manager_never_removed "BootOrder changed: '$old_order' -> '$(order "$QEMU_OUT/after.txt" | tr '\n' ',')'"
  grep -E "^Boot${new_first}\*? Plutos OS" "$QEMU_OUT/after.txt" >/dev/null && ok pikko_first_in_boot_order || bad pikko_first_in_boot_order "first is $new_first"
  cmp -s "$QEMU_OUT/after.txt" "$QEMU_OUT/again.txt" && ok second_run_adds_nothing || bad second_run_adds_nothing "the entries changed on the second run"
  if grep -E "^efibootmgr .*(-B|--delete-bootnum|--bootnum|-b |--active|--inactive|--bootnext)" "$QEMU_OUT/argv.txt" >/dev/null; then
    bad windows_boot_manager_never_removed "a deleting or editing efibootmgr form was started"
  else ok no_deleting_or_editing_form_started; fi
  grep -q "^verify-boot OK" "$QEMU_OUT/boot1.log" && ok verify_boot_passes || bad verify_boot_passes "verify-boot did not print OK"
  grep -q "PIKKO T ESP SAME" "$QEMU_OUT/boot1.log" && ok esp_windows_files_unchanged_by_firmware_step || bad esp_windows_files_unchanged_by_firmware_step "changed"
  grep -q "^firmware OK" "$QEMU_OUT/boot1.log" && ok firmware_step_ok || bad firmware_step_ok "the firmware step did not print OK"

  # ---- boot 2: from the disk, through our firmware entry, shim, GRUB and our menu
  log "boot 2: firmware -> shim -> GRUB -> Plutos OS entry"
  qemu_start --name $N --uefi --disk "$WORK/disk.img" --mem 1024 --smbios "type=1,product=PIKKOBOOT2" || exit 1
  if ! qemu_serial_wait 'PIKKO T BOOT2 DONE' 900; then tail -30 "$S"; qemu_hard_kill; echo "BOOT TESTS RED: boot 2 did not reach the test system through GRUB"; exit 1; fi
  ok firmware_shim_grub_menu_boots_the_pikko_entry
  sleep 3
  qemu_stop
  cp "$S" "$QEMU_OUT/boot2.log"
  local cur s0 s1
  s0="$(section "$QEMU_OUT/boot2.log" STATUS0)"
  s1="$(section "$QEMU_OUT/boot2.log" STATUS1)"
  cur="$(tr -d '\r' <"$QEMU_OUT/boot2.log" | sed -n 's/^PIKKO T CURRENT //p')"
  [ "$cur" = "$new_first" ] && ok booted_through_our_entry "BootCurrent is the Plutos OS entry" || bad booted_through_our_entry "BootCurrent $cur, ours $new_first"
  grep -q '"next":"none"' <<<"$s0" && ok status_next_none_before || bad restart_into_windows_sets_bootnext_once "status before: $s0"
  grep -q '"can_restart_into_windows":true' <<<"$s0" && ok status_can_restart || bad restart_into_windows_sets_bootnext_once "status before: $s0"
  grep -q '"next":"windows"' <<<"$s1" && ok status_next_windows_after_restart_into_windows || bad restart_into_windows_sets_bootnext_once "status after: $s1"
  grep -q "PIKKO T BAD EXIT 2" "$QEMU_OUT/boot2.log" && ok guest_bad_subcommand_exit_2 || bad bootctl_rejects_unknown_subcommands "in the guest"
  grep -q "PIKKO T RESTART EXIT 0" "$QEMU_OUT/boot2.log" || bad restart_into_windows_sets_bootnext_once "restart-into-windows failed in the guest"

  # ---- boot 3: the firmware honours BootNext: Windows (the stub) starts
  log "boot 3: BootNext -> the stub Windows loader"
  qemu_start --name $N --uefi --disk "$WORK/disk.img" --mem 1024 --smbios "type=1,product=PIKKOBOOT3" || exit 1
  if qemu_serial_wait 'WINDOWS STUB BOOTED' 600; then
    ok restart_into_windows_boots_windows_once "WINDOWS STUB BOOTED"
  else
    tail -20 "$S"; bad restart_into_windows_sets_bootnext_once "the stub Windows did not start"
  fi
  qemu_hard_kill
  cp "$S" "$QEMU_OUT/boot3.log"

  # ---- boot 4: BootNext was used up: back to GRUB and Pikko, status says none
  log "boot 4: once only"
  qemu_start --name $N --uefi --disk "$WORK/disk.img" --mem 1024 --smbios "type=1,product=PIKKOBOOT4" || exit 1
  if ! qemu_serial_wait 'PIKKO T BOOT4 DONE' 900; then tail -30 "$S"; qemu_hard_kill; echo "BOOT TESTS RED: boot 4 did not finish"; exit 1; fi
  sleep 2
  qemu_stop
  cp "$S" "$QEMU_OUT/boot4.log"
  grep -q 'WINDOWS STUB BOOTED' "$QEMU_OUT/boot4.log" && bad restart_into_windows_sets_bootnext_once "Windows started a second time"
  grep -q '"next":"none"' <<<"$(section "$QEMU_OUT/boot4.log" STATUS2)" && ok bootnext_cleared_after_one_boot || bad restart_into_windows_sets_bootnext_once "next is not none after one boot"

  if [ "$FAILS" = 0 ]; then echo "BOOT TESTS OK"; else echo "BOOT TESTS RED: $FAILS failed"; exit 1; fi
}

case "$PHASE" in
  build) phase_build ;;
  run) phase_run ;;
  *) echo "usage: t_boot.sh build|run (use os-run.sh --privileged --both)" >&2; exit 2 ;;
esac

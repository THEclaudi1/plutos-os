#!/usr/bin/env bash
# Self-test of the OS rig, in two phases that share /work:
#   os/docker/os-run.sh --both os/docker/selftest.sh
# build (linux/amd64 role): arch and signed-boot packages, makes a test initramfs.
# run (native role): boots the known amd64 kernel under QEMU TCG and checks the helpers.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
WORK="${OS_WORK_DIR:-/work}"
PHASE="${1:-}"
now() { date +%s; }

phase_build() {
  local t0 t1 d2 before
  t0="$(now)"
  [ "$(dpkg --print-architecture)" = amd64 ] || { echo "FAIL: build role is not amd64" >&2; exit 1; }
  dpkg -s shim-signed grub-efi-amd64-signed >/dev/null
  [ -s /opt/pikko-test/busybox ] || { echo "FAIL: no /opt/pikko-test/busybox" >&2; exit 1; }

  local d
  d="$(mktemp -d)"
  mkdir -p "$d"/{bin,dev,proc,sys}
  cp /opt/pikko-test/busybox "$d/bin/busybox"
  cat >"$d/init" <<'INIT'
#!/bin/busybox sh
/bin/busybox mount -t devtmpfs dev /dev
/bin/busybox mount -t proc proc /proc
/bin/busybox echo "QEMU SELFTEST OK" >/dev/console
exec /bin/busybox sleep 3600
INIT
  chmod 755 "$d/init"
  (cd "$d" && find . | cpio -o -H newc --quiet | gzip -1) >"$WORK/selftest-initrd.gz"
  rm -rf "$d"
  [ -s "$WORK/selftest-initrd.gz" ]
  t1="$(now)"
  echo "build_phase_core_seconds=$((t1 - t0))" >"$WORK/selftest-timing.txt"

  # Windows-like disk: layout, stub bootloader, and the known hashes inside C:.
  "$HERE/make-windows-like-disk.sh" "$WORK/windows-like.img"
  local img="$WORK/windows-like.img" parts
  parts="$(sfdisk -d "$img" | grep -c ': start=')"
  [ "$parts" = 3 ] || { echo "FAIL: expected 3 partitions, got $parts" >&2; exit 1; }
  mdir -i "$img@@1M" ::/EFI/Microsoft/Boot | grep -qi bootmgfw \
    || { echo "FAIL: no bootmgfw.efi on the ESP" >&2; exit 1; }
  local cimg
  d2="$(mktemp -d)"
  cimg="$d2/c.img"
  dd if="$img" of="$cimg" bs=512 skip=206848 count=409600 status=none
  while read -r sum name; do
    [ "$(ntfscat -f "$cimg" "$name" 2>/dev/null | sha256sum | cut -d' ' -f1)" = "$sum" ] \
      || { echo "FAIL: $name in C: does not match its sha256" >&2; exit 1; }
  done <"$img.sha256"
  ntfsinfo -m "$cimg" >/dev/null
  dd if="$img" of="$d2/r.img" bs=512 skip=616448 count=204800 status=none
  file -s "$d2/r.img" | grep -q NTFS || { echo "FAIL: recovery is not NTFS" >&2; exit 1; }
  rm -rf "$d2"

  # Stub debs: built, installable, and the boot-theme test double is reversible.
  rm -rf "$WORK/stubs"
  "$HERE/stubs/build-stubs.sh" "$WORK/stubs" >/dev/null
  for p in pikko-greeter pikko-branding pikko-apps pikko-desktop pikko-labwc; do
    ls "$WORK"/stubs/${p}_*.deb >/dev/null
    if dpkg-deb -I "$WORK"/stubs/${p}_*.deb | grep -qE 'postinst|preinst|prerm|postrm'; then
      echo "FAIL: $p has maintainer scripts" >&2
      exit 1
    fi
  done
  dpkg -i "$WORK"/stubs/pikko-*.deb >/dev/null
  [ "$(pikko-boot-theme status)" = disabled ]
  before="$(find /etc/default /usr/share/plymouth -type f -o -type l 2>/dev/null | sort | xargs -r ls -ld | sha256sum)"
  pikko-boot-theme --dry-run enable >/dev/null
  [ "$(find /etc/default /usr/share/plymouth -type f -o -type l 2>/dev/null | sort | xargs -r ls -ld | sha256sum)" = "$before" ] \
    || { echo "FAIL: dry run changed files" >&2; exit 1; }
  pikko-boot-theme enable >/dev/null
  pikko-boot-theme enable >/dev/null
  [ "$(pikko-boot-theme status)" = enabled ]
  update-alternatives --query default.plymouth | grep -q 'Value: /usr/share/plymouth/themes/pikko/pikko.plymouth'
  grep -q '^GRUB_THEME=/usr/share/grub/themes/pikko/theme.txt' /etc/default/grub.d/90-pikko.cfg
  pikko-boot-theme disable >/dev/null
  [ "$(pikko-boot-theme status)" = disabled ]
  [ ! -e /etc/default/grub.d/90-pikko.cfg ]
  if update-alternatives --query default.plymouth 2>/dev/null | grep -q pikko; then
    echo "FAIL: disable left the pikko alternative" >&2
    exit 1
  fi
  [ "$(XDG_CURRENT_DESKTOP=Pikko:wlroots /usr/libexec/pikko/pikko-not-in-pikko; echo $?)" = 1 ]
  /usr/libexec/pikko/pikko-not-in-pikko
  echo "build_phase_seconds=$(($(now) - t0))" >>"$WORK/selftest-timing.txt"
  echo "selftest build phase ok"
}

phase_run() {
  # shellcheck source=/dev/null
  . "$HERE/qemu.sh"
  local t0 t1 t2 t3
  t0="$(now)"
  file /opt/pikko-test/vmlinuz | grep -q 'x86 boot executable' \
    || { echo "FAIL: vmlinuz is not an x86 boot executable" >&2; exit 1; }
  [ -s "$WORK/selftest-initrd.gz" ] || { echo "FAIL: run the build phase first" >&2; exit 1; }
  ls /usr/share/OVMF/
  [ -s "$OVMF_CODE" ] || { echo "FAIL: missing $OVMF_CODE" >&2; exit 1; }
  [ -s "$OVMF_VARS_SB" ] || { echo "FAIL: missing $OVMF_VARS_SB" >&2; exit 1; }

  export QEMU_OUT="$WORK/selftest-qemu"
  rm -rf "$QEMU_OUT"
  mkdir -p "$QEMU_OUT"
  qemu_start --name selftest --kernel /opt/pikko-test/vmlinuz \
    --initrd "$WORK/selftest-initrd.gz" --append 'console=ttyS0 panic=-1' --mem 512
  qemu_serial_wait 'QEMU SELFTEST OK' 120
  t1="$(now)"

  local png="$QEMU_OUT/selftest.png"
  qemu_screenshot "$png"
  [ -s "$png" ] || { echo "FAIL: empty screenshot" >&2; exit 1; }
  file "$png" | grep -q 'PNG image' || { echo "FAIL: screenshot is not a PNG" >&2; exit 1; }

  t2="$(now)"
  local ms0 ms1
  ms0="$(date +%s%N)"
  qemu_hard_kill
  ms1="$(date +%s%N)"
  [ $(((ms1 - ms0) / 1000000)) -le 2000 ] || { echo "FAIL: hard kill took over 2 s" >&2; exit 1; }
  t3="$(now)"
  {
    echo "run_boot_to_serial_ok_seconds=$((t1 - t0))"
    echo "run_screenshot_seconds=$((t2 - t1))"
    echo "run_hard_kill_seconds=$((t3 - t2))"
  } >>"$WORK/selftest-timing.txt"

  # The stub Windows bootloader boots under UEFI (copied to the fallback path on a scratch copy).
  local scratch="$WORK/windows-like-boot.img"
  cp --sparse=always "$WORK/windows-like.img" "$scratch"
  mmd -i "$scratch@@1M" ::/EFI/BOOT
  mcopy -i "$scratch@@1M" -o ::/EFI/Microsoft/Boot/bootmgfw.efi ::/EFI/BOOT/BOOTX64.EFI
  QEMU_OUT="$WORK/selftest-qemu"
  qemu_start --name winstub --disk "$scratch" --uefi --mem 512
  qemu_serial_wait 'WINDOWS STUB BOOTED' 180
  qemu_stop
  rm -f "$scratch"
  echo "run_winstub_seconds=$(($(now) - t3))" >>"$WORK/selftest-timing.txt"
  echo "OS RIG SELFTEST OK"
}

case "$PHASE" in
  build) phase_build ;;
  run) phase_run ;;
  *) echo "usage: selftest.sh build|run (use os-run.sh --both)" >&2; exit 2 ;;
esac

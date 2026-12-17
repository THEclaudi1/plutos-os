#!/usr/bin/env bash
# Spike A build (plan Task 3): amd64 rootfs -> squashfs -> hybrid ISO that boots under UEFI with
# Secure Boot, UEFI without it, and legacy BIOS. Runs in the BUILD role only (linux/amd64, native
# amd64 packages, no qemu-user, no binfmt), under --privileged (mmdebstrap --mode=root needs
# chroot and mounts):
#   os/docker/os-run.sh --privileged --role build bash os/spikes/a-casper/build.sh build
# (boot-test.sh runs it for you.) Image files only; never a real disk.
#
# Stages (each is skipped when its marker exists; FORCE=1 redoes all; STAGES="rootfs iso" picks):
#   rootfs  mmdebstrap of the spike package set, then the spike units
#   checks  snapd absence, kernel meta-packages, casper user, installed sizes
#   squash  compressor / block-size table, picks the smallest, writes filesystem.squashfs
#   iso     GRUB (signed UEFI chain + BIOS), xorriso hybrid image
#   trim    TRIM_SAVINGS measurements on a copy of the rootfs (not part of the ISO)
# Results go to $WORK/build-results.txt as KEY=value lines, consumed by RESULT.md.
set -euo pipefail

[ "${OS_ROLE:-}" = build ] || { echo "FAIL: run through os/docker/os-run.sh (build role)" >&2; exit 1; }
[ "$(dpkg --print-architecture)" = amd64 ] || { echo "FAIL: build role is not amd64" >&2; exit 1; }

WORK="${A_WORK:-/work/a-casper}"
ROOT="${A_ROOT:-/src/os/target/a-casper/rootfs}" # on the per-role docker volume, not the host mount
MIRROR="${A_MIRROR:-http://archive.ubuntu.com/ubuntu}"
SUITE="${A_SUITE:-resolute}"
ISO="$WORK/pikko-spike.iso"
ISODIR="$WORK/iso"
RES="$WORK/build-results.txt"
MARK="$WORK/.stage"
SPIKE_SET="ubuntu-minimal casper linux-generic shim-signed grub-efi-amd64-signed grub-pc-bin systemd-oomd systemd-zram-generator"
TEST_ONLY="mokutil" # only so the unit can print `mokutil --sb-state`; not part of the product set
CMDLINE_PROD="boot=casper quiet splash panic=10"
CMDLINE_TEST="$CMDLINE_PROD console=tty0 console=ttyS0,115200"
now() { date +%s; }
log() { echo "[a-casper $(date +%H:%M:%S)] $*" >&2; }
die() { echo "FAIL: $*" >&2; exit 1; }
res() { echo "$*" >>"$RES"; }

# mmdebstrap hands apt a "cat >&16" hook; the rig's /bin/sh is dash, which rejects fd 16
# ("Bad fd number"). Inside this throwaway container only, make /bin/sh bash. (RESULT.md notes it.)
[ "$(readlink -f /bin/sh)" != /usr/bin/bash ] && ln -sf /usr/bin/bash /bin/sh

# On an Apple-silicon Docker host the amd64 role runs under emulation where GNU tar 1.35 cannot
# create a nested directory ("x/y: Cannot mkdir: Function not implemented"). mmdebstrap's extract step
# is always `tar -C ROOT --keep-directory-symlink --extract --file -`; when tar fails a self-test, a
# container-only shim does exactly that with python's tarfile. Native amd64 hosts never use it.
tar_shim() {
  local d
  d="$(mktemp -d)"
  local rc=0
  { mkdir -p "$d/x/y" && tar -cf "$d/x.tar" -C "$d" x && mkdir "$d/z" && tar -C "$d/z" -xf "$d/x.tar"; } 2>/dev/null || rc=$?
  rm -rf "$d"
  [ "$rc" = 0 ] && return 0
  cat >/usr/local/bin/tar <<'PY'
#!/usr/bin/python3
import os, sys, tarfile
a = sys.argv[1:]
if len(a) == 6 and a[0] == "-C" and a[2:] == ["--keep-directory-symlink", "--extract", "--file", "-"]:
    root = a[1]
    with tarfile.open(fileobj=sys.stdin.buffer, mode="r|") as tf:
        for m in tf:
            p = os.path.join(root, m.name)
            if m.isdir() and os.path.islink(p) and os.path.isdir(p):
                continue  # --keep-directory-symlink
            tf.extract(m, root, numeric_owner=True, filter="fully_trusted")
    sys.exit(0)
os.execv("/usr/bin/tar", ["tar"] + a)
PY
  chmod 755 /usr/local/bin/tar
  echo "tar_shim=installed" >&2
}
tar_shim

mkdir -p "$WORK" "$(dirname "$ROOT")"
[ "${FORCE:-0}" = 1 ] && rm -rf "$MARK"
mkdir -p "$MARK"
want() { case " ${STAGES:-rootfs checks squash iso trim} " in *" $1 "*) [ ! -e "$MARK/$1" ] ;; *) return 1 ;; esac; }

stage_rootfs() {
  local t0 inc
  t0="$(now)"
  rm -rf "$ROOT"
  inc="${SPIKE_SET// /,},${TEST_ONLY// /,}"
  # THE invocation (RESULT.md BUILD_TOOL): native amd64, no --arch emulation layer.
  log "mmdebstrap $SUITE"
  mmdebstrap --mode=root --variant=minbase --arch=amd64 --components=main,universe \
    --include="$inc" "$SUITE" "$ROOT" "$MIRROR"
  customize
  res "BUILD_SECONDS_rootfs=$(($(now) - t0))"
}

customize() {
  install -d "$ROOT/usr/local/bin" "$ROOT/etc/systemd/system/multi-user.target.wants"
  cat >"$ROOT/usr/local/bin/pikko-live-ready" <<'U'
#!/bin/sh
# Spike unit body: prints to the serial console (the last console= is /dev/console).
{
  echo "PIKKO CMDLINE: $(cat /proc/cmdline)"
  echo "PIKKO EFI: $([ -d /sys/firmware/efi ] && echo yes || echo no)"
  echo "PIKKO SB: $(mokutil --sb-state 2>&1 | tr '\n' ' ')"
  echo "PIKKO ROOT: $(findmnt -no SOURCE,FSTYPE / | tr '\n' ' ')"
  echo "PIKKO LOOP: $(losetup -a | tr '\n' ' ')"
  echo "PIKKO USER: $(getent passwd 1000)"
  echo "PIKKO SYSTEMD: $(systemctl is-system-running 2>&1)"
  echo "PIKKO LIVE READY"
} >/dev/console 2>&1
U
  cat >"$ROOT/usr/local/bin/pikko-heartbeat" <<'U'
#!/bin/sh
# Every 3 s: drop caches and read one file of the live image, so a missing boot medium shows.
files="$(find /usr/lib /usr/bin -type f -size +64k 2>/dev/null | head -n 400)"
total="$(echo "$files" | wc -l)"
n=0
while :; do
  n=$((n + 1))
  sync 2>/dev/null
  echo 3 >/proc/sys/vm/drop_caches 2>/dev/null
  f="$(echo "$files" | sed -n "$((n % total + 1))p")"
  if timeout 20 cat "$f" >/dev/null 2>&1; then r=ok; else r=FAIL; fi
  echo "PIKKO HB $n $r" >/dev/console 2>&1
  sleep 3
done
U
  chmod 755 "$ROOT/usr/local/bin/pikko-live-ready" "$ROOT/usr/local/bin/pikko-heartbeat"
  cat >"$ROOT/etc/systemd/system/pikko-live-ready.service" <<'U'
[Unit]
Description=Pikko spike: print PIKKO LIVE READY on the serial console
After=systemd-user-sessions.service
[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/usr/local/bin/pikko-live-ready
ExecStartPost=/usr/bin/systemctl --no-block start pikko-heartbeat.service
[Install]
WantedBy=multi-user.target
U
  cat >"$ROOT/etc/systemd/system/pikko-heartbeat.service" <<'U'
[Unit]
Description=Pikko spike: heartbeat that reads the live image
[Service]
ExecStart=/usr/local/bin/pikko-heartbeat
U
  ln -sf /etc/systemd/system/pikko-live-ready.service "$ROOT/etc/systemd/system/multi-user.target.wants/pikko-live-ready.service"
  : >"$ROOT/etc/machine-id"
  : >"$ROOT/etc/fstab"
  chroot "$ROOT" apt-get -qq clean
}

stage_checks() {
  : >"$WORK/checks.txt"
  {
    echo "== dpkg -s snapd =="
    chroot "$ROOT" dpkg -s snapd 2>&1 | head -n 2 || true
    echo "== apt-get -s install <spike set>: lines mentioning snapd (expect none) =="
    chroot "$ROOT" apt-get -s install $SPIKE_SET 2>&1 | grep -ci snapd || true
    echo "== apt-get -s install snapd: what it would add =="
    chroot "$ROOT" apt-get -s install snapd 2>&1 | grep -E '^(Inst|The following NEW)' | head -n 6 || true
    echo "== apt-cache policy kernels (resolute) =="
    chroot "$ROOT" apt-cache policy linux-generic linux-generic-hwe-26.04 linux-image-generic linux-image-generic-hwe-26.04 2>&1
    echo "== installed kernel packages =="
    chroot "$ROOT" dpkg-query -W -f '${Package} ${Version}\n' 'linux-image-*' 'linux-generic*' 2>&1
    echo "== casper.conf =="
    cat "$ROOT/etc/casper.conf" 2>&1
    echo "== is fwupd in the spike set =="
    chroot "$ROOT" dpkg-query -W fwupd 2>&1 || true
    echo "== shim / grub signed files =="
    ls -l "$ROOT"/usr/lib/shim/ "$ROOT"/usr/lib/grub/x86_64-efi-signed/ 2>&1
    echo "== /boot =="
    ls -l "$ROOT/boot"
  } >>"$WORK/checks.txt" 2>&1
  local sn
  sn="$(chroot "$ROOT" dpkg-query -W -f '${Status}' snapd 2>/dev/null || true)"
  case "$sn" in *"install ok installed"*) die "snapd is installed in the spike rootfs" ;; esac
  [ "$(chroot "$ROOT" apt-get -s install $SPIKE_SET 2>&1 | grep -ci snapd || true)" = 0 ] || die "installing the set would pull snapd"
  res "SNAPD_ABSENT=yes (dpkg -s snapd: not installed; apt-get -s install of the set mentions snapd 0 times)"
  res "ROOTFS_BYTES=$(du -sxb --exclude=boot "$ROOT" | cut -f1)"
}

# mksquashfs of the rootfs to $1 with the remaining args; prints bytes.
squash_to() {
  local out="$1"
  shift
  rm -f "$out"
  mksquashfs "$ROOT" "$out" -noappend -quiet -no-progress "$@" -e boot/vmlinuz\* boot/initrd\* >/dev/null
  stat -c %s "$out"
}

stage_squash() {
  local t0 best="" bestsz=999999999999 sz name tmp="$WORK/sq.tmp" t1
  local -a CANDS=(
    "xz-1M|-comp xz -b 1M"
    "xz-256K|-comp xz -b 256K"
    "zstd19-1M|-comp zstd -Xcompression-level 19 -b 1M"
    "zstd19-256K|-comp zstd -Xcompression-level 19 -b 256K"
    "zstd3-128K|-comp zstd -Xcompression-level 3 -b 128K"
  )
  : >"$WORK/squash-table.txt"
  for c in "${CANDS[@]}"; do
    name="${c%%|*}"
    t1="$(now)"
    # shellcheck disable=SC2086
    sz="$(squash_to "$tmp" ${c#*|})"
    echo "$name bytes=$sz seconds=$(($(now) - t1))" | tee -a "$WORK/squash-table.txt" >&2
    if [ "$sz" -lt "$bestsz" ]; then
      bestsz="$sz"
      best="$name"
      mv "$tmp" "$WORK/best.squashfs"
    fi
    rm -f "$tmp"
  done
  t0="$(now)"
  mkdir -p "$ISODIR/casper"
  mv "$WORK/best.squashfs" "$WORK/filesystem.squashfs"
  res "SQUASHFS_CHOSEN=$best bytes=$bestsz"
  sed 's/^/SQUASHFS_TABLE: /' "$WORK/squash-table.txt" >>"$RES"
  echo "$best" >"$WORK/squash-chosen"
}

stage_iso() {
  local t0 sh gr
  t0="$(now)"
  [ -s "$WORK/filesystem.squashfs" ] || die "no squashfs (run the squash stage)"
  rm -rf "$ISODIR" "$WORK/efi.img"
  mkdir -p "$ISODIR"/{casper,.disk,boot/grub/i386-pc}
  cp -L "$ROOT/boot/vmlinuz" "$ISODIR/casper/vmlinuz"
  cp -L "$ROOT/boot/initrd.img" "$ISODIR/casper/initrd"
  cp "$ISODIR/casper/vmlinuz" "$WORK/vmlinuz"
  cp "$ISODIR/casper/initrd" "$WORK/initrd"
  cp "$WORK/filesystem.squashfs" "$ISODIR/casper/filesystem.squashfs"
  du -sxb --exclude=boot "$ROOT" | cut -f1 >"$ISODIR/casper/filesystem.size"
  chroot "$ROOT" dpkg-query -W >"$ISODIR/casper/filesystem.manifest"
  echo "Pikko OS spike A (casper)" >"$ISODIR/.disk/info"

  cat >"$ISODIR/boot/grub/grub.cfg" <<G
set timeout=1
set default=0
search --no-floppy --set=root --file /.disk/info
menuentry "Pikko OS live (serial console for the spike test)" {
  linux /casper/vmlinuz $CMDLINE_TEST ---
  initrd /casper/initrd
}
menuentry "Pikko OS live (production command line)" {
  linux /casper/vmlinuz $CMDLINE_PROD ---
  initrd /casper/initrd
}
G
  # Small stub for the EFI system partition: signed GRUB reads one of these, then the real file.
  cat >"$WORK/stub.cfg" <<'G'
search --no-floppy --set=root --file /.disk/info
set prefix=($root)/boot/grub
configfile $prefix/grub.cfg
G

  # UEFI: signed chain in an appended FAT partition (the only way OVMF finds a USB-stick ISO).
  sh="$(ls "$ROOT"/usr/lib/shim/shimx64.efi.signed* | head -n 1)"
  gr="$ROOT/usr/lib/grub/x86_64-efi-signed/grubx64.efi.signed"
  [ -s "$sh" ] && [ -s "$gr" ] || die "signed shim or grub not found"
  truncate -s 16M "$WORK/efi.img"
  mkfs.vfat -n PIKKOEFI "$WORK/efi.img" >/dev/null
  mmd -i "$WORK/efi.img" ::/EFI ::/EFI/boot ::/EFI/ubuntu ::/boot ::/boot/grub
  mcopy -i "$WORK/efi.img" "$sh" ::/EFI/boot/bootx64.efi
  mcopy -i "$WORK/efi.img" "$gr" ::/EFI/boot/grubx64.efi
  mcopy -i "$WORK/efi.img" "$(ls "$ROOT"/usr/lib/shim/mmx64.efi.signed* "$ROOT"/usr/lib/shim/mmx64.efi 2>/dev/null | head -n 1)" ::/EFI/boot/mmx64.efi
  for d in EFI/boot EFI/ubuntu boot/grub; do mcopy -i "$WORK/efi.img" "$WORK/stub.cfg" "::/$d/grub.cfg"; done
  mkdir -p "$ISODIR/EFI/boot"
  cp "$WORK/stub.cfg" "$ISODIR/EFI/boot/grub.cfg"

  # BIOS: eltorito core image + hybrid MBR (from grub-pc-bin).
  grub-mkimage -O i386-pc-eltorito -d /usr/lib/grub/i386-pc -p /boot/grub \
    -o "$ISODIR/boot/grub/i386-pc/eltorito.img" \
    biosdisk iso9660 part_msdos part_gpt normal configfile linux search search_fs_file echo test
  cp /usr/lib/grub/i386-pc/*.mod /usr/lib/grub/i386-pc/*.lst "$ISODIR/boot/grub/i386-pc/"

  xorriso -as mkisofs -r -V PIKKO_SPIKE -J -joliet-long -o "$ISO" \
    --grub2-mbr /usr/lib/grub/i386-pc/boot_hybrid.img \
    -partition_offset 16 \
    -append_partition 2 0xef "$WORK/efi.img" \
    -appended_part_as_gpt \
    -c boot.catalog \
    -b boot/grub/i386-pc/eltorito.img -no-emul-boot -boot-load-size 4 -boot-info-table --grub2-boot-info \
    -eltorito-alt-boot -e --interval:appended_partition_2:all:: -no-emul-boot \
    "$ISODIR" >"$WORK/xorriso.log" 2>&1 || { tail -n 20 "$WORK/xorriso.log" >&2; die "xorriso failed"; }
  local isosz
  isosz="$(stat -c %s "$ISO")"
  res "ISO_BYTES=$isosz"
  res "BUILD_SECONDS_iso=$(($(now) - t0))"
  rm -rf "$ISODIR"
}

# TRIM_SAVINGS: size deltas on a copy of the rootfs, with the chosen compressor.
stage_trim() {
  local best opts base sz copy="${ROOT}.trim" c
  best="$(cat "$WORK/squash-chosen")"
  for c in "xz-1M|-comp xz -b 1M" "xz-256K|-comp xz -b 256K" "zstd19-1M|-comp zstd -Xcompression-level 19 -b 1M" "zstd19-256K|-comp zstd -Xcompression-level 19 -b 256K" "zstd3-128K|-comp zstd -Xcompression-level 3 -b 128K"; do
    [ "${c%%|*}" = "$best" ] && opts="${c#*|}"
  done
  # shellcheck disable=SC2086
  base="$(squash_to "$WORK/t.sq" $opts)"
  res "TRIM_BASE=$best bytes=$base"
  # shellcheck disable=SC2086
  sz="$(squash_to "$WORK/t.sq" $opts -wildcards -e usr/share/doc usr/share/man usr/share/info)"
  res "TRIM_docs_man_info_bytes_saved=$((base - sz))"
  # shellcheck disable=SC2086
  sz="$(squash_to "$WORK/t.sq" $opts -wildcards -e usr/share/doc usr/share/man usr/share/info 'usr/share/locale/[a-df-z]*' 'usr/share/locale/e[a-mo-z]*' )"
  res "TRIM_locales_too_bytes_saved_vs_base=$((base - sz)) (every locale except en* and none kept for the installer list; upper bound)"
  rm -f "$WORK/t.sq"
  # Kernel: generic vs HWE, and fwupd, on copies. mmdebstrap leaves no apt lists, so update first.
  rm -rf "$copy"
  cp -a "$ROOT" "$copy"
  mount_chroot "$copy"
  cp /etc/resolv.conf "$copy/etc/resolv.conf"
  chroot "$copy" apt-get -qq update >"$WORK/trim-update.log" 2>&1 || res "TRIM_apt_update=failed ($(tail -n 1 "$WORK/trim-update.log"))"
  {
    echo "== apt-cache policy (resolute, after apt-get update) =="
    chroot "$copy" apt-cache policy linux-generic linux-generic-hwe-26.04 linux-image-generic-hwe-26.04 fwupd 2>&1
    echo "== apt-cache search kernel meta-packages =="
    chroot "$copy" apt-cache search --names-only '^linux-(image-)?generic' 2>&1
  } >"$WORK/kernel-policy.txt"
  if timeout 1200 chroot "$copy" apt-get -y -qq install linux-generic-hwe-26.04 >"$WORK/trim-hwe.log" 2>&1; then
    chroot "$copy" apt-get -y -qq purge linux-generic linux-image-generic >>"$WORK/trim-hwe.log" 2>&1 || true
    chroot "$copy" apt-get -y -qq autoremove --purge >>"$WORK/trim-hwe.log" 2>&1 || true
    chroot "$copy" apt-get -y -qq clean
    umount_chroot "$copy" # measure only after /proc and /dev are gone (mksquashfs must not walk them)
    ROOT_SAVE="$ROOT"
    ROOT="$copy"
    # shellcheck disable=SC2086
    sz="$(squash_to "$WORK/t.sq" $opts)"
    ROOT="$ROOT_SAVE"
    res "TRIM_hwe_instead_of_generic_bytes_delta=$((sz - base)) (positive = HWE is bigger; generic saves this)"
    res "TRIM_hwe_kernels=$(chroot "$copy" dpkg-query -W -f '${Package} ' 'linux-image-*' 2>/dev/null)"
  else
    res "TRIM_hwe_instead_of_generic_bytes_delta=n/a (linux-generic-hwe-26.04 not installable: $(tail -n 1 "$WORK/trim-hwe.log"))"
  fi
  umount_chroot "$copy"
  rm -rf "$copy" "$WORK/t.sq"
  # fwupd: not in the spike set (ubuntu-minimal does not pull it); measure what adding it costs.
  cp -a "$ROOT" "$copy"
  mount_chroot "$copy"
  cp /etc/resolv.conf "$copy/etc/resolv.conf"
  chroot "$copy" apt-get -qq update >/dev/null 2>&1 || true
  if timeout 900 chroot "$copy" apt-get -y -qq install fwupd >"$WORK/trim-fwupd.log" 2>&1; then
    chroot "$copy" apt-get -y -qq clean
    umount_chroot "$copy"
    ROOT_SAVE="$ROOT"
    ROOT="$copy"
    # shellcheck disable=SC2086
    sz="$(squash_to "$WORK/t.sq" $opts)"
    ROOT="$ROOT_SAVE"
    res "TRIM_fwupd_bytes_saved_by_dropping=$((sz - base)) (fwupd is not in the spike set; this is what adding it costs, so what dropping it saves)"
  else
    res "TRIM_fwupd_bytes_saved_by_dropping=n/a ($(tail -n 1 "$WORK/trim-fwupd.log"))"
  fi
  umount_chroot "$copy"
  rm -rf "$copy" "$WORK/t.sq"
  res "TRIM_firmware_dir_bytes=$(du -sxb "$ROOT/usr/lib/firmware" | cut -f1) (usr/lib/firmware; already compressed, so xz cannot shrink it)"
}

mount_chroot() { mount -t proc proc "$1/proc"; mount --rbind /dev "$1/dev"; mount --make-rslave "$1/dev" 2>/dev/null || true; }
umount_chroot() { umount -R "$1/dev" 2>/dev/null || true; umount "$1/proc" 2>/dev/null || true; }

PHASE="${1:-build}"
[ "$PHASE" = build ] || { echo "(build.sh: nothing to do in the $PHASE phase)"; exit 0; }
T0="$(now)"
for s in rootfs checks squash iso; do
  if want "$s"; then "stage_$s"; touch "$MARK/$s"; fi
done
if [ "${DO_TRIM:-1}" = 1 ] && want trim; then
  # Measurement only: a failure here must not stop the boots, so it is recorded, not fatal.
  if stage_trim; then touch "$MARK/trim"; else res "TRIM_STAGE=failed"; umount_chroot "${ROOT}.trim"; fi
fi
res "BUILD_SECONDS_this_run=$(($(now) - T0))"
log "done: $(stat -c %s "$ISO" 2>/dev/null) bytes"

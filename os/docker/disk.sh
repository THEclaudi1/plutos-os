#!/usr/bin/env bash
# Disk image helpers for the image work (plan Task 5, ruling R3). Source this file (build role,
# privileged); it defines functions only. Image FILES only: every function refuses anything that
# is not a plain file, so a real disk can never be named by mistake.
#
#   disk_probe                      prints docker|guest: can this kernel mkfs.btrfs and mount a loop file
#   disk_make_image PATH LAYOUT.json  GPT image: ESP (FAT32), /boot (ext4), root (btrfs) with the subvolumes
#   disk_mount_target DIR [PATH]    mounts the target layout under DIR (@ at DIR, the other subvolumes,
#                                   /boot, /boot/efi); PATH defaults to $DISK_IMAGE (set by disk_make_image)
#   disk_umount_target DIR [PATH]   unmounts DIR and detaches the loop devices
#   disk_uuid KEY [PATH]            ESP_UUID | BOOT_UUID | ROOT_UUID of the image
#
# LAYOUT.json: {"size":"6G","esp_mib":256,"boot_mib":1024,"subvolumes":["@","@home",...]}
# DISK_ASSEMBLY (docker|guest) is decided once by disk_probe. "guest" means this kernel cannot do it
# and the assembly would have to run inside a QEMU guest booted from the live ISO; later tasks call
# only these functions, so the choice stays hidden here.

# Subvolume to mount point (R3). "@" is the root.
disk__mountpoint() {
  case "$1" in
    @) echo / ;;
    @home) echo /home ;;
    @log) echo /var/log ;;
    @flatpak) echo /var/lib/flatpak ;;
    @snapshots) echo /.snapshots ;;
    @roots) echo /.pikko-roots ;;
    @snapd) echo /var/lib/snapd ;;
    @varsnap) echo /var/snap ;;
    *) return 1 ;;
  esac
}

disk__plain_file() { # PATH : must be a regular file or absent, never a block device or link
  if [ -e "$1" ] && { [ ! -f "$1" ] || [ -L "$1" ]; }; then
    echo "disk.sh: $1 is not a plain image file" >&2
    return 1
  fi
}

# Loop device nodes do not appear in a container's /dev by themselves.
disk__loop_nodes() {
  local i
  [ -e /dev/loop-control ] || mknod -m660 /dev/loop-control c 10 237 2>/dev/null || true
  for i in $(seq 0 255); do
    [ -e "/dev/loop$i" ] || mknod -m660 "/dev/loop$i" b 7 "$i" 2>/dev/null || true
  done
}

disk__loop() { # IMG START_SECTOR SIZE_SECTORS : prints the loop device
  losetup -f --show -o $(($2 * 512)) --sizelimit $(($3 * 512)) "$1"
}

disk__parts() { # IMG : prints "start size" (sectors) for each partition
  sfdisk -J "$1" | jq -r '.partitiontable.partitions[] | "\(.start) \(.size)"'
}

disk_probe() {
  local d img loop ok=1
  d="$(mktemp -d)"
  img="$d/probe.img"
  truncate -s 300M "$img"
  disk__loop_nodes
  if loop="$(losetup -f --show "$img" 2>/dev/null)"; then
    mkfs.btrfs -q -f "$loop" >/dev/null 2>&1 \
      && mkdir "$d/m" && mount "$loop" "$d/m" 2>/dev/null \
      && btrfs -q subvolume create "$d/m/x" \
      && btrfs -q subvolume snapshot "$d/m/x" "$d/m/y" || ok=0
    umount "$d/m" 2>/dev/null || true
    losetup -d "$loop" 2>/dev/null || true
  else
    ok=0
  fi
  rm -rf "$d"
  if [ "$ok" = 1 ]; then echo docker; else echo guest; fi
}

disk__need_docker() {
  DISK_ASSEMBLY="${DISK_ASSEMBLY:-$(disk_probe)}"
  export DISK_ASSEMBLY
  if [ "$DISK_ASSEMBLY" != docker ]; then
    echo "disk.sh: this kernel cannot mkfs.btrfs and mount a loop file (DISK_ASSEMBLY=guest);" \
      "assembly would have to run in a QEMU guest from the live ISO, which is not built yet" >&2
    return 1
  fi
}

disk_make_image() { # PATH LAYOUT.json
  local img="$1" layout="$2" size esp boot s i top
  local -a subs loops start sz
  disk__plain_file "$img" || return 1
  [ -f "$layout" ] || { echo "disk.sh: no layout file $layout" >&2; return 1; }
  disk__need_docker || return 1
  size="$(jq -r .size "$layout")"
  esp="$(jq -r .esp_mib "$layout")"
  boot="$(jq -r .boot_mib "$layout")"
  mapfile -t subs < <(jq -r '.subvolumes[]' "$layout")
  for s in "${subs[@]}"; do disk__mountpoint "$s" >/dev/null || { echo "disk.sh: unknown subvolume $s" >&2; return 1; }; done
  rm -f "$img"
  truncate -s "$size" "$img"
  sfdisk -q "$img" <<EOF
label: gpt
size=${esp}MiB, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, name="ESP"
size=${boot}MiB, type=0FC63DAF-8483-4772-8E79-3D69D8478F99, name="pikko-boot"
type=0FC63DAF-8483-4772-8E79-3D69D8478F99, name="pikko-root"
EOF
  disk__loop_nodes
  i=0
  while read -r st sz_; do
    start[i]="$st"
    sz[i]="$sz_"
    i=$((i + 1))
  done < <(disk__parts "$img")
  [ "$i" = 3 ] || { echo "disk.sh: expected 3 partitions, found $i" >&2; return 1; }
  for i in 0 1 2; do loops[i]="$(disk__loop "$img" "${start[$i]}" "${sz[$i]}")" || return 1; done
  mkfs.vfat -F 32 -n PIKKOESP "${loops[0]}" >/dev/null
  mkfs.ext4 -q -F -L pikko-boot "${loops[1]}"
  mkfs.btrfs -q -f -L pikko-root "${loops[2]}"
  top="$(mktemp -d)"
  mount "${loops[2]}" "$top"
  for s in "${subs[@]}"; do btrfs -q subvolume create "$top/$s"; done
  umount "$top"
  rmdir "$top"
  {
    echo "ESP_UUID=$(blkid -o value -s UUID "${loops[0]}")"
    echo "BOOT_UUID=$(blkid -o value -s UUID "${loops[1]}")"
    echo "ROOT_UUID=$(blkid -o value -s UUID "${loops[2]}")"
  } >"$img.uuids"
  cp "$layout" "$img.layout.json"
  for i in 0 1 2; do losetup -d "${loops[$i]}"; done
  DISK_IMAGE="$img"
  export DISK_IMAGE
}

disk_uuid() { # KEY [PATH]
  local img="${2:-${DISK_IMAGE:-}}"
  sed -n "s/^$1=//p" "$img.uuids"
}

disk_mount_target() { # DIR [PATH]
  local dir="$1" img="${2:-${DISK_IMAGE:-}}" s mp i
  local -a subs loops start sz
  [ -n "$img" ] && [ -f "$img" ] || { echo "disk.sh: no image (pass PATH or run disk_make_image)" >&2; return 1; }
  disk__plain_file "$img" || return 1
  disk__need_docker || return 1
  [ ! -e "$img.loops" ] || { echo "disk.sh: $img is already mounted" >&2; return 1; }
  mapfile -t subs < <(jq -r '.subvolumes[]' "$img.layout.json")
  disk__loop_nodes
  i=0
  while read -r st sz_; do
    start[i]="$st"
    sz[i]="$sz_"
    i=$((i + 1))
  done < <(disk__parts "$img")
  for i in 0 1 2; do loops[i]="$(disk__loop "$img" "${start[$i]}" "${sz[$i]}")" || return 1; done
  printf '%s\n' "${loops[@]}" >"$img.loops"
  mkdir -p "$dir"
  mount -o subvol=@ "${loops[2]}" "$dir"
  for s in "${subs[@]}"; do
    [ "$s" = @ ] && continue
    mp="$(disk__mountpoint "$s")"
    mkdir -p "$dir$mp"
    mount -o "subvol=$s" "${loops[2]}" "$dir$mp"
  done
  mkdir -p "$dir/boot"
  mount "${loops[1]}" "$dir/boot"
  mkdir -p "$dir/boot/efi"
  mount "${loops[0]}" "$dir/boot/efi"
}

disk_umount_target() { # DIR [PATH]
  local dir="$1" img="${2:-${DISK_IMAGE:-}}" l
  sync
  umount -R "$dir" 2>/dev/null || umount -R -l "$dir"
  if [ -e "$img.loops" ]; then
    while read -r l; do losetup -d "$l" 2>/dev/null || true; done <"$img.loops"
    rm -f "$img.loops"
  fi
}

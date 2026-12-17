#!/usr/bin/env bash
# Makes a Windows-like GPT disk image (build role; write it under /work):
#   p1 ESP (FAT32) holding /EFI/Microsoft/Boot/bootmgfw.efi, a tiny GRUB standalone
#      image that prints WINDOWS STUB BOOTED
#   p2 NTFS "C:" holding fixture files of known sha256
#   p3 NTFS "Recovery", directly after C:
# The known hashes are written beside the image as PATH.sha256 (sha256sum format, names
# are the file names at the root of C:). Everything is a plain file; no loop devices.
#   os/docker/make-windows-like-disk.sh [--free-mb N] [--pad-mb N] /work/windows-like.img
# --pad-mb N adds a fourth, unformatted data partition of N MiB after Recovery: a full disk that is
# big enough for Replace (sparse, so cheap).
# --free-mb N leaves N MiB of unallocated space directly after C: (before Recovery), as
# Windows' own "Shrink Volume" leaves a disk. The image file is sparse, so a large N is cheap.
set -euo pipefail

FREE_MB=0
PAD_MB=0
while [ "${1:-}" = "--free-mb" ] || [ "${1:-}" = "--pad-mb" ]; do
  [ "$#" -ge 2 ] && [[ "$2" =~ ^[0-9]+$ ]] || { echo "usage: make-windows-like-disk.sh [--free-mb N] [--pad-mb N] PATH" >&2; exit 2; }
  if [ "$1" = "--free-mb" ]; then FREE_MB="$2"; else PAD_MB="$2"; fi
  shift 2
done
[ "$#" -eq 1 ] || { echo "usage: make-windows-like-disk.sh [--free-mb N] PATH" >&2; exit 2; }
OUT="$1"
SECTOR=512
ESP_START=2048;  ESP_SECTORS=204800   # 100 MiB
C_START=$((ESP_START + ESP_SECTORS)); C_SECTORS=409600   # 200 MiB
FREE_SECTORS=$((FREE_MB * 2048))
REC_START=$((C_START + C_SECTORS + FREE_SECTORS)); REC_SECTORS=204800 # 100 MiB
PAD_START=$((REC_START + REC_SECTORS)); PAD_SECTORS=$((PAD_MB * 2048))
TOTAL=$((PAD_START + PAD_SECTORS + 2048))

T="$(mktemp -d "$(dirname "$OUT")/.wld.XXXXXX")"
trap 'rm -rf "$T"' EXIT

# 1. The stub bootloader.
mkdir -p "$T/g"
cat >"$T/g/grub.cfg" <<'CFG'
serial --unit=0 --speed=115200
terminal_input console serial
terminal_output console serial
echo "WINDOWS STUB BOOTED"
sleep 3600
CFG
grub-mkstandalone -O x86_64-efi -o "$T/bootmgfw.efi" \
  --modules="normal echo serial terminal sleep" \
  "boot/grub/grub.cfg=$T/g/grub.cfg" >/dev/null 2>&1

# 2. ESP.
truncate -s "$((ESP_SECTORS * SECTOR))" "$T/esp.img"
mkfs.vfat -F 32 -n SYSTEM "$T/esp.img" >/dev/null
mmd -i "$T/esp.img" ::/EFI ::/EFI/Microsoft ::/EFI/Microsoft/Boot
mcopy -i "$T/esp.img" "$T/bootmgfw.efi" ::/EFI/Microsoft/Boot/bootmgfw.efi

# 3. C: with fixture files of known sha256.
truncate -s "$((C_SECTORS * SECTOR))" "$T/c.img"
mkntfs -F -Q -L Windows "$T/c.img" >/dev/null 2>&1
mkdir -p "$T/files"
for n in 1 2 3; do
  # Deterministic content, 1 MiB each.
  head -c 1048576 < <(yes "pikko windows-like fixture file $n") >"$T/files/fixture$n.dat"
done
printf 'not a real hiberfil\n' >"$T/files/notes.txt"
(cd "$T/files" && sha256sum -- * ) >"$OUT.sha256"
for f in "$T"/files/*; do
  ntfscp -f "$T/c.img" "$f" "$(basename "$f")" >/dev/null 2>&1
done

# 4. Recovery.
truncate -s "$((REC_SECTORS * SECTOR))" "$T/rec.img"
mkntfs -F -Q -L Recovery "$T/rec.img" >/dev/null 2>&1

# 5. Assemble the GPT disk.
rm -f "$OUT"
truncate -s "$((TOTAL * SECTOR))" "$OUT"
sfdisk --quiet "$OUT" <<SF
label: gpt
unit: sectors
first-lba: 2048

start=$ESP_START, size=$ESP_SECTORS, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, name="EFI system partition"
start=$C_START, size=$C_SECTORS, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7, name="Basic data partition"
start=$REC_START, size=$REC_SECTORS, type=DE94BBA4-06D1-4D40-A16A-BFD50179D6AC, name="Windows RE"
$([ "$PAD_MB" -gt 0 ] && echo "start=$PAD_START, size=$PAD_SECTORS, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7, name=\"Data\"")
SF
dd if="$T/esp.img" of="$OUT" bs=$SECTOR seek=$ESP_START conv=notrunc status=none
dd if="$T/c.img" of="$OUT" bs=$SECTOR seek=$C_START conv=notrunc status=none
dd if="$T/rec.img" of="$OUT" bs=$SECTOR seek=$REC_START conv=notrunc status=none
echo "wrote $OUT (hashes in $OUT.sha256)"

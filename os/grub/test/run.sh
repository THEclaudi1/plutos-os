#!/bin/bash
# Pikko GRUB theme test. Runs as root inside the test image only.
# Builds the theme, boots a grub-mkrescue ISO under QEMU (UEFI, TCG) and
# checks the screen. Prints "GRUB THEME TEST OK" and exits 0 when all pass.
set -u
SRC=/src/grub
OUT=${OUT:-/out}
T=/test
HERE=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$OUT" "$T/iso/boot/grub/themes"
FAILS=0
pass() { echo "PASS: $1"; }
fail() { echo "FAIL: $1 ($2)"; FAILS=$((FAILS+1)); }

# 1. The theme under test: built by the repo's script.
if [ ! -x "$SRC/build-theme.sh" ]; then
  fail theme_builds "os/grub/build-theme.sh is missing"
  echo "GRUB THEME TEST FAILED ($FAILS)"; exit 1
fi
if "$SRC/build-theme.sh" "$T/iso/boot/grub/themes/pikko" >"$OUT/build.log" 2>&1; then pass theme_builds
else fail theme_builds "see build.log: $(tail -n 3 "$OUT/build.log" | tr '\n' ' ')"; echo "GRUB THEME TEST FAILED ($FAILS)"; exit 1; fi

# 2. The ISO.
cat > "$T/iso/boot/grub/grub.cfg" <<'CFG'
insmod all_video
insmod gfxterm
insmod png
set gfxmode=1024x768
set gfxpayload=keep
terminal_output gfxterm
set theme=/boot/grub/themes/pikko/theme.txt
set timeout=30
set default=0
menuentry "Plutos OS" --class pikko { echo "pikko"; }
menuentry "Windows" --class windows { echo "windows"; }
menuentry "Plutos recovery" --class recovery { echo "recovery"; }
CFG
arch=$(dpkg --print-architecture)
if [ "$arch" = arm64 ]; then
  MKDIR=/usr/lib/grub/arm64-efi
  QEMU=(qemu-system-aarch64 -M virt -cpu cortex-a57 -m 512 -bios /usr/share/qemu-efi-aarch64/QEMU_EFI.fd
        -device ramfb -device qemu-xhci -device usb-kbd)
else
  MKDIR=/usr/lib/grub/x86_64-efi
  QEMU=(qemu-system-x86_64 -m 512 -bios /usr/share/ovmf/OVMF.fd -vga std)
fi
if grub-mkrescue -d "$MKDIR" -o "$T/grub.iso" "$T/iso" >"$OUT/mkrescue.log" 2>&1; then pass iso_built
else fail iso_built "$(tail -n 3 "$OUT/mkrescue.log" | tr '\n' ' ')"; echo "GRUB THEME TEST FAILED ($FAILS)"; exit 1; fi

# 3. Boot it.
SOCK=$T/qmp.sock
"${QEMU[@]}" -cdrom "$T/grub.iso" -boot d -display none -qmp "unix:$SOCK,server=on,wait=off" \
  >"$OUT/qemu.log" 2>&1 &
QPID=$!
trap 'kill $QPID 2>/dev/null' EXIT
for _ in $(seq 60); do [ -S "$SOCK" ] && break; sleep 0.5; done

# Poll until the menu is on screen (background pixel is ink), up to 240 s.
shot() { python3 "$HERE/qmp.py" "$SOCK" screendump "$1" 2>>"$OUT/qmp.err"; }
ok=0
for _ in $(seq 48); do
  rm -f "$OUT/s1.png"
  if shot "$OUT/s1.png" && [ -s "$OUT/s1.png" ] && python3 "$HERE/analyze.py" "$OUT/s1.png" background >/dev/null 2>&1 \
     && python3 "$HERE/analyze.py" "$OUT/s1.png" coral >/dev/null 2>&1; then ok=1; break; fi
  sleep 5
done
A="python3 $HERE/analyze.py"
if [ "$ok" = 1 ]; then
  r=$($A "$OUT/s1.png" background); pass "theme_background_is_ink ($r)"
else
  # Report what is on screen so the failure is readable.
  shot "$OUT/s1.png" && r=$($A "$OUT/s1.png" background 2>&1) || r="no screendump"
  fail theme_background_is_ink "menu never showed ink background with a coral row within 240 s: $r"
  echo "GRUB THEME TEST FAILED ($FAILS)"; exit 1
fi

check() {   # name, screendump, analyze check
  if r=$($A "$2" "$3"); then pass "$1 ($r)"; else fail "$1" "$r"; fi
}
check selected_row_is_coral "$OUT/s1.png" coral
check three_entries_visible "$OUT/s1.png" rows
check font_loaded "$OUT/s1.png" font
C1=$($A "$OUT/s1.png" coral | cut -d' ' -f1)

python3 "$HERE/qmp.py" "$SOCK" send-key down
sleep 2
shot "$OUT/s2.png"
r2=$($A "$OUT/s2.png" coral); C2=$(echo "$r2" | cut -d" " -f1)
d=$((C2 - C1))
if [ "$C2" != none ] && [ "$d" -ge 20 ] && [ "$d" -le 80 ]; then pass "down_arrow_moves_selection (rows $C1 -> $C2)"
else fail down_arrow_moves_selection "coral $C1 -> $r2"; fi

if [ "$FAILS" -eq 0 ]; then echo "GRUB THEME TEST OK"; exit 0; fi
echo "GRUB THEME TEST FAILED ($FAILS)"; exit 1

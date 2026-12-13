#!/bin/bash
# Pikko Plymouth theme test. Runs as root inside the test image only.
# Exits 0 and prints "PLYMOUTH TEST OK" when every check passes.
set -u
export DISPLAY=:9 OUT=/out
SHOT=/test/shot.sh
THEME_DIR=/usr/share/plymouth/themes/pikko
mkdir -p "$OUT" /run/plymouth /etc/plymouth
FAILS=0
pass() { echo "PASS: $1"; }
fail() { echo "FAIL: $1 ($2)"; FAILS=$((FAILS+1)); }

# The theme under test comes from the repo copy.
if [ -f /src/pikko/pikko.plymouth ]; then
  mkdir -p "$THEME_DIR" && cp -r /src/pikko/. "$THEME_DIR"/
else
  fail theme_installed "pikko.plymouth is missing"
  echo "PLYMOUTH TEST FAILED ($FAILS)"; exit 1
fi
printf '[Daemon]\nTheme=pikko\nShowDelay=0\n' > /etc/plymouth/plymouthd.conf

Xvfb :9 -screen 0 1280x800x24 >"$OUT/xvfb.log" 2>&1 &
for _ in $(seq 40); do xdotool getdisplaygeometry >/dev/null 2>&1 && break; sleep 0.25; done

start_ply() {   # $1 = mode
  pkill plymouthd 2>/dev/null; sleep 0.5; rm -f /run/plymouth/pid
  plymouthd --mode="$1" --no-daemon --ignore-serial-consoles --graphical-boot --debug --debug-file="$OUT/ply-$1.log" >"$OUT/plymouthd-$1.out" 2>&1 &
  PLY_PID=$!
  for _ in $(seq 40); do plymouth --ping 2>/dev/null && break; sleep 0.25; done
  plymouth show-splash
  T0=$(date +%s.%N)
}
elapsed() { awk -v a="$T0" -v b="$(date +%s.%N)" 'BEGIN{printf "%.2f", b-a}'; }
wait_until() {  # seconds since show-splash
  while awk -v e="$(elapsed)" -v t="$1" 'BEGIN{exit !(e<t)}'; do sleep 0.1; done
}

# Geometry the script is written for: the 360x340 lockup centred on 1280x800.
MARKBOX="576 330 128 128"   # inside the p: the finished logo has ice here
LOGO="460 230 360 340"      # the whole lockup
LBL="440 590 400 56"        # label area: x y w h (below the lockup)
BOX="440 645 400 56"        # password box area

start_ply boot
# The logo builds once over 1.5 s. Early frames carry far less ice than the finished one,
# and the last frame holds (frames are kept for the PR as proof).
wait_until 0.35
$SHOT grab anim1
wait_until 0.7
$SHOT grab anim2
wait_until 1.0
$SHOT grab anim3
wait_until 1.3
$SHOT grab anim4
wait_until 2.5
$SHOT grab boot1
c=$($SHOT hex boot1 3 3)
ice=$($SHOT near boot1 $MARKBOX '#F4E6D2')
if { [ "$c" = "16141A" ] || [ "$c" = "16131A" ]; } && [ "$ice" -gt 200 ]; then pass boot_splash_is_black_with_mark
else fail boot_splash_is_black_with_mark "corner=$c ice=$ice"; fi
early=$($SHOT near anim1 $LOGO '#F4E6D2')
final=$($SHOT near boot1 $LOGO '#F4E6D2')
if [ "$early" -lt $((final * 95 / 100)) ] && ! cmp -s "$OUT/anim1.png" "$OUT/boot1.png"; then pass logo_builds_up
else fail logo_builds_up "early=$early final=$final"; fi
haze=$($SHOT near boot1 $LOGO '#8CCBEA' 10)
if [ "$haze" -gt 50 ]; then pass moon_is_haze; else fail moon_is_haze "haze=$haze"; fi
wait_until 3.2
$SHOT grab boot_hold
if cmp -s "$OUT/boot1.png" "$OUT/boot_hold.png"; then pass logo_holds_still
else fail logo_holds_still "frame changed after the build finished"; fi

wait_until 3.4
$SHOT grab boot2
n=$($SHOT notink boot2 $LBL)
if [ "$n" -eq 0 ]; then pass no_text_before_slow; else fail no_text_before_slow "notink=$n"; fi

plymouth update --status=fsck:sda1:40
wait_until 5.5
$SHOT grab boot5
n=$($SHOT notink boot5 $LBL)
if [ "$n" -gt 100 ]; then pass fsck_text_after_slow; else fail fsck_text_after_slow "notink=$n"; fi

xdotool mousemove 640 400
( plymouth ask-for-password --prompt="Disk" >"$OUT/answer.txt" 2>&1 ) &
sleep 1.5
$SHOT grab pw0
b0=$($SHOT near pw0 $BOX '#F4E6D2')
for _ in 1 2 3; do xdotool key a; sleep 0.3; done
sleep 0.7
$SHOT grab pw3
b3=$($SHOT near pw3 $BOX '#F4E6D2')
if [ "$b3" -gt $((b0 + 100)) ]; then pass password_prompt_draws_bullets
else fail password_prompt_draws_bullets "before=$b0 after=$b3"; fi

start_ply updates
wait_until 5.5
$SHOT grab upd5
n=$($SHOT notink upd5 $LBL)
if [ "$n" -gt 100 ]; then pass updates_mode_phrase; else fail updates_mode_phrase "notink=$n"; fi

pkill plymouthd 2>/dev/null; sleep 0.5
if grep -hiE 'script.*error' "$OUT"/ply-*.log "$OUT"/plymouthd-*.out 2>/dev/null; then
  fail script_has_no_errors "see lines above"
else pass script_has_no_errors; fi

if [ "$FAILS" -eq 0 ]; then echo "PLYMOUTH TEST OK"; exit 0; fi
echo "PLYMOUTH TEST FAILED ($FAILS)"; exit 1

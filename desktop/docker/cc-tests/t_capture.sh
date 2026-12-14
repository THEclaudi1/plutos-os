#!/usr/bin/env bash
# Screens and capture on the trusted socket (Task 18). Two outputs, a ccwin of a
# different colour on each; the helper is driven with `drive` (Task 13).
#   capture_returns_the_focused_outputs_colour
#   capture_via_screencopy_fallback_matches
#   capture_never_writes_a_file
#   unplug_mid_capture_fails_in_plain_words
#   screens_after_removing_the_first_output_keep_the_second_where_it_was (R26)
# shellcheck disable=SC2016,SC2034
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

TMP="$(mktemp -d /tmp/cc-capture.XXXXXX)"
# shellcheck disable=SC2154
trap 'rc=$?; [ "$rc" -eq 0 ] || { echo "--- labwc log (first rig)"; tail -n 40 "$TMP/labwc-first.log" >&2; echo "--- labwc log (now)"; tail -n 40 "$RIG_OUT/labwc.log" >&2; }; rig_down; rm -rf "$TMP"' EXIT

: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"
RED=org.pikkoos.CcWinRed
BLUE=org.pikkoos.CcWinBlue

cargo build --quiet --manifest-path core/Cargo.toml -p pikko-wl-protocols --example probe
cargo build --quiet --manifest-path core/Cargo.toml -p pikko-input-helper --features test-hooks --bins --examples
PROBE="$PWD/core/target/debug/examples/probe"
DRIVE="$PWD/core/target/debug/examples/drive"
export PIKKO_INPUT_HELPER="$PWD/core/target/debug/pikko-input-helper"

# Each window lands on its own output when it maps.
mkdir -p "$TMP/cfg"
cat >"$TMP/cfg/rc.xml" <<XML
<?xml version="1.0"?>
<labwc_config>
  <windowRules>
    <windowRule identifier="$RED">
      <action name="MoveToOutput" output="HEADLESS-1"/>
    </windowRule>
    <windowRule identifier="$BLUE">
      <action name="MoveToOutput" output="HEADLESS-2"/>
    </windowRule>
  </windowRules>
  <keyboard>
    <keybind key="W-c"><action name="Close"/></keybind>
  </keyboard>
</labwc_config>
XML

rig_up --trusted --outputs 2 --labwc-config "$TMP/cfg"
rig_assert_eq "$(rig_output_names | sort | tr '\n' ' ')" "HEADLESS-1 HEADLESS-2 " "two outputs"

export XDG_SESSION_TYPE=wayland HOME="$TMP/home"
mkdir -p "$HOME"

rig_spawn "$PROBE" toplevels >"$TMP/probe.out" 2>"$TMP/probe.err"

# Newest update of the window with app id $1 (empty until one arrived); field of it.
last_win() { jq -c --arg a "$1" 'select(.app_id == $a)' "$TMP/probe.out" 2>/dev/null | tail -n 1; }
field() { last_win "$1" | jq -r ".$2"; }

start_win() { # APP COLOUR TITLE OUTPUT
  local app="$1" colour="$2" title="$3" output="$4"
  rig_spawn python3 desktop/docker/rig/ccwin.py --app-id "$app" --title "$title" --colour "$colour" --size 400x300 >"$TMP/$app.out"
  rig_wait 'grep -q "^ready pid=" "$TMP/$app.out"' 20 || { cat "$TMP/$app.out" >&2; echo "$app did not start" >&2; exit 1; }
  rig_wait '[ -n "$(last_win "$app")" ] && [ "$(field "$app" output)" = "$output" ] && [ "$(( $(field "$app" state) & 1 ))" -eq 1 ]' 20 \
    || { echo "$app never showed up focused on $output" >&2; cat "$TMP/probe.out" "$TMP/probe.err" >&2; exit 1; }
}

# stdin: one drive answer. args: layout point X Y. Prints: #RRGGBB origin_x origin_y scale width height
PYCHK='
import base64, io, json, sys
from PIL import Image
ans = json.loads(sys.stdin.readline())
if ans.get("kind") != "capture":
    print("NOT-A-CAPTURE " + json.dumps(ans)[:300]); sys.exit(0)
v = ans["value"]
im = Image.open(io.BytesIO(base64.b64decode(v["png"]))).convert("RGB")
px = int((float(sys.argv[1]) - v["origin"]["x"]) * v["scale"])
py = int((float(sys.argv[2]) - v["origin"]["y"]) * v["scale"])
r, g, b = im.getpixel((px, py))
print("#%02X%02X%02X %d %d %g %d %d" % (r, g, b, v["origin"]["x"], v["origin"]["y"], v["scale"], im.width, im.height))
'
centre() { # APP -> "X Y" of the middle of its client area, in layout points
  echo "$(( $(field "$1" x) + $(field "$1" width) / 2 )) $(( $(field "$1" y) + $(field "$1" height) / 2 ))"
}
capture_pixel() { # APP-whose-centre-to-read, then the drive args (env of the caller applies)
  local app="$1"; shift
  # shellcheck disable=SC2046
  "$DRIVE" "$@" 2>>"$TMP/drive.err" | python3 -c "$PYCHK" $(centre "$app")
}

# ---- phase A: blue on HEADLESS-2 is focused (it mapped last)
start_win "$RED" FF0000 CcRed HEADLESS-1
start_win "$BLUE" 0000FF CcBlue HEADLESS-2
rig_assert_eq "$(field "$RED" output)" HEADLESS-1 "red is on HEADLESS-1"
rig_assert_eq "$(field "$BLUE" output)" HEADLESS-2 "blue is on HEADLESS-2"
sleep 1

: >"$TMP/drive.err"
GOT="$(capture_pixel "$BLUE" '{"op":"capture","window":null}')"
echo "capture(None) with blue focused: $GOT"
rig_assert_eq "${GOT%% *}" "#0000FF" "capture_returns_the_focused_outputs_colour (blue)"
read -r _ OX OY SC W H <<<"$GOT"
rig_assert_eq "$OX $OY $SC $W $H" "1440 0 1 1440 900" "origin, scale and size of HEADLESS-2"
grep -q 'capture: ext-image-copy-capture' "$TMP/drive.err" || { cat "$TMP/drive.err" >&2; echo "the ext-image-copy-capture path was not used" >&2; exit 1; }

# the same window by title: a crop of its client area
# shellcheck disable=SC2046
CROP="$("$DRIVE" '{"op":"capture","window":"ccblue"}' | python3 -c "$PYCHK" $(centre "$BLUE"))"
echo "capture(Some(\"ccblue\")): $CROP"
read -r _ OX OY SC W H <<<"$CROP"
rig_assert_eq "${CROP%% *}" "#0000FF" "the window crop is blue"
rig_assert_eq "$W $H" "400 300" "the crop is the client area's size"

# ---- phase A2: the screencopy fallback gives the same pixel
: >"$TMP/drive.err"
GOT2="$(PIKKO_HELPER_FORCE_SCREENCOPY=1 capture_pixel "$BLUE" '{"op":"capture","window":null}')"
echo "capture(None) forced through screencopy: $GOT2"
rig_assert_eq "$GOT2" "$GOT" "capture_via_screencopy_fallback_matches"
grep -q 'capture: wlr-screencopy' "$TMP/drive.err" || { cat "$TMP/drive.err" >&2; echo "the screencopy path was not used" >&2; exit 1; }

# ---- phase B: close blue; red is focused and is on the first output
rig_key super+c
rig_wait '[ "$(( $(field "$RED" state) & 1 ))" -eq 1 ]' 15 || { echo "red never got focus back" >&2; cat "$TMP/probe.out" >&2; exit 1; }
sleep 1
GOT3="$(capture_pixel "$RED" '{"op":"capture","window":null}')"
echo "capture(None) with red focused: $GOT3"
rig_assert_eq "${GOT3%% *}" "#FF0000" "capture_returns_the_focused_outputs_colour (red)"
read -r _ OX OY SC W H <<<"$GOT3"
rig_assert_eq "$OX $OY" "0 0" "red's output starts at the origin"

# ---- phase C: five captures write no file
listing() {
  { find "$XDG_RUNTIME_DIR" "$HOME" /tmp -xdev \( -path "$TMP" -o -path /tmp/rig-out \) -prune -o -type f -print 2>/dev/null || true; } | sort
}
listing >"$TMP/before.list"
for _ in 1 2 3 4 5; do
  "$DRIVE" '{"op":"capture","window":null}' >/dev/null
done
listing >"$TMP/after.list"
if ! diff "$TMP/before.list" "$TMP/after.list"; then
  echo "capture_never_writes_a_file: new files appeared" >&2
  exit 1
fi
echo "capture_never_writes_a_file OK (5 captures)"

# ---- phase D: unplug HEADLESS-2 inside the delay
start_win "$BLUE" 0000FF CcBlue2 HEADLESS-2
sleep 1
(
  export PIKKO_HELPER_DELAY_BEFORE_COPY_MS=3000
  "$DRIVE" '{"op":"capture","window":null}' >"$TMP/unplug.out" 2>"$TMP/unplug.err"
) &
DRIVE_PID=$!
rig_wait 'pgrep -f "pikko-input-helper --fd" >/dev/null' 10 || { echo "the helper never started" >&2; exit 1; }
sleep 1
rig_output_remove HEADLESS-2
wait "$DRIVE_PID"
echo "answer after the unplug: $(head -c 300 "$TMP/unplug.out")"
rig_assert_eq "$(jq -r '.kind' "$TMP/unplug.out")" error "unplug_mid_capture is an error"
rig_assert_eq "$(jq -r '.value.error' "$TMP/unplug.out")" failed "unplug_mid_capture is Failed"
rig_assert_eq "$(jq -r '.value.detail' "$TMP/unplug.out")" "That screen isn't there any more." "unplug_mid_capture_fails_in_plain_words"

# ---- phase E (R26): a fresh rig with two outputs; HEADLESS-1 goes, the second stays where it was
cp "$RIG_OUT/labwc.log" "$TMP/labwc-first.log"
echo "first rig labwc alive before rig_down: $(kill -0 "$RIG_LABWC_PID" 2>/dev/null && echo yes || echo NO)"
# labwc 0.9.3 (the test build) segfaults on a good share of `rig_output_remove HEADLESS-1`
# runs, with no client of ours connected (desktop/docker/rig/selftest.sh already
# tolerates it with `|| true`). Each try is a fresh two-output rig; the layout is read
# from the first try where the compositor survives the unplug.
unplug_first_on_fresh_rig() {
  rig_down
  rig_up --trusted --outputs 2 --labwc-config "$TMP/cfg" || return 1
  export XDG_SESSION_TYPE=wayland HOME="$TMP/home"
  [ "$(wlr-randr --json | jq -r '[.[] | select(.name == "HEADLESS-2") | .position.x] | first')" = 1440 ] || return 1
  rig_output_remove HEADLESS-1 || return 1
  sleep 1
  [ "$(wlr-randr --json | jq -r 'length')" = 1 ]
}
for try in 1 2 3 4 5 6; do
  unplug_first_on_fresh_rig && break
  echo "the compositor did not survive unplugging HEADLESS-1 (try $try of 6)" >&2
  [ "$try" -lt 6 ] || { echo "labwc kept crashing when HEADLESS-1 was unplugged" >&2; exit 1; }
done
POS="$(wlr-randr --json | jq -c '[.[] | select(.enabled) | {name, x: .position.x}]')"
echo "outputs now: $POS"
EXPECT_X="$(echo "$POS" | jq -r '.[0].x')"
rig_assert_eq "$(echo "$POS" | jq -r 'length')" 1 "one output is left"
SCR="$("$DRIVE" '{"op":"screens"}')"
echo "screens: $SCR (wlr-randr says x=$EXPECT_X)"
rig_assert_eq "$(echo "$SCR" | jq -c --argjson x "$EXPECT_X" '.value | map([.x, .y, .width, .height]) == [[$x, 0, 1440, 900]]')" true \
  "screens_after_removing_the_first_output_keep_the_second_where_it_was (as wlr-randr reports it, R26)"

# R26 says to read, not assume: labwc 0.9.3 lays the lone output out at 0,0 on its own.
# A screen that does not start at zero is pinned by putting it back at 1440.
wlr-randr --output HEADLESS-2 --pos 1440,0
rig_wait '[ "$(wlr-randr --json | jq -r ".[0].position.x")" = 1440 ]' 10 || { echo "HEADLESS-2 would not move to 1440" >&2; exit 1; }
SCR2="$("$DRIVE" '{"op":"screens"}')"
echo "screens after moving it: $SCR2"
rig_assert_eq "$(echo "$SCR2" | jq -c '.value | map([.x, .y, .width, .height]) == [[1440, 0, 1440, 900]]')" true \
  "a screen that does not start at zero is reported where it is"
echo "capture OK"

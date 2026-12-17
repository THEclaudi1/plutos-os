#!/usr/bin/env bash
# pikko_toplevel_info_v1: the window list on the trusted socket. One window
# (ccwin, red, 400x300, moved by a window rule) must show up with its app_id,
# its client-area geometry (pinned with pixels, not just numbers), its pid,
# stacking 0 and the focused bit; a labwc action that moves it must produce a
# new geometry; closing it must produce `closed`.
# shellcheck disable=SC2016,SC2034
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

TMP="$(mktemp -d /tmp/cc-toplevel.XXXXXX)"
trap 'rig_down; rm -rf "$TMP"' EXIT

: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"
APP=org.pikkoos.CcWin

cargo build --quiet --manifest-path core/Cargo.toml -p pikko-wl-protocols --example probe
PROBE="$PWD/core/target/debug/examples/probe"

mkdir -p "$TMP/cfg"
cat >"$TMP/cfg/rc.xml" <<XML
<?xml version="1.0"?>
<labwc_config>
  <windowRules>
    <windowRule identifier="$APP">
      <action name="MoveTo" x="100" y="120"/>
    </windowRule>
  </windowRules>
  <keyboard>
    <keybind key="W-m"><action name="MoveTo" x="500" y="300"/></keybind>
    <keybind key="W-c"><action name="Close"/></keybind>
  </keyboard>
</labwc_config>
XML

rig_up --trusted --labwc-config "$TMP/cfg"

# The probe on the trusted socket (the rig exported its absolute path).
rig_spawn "$PROBE" toplevels >"$TMP/probe.out" 2>"$TMP/probe.err"
PROBE_PID=$RIG_LAST_PID
rig_spawn python3 desktop/docker/rig/ccwin.py --app-id "$APP" --title CcWin \
  --colour FF0000 --size 400x300 >"$TMP/win.out"
rig_wait 'grep -q "^ready pid=" "$TMP/win.out"' 20 || { cat "$TMP/win.out" "$TMP/probe.err" >&2; echo "ccwin did not start" >&2; exit 1; }
WIN_PID="$(sed -n 's/^ready pid=\([0-9]*\).*/\1/p' "$TMP/win.out" | head -n 1)"

# Newest update of the CcWin window (empty until one arrived).
last_win() { jq -c --arg a "$APP" 'select(.app_id == $a)' "$TMP/probe.out" 2>/dev/null | tail -n 1; }
field() { last_win | jq -r ".$1"; }

if ! rig_wait '[ -n "$(last_win)" ] && [ "$(( $(field state) & 1 ))" -eq 1 ]' 20; then
  echo "--- probe stderr"; cat "$TMP/probe.err" >&2
  echo "--- probe stdout"; cat "$TMP/probe.out" >&2
  echo "the probe never saw a focused $APP window" >&2
  exit 1
fi

rig_assert_eq "$(jq -s --arg a "$APP" '[.[] | select(.app_id == $a) | .id] | unique | length' "$TMP/probe.out")" 1 "one window with app_id $APP"
rig_assert_eq "$(jq -s '[.[] | .id] | unique | length' "$TMP/probe.out")" 1 "no other window in the list"
rig_assert_eq "$(field width)" 400 "geometry width is the client area's 400"
rig_assert_eq "$(field height)" 300 "geometry height is the client area's 300"
rig_assert_eq "$(field pid)" "$WIN_PID" "pid is the app's pid"
rig_assert_eq "$(field stacking)" 0 "the only window is topmost"
rig_assert_eq "$(( $(field state) & 1 ))" 1 "focused bit set"
rig_assert_eq "$(field output)" HEADLESS-1 "output is the one holding the window"

# Pin the rectangle with pixels: the client area starts at (x, y), the title bar
# and border are around it.
pin_rect() { # MSG
  local x y w h
  x="$(field x)"; y="$(field y)"; w="$(field width)"; h="$(field height)"
  rig_wait 'rig_shot toplevel && [ "$(rig_pixel toplevel "$x" "$y")" = "#FF0000" ]' 15 || true
  rig_shot toplevel
  rig_assert_eq "$(rig_pixel toplevel "$x" "$y")" "#FF0000" "$1: top-left pixel is red"
  [ "$(rig_pixel toplevel "$x" "$((y - 1))")" != "#FF0000" ] || { echo "$1: pixel above the top-left is red" >&2; exit 1; }
  [ "$(rig_pixel toplevel "$((x - 1))" "$y")" != "#FF0000" ] || { echo "$1: pixel left of the top-left is red" >&2; exit 1; }
  rig_assert_eq "$(rig_pixel toplevel "$((x + w - 1))" "$((y + h - 1))")" "#FF0000" "$1: bottom-right pixel is red"
  [ "$(rig_pixel toplevel "$((x + w))" "$((y + h - 1))")" != "#FF0000" ] || { echo "$1: pixel right of the client area is red" >&2; exit 1; }
}
pin_rect "after the window rule"
FIRST_X="$(field x)"; FIRST_Y="$(field y)"

# A labwc action moves it: the probe reports a new geometry.
rig_key super+m
rig_wait '[ "$(field x)" != "$FIRST_X" ] || [ "$(field y)" != "$FIRST_Y" ]' 15 || { echo "the probe saw no new geometry after the move" >&2; cat "$TMP/probe.out" >&2; exit 1; }
rig_assert_eq "$(field width)" 400 "width unchanged after the move"
pin_rect "after the move"

# Closing it: `closed`.
rig_key super+c
rig_wait 'jq -e "select(.closed == true)" "$TMP/probe.out"' 15 || { echo "the probe never saw closed" >&2; cat "$TMP/probe.out" >&2; exit 1; }
kill -0 "$PROBE_PID" 2>/dev/null || { echo "the probe died" >&2; cat "$TMP/probe.err" >&2; exit 1; }
echo "--- probe output"; cat "$TMP/probe.out"
echo "toplevel_info OK"

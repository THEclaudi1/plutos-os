#!/usr/bin/env bash
# pikko_shell_control_v1 (Task 38, patch P3): window actions on the trusted
# socket. Two outputs of 1440x900; one ccwin (400x300) without server-side
# decorations, so the client area is the whole frame and the expected
# rectangles are exact (labwc keeps the title bar and border out of them
# otherwise). Expected rectangles come from the output's own position and mode
# in `wlr-randr --json` (R26), and are checked in the geometry the
# `pikko_toplevel_info` stream reports (the client area, R20).
#   action 6 centre, 1 snap left half, 2 snap right half, 3/4/5 thirds,
#   7 next output (HEADLESS-2), 8 previous output (HEADLESS-1)
#   an action number that is not an action: protocol error invalid_action
#   the handle of a window that has closed: ignored, the connection lives on
#   an object that is not a window handle at all: protocol error unknown_window
#   the apps socket (a security-context socket) has no such global
#   with <gap> set, the thirds keep the gap at the edges and between them
# shellcheck disable=SC2016,SC2034,SC2154
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

TMP="$(mktemp -d /tmp/cc-shellctl.XXXXXX)"
trap 'rc=$?; [ "$rc" -eq 0 ] || { echo "--- probe stderr"; cat "$TMP/probe.err" >&2; echo "--- labwc log"; tail -n 40 "$RIG_OUT/labwc.log" >&2; }; rig_down; rm -rf "$TMP"' EXIT

: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"
APP=org.pikkoos.CcWin
APP2=org.pikkoos.CcWinTwo
IFACE=pikko_shell_control_manager_v1

cargo build --quiet --manifest-path core/Cargo.toml -p pikko-wl-protocols --example probe
PROBE="$PWD/core/target/debug/examples/probe"

mkdir -p "$TMP/cfg"
cat >"$TMP/cfg/rc.xml" <<XML
<?xml version="1.0"?>
<labwc_config>
  <windowRules>
    <windowRule identifier="$APP" serverDecoration="no">
      <action name="MoveTo" x="100" y="120"/>
    </windowRule>
    <windowRule identifier="$APP2" serverDecoration="no">
      <action name="MoveTo" x="200" y="220"/>
    </windowRule>
  </windowRules>
  <keyboard>
    <keybind key="W-c"><action name="Close"/></keybind>
  </keyboard>
</labwc_config>
XML

rig_up --trusted --outputs 2 --labwc-config "$TMP/cfg"
rig_assert_eq "$(rig_output_names | sort | tr '\n' ' ')" "HEADLESS-1 HEADLESS-2 " "two outputs"

# The outputs as the compositor has them (R26): origin and current mode.
out_field() { # OUTPUT x|y|w|h
  wlr-randr --json | jq -r --arg n "$1" --arg f "$2" '
    [.[] | select(.name == $n)
     | if $f == "x" then .position.x elif $f == "y" then .position.y
       else (.modes[] | select(.current) | if $f == "w" then .width else .height end) end] | first'
}
OX1="$(out_field HEADLESS-1 x)"; OY1="$(out_field HEADLESS-1 y)"
W="$(out_field HEADLESS-1 w)"; H="$(out_field HEADLESS-1 h)"
OX2="$(out_field HEADLESS-2 x)"
rig_assert_eq "$W $H" "1440 900" "HEADLESS-1 is 1440x900"
echo "layout: HEADLESS-1 at $OX1,$OY1 ${W}x$H, HEADLESS-2 at $OX2"

rig_spawn "$PROBE" toplevels >"$TMP/probe.out" 2>"$TMP/probe.err"
last_win() { jq -c --arg a "$1" 'select(.app_id == $a and (.closed | not))' "$TMP/probe.out" 2>/dev/null | tail -n 1; }
field() { last_win "$1" | jq -r ".$2"; }
geo() { echo "$(field "$1" x) $(field "$1" y) $(field "$1" width) $(field "$1" height) $(field "$1" output)"; }

start_win() { # APP COLOUR TITLE
  local app="$1"
  rig_spawn python3 desktop/docker/rig/ccwin.py --app-id "$app" --title "$3" --colour "$2" --size 400x300 >"$TMP/$app.out"
  rig_wait 'grep -q "^ready pid=" "$TMP/$app.out"' 20 || { cat "$TMP/$app.out" >&2; echo "$app did not start" >&2; exit 1; }
  rig_wait '[ -n "$(last_win "$app")" ] && [ "$(( $(field "$app" state) & 1 ))" -eq 1 ]' 20 \
    || { echo "$app never showed up focused" >&2; cat "$TMP/probe.out" >&2; exit 1; }
}

start_win "$APP" FF0000 CcWin
sleep 1
rig_assert_eq "$(geo "$APP")" "100 120 400 300 HEADLESS-1" "the window rule placed it, undecorated"

# Runs action $2 on window $1 and expects the compositor to take it.
act() {
  local out
  out="$("$PROBE" shell-action "$1" "$2" 2>>"$TMP/probe.err")"
  rig_assert_eq "$out" ok "shell-action $2 on $1 is accepted"
}
# Waits for the window's geometry to become `$3 $4 $5 $6 [$7]`.
expect_geo() { # APP MSG X Y W H [OUTPUT]
  local app="$1" msg="$2" want="$3 $4 $5 $6" nfields=4
  if [ -n "${7:-}" ]; then want="$want $7"; nfields=5; fi
  if ! rig_wait '[ "$(geo "$app" | cut -d" " -f1-$nfields)" = "$want" ]' 8; then
    echo "$msg: want '$want', got '$(geo "$app")'" >&2
    cat "$TMP/probe.out" >&2
    exit 1
  fi
  echo "ok: $msg = $(geo "$app")"
}

# 6: centre at the current size (400x300): ((W - w) / 2, (H - h) / 2) on the output.
act "$APP" 6
expect_geo "$APP" "action 6 centres the window" "$((OX1 + (W - 400) / 2))" "$((OY1 + (H - 300) / 2))" 400 300 HEADLESS-1

# 1, 2: left and right half, full height.
act "$APP" 1
expect_geo "$APP" "action 1 is the left half" "$OX1" "$OY1" "$((W / 2))" "$H" HEADLESS-1
act "$APP" 2
expect_geo "$APP" "action 2 is the right half" "$((OX1 + W / 2))" "$OY1" "$((W / 2))" "$H" HEADLESS-1

# 3, 4, 5: thirds, full height.
act "$APP" 3
expect_geo "$APP" "action 3 is the left third" "$OX1" "$OY1" "$((W / 3))" "$H" HEADLESS-1
act "$APP" 4
expect_geo "$APP" "action 4 is the middle third" "$((OX1 + W / 3))" "$OY1" "$((W / 3))" "$H" HEADLESS-1
act "$APP" 5
expect_geo "$APP" "action 5 is the right third" "$((OX1 + 2 * W / 3))" "$OY1" "$((W / 3))" "$H" HEADLESS-1

# Centre again, now at the third's size: the width and height it has.
CW="$(field "$APP" width)"; CH="$(field "$APP" height)"
act "$APP" 6
expect_geo "$APP" "action 6 centres a window of any size" "$((OX1 + (W - CW) / 2))" "$((OY1 + (H - CH) / 2))" "$CW" "$CH" HEADLESS-1

# 7, 8: the other output and back.
act "$APP" 7
rig_wait '[ "$(field "$APP" output)" = HEADLESS-2 ]' 8 || { echo "action 7 did not move it to HEADLESS-2: $(geo "$APP")" >&2; exit 1; }
[ "$(field "$APP" x)" -ge "$OX2" ] || { echo "action 7: x $(field "$APP" x) is not on HEADLESS-2 (starts at $OX2)" >&2; exit 1; }
echo "ok: action 7 moved it to $(geo "$APP")"
act "$APP" 8
rig_wait '[ "$(field "$APP" output)" = HEADLESS-1 ]' 8 || { echo "action 8 did not move it back to HEADLESS-1: $(geo "$APP")" >&2; exit 1; }
[ "$(field "$APP" x)" -lt "$OX2" ] || { echo "action 8: x $(field "$APP" x) is still on HEADLESS-2" >&2; exit 1; }
echo "ok: action 8 moved it to $(geo "$APP")"

# A number that is not an action is the invalid_action protocol error (code 0).
for bad in 0 9 99; do
  out="$("$PROBE" shell-action "$APP" "$bad" 2>>"$TMP/probe.err")"
  rig_assert_eq "$out" "protocol_error code=0 interface=$IFACE" "action $bad is the invalid_action error"
done

# An object that is not a window handle is the unknown_window protocol error (code 1).
out="$("$PROBE" shell-action-not-window "$APP" 6 2>>"$TMP/probe.err")"
rig_assert_eq "$out" "protocol_error code=1 interface=$IFACE" "an object that is not a window handle is the unknown_window error"

# The handle of a window that has closed (the user closed it while the shell
# was acting) is ignored: no error, and the connection is still alive.
start_win "$APP2" 0000FF CcTwo
rig_spawn "$PROBE" shell-action-stale "$APP2" 6 >"$TMP/stale.out" 2>>"$TMP/probe.err"
STALE_PID=$RIG_LAST_PID
rig_wait 'grep -q "^ready" "$TMP/stale.out"' 15 || { echo "the stale-handle probe never got the handle" >&2; exit 1; }
rig_key super+c # APP2 is the focused window
rig_wait '! kill -0 "$STALE_PID" 2>/dev/null' 15 || { echo "the stale-handle probe did not finish" >&2; cat "$TMP/stale.out" >&2; exit 1; }
rig_assert_eq "$(tail -n 1 "$TMP/stale.out")" ok "a closed window's handle is ignored and the connection lives on"

# The apps socket: a security-context socket is what an ordinary app gets.
APPS="$RIG_RUNTIME/wayland-apps"
rig_spawn "$PROBE" sandbox-socket "$APPS" >"$TMP/apps.out" 2>>"$TMP/probe.err"
rig_wait 'grep -q "^ready" "$TMP/apps.out"' 15 || { cat "$TMP/apps.out" "$TMP/probe.err" >&2; echo "no apps socket" >&2; exit 1; }
WAYLAND_DISPLAY="$APPS" "$PROBE" globals >"$TMP/apps.globals"
"$PROBE" globals >"$TMP/trusted.globals"
grep -qx wl_compositor "$TMP/apps.globals" || { cat "$TMP/apps.globals" >&2; echo "the apps socket lists no wl_compositor, so it is not working" >&2; exit 1; }
grep -qx "$IFACE" "$TMP/trusted.globals" || { cat "$TMP/trusted.globals" >&2; echo "the trusted socket has no $IFACE" >&2; exit 1; }
if grep -qx "$IFACE" "$TMP/apps.globals"; then
  echo "the apps socket lists $IFACE" >&2
  exit 1
fi
echo "ok: $IFACE is on the trusted socket and not on the apps socket"

# ---- the gap: labwc's halves keep rc.gap at the edges and between them; the
# thirds do the same. Split points W*k/3, half the gap either side of one.
GAP=10
cat >"$TMP/cfg/rc.xml" <<XML
<?xml version="1.0"?>
<labwc_config>
  <core><gap>$GAP</gap></core>
  <windowRules>
    <windowRule identifier="$APP" serverDecoration="no">
      <action name="MoveTo" x="100" y="120"/>
    </windowRule>
  </windowRules>
</labwc_config>
XML
rig_down
rig_up --trusted --outputs 2 --labwc-config "$TMP/cfg"
: >"$TMP/probe.out"
rig_spawn "$PROBE" toplevels >"$TMP/probe.out" 2>"$TMP/probe.err"
start_win "$APP" FF0000 CcWin
act "$APP" 1
expect_geo "$APP" "action 1 with gap $GAP" "$((OX1 + GAP))" "$((OY1 + GAP))" "$(((W - GAP) / 2 - GAP))" "$((H - 2 * GAP))" HEADLESS-1
for k in 0 1 2; do
  x1=$(( k == 0 ? GAP : (2 * (W * k / 3) + GAP) / 2 ))
  x2=$(( k == 2 ? W - GAP : (2 * (W * (k + 1) / 3) - GAP) / 2 ))
  act "$APP" "$((3 + k))"
  expect_geo "$APP" "action $((3 + k)) with gap $GAP" "$((OX1 + x1))" "$((OY1 + GAP))" "$((x2 - x1))" "$((H - 2 * GAP))" HEADLESS-1
done
echo "shell_control OK"

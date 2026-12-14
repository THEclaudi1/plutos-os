#!/usr/bin/env bash
# Guarantee G: when a virtual pointer or virtual keyboard object is destroyed,
# or its client disconnects for any reason including SIGKILL, every button and
# key that device still held is released through the seat: the focused client
# receives the release and the test hook's `state` reports 0 for vbuttons_down
# and vkeys_down.
# shellcheck disable=SC2016,SC2034
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

TMP="$(mktemp -d /tmp/cc-vinput.XXXXXX)"
trap 'rig_down; rm -rf "$TMP"' EXIT

: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"
APP=org.pikkoos.CcWin

cargo build --quiet --manifest-path core/Cargo.toml -p pikko-wl-protocols --example probe
PROBE="$PWD/core/target/debug/examples/probe"

export PIKKO_LABWC_TEST_SOCK="$TMP/hook.sock"
mkdir -p "$TMP/cfg"
cat >"$TMP/cfg/rc.xml" <<XML
<?xml version="1.0"?>
<labwc_config>
  <windowRules>
    <windowRule identifier="$APP">
      <action name="MoveTo" x="100" y="120"/>
    </windowRule>
  </windowRules>
</labwc_config>
XML
rig_up --trusted --labwc-config "$TMP/cfg"
rig_wait '[ -S "$PIKKO_LABWC_TEST_SOCK" ]' 10 || { echo "no test socket" >&2; exit 1; }

state() {
  python3 - "$PIKKO_LABWC_TEST_SOCK" <<'PY'
import socket
import sys

s = socket.socket(socket.AF_UNIX)
s.connect(sys.argv[1])
s.settimeout(5)
s.sendall(b"state\n")
buf = b""
while not buf.endswith(b"\n"):
    chunk = s.recv(4096)
    if not chunk:
        break
    buf += chunk
sys.stdout.write(buf.decode())
PY
}
field() { state | jq -r ".$1"; }

rig_spawn python3 desktop/docker/rig/ccwin.py --app-id "$APP" --title CcWin \
  --colour FF0000 --size 400x300 --log "$TMP/win.log" >"$TMP/win.out"
rig_wait 'grep -q "^ready pid=" "$TMP/win.out"' 20 || { cat "$TMP/win.out" >&2; echo "ccwin did not start" >&2; exit 1; }
sleep 0.5
# Pointer over the window (the click focuses it too); then clear the log.
"$PROBE" vptr-move 300 300
sleep 0.3
"$PROBE" vptr-hold clean 100 >/dev/null
sleep 0.5
: >"$TMP/win.log"
rig_assert_eq "$(field vbuttons_down)" 0 "nothing held at the start"
rig_assert_eq "$(field vkeys_down)" 0 "no key held at the start"

# ccwin logs GTK's button numbers: evdev 272 (BTN_LEFT) is GTK button 1.
# A virtual press only reaches the window under the pointer after a motion
# since the last virtual keyboard came and went (seen on stock labwc 0.9.3),
# so every pointer phase starts with one.
over_window() { "$PROBE" vptr-move 300 300; sleep 0.3; }

# wait_for_zero FIELD MSG: within 1 s the field is 0.
wait_zero() {
  rig_wait "[ \"\$(field $1)\" = 0 ]" 1 || { echo "$2: $1 is $(field "$1") after 1 s" >&2; cat "$TMP/win.log" >&2; exit 1; }
}
wait_log() { # LINE MSG
  rig_wait "grep -qx '$1' '$TMP/win.log'" 1 || { echo "$2: the window log never showed $1" >&2; cat "$TMP/win.log" >&2; exit 1; }
}

# ---- killed_virtual_pointer_client_releases_the_button
over_window
: >"$TMP/win.log"
"$PROBE" vptr-hold >"$TMP/hold.out" &
HOLD=$!
rig_wait 'grep -qx held "$TMP/hold.out"' 5 || { echo "vptr-hold never held" >&2; exit 1; }
rig_assert_eq "$(field vbuttons_down)" 1 "the pointer button is down while held"
wait_log press:1 "held button"
kill -9 "$HOLD"
wait "$HOLD" 2>/dev/null || true
wait_zero vbuttons_down "killed virtual pointer"
wait_log release:1 "killed virtual pointer"
echo "killed_virtual_pointer_client_releases_the_button OK"

# ---- killed_virtual_keyboard_client_releases_the_key
: >"$TMP/win.log"
"$PROBE" vkbd-hold 30 >"$TMP/hold.out" &
HOLD=$!
rig_wait 'grep -qx held "$TMP/hold.out"' 5 || { echo "vkbd-hold never held" >&2; exit 1; }
rig_assert_eq "$(field vkeys_down)" 1 "the key is down while held"
wait_log key-press:a "held key"
kill -9 "$HOLD"
wait "$HOLD" 2>/dev/null || true
wait_zero vkeys_down "killed virtual keyboard"
wait_log key-release:a "killed virtual keyboard"
echo "killed_virtual_keyboard_client_releases_the_key OK"

# ---- clean_destroy_releases_too
over_window
: >"$TMP/win.log"
"$PROBE" vptr-hold clean 1500 >"$TMP/hold.out" &
HOLD=$!
rig_wait 'grep -qx held "$TMP/hold.out"' 5 || { echo "vptr-hold never held" >&2; exit 1; }
rig_assert_eq "$(field vbuttons_down)" 1 "button down before the clean destroy"
wait_log press:1 "clean pointer destroy, held"
rig_wait 'grep -qx destroyed "$TMP/hold.out"' 5 || { echo "no clean destroy" >&2; exit 1; }
wait "$HOLD"
wait_zero vbuttons_down "clean pointer destroy"
wait_log release:1 "clean pointer destroy"

: >"$TMP/win.log"
"$PROBE" vkbd-hold 30 clean 1500 >"$TMP/hold.out" &
HOLD=$!
rig_wait 'grep -qx held "$TMP/hold.out"' 5 || { echo "vkbd-hold never held" >&2; exit 1; }
rig_assert_eq "$(field vkeys_down)" 1 "key down before the clean destroy"
wait_log key-press:a "clean keyboard destroy, held"
rig_wait 'grep -qx destroyed "$TMP/hold.out"' 5 || { echo "no clean destroy" >&2; exit 1; }
wait "$HOLD"
wait_zero vkeys_down "clean keyboard destroy"
wait_log key-release:a "clean keyboard destroy"
echo "clean_destroy_releases_too OK"

echo "vinput_release OK"

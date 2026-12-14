#!/usr/bin/env bash
# pikko_input_activity_v1: input from physical devices is reported, input from
# virtual devices never is. The rig has no physical device, so the test-hook
# build of labwc takes `hw key|motion|button` on PIKKO_LABWC_TEST_SOCK and runs
# the same pikko_activity_note() call the libinput handlers use; `state`
# answers {"last_hw_ms","vbuttons_down","vkeys_down"}. The libinput-to-handler
# glue is not reachable here (no devices) and is checked at the M1 VM run.
#
# Also: the shipped .deb has no test socket code (build check).
# shellcheck disable=SC2016,SC2034
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

TMP="$(mktemp -d /tmp/cc-activity.XXXXXX)"
trap 'rig_down; rm -rf "$TMP"' EXIT

: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"
APP=org.pikkoos.CcWin

cargo build --quiet --manifest-path core/Cargo.toml -p pikko-wl-protocols --example probe
PROBE="$PWD/core/target/debug/examples/probe"

# Build check: the normal build has no test socket code, the test build has.
DEB="$(find os/pikko-labwc/out -maxdepth 1 -name 'pikko-labwc_0.9.3-1pikko1_*.deb' | head -n 1)"
[ -n "$DEB" ] || { echo "no os/pikko-labwc/out/pikko-labwc_*.deb: run os/pikko-labwc/build-run.sh first" >&2; exit 1; }
mkdir -p "$TMP/ship"
dpkg-deb -x "$DEB" "$TMP/ship"
rig_assert_eq "$(grep -c -a PIKKO_LABWC_TEST_SOCK "$TMP/ship/usr/bin/labwc" || true)" 0 "the shipped labwc has no test socket code"
[ "$(grep -c -a PIKKO_LABWC_TEST_SOCK "$RIG_LABWC" || true)" -ge 1 ] || { echo "the test labwc has no test socket code: build with --test-hooks" >&2; exit 1; }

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

# hook LINE…: sends the lines on one connection, prints the answer to each
# `state`.
hook() {
  python3 - "$PIKKO_LABWC_TEST_SOCK" "$@" <<'PY'
import socket
import sys

s = socket.socket(socket.AF_UNIX)
s.connect(sys.argv[1])
s.settimeout(5)
lines = sys.argv[2:]
s.sendall(("\n".join(lines) + "\n").encode())
want = sum(1 for line in lines if line == "state")
buf = b""
while buf.count(b"\n") < want:
    chunk = s.recv(4096)
    if not chunk:
        break
    buf += chunk
sys.stdout.write(buf.decode())
PY
}
last_hw() { hook state | jq -r .last_hw_ms; }

# hook_timed FILE LINE: sends LINE, then prints how many ms passed until FILE
# had one more line; fails after 2 s.
hook_timed() {
  python3 - "$PIKKO_LABWC_TEST_SOCK" "$1" "$2" <<'PY'
import socket
import sys
import time

sock, path, line = sys.argv[1:4]
before = len(open(path).read().splitlines())
s = socket.socket(socket.AF_UNIX)
s.connect(sock)
t0 = time.monotonic()
s.sendall((line + "\n").encode())
while time.monotonic() - t0 < 2:
    if len(open(path).read().splitlines()) > before:
        print(int((time.monotonic() - t0) * 1000))
        sys.exit(0)
    time.sleep(0.001)
sys.exit(1)
PY
}

# ---- get_last_before_any_input_is_zero
"$PROBE" last >"$TMP/last0.out"
cat "$TMP/last0.out"
rig_assert_eq "$(jq -r .last.time_ms "$TMP/last0.out")" 0 "get_last before any input reports 0"
[ "$(jq -r .last.now_ms "$TMP/last0.out")" -gt 0 ] || { echo "now_ms is not a clock reading" >&2; exit 1; }
rig_assert_eq "$(last_hw)" 0 "state.last_hw_ms is 0 before any input"

# ---- hardware_events_are_reported
rig_spawn "$PROBE" activity >"$TMP/act.out" 2>"$TMP/act.err"
ACT_PID=$RIG_LAST_PID
rig_wait 'grep -q "^{\"last\"" "$TMP/act.out"' 10 || { cat "$TMP/act.err" >&2; echo "the probe never reported get_last" >&2; exit 1; }
ms="$(hook_timed "$TMP/act.out" "hw motion")" || { echo "no hardware_input within 2 s" >&2; cat "$TMP/act.err" >&2; exit 1; }
echo "hw motion reported after ${ms} ms"
[ "$ms" -le 50 ] || { echo "hardware_input took ${ms} ms, want <= 50" >&2; exit 1; }
rig_assert_eq "$(jq -c 'select(.hardware_input) | .hardware_input.kind' "$TMP/act.out" | tail -n 1)" 2 "hw motion is kind 2"
EVT_TIME="$(jq -c 'select(.hardware_input) | .hardware_input.time_ms' "$TMP/act.out" | tail -n 1)"
rig_assert_eq "$(last_hw)" "$EVT_TIME" "state.last_hw_ms is the event's time"
sleep 0.05
hook_timed "$TMP/act.out" "hw key" >/dev/null
sleep 0.05
hook_timed "$TMP/act.out" "hw button" >/dev/null
rig_assert_eq "$(jq -c 'select(.hardware_input) | .hardware_input.kind' "$TMP/act.out" | paste -sd, -)" "2,1,3" "motion, key, button come out as kinds 2,1,3"

# A later get_last sees the newest time.
"$PROBE" last >"$TMP/last1.out"
rig_assert_eq "$(jq -r .last.time_ms "$TMP/last1.out")" "$(last_hw)" "get_last agrees with state"
[ "$(jq -r .last.time_ms "$TMP/last1.out")" -gt 0 ] || { echo "get_last still reports 0" >&2; exit 1; }

# At most one hardware_input per 10 ms: a burst sent in one write is one event.
sleep 0.05
BEFORE="$(grep -c hardware_input "$TMP/act.out")"
hook "hw key" "hw key" "hw key" "hw key" >/dev/null
sleep 0.3
rig_assert_eq "$(( $(grep -c hardware_input "$TMP/act.out") - BEFORE ))" 1 "a burst inside 10 ms is one hardware_input"

# ---- virtual_pointer_motion_is_not_hardware
rig_spawn python3 desktop/docker/rig/ccwin.py --app-id "$APP" --title CcWin \
  --colour FF0000 --size 400x300 --log "$TMP/win.log" >"$TMP/win.out"
rig_wait 'grep -q "^ready pid=" "$TMP/win.out"' 20 || { cat "$TMP/win.out" >&2; echo "ccwin did not start" >&2; exit 1; }
sleep 0.5
: >"$TMP/win.log"
BEFORE_LINES="$(wc -l <"$TMP/act.out")"
BEFORE_HW="$(last_hw)"

# Negative control: a virtual click with the pointer away from the window
# does not reach it, so the move below is what puts the pointer over it.
"$PROBE" vptr-hold clean 200 >"$TMP/hold0.out"
sleep 0.3
if grep -q '^press:1$' "$TMP/win.log"; then
  echo "the pointer started over the window; the control is void" >&2
  exit 1
fi
"$PROBE" vptr-move 300 300
sleep 0.3
# Positive control: the move worked, a virtual click now lands on the window
# (ccwin logs GTK button 1 for evdev 272).
"$PROBE" vptr-hold clean 200 >"$TMP/hold1.out"
rig_wait 'grep -q "^press:1$" "$TMP/win.log"' 5 || { echo "the virtual pointer did not move onto the window" >&2; cat "$TMP/win.log" >&2; exit 1; }

rig_assert_eq "$(wc -l <"$TMP/act.out")" "$BEFORE_LINES" "virtual pointer motion and click produced no hardware_input"
rig_assert_eq "$(last_hw)" "$BEFORE_HW" "state.last_hw_ms did not move for virtual input"
kill -0 "$ACT_PID" 2>/dev/null || { echo "the activity probe died" >&2; exit 1; }

echo "--- activity output"; cat "$TMP/act.out"
echo "input_activity OK"

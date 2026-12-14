#!/usr/bin/env bash
# The helper's virtual input on the Pikko desktop (Task 29). The practice mail
# page and a plain window (ccwin, which logs buttons, keys and motion); the
# helper runs with `--fake-guard FILE` standing in for the shell and stays up
# between requests (helper_session.py).
#   xkb_lookup_matches_the_fixture_layouts   (cargo test, on Linux)
#   type_into_practice_entry
#   ctrl_a_selects_all
#   click_moves_pointer_and_clicks_send
#   drag_moves_in_steps
#   point_outside_layout_is_refused
#   tamil_goes_in_through_insert_text_or_is_refused   (R21; the spike's result)
#   killed_helper_releases_held_buttons_and_keys      (guarantee G of Task 8a)
# The long type cut by the pause latch is Task 34's (it needs the shell).
# shellcheck disable=SC2016,SC2034
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

TMP="$(mktemp -d /tmp/cc-input.XXXXXX)"
SESS_PID=""
SESS2_PID=""
# shellcheck disable=SC2154
trap 'rc=$?; [ "$rc" -eq 0 ] || { echo "--- helper stderr"; tail -n 40 "$TMP/sess.err" "$TMP/sess2.err" >&2 2>/dev/null; echo "--- labwc log"; tail -n 30 "$RIG_OUT/labwc.log" >&2; }; exec 7>&- 8<&- 9>&- 10<&- 2>/dev/null; [ -z "$SESS_PID" ] || kill "$SESS_PID" 2>/dev/null || true; [ -z "$SESS2_PID" ] || kill "$SESS2_PID" 2>/dev/null || true; rig_down; rm -rf "$TMP"' EXIT

: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"
PRACTICE=org.pikkoos.CcPractice
WIN=org.pikkoos.CcWin

cargo build --quiet --manifest-path core/Cargo.toml -p pikko-wl-protocols --example probe
cargo build --quiet --manifest-path core/Cargo.toml -p pikko-input-helper --features test-hooks --bins

# ---- xkb_lookup_matches_the_fixture_layouts
cargo test --quiet --manifest-path core/Cargo.toml -p pikko-input-helper --features test-hooks --bin pikko-input-helper -- xkb_lookup_matches_the_fixture_layouts tamil_is_not_on_a_latin_layout
echo "xkb_lookup_matches_the_fixture_layouts OK"

PROBE="$PWD/core/target/debug/examples/probe"
HELPER="$PWD/core/target/debug/pikko-input-helper"

export PIKKO_LABWC_TEST_SOCK="$TMP/hook.sock"
mkdir -p "$TMP/cfg"
cat >"$TMP/cfg/rc.xml" <<XML
<?xml version="1.0"?>
<labwc_config>
  <windowRules>
    <windowRule identifier="$PRACTICE">
      <action name="MoveTo" x="100" y="60"/>
    </windowRule>
    <windowRule identifier="$WIN">
      <action name="MoveTo" x="700" y="100"/>
    </windowRule>
  </windowRules>
</labwc_config>
XML

export GTK_A11Y=atspi
rig_up --trusted --labwc-config "$TMP/cfg"
rig_wait '[ -S "$PIKKO_LABWC_TEST_SOCK" ]' 10 || { echo "no test socket" >&2; exit 1; }
export XDG_SESSION_TYPE=wayland HOME="$TMP/home"
mkdir -p "$HOME"

rig_spawn "$PROBE" toplevels >"$TMP/probe.out" 2>"$TMP/probe.err"
last_win() { jq -c --arg a "$1" 'select(.app_id == $a)' "$TMP/probe.out" 2>/dev/null | tail -n 1; }
field() { last_win "$1" | jq -r ".$2"; }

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
hook() { state | jq -r ".$1"; }

# The plain window first, the practice page after it: the page has focus.
rig_spawn python3 desktop/docker/rig/ccwin.py --app-id "$WIN" --title CcWin --colour 336699 --size 400x300 \
  --log "$TMP/win.log" --log-motion >"$TMP/win.out"
rig_wait 'grep -q "^ready pid=" "$TMP/win.out"' 20 || { cat "$TMP/win.out" >&2; echo "ccwin did not start" >&2; exit 1; }
rig_spawn python3 desktop/docker/rig/practice/practice_app.py --page mail --log "$TMP/practice.log" >"$TMP/mail.out" 2>&1
PAGE_PID="$RIG_LAST_PID"
rig_wait 'grep -q "^ready" "$TMP/mail.out"' 30 || { cat "$TMP/mail.out" >&2; echo "mail page did not start" >&2; exit 1; }
rig_wait '[ -n "$(last_win "$PRACTICE")" ] && [ -n "$(last_win "$WIN")" ]' 20 \
  || { cat "$TMP/probe.out" "$TMP/probe.err" >&2; echo "the compositor never listed both windows" >&2; exit 1; }
sleep 1

# Window-relative extents of the widgets (AT-SPI), plus the window's place.
python3 desktop/docker/rig/atspi_record.py mail "$TMP/mail.json" --pid "$PAGE_PID" --extents
centre() { # NAME -> "x y" in layout points (the window's client origin + the extents)
  local px py w h
  px="$(field "$PRACTICE" x)"; py="$(field "$PRACTICE" y)"
  w="$(jq -r ".extents.\"$1\".width" "$TMP/mail.json")"; h="$(jq -r ".extents.\"$1\".height" "$TMP/mail.json")"
  echo "$(( px + $(jq -r ".extents.\"$1\".x" "$TMP/mail.json") + ${w%.*} / 2 )) $(( py + $(jq -r ".extents.\"$1\".y" "$TMP/mail.json") + ${h%.*} / 2 ))"
}
echo "Subject at $(centre Subject), Send at $(centre Send)"

# One helper for the rest of the test; requests go in on fd 7, answers come out on fd 8.
echo '{}' >"$TMP/guard.json"
mkfifo "$TMP/sess.in" "$TMP/sess.out"
python3 desktop/docker/rig/helper_session.py "$HELPER" --fake-guard "$TMP/guard.json" <"$TMP/sess.in" >"$TMP/sess.out" 2>"$TMP/sess.err" &
SESS_PID=$!
exec 7>"$TMP/sess.in" 8<"$TMP/sess.out"
ask() { printf '%s\n' "$1" >&7; IFS= read -r -t 60 ANSWER <&8; }
perform() { ask "{\"op\":\"perform\",\"action\":$1}"; }
click_at() { # X Y: a left click; ANSWER is the helper's answer
  perform "{\"kind\":\"click\",\"target\":{\"point\":{\"x\":$1,\"y\":$2}},\"button\":\"left\",\"count\":1}"
}
type_text() { perform "$(jq -cn --arg t "$1" '{kind:"type",text:$t}')"; }
press() { perform "{\"kind\":\"press\",\"combo\":\"$1\"}"; }
answer_kind() { printf '%s' "$ANSWER" | jq -r .kind; }
subject_text() { python3 desktop/docker/rig/atspi_act.py text Subject --pid "$PAGE_PID"; }
want_done() { rig_assert_eq "$(answer_kind)" "done" "$1 (helper said: $ANSWER)"; }

# ---- type_into_practice_entry
read -r SX SY <<<"$(centre Subject)"
click_at "$SX" "$SY"; want_done "click into the Subject entry"
sleep 0.3
type_text hello; want_done "type hello"
rig_wait '[ "$(subject_text)" = hello ]' 5 || { echo "the Subject entry holds '$(subject_text)', want hello" >&2; cat "$TMP/practice.log" >&2; exit 1; }
rig_assert_eq "$(subject_text)" hello "type_into_practice_entry: the entry reads back hello through AT-SPI"
echo "type_into_practice_entry OK"

# ---- ctrl_a_selects_all
press cmd+a; want_done "cmd+a"
sleep 0.2
type_text X; want_done "type X over the selection"
rig_wait '[ "$(subject_text)" = X ]' 5 || { echo "after cmd+a and X the entry holds '$(subject_text)', want X" >&2; exit 1; }
echo "ctrl_a_selects_all OK"

# ---- click_moves_pointer_and_clicks_send
: >"$TMP/practice.log"
read -r BX BY <<<"$(centre Send)"
click_at "$BX" "$BY"; want_done "click Send"
rig_wait 'grep -qx "click:Send" "$TMP/practice.log"' 5 || { echo "the practice log never showed click:Send" >&2; cat "$TMP/practice.log" >&2; exit 1; }
echo "click_moves_pointer_and_clicks_send OK"

# ---- drag_moves_in_steps
HW_BEFORE="$(hook last_hw_ms)"
: >"$TMP/win.log"
perform '{"kind":"drag","from":{"x":800,"y":150},"to":{"x":1000,"y":300}}'; want_done "drag"
sleep 0.3
MOTIONS="$(awk '/^press:1$/{on=1;next} /^release:1$/{on=0} on && /^motion$/{n++} END{print n+0}' "$TMP/win.log")"
echo "motions between press and release: $MOTIONS"
[ "$MOTIONS" -ge 5 ] || { echo "the drag moved in $MOTIONS steps, want at least 5" >&2; cat "$TMP/win.log" >&2; exit 1; }
grep -qx 'release:1' "$TMP/win.log" || { echo "the drag never released" >&2; cat "$TMP/win.log" >&2; exit 1; }
rig_assert_eq "$(hook last_hw_ms)" "$HW_BEFORE" "no motion of the drag counted as hardware"
rig_assert_eq "$(hook vbuttons_down)" 0 "nothing held after the drag"
echo "drag_moves_in_steps OK"

# ---- point_outside_layout_is_refused
: >"$TMP/win.log"; : >"$TMP/practice.log"
click_at 9000 50
rig_assert_eq "$(answer_kind)" error "a click outside every screen is refused"
rig_assert_eq "$(printf '%s' "$ANSWER" | jq -r '.value.detail')" "That spot isn't on any screen." "in plain words"
perform '{"kind":"drag","from":{"x":800,"y":150},"to":{"x":9000,"y":300}}'
rig_assert_eq "$(answer_kind)" error "a drag that ends outside is refused"
sleep 0.3
[ ! -s "$TMP/win.log" ] && [ ! -s "$TMP/practice.log" ] || { echo "something moved or clicked on a refused point" >&2; cat "$TMP/win.log" "$TMP/practice.log" >&2; exit 1; }
echo "point_outside_layout_is_refused OK"

# ---- tamil_goes_in_through_insert_text_or_is_refused
# Step 0 spike: does a GTK 4 Gtk.Entry accept EditableText.InsertText? Asked
# straight through AT-SPI on an empty field, then the field is emptied again.
click_at "$SX" "$SY"; want_done "click into the Subject entry again"
press cmd+a; want_done "select all"
press backspace; want_done "clear the field"
rig_assert_eq "$(subject_text)" "" "the field is empty before the spike"
SPIKE="$(python3 desktop/docker/rig/atspi_act.py spike Subject --pid "$PAGE_PID")"
echo "SPIKE (GTK 4 Gtk.Entry, EditableText.InsertText): $SPIKE"
# Pinned (R21): a GTK 4 entry accepts EditableText.InsertText, so Tamil goes in.
# If a GTK update changes that, this says so before anything else does.
rig_assert_eq "${SPIKE%% *}" accepted "the Step 0 spike result"
if [ "$(subject_text)" != "" ]; then
  click_at "$SX" "$SY"; press cmd+a; press backspace; want_done "clear the field after the spike"
fi
rig_assert_eq "$(subject_text)" "" "the field is empty again"
type_text "தமிழ்"
echo "Type 'தமிழ்' -> $ANSWER"
case "$SPIKE" in
  accepted*)
    want_done "Tamil goes in through InsertText"
    rig_assert_eq "$(subject_text)" "தமிழ்" "the entry holds the Tamil text"
    ;;
  *)
    rig_assert_eq "$(answer_kind)" error "Tamil is refused when InsertText is"
    rig_assert_eq "$(printf '%s' "$ANSWER" | jq -r '.value.detail')" "I can't type that here." "in plain words"
    rig_assert_eq "$(subject_text)" "" "and nothing was typed"
    ;;
esac
# Mixed text where the Tamil can't go in types nothing at all: a window with
# no text field focused (ccwin) refuses the whole thing.
click_at 800 150; want_done "focus the plain window"
type_text "ab தமிழ்"
rig_assert_eq "$(answer_kind)" error "Tamil with nowhere to put it is refused"
rig_assert_eq "$(printf '%s' "$ANSWER" | jq -r '.value.detail')" "I can't type that here." "in plain words"
echo "tamil_goes_in_through_insert_text_or_is_refused OK"

# ---- killed_helper_releases_held_buttons_and_keys
# A second helper, slow on purpose (test hooks): a drag that takes seconds and
# a key chord whose keys stay down for a second and a half each.
exec 7>&- 8<&-
kill "$SESS_PID" 2>/dev/null || true; wait "$SESS_PID" 2>/dev/null || true; SESS_PID=""
start_slow() {
  rm -f "$TMP/sess2.in" "$TMP/sess2.out"
  mkfifo "$TMP/sess2.in" "$TMP/sess2.out"
  PIKKO_HELPER_DRAG_STEP_MS=400 PIKKO_HELPER_KEY_HOLD_MS=1500 \
    python3 desktop/docker/rig/helper_session.py "$HELPER" --fake-guard "$TMP/guard.json" <"$TMP/sess2.in" >"$TMP/sess2.out" 2>"$TMP/sess2.err" &
  SESS2_PID=$!
  exec 9>"$TMP/sess2.in" 10<"$TMP/sess2.out"
}
kill_helper() { # kills the helper child of the session script, with SIGKILL
  local kid
  kid="$(pgrep -P "$SESS2_PID" -f pikko-input-helper | head -n 1)"
  [ -n "$kid" ] || { echo "no helper process under the session script" >&2; exit 1; }
  kill -9 "$kid"
}
wait_zero() { rig_wait "[ \"\$(hook $1)\" = 0 ]" 1 || { echo "$2: $1 is $(hook "$1") after 1 s" >&2; cat "$TMP/win.log" >&2; exit 1; }; }

start_slow
: >"$TMP/win.log"
printf '%s\n' '{"op":"perform","action":{"kind":"drag","from":{"x":800,"y":150},"to":{"x":1000,"y":300}}}' >&9
rig_wait '[ "$(hook vbuttons_down)" = 1 ]' 10 || { echo "the drag never held the button down" >&2; exit 1; }
grep -qx 'press:1' "$TMP/win.log" || rig_wait 'grep -qx "press:1" "$TMP/win.log"' 3 || { echo "the window never saw the press" >&2; exit 1; }
kill_helper
wait_zero vbuttons_down "killed during a drag"
rig_wait 'grep -qx "release:1" "$TMP/win.log"' 1 || { echo "killed during a drag: the window log never showed the release" >&2; cat "$TMP/win.log" >&2; exit 1; }
exec 9>&- 10<&-
kill "$SESS2_PID" 2>/dev/null || true; wait "$SESS2_PID" 2>/dev/null || true

start_slow
: >"$TMP/win.log"
printf '%s\n' '{"op":"perform","action":{"kind":"press","combo":"cmd+c"}}' >&9
rig_wait '[ "$(hook vkeys_down)" -ge 1 ]' 10 || { echo "the chord never held a key down" >&2; exit 1; }
rig_wait 'grep -q "^key-press:" "$TMP/win.log"' 3 || { echo "the window never saw a key press" >&2; cat "$TMP/win.log" >&2; exit 1; }
kill_helper
wait_zero vkeys_down "killed during a held key"
rig_wait 'grep -q "^key-release:" "$TMP/win.log"' 1 || { echo "killed during a held key: the window log never showed the release" >&2; cat "$TMP/win.log" >&2; exit 1; }
echo "killed_helper_releases_held_buttons_and_keys OK"

echo "input OK"

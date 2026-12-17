#!/usr/bin/env bash
# The helper's elements on the Pikko desktop (Task 19). The practice sign-in
# page and a second window with the KeePassXC app id (ccwin); the helper runs
# with `--fake-guard FILE` standing in for the shell, and stays up between
# requests (helper_session.py), so the window list is its live one.
#   password_box_is_a_must_hide_element_with_the_right_frame
#   keepass_window_is_hidden_whole
#   window_moved_between_reads_is_read_at_the_new_place
# and, on the way: element_at and focused agree, and a locked guard refuses.
# shellcheck disable=SC2016,SC2034
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

TMP="$(mktemp -d /tmp/cc-elements.XXXXXX)"
SESS_PID=""
# shellcheck disable=SC2154
trap 'rc=$?; [ "$rc" -eq 0 ] || { echo "--- helper stderr"; tail -n 40 "$TMP/sess.err" >&2; echo "--- labwc log"; tail -n 30 "$RIG_OUT/labwc.log" >&2; }; exec 7>&- 8<&- 2>/dev/null; [ -z "$SESS_PID" ] || kill "$SESS_PID" 2>/dev/null; rig_down; rm -rf "$TMP"' EXIT

: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"
PRACTICE=org.pikkoos.CcPractice
KEEPASS=org.keepassxc.KeePassXC

cargo build --quiet --manifest-path core/Cargo.toml -p pikko-wl-protocols --example probe
cargo build --quiet --manifest-path core/Cargo.toml -p pikko-input-helper --features test-hooks --bins
PROBE="$PWD/core/target/debug/examples/probe"
HELPER="$PWD/core/target/debug/pikko-input-helper"

mkdir -p "$TMP/cfg"
cat >"$TMP/cfg/rc.xml" <<XML
<?xml version="1.0"?>
<labwc_config>
  <windowRules>
    <windowRule identifier="$PRACTICE">
      <action name="MoveTo" x="100" y="60"/>
    </windowRule>
    <windowRule identifier="$KEEPASS">
      <action name="MoveTo" x="700" y="100"/>
    </windowRule>
  </windowRules>
  <keyboard>
    <keybind key="W-m"><action name="MoveTo" x="400" y="300"/></keybind>
  </keyboard>
</labwc_config>
XML

export GTK_A11Y=atspi
rig_up --trusted --labwc-config "$TMP/cfg"
export XDG_SESSION_TYPE=wayland HOME="$TMP/home"
mkdir -p "$HOME"

rig_spawn "$PROBE" toplevels >"$TMP/probe.out" 2>"$TMP/probe.err"
# Newest update of the window with app id $1 (empty until one arrived); field of it.
last_win() { jq -c --arg a "$1" 'select(.app_id == $a)' "$TMP/probe.out" 2>/dev/null | tail -n 1; }
field() { last_win "$1" | jq -r ".$2"; }

# The KeePassXC-looking window first, the practice page after it: the page has focus.
rig_spawn python3 desktop/docker/rig/ccwin.py --app-id "$KEEPASS" --title KeePassXC --colour 336699 --size 400x300 >"$TMP/keepass.out"
rig_wait 'grep -q "^ready pid=" "$TMP/keepass.out"' 20 || { cat "$TMP/keepass.out" >&2; echo "the KeePassXC-id window did not start" >&2; exit 1; }
rig_wait '[ -n "$(last_win "$KEEPASS")" ]' 20 || { cat "$TMP/probe.out" "$TMP/probe.err" >&2; echo "the compositor never listed the KeePassXC-id window" >&2; exit 1; }

rig_spawn python3 desktop/docker/rig/practice/practice_app.py --page login >"$TMP/login.out" 2>&1
PAGE_PID="$RIG_LAST_PID"
rig_wait 'grep -q "^ready" "$TMP/login.out"' 30 || { cat "$TMP/login.out" >&2; echo "login page did not start" >&2; exit 1; }
rig_wait '[ -n "$(last_win "$PRACTICE")" ] && [ "$(( $(field "$PRACTICE" state) & 1 ))" -eq 1 ]' 20 \
  || { cat "$TMP/probe.out" "$TMP/probe.err" >&2; echo "the practice page never showed up focused" >&2; exit 1; }
sleep 1

# The window-relative extents AT-SPI gives the Password entry (Task 27/29 use the same).
python3 desktop/docker/rig/atspi_record.py login "$TMP/login.json" --pid "$PAGE_PID" --extents
REL_X="$(jq -r .extents.Password.x "$TMP/login.json")"
REL_Y="$(jq -r .extents.Password.y "$TMP/login.json")"
REL_W="$(jq -r .extents.Password.width "$TMP/login.json")"
REL_H="$(jq -r .extents.Password.height "$TMP/login.json")"
echo "Password entry, window-relative: $REL_X $REL_Y $REL_W $REL_H"

# One helper for the rest of the test; requests go in on fd 7, answers come out on fd 8.
echo '{}' >"$TMP/guard.json"
mkfifo "$TMP/sess.in" "$TMP/sess.out"
python3 desktop/docker/rig/helper_session.py "$HELPER" --fake-guard "$TMP/guard.json" <"$TMP/sess.in" >"$TMP/sess.out" 2>"$TMP/sess.err" &
SESS_PID=$!
exec 7>"$TMP/sess.in" 8<"$TMP/sess.out"
ask() { printf '%s\n' "$1" >&7; IFS= read -r -t 60 ANSWER <&8; }
pw_frame() { # the listed password box's frame: "x y w h"
  ask '{"op":"elements"}' || return 1
  printf '%s' "$ANSWER" | jq -r '.value[]? | select(.role == "AXSecureTextField") | "\(.frame.x + 0) \(.frame.y + 0) \(.frame.width + 0) \(.frame.height + 0)"' | head -n 1
}
want_pw_frame() { echo "$(( $(field "$PRACTICE" x) + REL_X )) $(( $(field "$PRACTICE" y) + REL_Y )) $REL_W $REL_H"; }

# ---- password_box_is_a_must_hide_element_with_the_right_frame
ask '{"op":"elements"}' || { echo "the helper did not answer elements" >&2; exit 1; }
echo "$ANSWER" | head -c 600; echo
rig_assert_eq "$(printf '%s' "$ANSWER" | jq -r .kind)" elements "elements answers with a list"
PW="$(printf '%s' "$ANSWER" | jq -c '[.value[] | select(.role == "AXSecureTextField")]')"
rig_assert_eq "$(printf '%s' "$PW" | jq length)" 1 "one password box is listed"
rig_assert_eq "$(printf '%s' "$PW" | jq -r '.[0].secure')" true "the password box is secure (must-hide)"
rig_assert_eq "$(printf '%s' "$ANSWER" | jq -r '.value[0].secure')" true "must-hide elements come first"
rig_assert_eq "$(pw_frame)" "$(want_pw_frame)" "the password box's frame is the window's rect plus AT-SPI's extents"

# A pixel probe: put some text in the box and see where the screen changed.
# Tab moves focus from Username to Password (GTK 4 has no AT-SPI GrabFocus here).
rig_key Tab
sleep 0.7
ask '{"op":"capture","window":null}'; printf '%s' "$ANSWER" >"$TMP/cap-a.json"
rig_type aaaaaa
sleep 0.7
ask '{"op":"capture","window":null}'; printf '%s' "$ANSWER" >"$TMP/cap-b.json"
FRAME="$(pw_frame)"
# shellcheck disable=SC2086 # the frame is four numbers for argv
python3 - "$TMP/cap-a.json" "$TMP/cap-b.json" $FRAME <<'PY'
import base64, io, json, sys
from PIL import Image, ImageChops

def load(path):
    a = json.load(open(path))
    assert a["kind"] == "capture", str(a)[:300]
    v = a["value"]
    return Image.open(io.BytesIO(base64.b64decode(v["png"]))).convert("RGB"), v["origin"], v["scale"]

a, origin, scale = load(sys.argv[1])
b, _, _ = load(sys.argv[2])
fx, fy, fw, fh = (float(v) for v in sys.argv[3:7])
diff = ImageChops.difference(a, b).convert("L").point(lambda v: 255 if v > 24 else 0)
box = diff.getbbox()
if box is None:
    sys.exit("the capture did not change when text went into the password box")
left, top, right, bottom = (origin["x"] + box[0] / scale, origin["y"] + box[1] / scale,
                            origin["x"] + box[2] / scale, origin["y"] + box[3] / scale)
print(f"changed pixels (layout points): {left:.0f},{top:.0f} to {right:.0f},{bottom:.0f}; frame {fx:.0f},{fy:.0f} {fw:.0f}x{fh:.0f}")
slack = 2.0
if not (left >= fx - slack and top >= fy - slack and right <= fx + fw + slack and bottom <= fy + fh + slack):
    sys.exit("the pixels that changed are not inside the listed frame")
if (right - left) < 10:
    sys.exit("too little changed to be the typed text")
print("pixel probe: the typed text is inside the frame")
PY

# element_at the middle of the frame, and focused, both name the password box.
read -r FX FY FW FH <<<"$FRAME"
ask "{\"op\":\"element_at\",\"at\":{\"x\":$(( ${FX%.*} + ${FW%.*} / 2 )),\"y\":$(( ${FY%.*} + ${FH%.*} / 2 ))}}"
rig_assert_eq "$(printf '%s' "$ANSWER" | jq -r '.value.role')" AXSecureTextField "element_at the middle of the box is the box"
ask '{"op":"focused"}'
rig_assert_eq "$(printf '%s' "$ANSWER" | jq -r '.value.role')" AXSecureTextField "focused is the password box after Tab"

# ---- keepass_window_is_hidden_whole
ask '{"op":"elements"}'
KP="$(printf '%s' "$ANSWER" | jq -c --arg b "$KEEPASS" '[.value[] | select(.app_bundle == $b)]')"
rig_assert_eq "$(printf '%s' "$KP" | jq length)" 1 "the KeePassXC-id window is one element"
rig_assert_eq "$(printf '%s' "$KP" | jq -r '.[0].secure')" true "and it is must-hide"
rig_assert_eq "$(printf '%s' "$KP" | jq -r '.[0].role')" AXWindow "it stands for the whole window"
rig_assert_eq "$(printf '%s' "$KP" | jq -r '.[0].frame | "\(.x + 0) \(.y + 0) \(.width + 0) \(.height + 0)"')" \
  "$(field "$KEEPASS" x) $(field "$KEEPASS" y) $(field "$KEEPASS" width) $(field "$KEEPASS" height)" "its frame is the window's compositor rect"

# ---- a locked guard refuses in plain words (and the file is read again each call)
echo '{"locked":true}' >"$TMP/guard.json"
ask '{"op":"elements"}'
rig_assert_eq "$(printf '%s' "$ANSWER" | jq -r .kind)" error "a locked screen is refused"
rig_assert_eq "$(printf '%s' "$ANSWER" | jq -r '.value.detail')" "Your screen is locked, so I stopped." "in plain words"
echo '{}' >"$TMP/guard.json"

# ---- window_moved_between_reads_is_read_at_the_new_place
BEFORE="$(field "$PRACTICE" x) $(field "$PRACTICE" y)"
rig_key super+m
rig_wait '[ "$(field "$PRACTICE" x) $(field "$PRACTICE" y)" != "$BEFORE" ]' 15 \
  || { echo "the practice window did not move" >&2; cat "$TMP/probe.out" >&2; exit 1; }
echo "the practice window moved: $BEFORE -> $(field "$PRACTICE" x) $(field "$PRACTICE" y)"
# The helper's list follows the compositor's events; give it a moment, then it must agree.
rig_wait '[ "$(pw_frame)" = "$(want_pw_frame)" ]' 15 \
  || { echo "after the move the box is at '$(pw_frame)', want '$(want_pw_frame)'" >&2; exit 1; }
rig_assert_eq "$(pw_frame)" "$(want_pw_frame)" "the password box is read at the window's new place"
[ "$(pw_frame)" != "$FRAME" ] || { echo "the frame did not change with the window" >&2; exit 1; }

echo "elements OK"

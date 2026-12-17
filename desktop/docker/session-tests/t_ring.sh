#!/usr/bin/env bash
# Session test: the card when something rings (docs/superpowers/specs/2026-12-17-clock-design.md),
# with the real pikko-ringer. Its sound is the rig's stand-ins.
# - It is over a full-screen window and doesn't take the keyboard: what is typed goes on into the
#   window. Super+P puts the keyboard on it, Esc gives it back and stops nothing; Super+P, Enter
#   stops it.
# - The assistant can't press it (it is among the protected rectangles), and no other surface of
#   the shell may answer for it.
# - Focus doesn't hold it back. While presenting it is there without the name.
# - A locked screen has no card (pikko-lock shows what rings itself). Unlocked, it is back.
# - What was missed stays until OK.
# - It goes when the ringer dies and is back when the ringer is. A page whose web process died is
#   made again with what rings.
# - The ringer hears from the shell about 12 or 24 hours, the battery and the lid.
# rig_wait takes its command in single quotes on purpose; it is eval'd later.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh
# shellcheck source=../rig/ringer.sh
. desktop/docker/rig/ringer.sh
# shellcheck source=shell.sh
. desktop/docker/session-tests/shell.sh
trap rig_down EXIT

shell_build
ringer_build
cargo build -q --manifest-path desktop/Cargo.toml --locked -p pikko-shell --bin pikko-shellctl
SHELLCTL="$PWD/desktop/target/debug/pikko-shellctl"

# labwc with the shipped keys; their pikko-shellctl is the one just built.
LABWC_DIR="$(mktemp -d /tmp/pikko-labwc.XXXXXX)"
cp -R desktop/session/data/labwc/. "$LABWC_DIR/"
sed -i "s#command=\"/usr/bin/pikko-shellctl #command=\"$SHELLCTL #" "$LABWC_DIR/rc.xml" "$LABWC_DIR/menu.xml"
rig_up --labwc-config "$LABWC_DIR"
export XDG_DATA_HOME="$RIG_RUNTIME/data"
CLOCK="$XDG_DATA_HOME/pikko/clock"
rm -f "$RIG_OUT"/wpctl.* "$RIG_OUT"/pw-play.*

# A laptop with its lid open, plugged in.
rig_mock_start upower
upower() { # PROPERTY true|false
  python3 - "$@" <<'PY'
import sys

import dbus

up = dbus.SystemBus().get_object("org.freedesktop.UPower", "/org/freedesktop/UPower")
mock = dbus.Interface(up, "org.freedesktop.DBus.Mock")
change = {sys.argv[1]: dbus.Boolean(sys.argv[2] == "true", variant_level=1)}
mock.UpdateProperties("org.freedesktop.UPower", change)
PY
}
python3 - <<'PY'
import dbus

up = dbus.SystemBus().get_object("org.freedesktop.UPower", "/org/freedesktop/UPower")
dbus.Interface(up, "org.freedesktop.DBus.Mock").SetupDisplayDevice(
    dbus.UInt32(2), dbus.UInt32(2), dbus.Double(82.0), dbus.Double(41.0), dbus.Double(50.0),
    dbus.Double(5.0), dbus.Int64(3600), dbus.Int64(0), True, "battery-good-symbolic", dbus.UInt32(1),
)
PY
upower OnBattery false
upower LidIsPresent true

ringer_start
shell_start

ring_windows() { shell_json 'sum(x["kind"] == "ringing" and x["visible"] for x in s["surfaces"])'; }
# The names of the shell's own accessibility tree, as "role:name" lines.
shell_names() {
  rig_atspi_dump | python3 -c '
import json, sys

def walk(n, inside):
    inside = inside or (n["role"] == "application" and "pikko" in n["name"].lower())
    if inside and n["name"]:
        yield n["role"] + ":" + n["name"]
    for c in n.get("children", []):
        yield from walk(c, inside)

print("\n".join(walk(json.load(sys.stdin), False)))'
}
card_says() { [ "$(ring_windows)" = 1 ] && shell_names | grep -qF -- "$1"; }
expect_card() { # TEXT WHAT
  rig_wait "card_says $(printf %q "$1")" 15 || {
    tail -20 "$RIG_OUT/shell.log" >&2
    shell_names >&2 || true
    rig_assert_eq "$(ring_windows) card(s)" "a card with $1" "$2"
  }
}
expect_no_card() { # WHAT
  rig_wait '[ "$(ring_windows)" = 0 ]' 10 || rig_assert_eq "$(ring_windows)" 0 "$1"
}
hold() { # REASON true|false
  gdbus call --session -d org.pikkoos.Shell -o /org/pikkoos/ShellTest1 \
    -m org.pikkoos.ShellTest1.SetHold "$1" "$2" >/dev/null
}
typed() { cat "$RIG_OUT/typed.txt" 2>/dev/null || true; }
expect_typed() { # TEXT WHAT
  rig_wait "[ \"\$(typed)\" = $(printf %q "$1") ]" 5 || rig_assert_eq "$(typed)" "$1" "$2"
}

rig_assert_eq "$(ring_windows)" 0 "no card while nothing rings"

# ------------------------------------------------- over a full-screen window
rig_spawn python3 desktop/docker/rig/testapp.py --fullscreen --record "$RIG_OUT/typed.txt" "A film" \
  >"$RIG_OUT/testapp.log" 2>&1
rig_wait 'rig_shot film && [ "$(rig_pixel film 100 2)" = "#13579B" ]' 20 ||
  rig_assert_eq "$(rig_pixel film 100 2)" "#13579B" "a window over the whole screen"
rig_type "one"
expect_typed "one" "the window has the keyboard"

tell StartTimer 1 Rice
expect_card Rice "a timer rings, with its name"
shell_names | grep -q 'Press Super and P to answer' || rig_assert_eq "$(shell_names)" "how to answer" "a screen reader is told"
rig_type " two"
expect_typed "one two" "the window still has the keyboard"

rect() { shell_json 'next((" ".join(str(round(n)) for n in p["rect"]) for p in s["protected"] if p["surface"] == "ringing"), "")'; }
rig_wait '[ -n "$(rect)" ]' 5 || rig_assert_eq "$(shell_json 's["protected"]')" "the card" "the assistant can't press it"
read -r x y w h < <(rect)
rig_assert_eq "$(shell_json '[p["what"] for p in s["protected"] if p["surface"] == "ringing"]') $w $y" "['card'] 580 44" "where the card is"
rig_shot ring
rig_assert_eq "$(rig_pixel ring $((x + w / 2)) $((y + 6)))" "#FFFFFF" "it is over the full-screen window"
rig_assert_eq "$(rig_pixel ring $((x + w / 2)) $((y + h + 120)))" "#13579B" "which is still there below it"

answer='{"id":1,"body":{"call":"ringer_answer","args":{"id":'$(ring_id)',"answer":"stop"}}}'
for who in menu_bar banners dialog; do
  rig_assert_eq "$(json_get "$(shell_call_as "$who" "$answer")" 'j["err"] is not None')" True "$who may not answer"
done
rig_assert_eq "$(ringing)" 1 "it still rings"

# ------------------------------------------------- with keys only
rig_key super+p
sleep 0.5
rig_type "x" # goes to the card, which has no use for it
rig_key Escape
sleep 0.5
rig_assert_eq "$(ringing) $(ring_windows)" "1 1" "Esc stops nothing"
rig_type " three"
expect_typed "one two three" "Esc gives the keyboard back"
rig_key super+p
sleep 0.5
rig_key Return
rig_wait '[ "$(ringing)" = 0 ]' 5 || rig_assert_eq "$(ringing)" 0 "Super+P, then Enter, stops it"
expect_no_card "nothing rings any more"
rig_type " four"
expect_typed "one two three four" "and the window has the keyboard again"

# ------------------------------------------------- others looking at the screen
hold Focus true
hold Presenting true
tell StartTimer 1 Rice
expect_card "1 second timer" "Focus and presenting don't hold it back"
! shell_names | grep -q Rice || rig_assert_eq "Rice" "no name" "what others may see while presenting"
hold Presenting false
expect_card Rice "the name is back after it"
hold Focus false

# ------------------------------------------------- a locked screen
hold Locked true
expect_no_card "a locked screen has no card"
rig_assert_eq "$(ringing)" 1 "it rings on"
hold Locked false
expect_card Rice "unlocked, the card is back"

# ------------------------------------------------- what dies and comes back
ringer_end KILL
expect_no_card "nobody rings"
ringer_start
expect_card Rice "a new ringer rings on"
kill -KILL "$(shell_json 's["web_process_pids"][0]')"
sleep 1
expect_card Rice "a new page shows what rings"
tell Answer "$(ring_id)" stop
expect_no_card "stopped elsewhere"

# ------------------------------------------------- missed
ringer_end TERM
python3 - "$CLOCK/clock.json" <<'PY'
import datetime
import json
import sys

# An alarm an hour ago, while the computer was off.
then = datetime.datetime.now() - datetime.timedelta(hours=1)
set_at = datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(hours=9)
path = sys.argv[1]
book = json.load(open(path))
book["alarms"] = [{
    "id": 77, "hour": then.hour, "minute": then.minute, "days": 0, "date": then.date().isoformat(),
    "name": "Yoga", "on": True, "after": set_at.isoformat(), "snoozed": None,
}]
json.dump(book, open(path, "w"))
PY
ringer_start
rig_wait '[ "$(missed)" != "[]" ]' 5 || rig_assert_eq "$(ringer State)" "a missed alarm" "an alarm while it was off"
expect_card "didn't ring. The computer was asleep or off." "what was missed is said"
rig_shot missed
rig_key super+p
sleep 0.5
rig_key Return
rig_wait '[ "$(missed)" = "[]" ]' 5 || rig_assert_eq "$(missed)" "[]" "OK takes it away"
expect_no_card "OK closes the card"

# ------------------------------------------------- what the ringer hears about this computer
read -r hour minute < <(date -d '+3 hours' '+%-H %-M')
tell SetAlarm "{\"hour\":$hour,\"minute\":$minute,\"days\":127}"
sentence() { ringer State | json 'v["sentence"]["text"]'; }
expect_sentence() { # PATTERN WHAT
  rig_wait "sentence | grep -qE $(printf %q "$1")" 10 || rig_assert_eq "$(sentence)" "$1" "$2"
}
expect_sentence 'Keep the lid open\.$' "closing the lid makes this computer sleep"
gsettings set org.pikkoos.power lid-close-action nothing
rig_wait '! sentence | grep -q lid' 10 || rig_assert_eq "$(sentence)" "nothing about the lid" "closing it does nothing"
gsettings set org.pikkoos.power lid-close-action sleep
expect_sentence 'lid open\.$' "it sleeps again"
gsettings set org.gnome.desktop.interface clock-format 12h
upower OnBattery true
expect_sentence '^Plug this computer in, or it may be asleep at [0-9]+:[0-9]{2} [AP]M\.$' "on battery, in 12 hours"
echo "ring ok"

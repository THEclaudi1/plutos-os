#!/usr/bin/env bash
# The protected-surface registry (Task 20a), against the real shell with its
# test hooks (State().protected), on the trusted-socket layout.
#   approval_card_rect_matches_the_pixels   an ask that needs approval: one
#     `card` rect; the card's own colour just inside every edge and not just
#     outside it; the dock's transparent strip above the card is in no rect
#   secret_prompt_rect_is_registered_and_removed   the Wi-Fi connect: present
#     while the prompt is up, gone after Cancel
#   banner_rect_is_registered               notify-send
#   surface_without_a_report_is_covered_by_its_input_region   the test page
#     with its reporter off
#   rects_are_in_layout_points_on_the_second_output   HEADLESS-1 unplugged,
#     (plugged in, then HEADLESS-1 unplugged) the card on HEADLESS-2 has x at least 1440
# rig_wait takes its command in single quotes on purpose; it is eval'd later.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh
# shellcheck source=../session-tests/shell.sh
. desktop/docker/session-tests/shell.sh
trap rig_down EXIT

: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"
shell_build
cargo build -q --manifest-path core/Cargo.toml -p agentd
AGENTD_BIN="$PWD/core/target/debug/agentd"

rig_up --trusted
rig_mock_start networkmanager
gdbus call --system -d org.freedesktop.NetworkManager -o /org/freedesktop \
  -m org.freedesktop.DBus.Mock.AddTemplate "$PWD/desktop/docker/rig/nm_agent_probe.py" '@a{sv} {}' >/dev/null
python3 - <<'PY'
import dbus

mock = dbus.Interface(
    dbus.SystemBus().get_object("org.freedesktop.NetworkManager", "/org/freedesktop"),
    "org.freedesktop.DBus.Mock",
)
dev = mock.AddWiFiDevice("wlan0", "wlan0", dbus.Int32(30))
mock.AddAccessPoint(dev, "home", "Home-5G", "00:11:22:33:44:55", dbus.UInt32(2),
                    dbus.UInt32(5180), dbus.UInt32(54000), dbus.Byte(74), dbus.UInt32(0x100))
PY
rig_spawn "$AGENTD_BIN" --fake-system >>"$RIG_OUT/agentd.log" 2>&1
PIKKO_TESTPAGE_PROBE=noprotect PIKKO_TEST_NO_DOCK=0 PIKKO_TEST_NO_MENUBAR=0 shell_start

rig_wait '[ "$(shell_json "\",\".join(x[\"output\"] for x in s[\"surfaces\"] if x[\"kind\"] == \"dock\" and x[\"visible\"])")" = "HEADLESS-1" ]' 30 ||
  rig_assert_eq "$(shell_json 's["surfaces"]')" "a visible dock on HEADLESS-1" "the dock is up"
rig_wait '[ "$(shell_json "[x[\"indicator\"] for x in [s]][0]")" = "AI on device" ]' 20 ||
  rig_assert_eq "$(shell_json 's["indicator"]')" "AI on device" "agentd is up"

# protected_of KIND: the rects of that kind, as JSON.
protected_of() { shell_json "[p for p in s['protected'] if p['what'] == '$1']" | tr "'" '"'; }
count_of() { shell_json "len([p for p in s['protected'] if p['what'] == '$1'])"; }
# pixel_close X Y REF: pixel (x, y) of the last shot is within 4 per channel of REF (#RRGGBB).
shot_pixel() { rig_pixel "$1" "$2" "$3"; }
near() { python3 - "$1" "$2" <<'PY'
import sys
a, b = (tuple(int(h[i:i + 2], 16) for i in (1, 3, 5)) for h in sys.argv[1:3])
sys.exit(0 if max(abs(x - y) for x, y in zip(a, b)) <= 4 else 1)
PY
}

# ---- approval_card_rect_matches_the_pixels
ask_card() {
  shell_call_as dock '{"id":1,"body":{"call":"agent_ask","args":{"text":"free up space"}}}' >/dev/null
}
ask_card
rig_wait '[ "$(count_of card)" -ge 1 ]' 20 || rig_assert_eq "$(shell_state)" "a card rect" "an approval card registers its rect"
sleep 1 # the card has slid in and the page has reported again
rig_assert_eq "$(count_of card)" 1 "one card rect"
read -r X Y W H < <(shell_json "' '.join(str(round(v)) for v in [p for p in s['protected'] if p['what'] == 'card'][0]['rect'])")
echo "card rect: $X,$Y ${W}x$H"
rig_shot card
INSIDE="$(shot_pixel card "$((X + 12))" "$((Y + H / 2))")"
for pt in "$((X + 2)) $((Y + H / 2))" "$((X + W - 3)) $((Y + H / 2))" "$((X + W / 2)) $((Y + 2))" "$((X + W / 2)) $((Y + H - 3))"; do
  read -r px py <<<"$pt"
  near "$(shot_pixel card "$px" "$py")" "$INSIDE" || rig_assert_eq "$(shot_pixel card "$px" "$py")" "$INSIDE" "the card's colour just inside the edge at $px,$py"
done
for pt in "$((X - 3)) $((Y + H / 2))" "$((X + W + 2)) $((Y + H / 2))" "$((X + W / 2)) $((Y - 3))" "$((X + W / 2)) $((Y + H + 2))"; do
  read -r px py <<<"$pt"
  if near "$(shot_pixel card "$px" "$py")" "$INSIDE"; then
    rig_assert_eq "$(shot_pixel card "$px" "$py")" "not $INSIDE" "just outside the edge at $px,$py is not the card's colour"
  fi
done
# The dock's transparent strip above the card is in no rect: the dock window
# starts above the card, so its top edge is above Y.
DOCK_TOP="$(shell_json "min(p['rect'][1] for p in s['protected'])")"
[ "${DOCK_TOP%.*}" -ge "$((Y - 1))" ] || rig_assert_eq "$DOCK_TOP" ">= $Y" "no rect reaches above the card"
echo "ok: approval_card_rect_matches_the_pixels"

# ---- banner_rect_is_registered
notify-send -t 0 -a Mail "Protected banner" "its rect must be registered" >/dev/null
rig_wait '[ "$(count_of banner)" -ge 1 ]' 10 || rig_assert_eq "$(shell_state)" "a banner rect" "a banner registers its rect"
read -r BX BY BW BH < <(shell_json "' '.join(str(round(v)) for v in [p for p in s['protected'] if p['what'] == 'banner'][0]['rect'])")
echo "banner rect: $BX,$BY ${BW}x$BH"
[ "$BW" -gt 100 ] && [ "$BH" -gt 20 ] && [ "$BX" -ge 1000 ] || rig_assert_eq "$BX $BY $BW $BH" "a banner at the top right" "the banner's rect"
echo "ok: banner_rect_is_registered"

# ---- secret_prompt_rect_is_registered_and_removed
probe_ask() {
  python3 -c '
import sys
import dbus
probe = dbus.Interface(dbus.SystemBus().get_object("org.freedesktop.NetworkManager", "/org/pikkoos/NmAgentProbe"),
                       "org.pikkoos.NmAgentProbe")
print(int(probe.Ask(dbus.ObjectPath(sys.argv[1]), dbus.UInt32(1))))' "$1"
}
press() {
  python3 - "$1" <<'PY'
import sys

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi

desktop = Atspi.get_desktop(0)


def walk(a, d=0):
    yield a
    if d < 64:
        for i in range(a.get_child_count()):
            c = a.get_child_at_index(i)
            if c is not None:
                yield from walk(c, d + 1)


for i in range(desktop.get_child_count()):
    app = desktop.get_child_at_index(i)
    if app is not None and "pikko" in (app.get_name() or "").lower():
        for n in walk(app):
            if n.get_role_name() in ("push button", "button") and n.get_name() == sys.argv[1]:
                act = n.get_action_iface()
                if act is not None and Atspi.Action.do_action(act, 0):
                    sys.exit(0)
sys.exit(1)
PY
}
rig_assert_eq "$(count_of 'secret prompt')" 0 "no prompt rect before the prompt"
probe_ask /org/freedesktop/NetworkManager/AccessPoint/home >/dev/null
rig_wait '[ "$(count_of "secret prompt")" -ge 1 ]' 15 || rig_assert_eq "$(shell_state)" "a prompt rect" "the prompt registers its rect"
sleep 1
read -r SW SH < <(shell_json "' '.join(str(round(v)) for v in [p for p in s['protected'] if p['what'] == 'secret prompt'][0]['rect'][2:])")
[ "$SW" -ge 300 ] && [ "$SW" -lt 1440 ] && [ "$SH" -gt 100 ] && [ "$SH" -lt 900 ] ||
  rig_assert_eq "${SW}x$SH" "the prompt's own size" "the prompt's rect is its window, not the whole screen"
rig_wait 'press Cancel' 10 || rig_assert_eq "no button" "Cancel" "Cancel is pressable"
rig_wait '[ "$(count_of "secret prompt")" = 0 ]' 10 || rig_assert_eq "$(count_of 'secret prompt')" 0 "the prompt's rect is gone after Cancel"
echo "ok: secret_prompt_rect_is_registered_and_removed"

# ---- surface_without_a_report_is_covered_by_its_input_region
shell_test OpenTestPage >/dev/null
rig_wait '[ "$(shell_json "len([p for p in s[\"protected\"] if p[\"surface\"] == \"test_page\"])")" -ge 1 ]' 10 ||
  rig_assert_eq "$(shell_state)" "a test_page rect" "a silent surface is covered by its input region"
read -r TW TH < <(shell_json "' '.join(str(round(v)) for v in [p for p in s['protected'] if p['surface'] == 'test_page'][0]['rect'][2:])")
rig_assert_eq "${TW}x$TH" "480x320" "the test page's whole window"
echo "ok: surface_without_a_report_is_covered_by_its_input_region"

# ---- rects_are_in_layout_points_on_the_second_output
rig_output_add HEADLESS-2
rig_output_remove HEADLESS-1
rig_wait '[ "$(shell_json "\",\".join(x[\"output\"] for x in s[\"surfaces\"] if x[\"kind\"] == \"dock\" and x[\"visible\"])")" = "HEADLESS-2" ]' 30 ||
  rig_assert_eq "$(shell_json 's["surfaces"]')" "a dock on HEADLESS-2" "the dock follows to HEADLESS-2"
# labwc re-seats the one remaining output at 0,0; put it back where the layout had it.
wlr-randr --output HEADLESS-2 --pos 1440,0
sleep 1
OX2="$(wlr-randr --json | jq -r '[.[] | select(.name == "HEADLESS-2") | .position.x] | first')"
[ "$OX2" -ge 1440 ] || rig_assert_eq "$OX2" ">= 1440" "HEADLESS-2 keeps its place in the layout"
ask_card
rig_wait '[ "$(count_of card)" -ge 1 ]' 20 || rig_assert_eq "$(shell_state)" "a card rect" "the card registers on HEADLESS-2"
sleep 1
CX="$(shell_json "round([p for p in s['protected'] if p['what'] == 'card'][0]['rect'][0])")"
[ "$CX" -ge 1440 ] || rig_assert_eq "$CX" ">= 1440" "the card's x is in layout points on the second output"
echo "ok: rects_are_in_layout_points_on_the_second_output"
echo "protected_rects OK"

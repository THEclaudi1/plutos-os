#!/usr/bin/env bash
# The ComputerControl1 service (Task 20) against the real shell with its test
# hooks, called as the allowed pair (see cc_lib.sh), on the trusted layout.
#   bar_working_holds_and_hidden_releases   Bar working: a notification sent
#     after is held (State().held 1, no banner); Bar hidden: the hold is
#     released (the next notification shows) and the held one stays in history
#   looking_dot_shows_during_looking_and_not_after   State().looking
#   unknown_state_is_refused                 plain words, nothing changes
#   guard_sees_the_wifi_secret_prompt        protected_focus and the prompt's
#     rect in `protected`, system_prompt true; gone after Cancel
#   guard_sees_a_share                       a running video source that is
#     not Pikko's (PIKKO_PW_DUMP stands in for pw-dump, test hooks only)
#   open_app_resolves_a_name                 unknown and ambiguous names are
#     refused in plain words
#   take_events_is_empty_and_repeatable      nothing pressed, nothing returned
# The dot's rendering is Playwright's job (the rig cannot read web content
# through AT-SPI).
# rig_wait takes its command in single quotes on purpose; it is eval'd later.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh
# shellcheck source=../session-tests/shell.sh
. desktop/docker/session-tests/shell.sh
# shellcheck source=cc_lib.sh
. desktop/docker/cc-tests/cc_lib.sh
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
PW_FIXTURE="$RIG_OUT/pw-dump.json"
echo '[]' >"$PW_FIXTURE"
export PIKKO_PW_DUMP="$PW_FIXTURE"
shell_start
cc_pair_setup

rig_wait '[ "$(shell_json "[x[\"indicator\"] for x in [s]][0]")" = "AI on device" ]' 20 ||
  rig_assert_eq "$(shell_json 's["indicator"]')" "AI on device" "agentd is up"

guard() { cc_call Guard; }
# guard_flag N: the Nth boolean of Guard() (locked, shared, system_prompt, protected_focus).
guard_flag() { guard | grep -o 'true\|false' | sed -n "$1p"; }

# ---- looking_dot_shows_during_looking_and_not_after
rig_assert_eq "$(shell_json 's["looking"]')" False "no dot before a look"
cc_call Bar looking "" >/dev/null
rig_assert_eq "$(shell_json 's["looking"]')" True "the dot shows while looking"
rig_assert_eq "$(shell_json 's["cc_bar"]')" looking "the bar state is looking"
rig_assert_eq "$(shell_json 's["held"]')" 0 "looking alone holds nothing"
notify-send -t 0 -a Mail "Shown while looking" >/dev/null
rig_wait '[ "$(shell_json "s[\"banners\"]")" = 1 ]' 10 || rig_assert_eq "$(shell_state)" "one banner" "looking does not hold banners"
cc_call Bar hidden "" >/dev/null
rig_assert_eq "$(shell_json 's["looking"]')" False "the dot goes after hidden"
rig_assert_eq "$(shell_json 's["cc_bar"]')" hidden "the bar state is hidden"
echo "ok: looking_dot_shows_during_looking_and_not_after"

# ---- bar_working_holds_and_hidden_releases
cc_call Bar working "Opening Files" >/dev/null
rig_assert_eq "$(shell_json 's["cc_bar"]')" working "the bar state is working"
rig_assert_eq "$(shell_json 's["banners"]')" 0 "working takes the banners off the screen"
before="$(shell_json 's["held"]')"
notify-send -t 0 -a Mail "Held while working" >/dev/null
rig_wait '[ "$(shell_json "s[\"held\"]")" = "$((before + 1))" ]' 10 ||
  rig_assert_eq "$(shell_json 's["held"]')" "$((before + 1))" "a notification sent after Bar working is held"
rig_assert_eq "$(shell_json 's["banners"]')" 0 "and shows no banner"
for st in paused needs_you; do
  cc_call Bar "$st" "x" >/dev/null
  rig_assert_eq "$(shell_json 's["cc_bar"]')" "$st" "state $st"
  notify-send -t 0 -a Mail "Held while $st" >/dev/null
  rig_wait '[ "$(shell_json "s[\"banners\"]")" = 0 ]' 5 || rig_assert_eq "$(shell_state)" "no banner" "$st holds banners"
done
cc_call Bar hidden "" >/dev/null
notify-send -t 0 -a Mail "After hidden" >/dev/null
rig_wait '[ "$(shell_json "s[\"banners\"]")" = 1 ]' 10 || rig_assert_eq "$(shell_state)" "one banner" "hidden releases the hold"
rig_assert_eq "$(shell_json 's["held"]')" "$((before + 3))" "the held ones stay in history"
echo "ok: bar_working_holds_and_hidden_releases"

# ---- unknown_state_is_refused
out="$(cc_call Bar busy "" || true)"
case "$out" in
  *"isn't a state"*) ;;
  *) rig_assert_eq "$out" "a plain refusal" "an unknown state is refused" ;;
esac
rig_assert_eq "$(shell_json 's["cc_bar"]')" hidden "a refused state changes nothing"
echo "ok: unknown_state_is_refused"

# ---- take_events_is_empty_and_repeatable
for _ in 1 2; do
  out="$(cc_call TakeEvents)"
  case "$out" in
    *"[]"*) ;;
    *) rig_assert_eq "$out" "an empty list" "no events when nothing was pressed" ;;
  esac
done
echo "ok: take_events_is_empty_and_repeatable"

# ---- open_app_resolves_a_name
out="$(cc_call OpenApp "No Such App Anywhere" || true)"
case "$out" in
  *org.pikkoos.Shell.Error.Failed*"isn't installed"*) ;;
  *) rig_assert_eq "$out" "Failed: isn't installed" "an unknown app name is refused in plain words" ;;
esac
echo "ok: open_app_resolves_a_name"

# ---- guard_sees_a_share
rig_assert_eq "$(guard_flag 2)" false "nothing shared at first"
cc_call Bar looking "" >/dev/null
cat >"$PW_FIXTURE" <<'JSON'
[{"id":40,"type":"PipeWire:Interface:Node","info":{"state":"running","props":{"media.class":"Video/Source","node.name":"screencast"}}}]
JSON
rig_wait '[ "$(guard_flag 2)" = true ]' 15 || rig_assert_eq "$(guard)" "shared true" "a running video source is a share (polled every 2 s while looking)"
echo '[]' >"$PW_FIXTURE"
rig_wait '[ "$(guard_flag 2)" = false ]' 15 || rig_assert_eq "$(guard)" "shared false" "the share ends"
cc_call Bar hidden "" >/dev/null
echo "ok: guard_sees_a_share"

# ---- guard_sees_the_wifi_secret_prompt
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
rig_assert_eq "$(guard_flag 3)" false "no system prompt before the prompt"
rig_assert_eq "$(guard_flag 4)" false "no protected focus before the prompt"
python3 -c '
import dbus
probe = dbus.Interface(dbus.SystemBus().get_object("org.freedesktop.NetworkManager", "/org/pikkoos/NmAgentProbe"),
                       "org.pikkoos.NmAgentProbe")
probe.Ask(dbus.ObjectPath("/org/freedesktop/NetworkManager/AccessPoint/home"), dbus.UInt32(1))' >/dev/null &
ASK_PID=$!
rig_wait '[ "$(guard_flag 3)" = true ]' 15 || rig_assert_eq "$(guard)" "system_prompt true" "the Wi-Fi prompt is a system prompt"
rig_wait '[ "$(guard_flag 4)" = true ]' 10 || rig_assert_eq "$(guard)" "protected_focus true" "the prompt has the keyboard"
case "$(guard)" in
  *"'secret prompt'"*) ;;
  *) rig_assert_eq "$(guard)" "a secret prompt rect" "the prompt's rect is in protected" ;;
esac
rig_wait 'press Cancel' 10 || rig_assert_eq "no button" "Cancel" "Cancel is pressable"
rig_wait '[ "$(guard_flag 3)" = false ]' 10 || rig_assert_eq "$(guard)" "system_prompt false" "gone after Cancel"
kill "$ASK_PID" 2>/dev/null || true
echo "ok: guard_sees_the_wifi_secret_prompt"
echo "cc_service OK"

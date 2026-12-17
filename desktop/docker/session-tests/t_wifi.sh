#!/usr/bin/env bash
# Session test: Wi-Fi in the shell, and the native password prompt as
# NetworkManager's secret agent. NetworkManager is python3-dbusmock's
# `networkmanager` template with desktop/docker/rig/nm_agent_probe.py loaded
# into it: the probe is NetworkManager's side of the agent protocol (the
# AgentManager, and GetSecrets after each AddAndActivateConnection), sent
# from NetworkManager's own bus name.
# - The list names the secured network "Home\x07-5G" as "Home-5G", by a
#   token valid for the control centre's latest list only.
# - Joining it with that token: NetworkManager asks the shell, the native
#   prompt shows (AT-SPI role "password text", "Password for Home-5G"), no
#   web view holds a password field, and nothing the shell sent carries one.
# - "hunter22" + Enter: GetSecrets returns psk = hunter22 to NetworkManager.
#   The text is never readable through AT-SPI, nor in the shell's log.
# - Cancel (or Esc): UserCanceled. CancelGetSecrets closes the prompt.
#   One prompt at a time. Only NetworkManager may ask.
# - shell_exit_during_secret_prompt_cancels_request (review focus 5): the
#   shell is killed with the prompt open; NetworkManager sees the agent's
#   name vanish and its request fail (nothing approved); a restarted shell
#   registers again within 3 s.
# rig_wait takes its command in single quotes on purpose; it is eval'd later.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh
# shellcheck source=shell.sh
. desktop/docker/session-tests/shell.sh
trap rig_down EXIT

shell_build
rig_up

AP_HOME=/org/freedesktop/NetworkManager/AccessPoint/home
SECRET=hunter22
rig_mock_start networkmanager
gdbus call --system -d org.freedesktop.NetworkManager -o /org/freedesktop \
  -m org.freedesktop.DBus.Mock.AddTemplate "$PWD/desktop/docker/rig/nm_agent_probe.py" '@a{sv} {}' >/dev/null
python3 - <<'PY'
import dbus

mock = dbus.Interface(
    dbus.SystemBus().get_object("org.freedesktop.NetworkManager", "/org/freedesktop"),
    "org.freedesktop.DBus.Mock",
)
dev = mock.AddWiFiDevice("wlan0", "wlan0", dbus.Int32(30))  # disconnected
# A WPA2 network whose name holds a control character, and an open one.
mock.AddAccessPoint(dev, "home", "Home\x07-5G", "00:11:22:33:44:55", dbus.UInt32(2),
                    dbus.UInt32(5180), dbus.UInt32(54000), dbus.Byte(74), dbus.UInt32(0x100))
mock.AddAccessPoint(dev, "library", "Library", "00:11:22:33:44:66", dbus.UInt32(2),
                    dbus.UInt32(2412), dbus.UInt32(54000), dbus.Byte(40), dbus.UInt32(0))
PY

# probe_json EXPR: a Python expression over the probe's state `p`.
probe_json() {
  python3 -c '
import json, sys
import dbus
probe = dbus.Interface(dbus.SystemBus().get_object("org.freedesktop.NetworkManager", "/org/pikkoos/NmAgentProbe"),
                       "org.pikkoos.NmAgentProbe")
p = json.loads(probe.State())
print(eval(sys.argv[1]))' "$1"
}
probe_is() { [ "$(probe_json "$1")" = True ]; }
# probe_ask AP: NetworkManager asks the agent for that network's password;
# prints the request's id.
probe_ask() {
  python3 -c '
import sys
import dbus
probe = dbus.Interface(dbus.SystemBus().get_object("org.freedesktop.NetworkManager", "/org/pikkoos/NmAgentProbe"),
                       "org.pikkoos.NmAgentProbe")
print(int(probe.Ask(dbus.ObjectPath(sys.argv[1]), dbus.UInt32(1))))' "$1"
}
probe_cancel() {
  python3 -c '
import sys
import dbus
probe = dbus.Interface(dbus.SystemBus().get_object("org.freedesktop.NetworkManager", "/org/pikkoos/NmAgentProbe"),
                       "org.pikkoos.NmAgentProbe")
probe.Cancel(dbus.UInt32(int(sys.argv[1])))' "$1"
}
# request_is ID STATUS [ERROR]: that request ended so (or is still pending).
request_is() {
  probe_is "p[\"requests\"][$1][\"status\"] == \"$2\" and (\"${3:-}\" == \"\" or p[\"requests\"][$1][\"error\"] == \"${3:-}\")"
}
expect_request() { # ID STATUS ERROR TIMEOUT WHAT
  if ! rig_wait "request_is $1 $2 $3" "$4"; then
    probe_json "p[\"requests\"][$1]" >&2
    tail -20 "$RIG_OUT/shell.log" >&2 || true
    rig_assert_eq "not $2 $3" "$2 $3" "$5"
  fi
}

# atspi CMD [ARG]: the shell's accessibility tree, as a screen reader sees it.
#   password      the "password text" nodes, as role:name
#   texts         every text the tree exposes (names and Text contents)
#   press NAME    the shell's button NAME pressed through its AT-SPI action
atspi() {
  python3 - "$@" <<'PY'
import sys

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi


def shell_nodes():
    desktop = Atspi.get_desktop(0)
    for i in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(i)
        if app is not None and "pikko" in (app.get_name() or "").lower():
            yield from walk(app, 0)


def walk(acc, depth):
    yield acc
    if depth < 64:
        for i in range(acc.get_child_count()):
            child = acc.get_child_at_index(i)
            if child is not None:
                yield from walk(child, depth + 1)


cmd = sys.argv[1]
if cmd == "password":
    for n in shell_nodes():
        if n.get_role_name() == "password text":
            print(f"password text:{n.get_name() or ''}")
elif cmd == "texts":
    for n in shell_nodes():
        print(n.get_name() or "")
        print(n.get_description() or "")
        text = n.get_text_iface() if hasattr(n, "get_text_iface") else None
        if text is not None:
            print(Atspi.Text.get_text(text, 0, -1) or "")
elif cmd == "press":
    for n in shell_nodes():
        if n.get_role_name() in ("push button", "button") and n.get_name() == sys.argv[2]:
            action = n.get_action_iface()
            if action is not None and Atspi.Action.do_action(action, 0):
                sys.exit(0)
    sys.exit(1)
PY
}

# The secret prompt's surfaces on screen (none, or one).
prompts() { shell_json 'len([x for x in s["surfaces"] if x["kind"] == "secret_prompt" and x["visible"]])'; }
prompt_up() { [ "$(prompts)" = 1 ]; }
prompt_gone() { [ "$(prompts)" = 0 ]; }
expect_prompt() { # WHAT
  if ! rig_wait prompt_up 10; then
    shell_state >&2 || true
    tail -20 "$RIG_OUT/shell.log" >&2 || true
    rig_assert_eq "$(prompts)" 1 "$1"
  fi
  # GTK draws it a moment after it maps; the tree follows.
  rig_wait '[ -n "$(atspi password)" ]' 10 || true
}
expect_no_prompt() { # WHAT
  rig_wait prompt_gone 5 || rig_assert_eq "$(prompts)" 0 "$1"
}

# A dock and menu bars too, so there are web views to look into.
PIKKO_TEST_NO_DOCK=0 PIKKO_TEST_NO_MENUBAR=0 shell_start
shell_test OpenTestPage >/dev/null

# The shell registers as NetworkManager's secret agent.
registered() {
  probe_is 'len(p["agents"]) == 1 and p["agents"][0]["identifier"] == "org.pikkoos.shell" and p["agents"][0]["capabilities"] == 0'
}
rig_wait registered 10 || rig_assert_eq "$(probe_json 'p["agents"]')" "org.pikkoos.shell, capabilities 0" \
  "the shell registers as the secret agent"
AGENT="$(probe_json 'p["agents"][0]["name"]')"

# The list: plain names, by token. Only the control centre may ask.
call() { shell_call_as "$1" "{\"id\":1,\"body\":$2}"; }
reply="$(call dock '{"call":"net_wifi_list"}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" "not allowed: net" "the dock can't list Wi-Fi"
reply="$(call control_centre '{"call":"net_wifi_list"}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" None "the control centre lists Wi-Fi"
rig_assert_eq "$(json_get "$reply" 'j["ok"]["enabled"]')" True "Wi-Fi is on"
rig_assert_eq "$(json_get "$reply" '[(n["ssid"], n["strength"], n["secure"], n["active"]) for n in j["ok"]["networks"]]')" \
  "[('Home-5G', 74, True, False), ('Library', 40, False, False)]" "the list shows Home-5G, made plain"
OLD_TOKEN="$(json_get "$reply" 'j["ok"]["networks"][0]["token"]')"
case "$OLD_TOKEN" in
  *home* | *Home* | *AccessPoint* | "") rig_assert_eq "$OLD_TOKEN" "an opaque token" "tokens say nothing" ;;
esac
# A new list: the old token is gone. Made-up tokens are refused.
reply="$(call control_centre '{"call":"net_wifi_list"}')"
TOKEN="$(json_get "$reply" 'j["ok"]["networks"][0]["token"]')"
[ "$TOKEN" != "$OLD_TOKEN" ] || rig_assert_eq "$TOKEN" "a new token" "each list issues new tokens"
for t in "$OLD_TOKEN" "$AP_HOME" "nope"; do
  reply="$(call control_centre "{\"call\":\"net_wifi_connect\",\"args\":{\"ap_token\":\"$t\"}}")"
  [ "$(json_get "$reply" 'bool(j["err"])')" = True ] || rig_assert_eq "$reply" "refused" "token $t"
done
rig_assert_eq "$(probe_json 'len(p["activations"])')" 0 "nothing was joined"
# Wi-Fi off and on again (NetworkManager's WirelessEnabled).
reply="$(call control_centre '{"call":"net_wifi_set_enabled","args":{"on":false}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" None "Wi-Fi off"
reply="$(call control_centre '{"call":"net_wifi_list"}')"
rig_assert_eq "$(json_get "$reply" 'j["ok"]["enabled"]')" False "the list says Wi-Fi is off"
reply="$(call control_centre '{"call":"net_wifi_set_enabled","args":{"on":true}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" None "Wi-Fi on"
reply="$(call control_centre '{"call":"net_wifi_list"}')"
rig_assert_eq "$(json_get "$reply" 'j["ok"]["enabled"]')" True "the list says Wi-Fi is on"
TOKEN="$(json_get "$reply" 'j["ok"]["networks"][0]["token"]')"

# Join Home-5G: NetworkManager asks the shell for the password.
reply="$(call control_centre "{\"call\":\"net_wifi_connect\",\"args\":{\"ap_token\":\"$TOKEN\"}}")"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" None "joining starts"
expect_prompt "joining a secured network shows the native prompt"
rig_assert_eq "$(atspi password)" "password text:Password for Home-5G" "a secure field, labelled with the plain name"
rig_assert_eq "$(probe_json 'len(p["activations"])')" 1 "one connection was added"
probe_is 'not any(k in json.dumps(p["activations"]) for k in ("psk", "password", "secret"))' ||
  rig_assert_eq "$(probe_json 'p["activations"]')" "no secret" "nothing the shell sent carries a secret"
dom="$(shell_test DomInputTypes)"
[ "$(json_get "$dom" 'j["views"] >= 3')" = True ] || rig_assert_eq "$dom" "dock, menu bar and test page" "web views looked into"
# Every view was read (an error is a failure, never a pass), and the read
# really sees inputs: the dock's ask bar is there.
rig_assert_eq "$(json_get "$dom" 'j["errors"]')" "[]" "every web view's inputs were read"
rig_assert_eq "$(json_get "$dom" 'j["read"] == j["views"]')" True "every web view was read"
rig_assert_eq "$(json_get "$dom" '"ask:text" in j["inputs"]')" True "the read sees the dock's ask bar"
rig_assert_eq "$(json_get "$dom" '"password" in j["types"]')" False "no web view holds a password field"
rig_shot wifi-prompt
rig_log "prompt screenshot: $RIG_OUT/wifi-prompt.png"

rig_type "$SECRET"
sleep 0.5
# The dump reads the prompt (its label, and the field's own text, which
# while hidden is only the bullets GTK draws), never what was typed.
texts="$(atspi texts)" || rig_assert_eq "failed" "an AT-SPI dump" "reading the prompt as a screen reader"
grep -q "Password for Home-5G" <<<"$texts" || rig_assert_eq "$texts" "the prompt's label" "the AT-SPI dump reads the prompt"
grep -qx "●●●●●●●●" <<<"$texts" ||
  rig_assert_eq "$texts" "8 bullets" "the field's text is 8 hidden characters"
if grep -q "$SECRET" <<<"$texts"; then
  rig_assert_eq "readable" "hidden" "the typed password through AT-SPI"
fi
rig_key Return
expect_request 0 ok "" 10 "Enter answers GetSecrets"
rig_assert_eq "$(probe_json 'p["requests"][0]["secrets"]')" "{'802-11-wireless-security': {'psk': '$SECRET'}}" \
  "GetSecrets returns psk = $SECRET to NetworkManager"
rig_assert_eq "$(probe_json 'p["requests"][0]["agent"] == "'"$AGENT"'"')" True "from the registered agent"
expect_no_prompt "the prompt closes once answered"
reply="$(call control_centre '{"call":"net_wifi_list"}')"
rig_assert_eq "$(json_get "$reply" '[(n["ssid"], n["active"]) for n in j["ok"]["networks"]]')" \
  "[('Home-5G', True), ('Library', False)]" "the joined network is the one in use"

# Cancel, and Esc: UserCanceled.
id="$(probe_ask "$AP_HOME")"
expect_prompt "a second ask shows the prompt again"
atspi press Cancel || rig_assert_eq "no Cancel button" "Cancel" "the prompt's Cancel button"
expect_request "$id" error org.freedesktop.NetworkManager.SecretAgent.UserCanceled 10 "Cancel answers UserCanceled"
expect_no_prompt "Cancel closes the prompt"

# One prompt at a time: two asks, one prompt; each Esc answers one.
first="$(probe_ask "$AP_HOME")"
second="$(probe_ask "$AP_HOME")"
expect_prompt "the first of two asks"
sleep 0.5
rig_assert_eq "$(prompts)" 1 "one prompt at a time"
request_is "$second" pending || rig_assert_eq "answered" "pending" "the second ask waits its turn"
rig_key Escape
expect_request "$first" error org.freedesktop.NetworkManager.SecretAgent.UserCanceled 10 "Esc answers UserCanceled"
expect_prompt "the second ask's turn"
rig_key Escape
expect_request "$second" error org.freedesktop.NetworkManager.SecretAgent.UserCanceled 10 "Esc answers the second"
expect_no_prompt "no ask left"

# CancelGetSecrets closes the prompt.
id="$(probe_ask "$AP_HOME")"
expect_prompt "an ask NetworkManager will cancel"
probe_cancel "$id"
expect_no_prompt "CancelGetSecrets closes the prompt"
expect_request "$id" error org.freedesktop.NetworkManager.SecretAgent.AgentCanceled 10 "and ends the request"

# Only NetworkManager may ask: anyone else is refused, with no prompt.
refused="$(python3 - "$AGENT" <<'PY'
import sys

import dbus

agent = dbus.Interface(dbus.SystemBus().get_object(sys.argv[1], "/org/freedesktop/NetworkManager/SecretAgent"),
                       "org.freedesktop.NetworkManager.SecretAgent")
conn = {
    "connection": {"id": "Bank", "type": "802-11-wireless"},
    "802-11-wireless": {"ssid": dbus.ByteArray(b"Home-5G")},
    "802-11-wireless-security": {"key-mgmt": "wpa-psk"},
}
try:
    agent.GetSecrets(dbus.Dictionary(conn, signature="sa{sv}"), dbus.ObjectPath("/x"),
                     "802-11-wireless-security", dbus.Array([], signature="s"), dbus.UInt32(1), timeout=10)
    print("answered")
except dbus.exceptions.DBusException as e:
    print(e.get_dbus_name())
PY
)"
rig_assert_eq "$refused" org.freedesktop.NetworkManager.SecretAgent.PermissionDenied "a caller that isn't NetworkManager"
sleep 0.5
rig_assert_eq "$(prompts)" 0 "and no prompt for it"

if grep -q "$SECRET" "$RIG_OUT/shell.log"; then
  rig_assert_eq "logged" "never logged" "the password"
fi

# shell_exit_during_secret_prompt_cancels_request: the shell dies with the
# prompt open. NetworkManager sees the agent's name go and its request
# fail, so it can ask again; nothing was given.
id="$(probe_ask "$AP_HOME")"
expect_prompt "an ask the shell won't live to answer"
rig_type "$SECRET"
kill -9 "$SHELL_PID"
wait "$SHELL_PID" 2>/dev/null || true
if ! rig_wait "request_is $id error && probe_is 'p[\"requests\"][$id][\"agent_vanished\"]'" 10; then
  probe_json "p[\"requests\"][$id]" >&2
  rig_assert_eq "still pending" "failed, agent gone" "NetworkManager's request when the shell dies"
fi
rig_assert_eq "$(probe_json "p[\"requests\"][$id][\"secrets\"]")" "{}" "nothing was given"
rig_assert_eq "$(probe_json 'len(p["agents"])')" 0 "no agent is left registered"
REGS="$(probe_json 'p["registrations"]')"
PIKKO_TEST_NO_DOCK=0 PIKKO_TEST_NO_MENUBAR=0 shell_start
reregistered() {
  probe_is "p[\"registrations\"] == $REGS + 1 and len(p[\"agents\"]) == 1 and p[\"agents\"][0][\"name\"] != \"$AGENT\""
}
rig_wait reregistered 3 || rig_assert_eq "$(probe_json 'p["agents"]')" "a new agent" \
  "the restarted shell registers again within 3 s"
# And it answers again.
id="$(probe_ask "$AP_HOME")"
expect_prompt "the restarted shell prompts"
rig_key Escape
expect_request "$id" error org.freedesktop.NetworkManager.SecretAgent.UserCanceled 10 "the restarted shell answers"
kill -0 "$SHELL_PID" || rig_assert_eq "exited" "running" "the shell"

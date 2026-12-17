#!/usr/bin/env bash
# App test: the pikko-app host (Task 4). `pikko-app calculator` (with the test
# app's page in place of the Calculator's, which has no UI yet) shows one
# undecorated toplevel with the app id org.pikkoos.Calculator and one web
# process; the page's app_ready is answered; a malformed envelope counts as a
# bridge error; a second launch raises the same window and starts no second
# process; anything but the fixed command line exits 2.
# rig_wait takes its command in single quotes on purpose; it is eval'd later.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh
# shellcheck source=../session-tests/shell.sh
. desktop/docker/session-tests/shell.sh
# shellcheck source=apphost.sh
. desktop/docker/app-tests/apphost.sh
trap rig_down EXIT

shell_build
app_build

# The command line is fixed (5.3.2): anything else exits 2 before a window.
for bad in "" "evil" "Calculator" "calculator --bogus" "calculator -e ls" "--place home" "files --place desktop"; do
  rc=0
  # shellcheck disable=SC2086 # the words are the arguments
  "$APP_BIN" $bad >/dev/null 2>&1 || rc=$?
  rig_assert_eq "$rc" 2 "pikko-app $bad exits 2"
done

rig_up
# The shell is only here to list the windows (its toplevel worker).
shell_start
app_start calculator

# One undecorated toplevel with the app's id, and one web process.
if ! rig_wait '[ "$(shell_json "len([t for t in s[\"toplevels\"] if t[\"app_id\"] == \"org.pikkoos.Calculator\"])")" = 1 ]' 30; then
  cat "$RIG_OUT/app-calculator.log"
  rig_assert_eq "$(shell_json 's["toplevels"]')" "one Calculator window" "the app's window is a toplevel"
fi
rig_assert_eq "$(shell_json 'len(s["toplevels"])')" 1 "and it is the only toplevel"
rig_assert_eq "$(app_json 'len(s["windows"])')" 1 "one window"
rig_assert_eq "$(app_json 's["decorated"]')" False "no window is decorated (the compositor draws the bar)"
if ! rig_wait '[ "$(app_json "len(s[\"web_process_pids\"])")" = 1 ]' 30; then
  rig_assert_eq "$(app_state)" "one web process" "the app has one web process"
fi
rig_assert_eq "$(app_json 's["windows"][0]["has_view"]')" True "the window has a view"
rig_assert_eq "$(app_json 's["hidden"]')" False "not hidden"

# The page's own app_ready was answered: only then does it set its title.
if ! rig_wait '[[ "$(app_title)" =~ ^Count\ [0-9]+$ ]]' 30; then
  cat "$RIG_OUT/app-calculator.log"
  rig_assert_eq "$(app_title)" "Count N" "the test app page ran and its calls were answered"
fi
rig_assert_eq "$(app_json 's["refused_loads"]')" "[]" "nothing was loaded from outside pikko://"

# CallAs: the same decode + permission + handler path as the page's.
reply="$(app_call_as calculator '{"id":7,"body":{"call":"app_ready"}}')"
rig_assert_eq "$(json_get "$reply" 'j["id"], j["err"]')" "(7, None)" "app_ready is answered"
rig_assert_eq "$(json_get "$reply" 'sorted(j)')" "['err', 'id', 'ok']" "the reply is a Reply"
rig_assert_eq "$(json_get "$reply" 'sorted(j["ok"])')" "['state']" "app_ready's reply carries the kept state"

before="$(app_json 's["bridge_errors"]')"
reply="$(app_call_as calculator '{"id":1,"body":{"call":"app_ready"},"x":1}')"
rig_assert_eq "$(json_get "$reply" 'j["ok"] is None and bool(j["err"])')" True "an unknown field is refused with {err}"
rig_assert_eq "$(json_get "$reply" 'j["id"]')" 1 "the refusal carries the page's id"
rig_assert_eq "$(app_json 's["bridge_errors"]')" "$((before + 1))" "a malformed envelope counts as a bridge error"

reply="$(app_call_as calculator '{"id":2,"body":{"call":"agent_ask","args":{"text":"hi"}}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" "This app can't do that." "the Calculator may not call the agent"
rig_assert_eq "$(app_json 's["bridge_errors"]')" "$((before + 2))" "a refused call counts too"

before="$(app_json 's["bridge_errors"]')"
reply="$(app_call_as calculator '{"id":3,"body":{"call":"app_set_title","args":{"title":"Sums"}}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" None "app_set_title is answered"
rig_assert_eq "$(app_title)" "Sums" "and sets the window's title"
rig_assert_eq "$(app_json 's["bridge_errors"]')" "$before" "a good call is not an error"

if app_call_as nothing '{"id":3,"body":{"call":"app_ready"}}' >/dev/null 2>&1; then
  rig_assert_eq "answered" "a D-Bus error" "CallAs with an unknown app"
fi

# A second launch hands over to the first: same window, no second process.
WEB="$(app_json 's["web_process_pids"]')"
rc=0
"$APP_BIN" calculator >/dev/null 2>&1 || rc=$?
rig_assert_eq "$rc" 0 "a second pikko-app calculator succeeds"
sleep 1
rig_assert_eq "$(app_procs calculator)" 1 "there is still one pikko-app calculator process"
rig_assert_eq "$(app_json 'len(s["windows"])')" 1 "and one window"
rig_assert_eq "$(app_json 's["web_process_pids"]')" "$WEB" "with the same web process"
rig_assert_eq "$(shell_json 'len([t for t in s["toplevels"] if t["app_id"] == "org.pikkoos.Calculator"])')" 1 "and one toplevel"

echo "host ok"

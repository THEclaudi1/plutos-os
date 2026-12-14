#!/usr/bin/env bash
# App test: hiding an app (Task 4). `hidden true` destroys each window's web
# view, so the web process exits within 2 s, while the window stays; `hidden
# false` brings a view back within 2 s, with a new web process, and the page
# gets back the state it kept (the test app's counter).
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

app_build
rig_up
app_start calculator

rig_wait '[[ "$(app_title)" =~ ^Count\ [0-9]+$ ]]' 30 || {
  cat "$RIG_OUT/app-calculator.log"
  rig_assert_eq "$(app_title)" "Count N" "the test app page ran"
}
COUNT_TITLE="$(app_title)"
rig_assert_eq "$(app_json 'len(s["web_process_pids"])')" 1 "one web process while shown"
PID0="$(app_json 's["web_process_pids"][0]')"
HOST_KB="$(rig_mem "$APP_PID")"
# The host puts its own title on the window now; only the page can set the
# counter's back, so seeing it again means the page ran with its state.
reply="$(app_call_as calculator '{"id":4,"body":{"call":"app_set_title","args":{"title":"cleared"}}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" None "the title is cleared"

# Hide: the web process is gone within 2 s, the window is not.
app_action hidden true
rig_wait '[ "$(app_json "len(s[\"web_process_pids\"])")" = 0 ]' 2 || {
  cat "$RIG_OUT/app-calculator.log"
  rig_assert_eq "$(app_state)" "no web process" "hidden true releases the web process within 2 s"
}
rig_assert_eq "$(app_json 's["hidden"]')" True "hidden"
rig_assert_eq "$(app_json 'len(s["windows"])')" 1 "the window still exists"
rig_assert_eq "$(app_json 's["windows"][0]["has_view"]')" False "but has no view"
rig_assert_eq "$(app_title)" "cleared" "and keeps its title"
# The process is alive and small.
kill -0 "$APP_PID"
echo "hidden: host_kb=$(rig_mem "$APP_PID") shown host_kb=$HOST_KB" >"$RIG_OUT/hidden-mem.txt"

# Show: a view returns within 2 s, in a new web process, and its page gets the
# state it kept, so the counter is the same.
app_action hidden false
rig_wait '[ "$(app_json "s[\"windows\"][0][\"has_view\"]")" = True ]' 2 || {
  rig_assert_eq "$(app_state)" "a view" "hidden false brings a view back within 2 s"
}
rig_assert_eq "$(app_json 's["hidden"]')" False "not hidden"
rig_wait '[ "$(app_json "len(s[\"web_process_pids\"])")" = 1 ]' 10 || {
  rig_assert_eq "$(app_state)" "one web process" "the view has a web process"
}
rig_assert_eq "$(app_json 's["web_process_pids"][0] != '"$PID0"'')" True "a new web process"
rig_wait '[ "$(app_title)" = "$COUNT_TITLE" ]' 10 || {
  cat "$RIG_OUT/app-calculator.log"
  rig_assert_eq "$(app_title)" "$COUNT_TITLE" "the page's counter is unchanged after hide and show"
}
rig_assert_eq "$(app_json 's["refused_loads"]')" "[]" "nothing was loaded from outside pikko://"

echo "hidden ok"

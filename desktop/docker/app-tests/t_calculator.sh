#!/usr/bin/env bash
# App test: the Calculator (Task 5), its own page and the real backend.
#   - typing 6*7 and Enter shows 42 (the AT-SPI tree has it);
#   - the Calculator may not call the agent (CallAs agent_ask is refused);
#   - the backend groups numbers by LC_NUMERIC (Indian here) and keeps the
#     history; what the page kept is in ~/.local/state/pikko/apps/calculator.json
#     (private) and comes back after the process is killed and started again;
#   - atspi_check: every focusable node has a name and a role a screen reader
#     handles (WebKitGTK's own text-input node, which has neither, is left out).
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

# The page first: without it nothing below means anything (and no cargo build).
if [ ! -f "${PIKKO_UI_DIST:-$PWD/desktop/ui/dist}/apps/calculator/index.html" ]; then
  echo "t_calculator: the UI build has no Calculator page; run desktop/docker/ui-run.sh npm run build:test" >&2
  exit 1
fi
shell_build
app_build

rig_up
# The shell lists the toplevels (which one has the keyboard).
shell_start

# Numbers are grouped as the locale says; the backend reads it at start.
export LC_NUMERIC=en_IN.UTF-8
unset LC_ALL
STATE_FILE="$XDG_STATE_HOME/pikko/apps/calculator.json"
rm -f "$STATE_FILE"

# "role:name" of every node of the AT-SPI tree.
names() {
  rig_atspi_dump | python3 -c '
import json, sys

def walk(n):
    if n["name"]:
        yield n["role"] + ":" + n["name"]
    for c in n.get("children", []):
        yield from walk(c)

print("\n".join(walk(json.load(sys.stdin))))'
}
shows() { names | grep -q -- "$1"; }
page_up() { shows '^radio button:Standard$'; }
has_keyboard() {
  [ "$(shell_json '[t["activated"] for t in s["toplevels"] if t["app_id"] == "org.pikkoos.Calculator"]')" = "[True]" ]
}

start_calculator() {
  APP_PAGE="" app_start calculator
  rig_wait 'page_up' 60 || {
    cat "$RIG_OUT/app-calculator.log"
    names >&2 || true
    rig_assert_eq "no Standard tab" "the Calculator's page" "the Calculator's own page is up"
  }
  rig_wait 'has_keyboard' 30 || rig_assert_eq "$(shell_json 's["toplevels"]')" "the Calculator, activated" "the Calculator has the keyboard"
}

start_calculator
rig_assert_eq "$(app_json 'len(s["windows"])')" 1 "one window"
rig_assert_eq "$(app_json 's["refused_loads"]')" "[]" "nothing was loaded from outside pikko://"

# The first key may be lost while the window takes the keyboard: type 6 until
# it shows, then clear and type the real sum.
rig_wait 'rig_type 6; sleep 0.5; shows "^panel:Result 6$"' 30 || {
  names >&2 || true
  rig_assert_eq "no 6" "6" "typing reaches the Calculator"
}
rig_key Escape
rig_wait '! shows "^panel:Result 6$"' 10 || rig_assert_eq "6 still shown" "cleared" "Esc clears the entry"
rig_type "6*7"
rig_wait 'shows "^panel:Result 6×7$"' 10 || {
  names >&2 || true
  rig_assert_eq "no 6×7" "6×7" "the keys make the sum"
}
rig_key Return
rig_wait 'shows "^panel:Result 42$"' 10 || {
  cat "$RIG_OUT/app-calculator.log"
  names >&2 || true
  rig_assert_eq "no 42" "42" "6*7 and Enter show 42"
}

# The Calculator may not talk to the agent; its own calls work as itself.
before="$(app_json 's["bridge_errors"]')"
reply="$(app_call_as calculator '{"id":2,"body":{"call":"agent_ask","args":{"text":"hi"}}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" "This app can't do that." "agent_ask is refused for the Calculator"
rig_assert_eq "$(app_json 's["bridge_errors"]')" "$((before + 1))" "and counted"
for other in notes files viewer; do
  reply="$(app_call_as "$other" '{"id":3,"body":{"call":"calc_eval","args":{"expr":"1+1","mode":"standard","angle":"degrees"}}}')"
  rig_assert_eq "$(json_get "$reply" 'j["err"]')" "This app can't do that." "$other may not use the Calculator's calls"
done

# The real engine and the locale's grouping (Indian here).
reply="$(app_call_as calculator '{"id":4,"body":{"call":"calc_eval","args":{"expr":"18500÷4","mode":"standard","angle":"degrees"}}}')"
rig_assert_eq "$(json_get "$reply" 'j["ok"]["text"], j["ok"]["error"]')" "('4,625', None)" "18500÷4 is 4,625"
reply="$(app_call_as calculator '{"id":5,"body":{"call":"calc_eval","args":{"expr":"12345678+0","mode":"standard","angle":"degrees"}}}')"
rig_assert_eq "$(json_get "$reply" 'j["ok"]["text"]')" "1,23,45,678" "lakh and crore grouping from LC_NUMERIC"
reply="$(app_call_as calculator '{"id":6,"body":{"call":"calc_eval","args":{"expr":"1÷0","mode":"standard","angle":"degrees"}}}')"
rig_assert_eq "$(json_get "$reply" 'j["ok"]["text"] == "" and j["ok"]["error"]')" "Cannot divide by zero" "division by zero is a plain sentence"
reply="$(app_call_as calculator '{"id":7,"body":{"call":"calc_eval","args":{"expr":"sin(30)","mode":"scientific","angle":"degrees"}}}')"
rig_assert_eq "$(json_get "$reply" 'j["ok"]["text"]')" "0.5" "sin(30) in degrees is 0.5"
reply="$(app_call_as calculator '{"id":8,"body":{"call":"calc_convert","args":{"category":"length","from":"km","to":"mi","value":"10"}}}')"
rig_assert_eq "$(json_get "$reply" 'j["ok"]["text"]')" "6.21371192237" "10 km in miles"
reply="$(app_call_as calculator '{"id":9,"body":{"call":"calc_grouping"}}')"
rig_assert_eq "$(json_get "$reply" 'j["ok"]["grouping"]')" "indian" "LC_NUMERIC=en_IN gives Indian grouping"

# The page kept its state on change: the file is there, private, and holds 6×7.
rig_wait 'grep -q "6×7" "$STATE_FILE"' 10 || {
  ls -la "$XDG_STATE_HOME/pikko/apps" >&2 || true
  rig_assert_eq "no state file" "6×7 in $STATE_FILE" "the Calculator keeps its state on change"
}
rig_assert_eq "$(stat -c %a "$STATE_FILE")" 600 "the state file is private"
rig_assert_eq "$(stat -c %a "$(dirname "$STATE_FILE")")" 700 "and so is its folder"

# The accessibility tree: names and roles a screen reader handles.
python3 desktop/docker/rig/atspi_check.py --app pikko-app --allow-webkit-input \
  --require "radio button:Standard" --require "radio button:Scientific" --require "radio button:Convert" \
  --require "push button:Equals" --require "push button:History"

# Kill it (as a crash would) and start it again: the history comes back. Nothing
# shows 42 until History is open (Tab to the History button, then Enter).
kill -KILL "$APP_PID"
rig_wait '! kill -0 "$APP_PID"' 10 || rig_assert_eq "alive" "gone" "the Calculator was killed"
start_calculator
rig_assert_eq "$(shows '42' && echo yes || echo no)" no "the answer is not on screen before History is open"
rig_key Tab
rig_key Tab
rig_key Return
rig_wait 'shows "42"' 10 || {
  cat "$RIG_OUT/app-calculator.log"
  names >&2 || true
  rig_assert_eq "no 42" "a history row with 42" "killing and restarting restores the history rows"
}
reply="$(app_call_as calculator '{"id":10,"body":{"call":"calc_load_state"}}')"
rig_assert_eq "$(json_get "$reply" 'j["ok"]["state"]["history"][0]["expr"], j["ok"]["state"]["history"][0]["result"]')" "('6×7', '42')" "calc_load_state hands the saved history back"
rig_assert_eq "$(json_get "$reply" 'j["ok"]["state"]["mode"]')" standard "and the tab"
rig_assert_eq "$(app_json 's["refused_loads"]')" "[]" "nothing was loaded from outside pikko://"

echo "calculator ok"

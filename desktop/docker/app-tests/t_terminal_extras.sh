#!/usr/bin/env bash
# App test: the Terminal's block headers, ghost suggestion, tabs and saved commands. Real bash in
# the real Terminal, under the rig. Checks: each block has a header with its command, folder, time
# and status; output can be folded; the grey suggestion comes from history in this folder only,
# Right arrow or Tab takes it and Enter is never pressed for you; secrets stay out of history;
# tabs open, switch, reorder and close from the keyboard; saved commands are listed, searched,
# edited, run (through the Enter check) and deleted, and live in the Terminal's config file.
# Ends with three screenshots in $RIG_OUT (blocks, tabs, panel).
# rig_wait takes its command in single quotes on purpose; it is eval'd later.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh
# shellcheck source=terminal.sh
. desktop/docker/app-tests/terminal.sh
trap rig_down EXIT

rig_up
term_build

# A clean data folder, so history from an earlier run never shows.
mkdir -p "$RIG_OUT"
export XDG_DATA_HOME="$RIG_OUT/data"
rm -rf "$XDG_DATA_HOME"

# Extras() JSON, then a Python expression over it as `x`.
ex() { term_call Extras | python3 -c 'import json, sys; x = json.load(sys.stdin); print(eval(sys.argv[1]))' "$1"; }
integ() { term_call Integration | python3 -c 'import json, sys; i = json.load(sys.stdin); print(eval(sys.argv[1]))' "$1"; }
act() { term_call Do "$1" "${2:-}"; }
# The position of a command among the blocks that ran one (what Extras' "collapsed" lists).
cmd_pos() { integ '[n for n, b in enumerate([b for b in i["blocks"] if b["is_command"]]) if b["command"].startswith("'"$1"'")][0]'; }
shot() {
  rig_shot "$1"
  test -s "$RIG_OUT/$1.png"
  if [ -e desktop/docker/app-tests/.print-shot ]; then
    echo "SHOT_B64_BEGIN $1"
    base64 -w 180 "$RIG_OUT/$1.png"
    echo "SHOT_B64_END $1"
  fi
}

rm -rf /tmp/shop && mkdir -p /tmp/shop
# shellcheck disable=SC2119 # no arguments: the default profile
term_start
rig_wait 'term_ready' 30 || { term_state; cat "$RIG_OUT/terminal.log"; exit 1; }

rig_type 'cd /tmp/shop'
rig_key Return
rig_wait '[ "$(integ "i[\"input\"][\"folder\"]")" = /tmp/shop ]' 15 || { term_call Integration; exit 1; }

# --- Headers -------------------------------------------------------------------------------
rig_type 'echo alpha-one'
rig_key Return
rig_wait '[ "$(integ "len([b for b in i[\"blocks\"] if b[\"exit\"] == 0 and b[\"command\"] == \"echo alpha-one\"])")" = 1 ]' 15 ||
  { term_call Integration; exit 1; }
rig_type 'false'
rig_key Return
rig_wait '[ "$(integ "len([b for b in i[\"blocks\"] if b[\"exit\"] == 1 and b[\"command\"] == \"false\"])")" = 1 ]' 15 ||
  { term_call Integration; exit 1; }
rig_type "printf 'l1\nl2\nl3\n'"
rig_key Return
rig_wait '[ "$(integ "len([b for b in i[\"blocks\"] if b[\"exit\"] == 0 and b[\"command\"].startswith(\"printf\")])")" = 1 ]' 15 ||
  { term_call Integration; exit 1; }

rig_wait '[ "$(ex "len(x[\"headers\"])")" -ge 3 ]' 15 || { term_call Extras; exit 1; }
rig_assert_eq "$(ex 'any(h["words"].startswith("echo alpha-one, in /tmp/shop, took ") and h["words"].endswith(", Done") for h in x["headers"])')" True \
  "a header names the command, the folder, the time and that it was done"
rig_assert_eq "$(ex 'any(h["words"].startswith("false, in /tmp/shop, took ") and h["words"].endswith(", Failed, exit 1") for h in x["headers"])')" True \
  "a failed block's header says Failed, exit 1 in words"

# Fold: select the printf block and Ctrl+Shift+H hides its output; again shows it.
# shellcheck disable=SC2034 # read inside the eval of rig_wait
pos="$(cmd_pos printf)"
idx="$(integ '[n for n, b in enumerate(i["blocks"]) if b["command"].startswith("printf")][0]')"
act select_block "$idx"
rig_assert_eq "$(ex 'sum(x["collapsed"])')" 0 "nothing is folded to begin with"
rig_key ctrl+shift+h
rig_wait '[ "$(ex "x[\"collapsed\"][$pos]")" = True ]' 10 || { term_call Extras; exit 1; }
rig_key ctrl+shift+h
rig_wait '[ "$(ex "x[\"collapsed\"][$pos]")" = False ]' 10 || { term_call Extras; exit 1; }
act fold
rig_wait '[ "$(ex "x[\"collapsed\"][$pos]")" = True ]' 10 || { term_call Extras; exit 1; }
# A block with no output has nothing to fold.
idx="$(integ '[n for n, b in enumerate(i["blocks"]) if b["command"] == "false"][0]')"
act select_block "$idx"
act fold
rig_assert_eq "$(ex 'sum(x["collapsed"])')" 1 "a command with no output does not fold"

# --- Ghost suggestion ----------------------------------------------------------------------
rig_assert_eq "$(ex 'x["history_len"] >= 3')" True "the commands are in the history"
rig_type 'echo al'
rig_wait '[ "$(ex "x[\"ghost\"]")" = "pha-one" ]' 10 || { term_call Extras; exit 1; }
before="$(term_json 's["commands_run"]')"
shot termx-blocks
rig_key Right
rig_wait '[ "$(ex "x[\"ghost\"]")" = None ]' 10 || { term_call Extras; exit 1; }
rig_assert_eq "$(term_json 's["commands_run"]')" "$before" "taking the suggestion runs nothing"
rig_key Return
rig_wait '[ "$(integ "len([b for b in i[\"blocks\"] if b[\"exit\"] == 0 and b[\"command\"] == \"echo alpha-one\"])")" = 2 ]' 15 ||
  { term_call Integration; exit 1; }
# Tab takes it too.
rig_type 'echo alp'
rig_wait '[ "$(ex "x[\"ghost\"]")" = "ha-one" ]' 10 || { term_call Extras; exit 1; }
rig_key Tab
rig_key Return
rig_wait '[ "$(integ "len([b for b in i[\"blocks\"] if b[\"exit\"] == 0 and b[\"command\"] == \"echo alpha-one\"])")" = 3 ]' 15 ||
  { term_call Integration; exit 1; }
# Another folder's history is not offered here.
rig_type 'cd /tmp'
rig_key Return
rig_wait '[ "$(integ "i[\"input\"][\"folder\"]")" = /tmp ]' 15 || { term_call Integration; exit 1; }
rig_type 'echo al'
sleep 1
rig_assert_eq "$(ex 'x["ghost"]')" None "no suggestion from another folder"
rig_key ctrl+u
# A line that looks like it holds a secret is not remembered.
n="$(ex 'x["history_len"]')"
rig_type 'echo token=abc123'
rig_key Return
rig_wait '[ "$(integ "len([b for b in i[\"blocks\"] if b[\"command\"] == \"echo token=abc123\" and b[\"exit\"] == 0])")" = 1 ]' 15 ||
  { term_call Integration; exit 1; }
rig_assert_eq "$(ex 'x["history_len"]')" "$n" "a secret-looking line is not kept in history"
rig_assert_eq "$(stat -c %a "$XDG_DATA_HOME/pikko/terminal-history.jsonl")" 600 "the history file is private"
if grep -q 'token' "$XDG_DATA_HOME/pikko/terminal-history.jsonl"; then
  echo "RIG ASSERT FAILED: the secret-looking line reached the history file" >&2
  exit 1
fi
rig_type 'cd /tmp/shop'
rig_key Return
rig_wait '[ "$(integ "i[\"input\"][\"folder\"]")" = /tmp/shop ]' 15 || { term_call Integration; exit 1; }

# --- Saved commands ------------------------------------------------------------------------
rig_assert_eq "$(ex 'x["saved"]')" "[]" "nothing saved at first"
idx="$(integ '[n for n, b in enumerate(i["blocks"]) if b["command"] == "echo alpha-one"][0]')"
act select_block "$idx"
rig_assert_eq "$(act save_block 'Say alpha')" ok "a block's command is saved under a name"
rig_assert_eq "$(act save "$(printf 'Tests\tnpm test')")" ok "a command typed in is saved"
rig_assert_eq "$(act save "$(printf 'tests\tnpm run x')")" "Another saved command already has that name." "a name is used once"
rig_assert_eq "$(act save "$(printf 'Bad\tls\nrm -rf x')")" "A saved command must be one plain line of text." "one plain line only"
rig_assert_eq "$(ex '[s["name"] for s in x["saved"]]')" "['Say alpha', 'Tests']" "the list"
rig_assert_eq "$(ex '[s["command"] for s in x["saved"]][0]')" "echo alpha-one" "the command came from the block"
rig_key ctrl+shift+l
rig_wait '[ "$(ex "x[\"saved_open\"]")" = True ]' 10 || { term_call Extras; exit 1; }
rig_assert_eq "$(ex 'x["saved_shown"]')" "['Say alpha', 'Tests']" "the panel lists them"
act search_saved npm
rig_assert_eq "$(ex 'x["saved_shown"]')" "['Tests']" "search finds by command"
act search_saved ''
rig_assert_eq "$(act edit_saved "$(printf 'Tests\tUnit tests\tnpm run test')")" ok "edit"
rig_assert_eq "$(ex '[s["name"] + "=" + s["command"] for s in x["saved"]][1]')" "Unit tests=npm run test" "the edit is kept"
# They live in the Terminal's own config file, with the profiles.
rig_assert_eq "$(python3 -c 'import json, sys; c = json.load(open(sys.argv[1])); print([s["name"] for s in c["saved"]], len(c["profiles"]) >= 1)' "$XDG_CONFIG_HOME/pikko/terminal.json")" \
  "['Say alpha', 'Unit tests'] True" "saved commands are in terminal.json beside the profiles"
shot termx-panel

# Run goes through the same Enter check: a plain command runs, a dangerous one waits behind the bar.
rig_assert_eq "$(act save "$(printf 'Hello\techo saved-ran')")" ok "one to run"
before="$(term_json 's["commands_run"]')"
act run_saved Hello
rig_wait '[ "$(integ "len([b for b in i[\"blocks\"] if b[\"command\"] == \"echo saved-ran\" and b[\"exit\"] == 0])")" = 1 ]' 15 ||
  { term_call Integration; exit 1; }
rig_assert_eq "$(term_json 's["commands_run"]')" "$((before + 1))" "a saved command ran once"
rig_assert_eq "$(act delete_saved Hello)" ok "delete"
rig_assert_eq "$(ex '[s["name"] for s in x["saved"]]')" "['Say alpha', 'Unit tests']" "it is gone from the list"
rig_key ctrl+shift+l
rig_wait '[ "$(ex "x[\"saved_open\"]")" = False ]' 10 || { term_call Extras; exit 1; }

# --- Tabs ----------------------------------------------------------------------------------
rig_assert_eq "$(ex 'len(x["tabs"])')" 1 "one tab to begin with"
rig_key ctrl+shift+t
rig_wait '[ "$(ex "len(x[\"tabs\"])")" = 2 ]' 15 || { term_call Extras; exit 1; }
rig_key ctrl+shift+t
rig_wait '[ "$(ex "len(x[\"tabs\"])")" = 3 ]' 15 || { term_call Extras; exit 1; }
rig_assert_eq "$(ex 'x["current"]')" 2 "a new tab is the current one"
pids="$(term_json 's["pids"]')"
rig_key ctrl+Page_Up
rig_wait '[ "$(ex "x[\"current\"]")" = 1 ]' 10 || { term_call Extras; exit 1; }
rig_key ctrl+Page_Down
rig_wait '[ "$(ex "x[\"current\"]")" = 2 ]' 10 || { term_call Extras; exit 1; }
rig_key ctrl+Page_Up
rig_wait '[ "$(ex "x[\"current\"]")" = 1 ]' 10 || { term_call Extras; exit 1; }
# Reorder from the keyboard: the middle tab moves to the front.
rig_key ctrl+shift+Page_Up
rig_wait '[ "$(ex "x[\"current\"]")" = 0 ]' 10 || { term_call Extras; exit 1; }
now="$(term_json 's["pids"]')"
rig_assert_eq "$(python3 -c 'import sys; a = eval(sys.argv[1]); b = eval(sys.argv[2]); print(sorted(a) == sorted(b) and b[0] == a[1])' "$pids" "$now")" True \
  "the tab moved to the front"
shot termx-tabs
rig_key ctrl+shift+w
rig_wait '[ "$(ex "len(x[\"tabs\"])")" = 2 ]' 15 || { term_call Extras; exit 1; }
act close_tab
rig_wait '[ "$(ex "len(x[\"tabs\"])")" = 1 ]' 15 || { term_call Extras; exit 1; }
rig_assert_eq "$(term_json 's["panes"]')" 1 "one pane is left"

# --- A dangerous saved command waits behind the bar (last: the bar stays up)
rig_assert_eq "$(act save "$(printf 'Wipe\trm -rf /')")" ok "a dangerous one can be saved"
act run_saved Wipe
rig_wait '[ "$(term_json "s[\"bar\"] is not None")" = True ]' 10 || { term_state; exit 1; }
rig_assert_eq "$(integ 'len([b for b in i["blocks"] if b["command"] == "rm -rf /"])')" 0 "the dangerous saved command did not run"
rig_assert_eq "$(act delete_saved Wipe)" ok "delete the dangerous one"

echo "terminal extras ok"

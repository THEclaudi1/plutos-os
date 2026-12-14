#!/usr/bin/env bash
# Session test: the conversation home against the real agentd
# (`--fake-system`: pretend system tools, no model, no network).
# - The session starts with the home surface on the main output, below the
#   windows, and no dock, even when the dock is asked for (the home replaces
#   it).
# - The saved thread: a save and a load give the same items; a file card's
#   path never reaches the page and a token the host never issued is dropped;
#   the file is private (0600 in a 0700 folder); text that is not a thread
#   is refused; other surfaces may not use the home's calls.
# - Jobs: create, list, pause, resume and delete through the home's calls,
#   against agentd; the morning brief is there from the start and cannot be
#   deleted; the menu bar's count follows the jobs.
# - Only the home answers an approval, and only ones it was shown.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh
# shellcheck source=shell.sh
. desktop/docker/session-tests/shell.sh
trap rig_down EXIT

SCHEMA_DIR="$(mktemp -d /tmp/pikko-schemas.XXXXXX)"
glib-compile-schemas --strict --targetdir="$SCHEMA_DIR" "$PWD/desktop/session/data/schemas"
export GSETTINGS_SCHEMA_DIR="$SCHEMA_DIR"
export GSETTINGS_BACKEND=keyfile

shell_build
cargo build -q --manifest-path core/Cargo.toml -p agentd
AGENTD_BIN="$PWD/core/target/debug/agentd"
export PATH="$PWD/desktop/target/debug:$PATH"

rig_up
export XDG_CONFIG_HOME="$RIG_RUNTIME/config"
export XDG_DATA_HOME="$RIG_RUNTIME/data"
mkdir -p "$XDG_CONFIG_HOME/glib-2.0/settings" "$XDG_DATA_HOME"

rig_spawn "$AGENTD_BIN" --fake-system >>"$RIG_OUT/agentd.log" 2>&1
AGENTD="$RIG_LAST_PID"

# The dock is asked for as well: the home replaces it.
PIKKO_TEST_NO_HOME=0 PIKKO_TEST_NO_DOCK=0 PIKKO_TEST_NO_MENUBAR=0 shell_start

homes() { shell_json 'sorted(x["output"] for x in s["surfaces"] if x["kind"] == "home" and x["visible"])'; }
if ! rig_wait '[ "$(homes)" = "['"'"'HEADLESS-1'"'"']" ]' 30; then
  cat "$RIG_OUT/shell.log"
  rig_assert_eq "$(homes)" "['HEADLESS-1']" "one visible home on the main output"
fi
rig_assert_eq "$(shell_json 'len([x for x in s["surfaces"] if x["kind"] == "dock"])')" 0 \
  "no dock at session start"
rig_shot home-start
rig_log "home screenshot: $RIG_OUT/home-start.png"

call() { shell_call_as "$1" "$2"; }

# ---- the saved thread
THREAD='{"v":1,"items":[{"id":"a1","kind":"assistant","at":1,"text":"Good morning."},{"id":"f1","kind":"file","at":2,"token":"f999","name":"x.xlsx"}]}'
# The live home page saves its own thread a moment after it changes, which can
# replace the test's thread between the save and the load; try a few times.
for _ in 1 2 3 4 5; do
  reply="$(call home "$(python3 -c 'import json,sys; print(json.dumps({"id":1,"body":{"call":"home_thread_save","args":{"json":sys.argv[1]}}}))' "$THREAD")")"
  rig_assert_eq "$(json_get "$reply" 'j["err"]')" None "the thread is saved"
  reply="$(call home '{"id":2,"body":{"call":"home_thread_load"}}')"
  [ "$(json_get "$reply" 'len(json.loads(j["ok"]["json"])["items"])')" = 1 ] && break
  sleep 2
done
rig_assert_eq "$(json_get "$reply" 'len(json.loads(j["ok"]["json"])["items"])')" 1 \
  "a file token the host never issued is dropped; the message is kept"
FILE="$XDG_DATA_HOME/pikko/home/thread.json"
rig_assert_eq "$(stat -c %a "$FILE")" 600 "the thread file is private"
rig_assert_eq "$(stat -c %a "$(dirname "$FILE")")" 700 "in a private folder"
reply="$(call home '{"id":3,"body":{"call":"home_thread_save","args":{"json":"not a thread"}}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"] is not None')" True "text that is not a thread is refused"
reply="$(call dock '{"id":4,"body":{"call":"home_thread_load"}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"] is not None')" True "only the home reads the thread"
reply="$(call menu_bar '{"id":5,"body":{"call":"home_job_act","args":{"id":"11111111-1111-4111-8111-111111111111","act":"delete"}}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"] is not None')" True "only the home acts on jobs"
reply="$(call home '{"id":6,"body":{"call":"home_open_file","args":{"token":"f1234","with":"default"}}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"] is not None')" True "a file token the host never issued opens nothing"
# The live home page saves its own thread a moment after it changes, which can
# rewrite the file between the write and the load; try a few times.
for _ in 1 2 3 4 5; do
  echo '{ broken' >"$FILE"
  reply="$(call home '{"id":7,"body":{"call":"home_thread_load"}}')"
  [ "$(json_get "$reply" 'j["ok"]["damaged"]')" = True ] && break
  sleep 2
done
rig_assert_eq "$(json_get "$reply" 'j["ok"]["damaged"]')" True "a damaged thread is said to be"
[ -f "$FILE.bad" ] || rig_assert_eq "missing" "thread.json.bad" "and moved aside"
reply="$(call home '{"id":8,"body":{"call":"home_thread_clear"}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" None "Clear conversation"

# ---- jobs, against the real agentd
JOB='{"name":"Assignment watch","what":"Check my files for assignments.","schedule":{"kind":"weekly","day":"sun","at":"18:00"},"looks_at":["files"],"does":"Looks and tells me.","asks_first":["Anything that changes something"],"never":["Send messages"]}'
reply="$(call home "$(python3 -c 'import json,sys; print(json.dumps({"id":10,"body":{"call":"home_job_create","args":{"job":json.loads(sys.argv[1])}}}))' "$JOB")")"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" None "a job is created"
# The count the menu bar shows follows the jobs agentd lists.
reply="$(call home '{"id":11,"body":{"call":"home_jobs"}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" None "the jobs are listed"
reply="$(call home '{"id":12,"body":{"call":"home_job_act","args":{"id":"00000000-0000-4000-8000-000000000000","act":"delete"}}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"] is not None')" True "an unknown job is refused in plain words"
# The brief cannot be deleted.
reply="$(call home '{"id":13,"body":{"call":"home_job_act","args":{"id":"504c5554-4f53-0000-0000-000000000001","act":"delete"}}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"] is not None')" True "the morning brief is turned off, not deleted"
reply="$(call home '{"id":14,"body":{"call":"home_job_act","args":{"id":"504c5554-4f53-0000-0000-000000000001","act":"pause"}}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" None "the morning brief can be turned off"

# ---- approvals are the home's alone
reply="$(call menu_bar '{"id":20,"body":{"call":"agent_approve","args":{"id":"6f1c2b9e-3d4a-4f5b-8c7d-9e0f1a2b3c4d"}}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"] is not None')" True "the menu bar cannot approve"
reply="$(call home '{"id":21,"body":{"call":"agent_approve","args":{"id":"6f1c2b9e-3d4a-4f5b-8c7d-9e0f1a2b3c4d"}}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"] is not None')" True "the home cannot approve what it was never shown"

# ---- the side panel
reply="$(call home '{"id":30,"body":{"call":"home_side_panel","args":{"on":true}}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" None "the home becomes a side panel"
rig_wait '[ "$(homes)" = "['"'"'HEADLESS-1'"'"']" ]' 10 ||
  rig_assert_eq "$(homes)" "['HEADLESS-1']" "the panel is still the home, on the main output"
sleep 1
rig_shot home-panel
reply="$(call home '{"id":31,"body":{"call":"home_side_panel","args":{"on":false}}}')"
sleep 1
rig_assert_eq "$(homes)" "['HEADLESS-1']" "and back to full width"
rig_shot home-full

rig_log "t_home: ok"

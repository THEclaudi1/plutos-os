#!/usr/bin/env bash
# App test: Clock is light. The shipped build (release, no test hooks), with the shell and
# pikko-ringer beside it as on a real desktop: Clock's own process and its WebKit processes are at
# most 100 MB together, on the page of alarms, and on the World clock with 30 cities while it finds
# one more. The numbers go to $RIG_OUT/clock-mem.txt, with the Calculator's to compare with. The
# World clock is chosen in the menu bar, as a person would.
# rig_wait takes its command in single quotes on purpose; it is eval'd later.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh
# shellcheck source=../rig/ringer.sh
. desktop/docker/rig/ringer.sh
# shellcheck source=../session-tests/shell.sh
. desktop/docker/session-tests/shell.sh
# shellcheck source=../session-tests/lib_appmem.sh
. desktop/docker/session-tests/lib_appmem.sh
trap rig_down EXIT

LIMIT_MB=100

shell_build
ringer_build
cargo build -q --release --locked --manifest-path desktop/Cargo.toml -p pikko-app-host

LABWC_DIR="$(mktemp -d /tmp/pikko-labwc.XXXXXX)"
cp -R desktop/session/data/labwc/. "$LABWC_DIR/"
rig_up --labwc-config "$LABWC_DIR"
export XDG_DATA_HOME="$RIG_RUNTIME/data" XDG_STATE_HOME="$RIG_RUNTIME/state"
ringer_start
for i in 0 1 2 3 4; do tell SetAlarm "{\"hour\":7,\"minute\":$((i * 10)),\"days\":31,\"name\":\"Alarm $i\"}"; done
tell StartTimer 3600 Rice
mkdir -p "$XDG_STATE_HOME/pikko/apps"
IDS="$(head -30 desktop/apps-core/data/cities.tsv | cut -f1 | paste -sd, -)"
printf '{"version":1,"stopwatch":{"since":null,"before_ms":0,"laps":[]},"cities":[%s]}' "$IDS" \
  >"$XDG_STATE_HOME/pikko/apps/clock.json"
# The shell takes an app's menu only from the packaged programs (/usr/bin/pikko-app); a shell with
# test hooks also from $PIKKO_TEST_APPS_DIR, here the release build this test runs.
PIKKO_TEST_APPS_DIR="$PWD/desktop/target/release" PIKKO_TEST_NO_MENUBAR=0 shell_start

: >"$RIG_OUT/clock-mem.txt"
note() { echo "$1: $((APPMEM_HOST_KB + APPMEM_WEB_KB)) kB (host $APPMEM_HOST_KB, web $APPMEM_WEB_KB)" | tee -a "$RIG_OUT/clock-mem.txt"; }
front() { shell_json '[t["app_id"] for t in s["toplevels"] if t["activated"]]'; }

appmem_open calculator
note "the Calculator"
kill "$APPMEM_PID"
rig_wait '[ "$(front)" = "[]" ]' 10 || rig_assert_eq "$(front)" "[]" "the Calculator is closed"

appmem_open clock
rig_wait '[ "$(front)" = "['"'org.pikkoos.Clock'"']" ]' 20 || rig_assert_eq "$(front)" "['org.pikkoos.Clock']" "Clock is in front"
rig_shot clock-mem-alarms
appmem_now
note "alarms"
ALARMS_HOST=$APPMEM_HOST_KB ALARMS_WEB=$APPMEM_WEB_KB

# Asked until the shell has Clock's menu: a choice it refuses ("That menu isn't open any more.")
# reaches nothing.
WORLD='{"id":1,"body":{"call":"shell_app_menu_activate","args":{"item":"view.world"}}}'
menu_world() { json_get "$(shell_call_as menu_bar "$WORLD")" 'j["err"]'; }
rig_wait '[ "$(menu_world)" = None ]' 10 || rig_assert_eq "$(menu_world)" None "the menu bar's World clock"
sleep 1
# From the page's title past the 30 cities' Remove to the line that finds one.
for _ in $(seq 31); do rig_key Tab; done
rig_type "san"
sleep 5
rig_shot clock-mem-world
appmem_now
note "world clock"
# A screen reader's look costs memory, so it comes last.
found() {
  rig_atspi_dump | python3 -c '
import json, sys

def walk(n):
    yield n
    for c in n.get("children", []):
        yield from walk(c)

names = [n["name"] for n in walk(json.load(sys.stdin)) if n["role"] in ("list item", "option", "list box option")]
print(sum(name.startswith("San ") for name in names) > 2)'
}
rig_wait '[ "$(found)" = True ]' 10 || rig_assert_eq "$(rig_atspi_dump | head -c 3000)" "cities called San" "it was finding a city"

appmem_under "$LIMIT_MB" "Clock's World clock"
APPMEM_HOST_KB=$ALARMS_HOST APPMEM_WEB_KB=$ALARMS_WEB
appmem_under "$LIMIT_MB" "Clock's page of alarms"
echo "clock_mem ok"

#!/usr/bin/env bash
# Canned asks (Task 8A): Settings' backend calls org.pikkoos.Shell1.CannedAsk
# (kind: s) on the session bus; the shell relays it to the dock only, which
# sends exactly one agent_ask with the fixed text, through the same path as
# a typed ask. Run inside the rig until Task 9 creates run.sh:
#   desktop/docker/rig-run.sh desktop/docker/settings-tests/t_canned.sh
# - `CannedAsk free-up-space`: State().canned_asks == ["free-up-space"] and
#   the dock shows its Working card (agentd under --fake-system).
# - An unknown kind ("rm -rf /", "", a path) is a D-Bus InvalidArgs error and
#   changes nothing (no ask, no card).
# - agentd locked or down: the dock shows the refusal card, no crash.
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
mkdir -p "$XDG_CONFIG_HOME/glib-2.0/settings" "$XDG_DATA_HOME/applications"

start_agentd() {
  rig_spawn "$AGENTD_BIN" --fake-system "$@" >>"$RIG_OUT/agentd.log" 2>&1
  AGENTD="$RIG_LAST_PID"
}
start_agentd
PIKKO_TEST_NO_DOCK=0 shell_start

indicator() { shell_json 's["indicator"]'; }
docks() { shell_json 'sorted(x["output"] for x in s["surfaces"] if x["kind"] == "dock" and x["visible"])'; }
rig_wait '[ "$(docks)" = "['"'"'HEADLESS-1'"'"']" ]' 30 ||
  rig_assert_eq "$(docks)" "['HEADLESS-1']" "one visible dock on the main output"
rig_wait '[ "$(indicator)" = "AI on device" ]' 20 ||
  rig_assert_eq "$(indicator)" "AI on device" "agentd (device only) is up"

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
has() { shell_names | grep -q -- "$1"; }
canned() { # KIND: gdbus call; prints the output, never fails the script
  gdbus call --session -d org.pikkoos.Shell -o /org/pikkoos/Shell1 \
    -m org.pikkoos.Shell1.CannedAsk "$1" 2>&1 || true
}

rig_assert_eq "$(shell_json 's["canned_asks"]')" "[]" "no canned ask before the first"

# An unknown kind is InvalidArgs and changes nothing.
for bad in "rm -rf /" "" "FREE-UP-SPACE" "../free-up-space" "free-up-space "; do
  out="$(canned "$bad")"
  case "$out" in
    *InvalidArgs*) ;;
    *) rig_assert_eq "$out" "InvalidArgs" "unknown kind '$bad' is refused" ;;
  esac
done
sleep 1
rig_assert_eq "$(shell_json 's["canned_asks"]')" "[]" "refused kinds are not recorded"
rig_assert_eq "$(has 'Working' && echo yes || echo no)" no "and the dock shows no card"

# A known kind: recorded once, and the dock shows its Working card (the
# approval card comes after it, as for a typed "free up space").
out="$(canned free-up-space)"
case "$out" in
  "()"*) ;;
  *) rig_assert_eq "$out" "()" "free-up-space is accepted" ;;
esac
rig_wait '[ "$(shell_json "s[\"canned_asks\"]")" = "[\"free-up-space\"]" ]' 10 ||
  rig_assert_eq "$(shell_json 's["canned_asks"]')" "['free-up-space']" "the ask is recorded once"
rig_wait 'has "Working\|Thinking\|Free up"' 20 || {
  shell_names >&2 || true
  rig_assert_eq "missing" "Working card" "the dock shows its Working card"
}
rig_wait 'has "Free up"' 30 ||
  rig_assert_eq "missing" "Free up" "agentd's approval for the same words a typed ask gets"
rig_shot canned-working
rig_assert_eq "$(shell_json 's["bridge_errors"]')" 0 "no bridge error"
rig_key Escape

# agentd's screen is locked (its pretend lock file): the dock shows the
# refusal card, not a crash, and the ask is still recorded by the shell.
touch "$XDG_RUNTIME_DIR/pikko/fake-locked"
canned set-up-dev-tools >/dev/null
rig_wait 'has "after you unlock"' 15 || {
  shell_names >&2 || true
  rig_assert_eq "missing" "I can do that after you unlock." "the dock shows the refusal card"
}
rig_assert_eq "$(shell_json 's["canned_asks"][-1]')" "set-up-dev-tools" "the ask was still recorded"
rig_assert_eq "$(kill -0 "$SHELL_PID" 2>/dev/null && echo up || echo down)" up "the shell is still running"
rm -f "$XDG_RUNTIME_DIR/pikko/fake-locked"
rig_log "t_canned: ok"

#!/usr/bin/env bash
# Session test: the memory gate. The shipped build (release, no test hooks)
# of pikko-shell runs its real start (wallpaper, menu bar and dock) under
# rig_up with agentd (`--fake-system`); after a 20 s settle, pikko-mem
# counts the shell's own WebKit processes as its pages and network, says it
# in one sentence, and `--gate shell+compositor=420` passes.
#
# 420 MB (amd64) is a regression gate (ruling P3): the rig has no GPU, so PSS
# charges whole shared GTK/WebKit libraries to few processes. arm64 is 460 MB:
# the conversation home measured 429-440 MB there (amd64 about 345 MB); the
# founder raised it on 2026-12-14, with a follow-up to trim the home. The target stays
# 300 MB, measured on real hardware at the M1 founder VM run.
# Writes the sentence and the numbers to $RIG_OUT/memory.txt and
# $RIG_OUT/memory.json.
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

case "$(uname -m)" in
  aarch64|arm64) GATE_MB=460 ;;
  *) GATE_MB=420 ;;
esac

SCHEMA_DIR="$(mktemp -d /tmp/pikko-schemas.XXXXXX)"
glib-compile-schemas --strict --targetdir="$SCHEMA_DIR" "$PWD/desktop/session/data/schemas"
export GSETTINGS_SCHEMA_DIR="$SCHEMA_DIR"
export GSETTINGS_BACKEND=keyfile

# What the package ships: release, without the test-hooks feature.
shell_ui_ready
cargo build -q --release --locked --manifest-path desktop/Cargo.toml -p pikko-shell -p pikko-session
cargo build -q --release --locked --manifest-path core/Cargo.toml -p agentd
REL="$PWD/desktop/target/release"
MEM="$REL/pikko-mem"

# The shipped labwc config (its theme and bindings), as in a real session.
LABWC_DIR="$(mktemp -d /tmp/pikko-labwc.XXXXXX)"
cp -R "$PWD/desktop/session/data/labwc/." "$LABWC_DIR/"
rig_up --labwc-config "$LABWC_DIR"
export XDG_CONFIG_HOME="$RIG_RUNTIME/config"
export XDG_DATA_HOME="$RIG_RUNTIME/data"
mkdir -p "$XDG_CONFIG_HOME/glib-2.0/settings" "$XDG_DATA_HOME/applications"

# The services the menu bar and the dock talk to.
rig_mock_start upower networkmanager
rig_mock_start_file "$PWD/desktop/docker/rig/logind_mock.py" org.freedesktop.login1
rig_mock_systemd

# Transparent huge pages: Ubuntu's default is "madvise", and on such a host
# the shell and agentd run as they are. Docker Desktop's VM says "always",
# which fills a whole 2 MB page for every thread stack and malloc arena (the
# shell read ~440 MB there against ~290 MB on a CI runner), so there, and
# only there, the shell and agentd opt out with PR_SET_THP_DISABLE (WebKit's
# processes inherit it; labwc, started by rig_up, is not wrapped). The host
# setting goes into memory.txt. Only under rig_spawn: it execs, so
# rig_spawn's PID is the program's own.
THP="$(cat /sys/kernel/mm/transparent_hugepage/enabled 2>/dev/null || echo unknown)"
case "$THP" in
  *"[always]"*) THP_NOTE="huge pages off for the shell and agentd" ;;
  *) THP_NOTE="as the host runs" ;;
esac
no_thp() {
  case "$THP" in
    *"[always]"*) ;;
    *) exec "$@" ;;
  esac
  exec python3 -c 'import ctypes, os, sys
if ctypes.CDLL(None, use_errno=True).prctl(41, 1, 0, 0, 0) != 0:  # PR_SET_THP_DISABLE
    sys.exit("prctl(PR_SET_THP_DISABLE) failed")
os.execv(sys.argv[1], sys.argv[1:])' "$@"
}

rig_spawn no_thp "$PWD/core/target/release/agentd" --fake-system >"$RIG_OUT/agentd.log" 2>&1
rig_wait '[ -S "$XDG_RUNTIME_DIR/pikko/agentd.sock" ]' 20 ||
  { cat "$RIG_OUT/agentd.log"; rig_assert_eq "no socket" "agentd.sock" "agentd starts"; }

rig_spawn no_thp "$REL/pikko-shell" >"$RIG_OUT/shell.log" 2>&1
SHELL_PID="$RIG_LAST_PID"
rig_wait "rig_bus_has session $SHELL_BUS_NAME" 30 ||
  { cat "$RIG_OUT/shell.log"; rig_assert_eq "not on the bus" "$SHELL_BUS_NAME" "the release shell starts"; }

# The shell's pages (menu bar and dock share one web process) and its
# network process are found below it.
group_kb() { "$MEM" --json | python3 -c 'import json, sys; print(json.load(sys.stdin)["groups_kb"][sys.argv[1]])' "$1"; }
if ! rig_wait '[ "$(group_kb web_pages)" -gt 0 ] && [ "$(group_kb web_network)" -gt 0 ]' 60; then
  cat "$RIG_OUT/shell.log"
  "$MEM" --json
  rig_assert_eq "none" "web pages and network" "pikko-mem finds the shell's WebKit processes"
fi

sleep 20
[ "$(cat "/proc/$SHELL_PID/comm")" = pikko-shell ] || { cat "$RIG_OUT/shell.log"; rig_assert_eq "gone" "running" "the shell is still up"; }

"$MEM" --json >"$RIG_OUT/memory.json"
rc=0
out="$("$MEM" --gate "shell+compositor=$GATE_MB" 2>&1)" || rc=$?
{
  echo "$out"
  echo "(release build, rig, $(uname -m), $THP_NOTE; host transparent huge pages: $THP)"
} >"$RIG_OUT/memory.txt"
echo "$out"
rig_assert_eq "$rc" 0 "pikko-mem --gate shell+compositor=$GATE_MB"
grep -qE "^Plutos's desktop is using [0-9]+ MB \(screen manager [1-9][0-9]* MB, desktop [1-9][0-9]* MB, pages [1-9][0-9]* MB, network [1-9][0-9]* MB\)\. The assistant is using [1-9][0-9]* MB\.( .+ is using the most of everything else \([0-9]+ MB\)\.)?$" <<<"$out" ||
  rig_assert_eq "$out" "the sentence" "pikko-mem says it in one sentence"

# The same gate refuses a limit the desktop is over.
rc=0
out="$("$MEM" --gate shell+compositor=1 2>&1)" || rc=$?
rig_assert_eq "$rc" 1 "a gate the desktop is over exits 1"
grep -qE "^Over the limit: shell \+ compositor [0-9]+ MB > 1 MB$" <<<"$out" ||
  rig_assert_eq "$out" "Over the limit: …" "the failed gate says so"

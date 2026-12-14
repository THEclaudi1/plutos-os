#!/usr/bin/env bash
# App test (ruling 1): the Terminal's memory. With 10 000 scrollback lines
# filled in one window, pss(pikko-terminal) minus pss(gtk-empty) is at most
# 30 720 kB. gtk-empty is an empty GTK 4 window, so the shared GTK libraries
# cost the same in both and the delta is what the Terminal adds. Release
# builds. Prints: PSS terminal=… baseline=… delta=… (kB). The delta, not the
# raw number, is the gate. Over 30 MB: stop and report to the controller.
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

LIMIT_KB=30720

rig_up
term_build release

# The baseline: an empty GTK 4 window, measured once it has settled.
rig_spawn "$EMPTY_BIN" >"$RIG_OUT/gtk-empty.log" 2>&1
EMPTY_PID="$RIG_LAST_PID"
sleep 5
baseline="$(rig_mem "$EMPTY_PID")"
kill "$EMPTY_PID" 2>/dev/null || true

# shellcheck disable=SC2119 # no arguments
term_start
rig_wait 'term_ready' 30 || { term_state; exit 1; }
rig_type 'seq 1 12000'
rig_key Return
rig_wait 'term_has_row "^12000$"' 60 || { term_state; exit 1; }
sleep 3
terminal="$(rig_mem "$TERM_PID")"
delta=$((terminal - baseline))
echo "PSS terminal=$terminal baseline=$baseline delta=$delta"
if [ "$delta" -gt "$LIMIT_KB" ]; then
  echo "the Terminal adds $delta kB over an empty GTK window; the limit is $LIMIT_KB kB. Stop and report to the controller." >&2
  exit 1
fi

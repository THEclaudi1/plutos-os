#!/usr/bin/env bash
# The stage 2 interim carrier on a live session (Task 12): the helper's PAP
# socket ($XDG_RUNTIME_DIR/pikko/pap/interim.sock) exists only with
# PIKKO_PAP_INTERIM=1, keeps only the allowed program, and matches an app's
# tree to its window by pid and app id. The practice app plays the Plutos
# app: with --pap-frames it replays a surface's Hello and snapshot (from the
# interim_frames example) from its own process, and the test build lets the
# helper accept its python (PIKKO_PAP_INTERIM_APP_EXE). The helper runs
# under the test driver (`drive pap-dump SCOPE WAIT_MS`), its log in
# $TMP/dump*.err.
#   listener_absent_without_flag
#   app_tree_reaches_the_helper_and_matches_its_window
#   wrong_exe_peer_is_dropped
#   closing_the_app_drops_its_source
# Task 16 extends this test once the trees are merged into the desktop tree
# (Notes's `window "Notes"` with a `[notes.new]` button, needing Task 14).
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

TMP="$(mktemp -d /tmp/cc-pap-interim.XXXXXX)"
# shellcheck disable=SC2154
trap 'rc=$?; [ "$rc" -eq 0 ] || { for f in "$TMP"/dump*.err "$TMP"/mail.out; do echo "--- $f"; cat "$f" >&2 2>/dev/null; done; }; rig_down; rm -rf "$TMP"' EXIT

: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"
PRACTICE=org.pikkoos.CcPractice

cargo build --quiet --manifest-path core/Cargo.toml -p pikko-input-helper --features test-hooks --bins --examples
DRIVE="$PWD/core/target/debug/examples/drive"
FRAMES="$PWD/core/target/debug/examples/interim_frames"
export PIKKO_INPUT_HELPER="$PWD/core/target/debug/pikko-input-helper"

export GTK_A11Y=atspi
rig_up --trusted
export XDG_SESSION_TYPE=wayland HOME="$TMP/home"
mkdir -p "$HOME"
echo '{}' >"$TMP/guard.json"
SOCK="$XDG_RUNTIME_DIR/pikko/pap/interim.sock"
# The program the helper accepts here: the practice app's python, as
# /proc/<pid>/exe names it.
PY="$(readlink -f "$(command -v python3)")"

"$FRAMES" "$PRACTICE" "Practice Mail" 1 >"$TMP/mail.frames"
rig_spawn python3 desktop/docker/rig/practice/practice_app.py --page mail --pap-frames "$TMP/mail.frames" >"$TMP/mail.out" 2>&1
rig_wait "grep -q '^ready' '$TMP/mail.out'" 30 || { cat "$TMP/mail.out" >&2; echo "the mail page did not start" >&2; exit 1; }
APP_PID="$(sed -n 's/^ready pid=//p' "$TMP/mail.out" | head -n 1)"

dump_bg() { # OUT WAIT_MS: one PapRead after WAIT_MS, in the background
  "$DRIVE" --fake-guard "$TMP/guard.json" pap-dump focused "$2" >"$TMP/$1.jsonl" 2>"$TMP/$1.err" &
  DRIVE_PID=$!
}

# ---- listener_absent_without_flag
unset PIKKO_PAP_INTERIM
dump_bg dump0 2500
# The helper is up (it answered PapConfig) and waits 2.5 s before its read.
sleep 1.5
rig_assert_eq "$([ -e "$XDG_RUNTIME_DIR/pikko/pap" ] && echo yes || echo no)" no "no PAP folder or socket without the flag"
wait "$DRIVE_PID" || { echo "pap-dump failed" >&2; exit 1; }
rig_assert_eq "$(grep -c 'pap interim' "$TMP/dump0.err" || true)" 0 "and no app was taken"

# ---- app_tree_reaches_the_helper_and_matches_its_window
export PIKKO_PAP_INTERIM=1 PIKKO_PAP_INTERIM_APP_EXE="$PY"
dump_bg dump1 5000
rig_wait '[ -S "$SOCK" ]' 5 || { echo "no socket with the flag on" >&2; exit 1; }
rig_assert_eq "$(stat -c %a "$SOCK")" 600 "the socket is the user's only"
rig_assert_eq "$(stat -c %a "$(dirname "$SOCK")")" 700 "in a folder that is the user's only"
rig_wait "grep -q '^pap: the helper answered' '$TMP/mail.out'" 5 || { echo "the practice app never got the helper's hello" >&2; exit 1; }

# ---- wrong_exe_peer_is_dropped
# A copy of the same python, elsewhere: another program as far as the
# helper can tell (path and file differ). It sends the same hello.
mkdir -p "$TMP/bin"
cp "$PY" "$TMP/bin/pikko-app"
PYTHONHOME="$(python3 -c 'import sys; print(sys.base_prefix)')" "$TMP/bin/pikko-app" - "$SOCK" "$TMP/mail.frames" >"$TMP/impostor.out" 2>&1 <<'PY' &
import socket, sys
s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
s.settimeout(5)
s.connect(sys.argv[1])
try:
    s.sendall(open(sys.argv[2], "rb").read())
    print("got bytes" if s.recv(64) else "closed")
except (ConnectionResetError, BrokenPipeError):
    # Closed with our bytes unread.
    print("closed")
except OSError as e:
    print(f"error {e}")
PY
IMPOSTOR=$!
wait "$IMPOSTOR" || true
rig_assert_eq "$(cat "$TMP/impostor.out")" closed "the helper closed the copy's connection without a word"

wait "$DRIVE_PID" || { echo "pap-dump failed" >&2; exit 1; }
grep -q "pap interim: $PRACTICE surface 1 connected" "$TMP/dump1.err" || { echo "the practice app's surface was not taken" >&2; exit 1; }
grep -q "pap interim: turned away a program that isn't a Plutos app" "$TMP/dump1.err" || { echo "the copy was not turned away" >&2; exit 1; }
rig_assert_eq "$(grep -c "surface 1 connected" "$TMP/dump1.err")" 1 "only the real app's surface was taken"
grep -q "pap read: 1 window(s) and 0 shell surface(s) have their app's own tree" "$TMP/dump1.err" \
  || { echo "the practice app's tree did not match its window" >&2; exit 1; }
rig_assert_eq "$([ -e "$SOCK" ] && echo yes || echo no)" no "the socket goes with the helper"
rig_wait "grep -q '^pap: the helper went' '$TMP/mail.out'" 5 || { echo "the practice app never saw the helper go" >&2; exit 1; }

# ---- closing_the_app_drops_its_source
dump_bg dump2 6000
rig_wait "grep -q 'surface 1 connected' '$TMP/dump2.err'" 8 || { echo "the practice app did not come back" >&2; exit 1; }
kill "$APP_PID"
rig_wait "grep -q 'pap interim: $PRACTICE surface 1 closed' '$TMP/dump2.err'" 5 || { echo "closing the app left its source" >&2; exit 1; }
wait "$DRIVE_PID" || { echo "pap-dump failed" >&2; exit 1; }
if grep -q "have their app's own tree" "$TMP/dump2.err"; then
  echo "a closed app's tree was still kept" >&2
  exit 1
fi

echo "pap interim OK"

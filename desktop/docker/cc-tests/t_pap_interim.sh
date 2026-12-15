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
#   native_tree_is_the_windows_tree (Task 16)
#   wrong_exe_peer_is_dropped
#   closing_the_app_drops_its_source
#   provider_gone_falls_back_to_bridge (Task 16)
#   an_invoke_reaches_the_app_and_is_done (Task 17)
#   an_unanswered_press_is_sent_once_and_never_done_blind (Task 17)
# The practice app's surface stands in for a Plutos app's (Notes's tree, a
# `[notes.new]` button, under the practice window's title).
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
nodes() { jq -c '.nodes[]?' "$TMP/$1.jsonl"; } # OUT: the nodes a dump holds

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

# ---- native_tree_is_the_windows_tree
# The window node is the compositor's window (key, title); under it is the
# app's own tree, not what AT-SPI reads.
WIN="$(nodes dump1 | jq -c --arg k "window.$PRACTICE" 'select(.key == $k)')"
rig_assert_eq "$(printf '%s' "$WIN" | jq -r .name)" "Practice Mail" "the window node is named by its title"
NEW="$(nodes dump1 | jq -c 'select(.key == "notes.new")')"
[ -n "$NEW" ] || { echo "no [notes.new] in the desktop tree" >&2; head -c 2000 "$TMP/dump1.jsonl" >&2; exit 1; }
rig_assert_eq "$(printf '%s' "$NEW" | jq -r '"\(.role) \(.name)"')" "Button New note" "the app's button, as the app named it"
rig_assert_eq "$(printf '%s' "$NEW" | jq -c '(.actions // []) | index(1) != null')" true "its press (1) stays 1"
rig_assert_eq "$(printf '%s' "$WIN" | jq -c --argjson id "$(printf '%s' "$NEW" | jq .id)" '.children | index($id) != null')" true "it is the window's child"
rig_assert_eq "$(nodes dump1 | jq -c 'select(.name == "Send" or .name == "Subject")' | wc -l | tr -d ' ')" 0 "the AT-SPI tree isn't read for it"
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

# ---- provider_gone_falls_back_to_bridge
# The app stops its provider (SIGUSR1) and keeps its window: the helper
# drops the source, and its next read of the window is the bridge's.
rig_spawn python3 desktop/docker/rig/practice/practice_app.py --page mail --pap-frames "$TMP/mail.frames" >"$TMP/mail.out" 2>&1
rig_wait "grep -q '^ready' '$TMP/mail.out'" 30 || { cat "$TMP/mail.out" >&2; echo "the mail page did not start again" >&2; exit 1; }
APP_PID="$(sed -n 's/^ready pid=//p' "$TMP/mail.out" | head -n 1)"
dump_bg dump3 6000
rig_wait "grep -q 'pap interim: $PRACTICE surface 1 connected' '$TMP/dump3.err'" 8 || { echo "the practice app did not connect" >&2; exit 1; }
kill -USR1 "$APP_PID"
rig_wait "grep -q '^pap: stopped' '$TMP/mail.out'" 5 || { echo "the practice app did not stop its provider" >&2; exit 1; }
rig_wait "grep -q 'pap interim: $PRACTICE surface 1 closed' '$TMP/dump3.err'" 5 || { echo "the helper kept the stopped source" >&2; exit 1; }
wait "$DRIVE_PID" || { echo "pap-dump failed" >&2; exit 1; }
rig_assert_eq "$(kill -0 "$APP_PID" 2>/dev/null && echo up || echo gone)" up "the window is still there"
if grep -q "have their app's own tree" "$TMP/dump3.err"; then
  echo "a gone provider's tree was still used" >&2
  exit 1
fi
rig_assert_eq "$(nodes dump3 | jq -c 'select(.key == "notes.new")' | wc -l | tr -d ' ')" 0 "the gone tree is not in the read"
rig_assert_eq "$(nodes dump3 | jq -c 'select(.role == "Button" and .name == "Send")' | wc -l | tr -d ' ')" 1 "the bridge reads the window"
rig_assert_eq "$(nodes dump3 | jq -r --arg k "window.$PRACTICE" 'select(.key == $k) | .name')" "Practice Mail" "the same window, by the bridge"

# ---- an_invoke_reaches_the_app_and_is_done
# `drive` reads the tree until [notes.new] is there, then presses it by
# name: the press goes to the app, once, with a deadline still ahead, and
# the app's answer comes back.
kill "$APP_PID" 2>/dev/null || true
rig_spawn python3 desktop/docker/rig/practice/practice_app.py --page mail --pap-frames "$TMP/mail.frames" --pap-answer "done" >"$TMP/mail.out" 2>&1
rig_wait "grep -q '^ready' '$TMP/mail.out'" 30 || { cat "$TMP/mail.out" >&2; echo "the mail page did not start again" >&2; exit 1; }
APP_PID="$(sed -n 's/^ready pid=//p' "$TMP/mail.out" | head -n 1)"
press_new_note() { # TIMEOUT_MS: drive's answer, as JSON (its last line)
  "$DRIVE" --fake-guard "$TMP/guard.json" \
    "{\"PapInvoke\":{\"app_id\":\"$PRACTICE\",\"verb\":\"press\",\"key\":\"notes.new\",\"timeout_ms\":$1}}" \
    2>>"$TMP/dump_invoke.err" | tail -n 1
}
outcome() { jq -r '.value | if type == "object" then keys[0] else . end'; }
OUT="$(press_new_note 2000)"
rig_assert_eq "$(printf '%s' "$OUT" | jq -r .kind)" pap_invoked "drive got an invoke's answer"
rig_assert_eq "$(printf '%s' "$OUT" | outcome)" "done" "the app did it by name"
rig_assert_eq "$(grep -c '^pap: invoke ' "$TMP/mail.out")" 1 "it was sent once"
rig_assert_eq "$(grep '^pap: invoke ' "$TMP/mail.out")" "pap: invoke action=1 node=2 deadline=ahead" \
  "a press on the app's own node, before its deadline"

# ---- an_unanswered_press_is_sent_once_and_never_done_blind
# The app never answers: after the timeout a press may fall back to a click
# at the node, but this node has no bounds, so nothing is clicked; it is
# never sent again.
kill "$APP_PID" 2>/dev/null || true
rig_spawn python3 desktop/docker/rig/practice/practice_app.py --page mail --pap-frames "$TMP/mail.frames" >"$TMP/mail.out" 2>&1
rig_wait "grep -q '^ready' '$TMP/mail.out'" 30 || { cat "$TMP/mail.out" >&2; echo "the mail page did not start again" >&2; exit 1; }
OUT="$(press_new_note 500)"
case "$(printf '%s' "$OUT" | outcome)" in
  gone | paused) ;;
  *) echo "an unanswered press with nowhere to click answered: $OUT" >&2; exit 1 ;;
esac
rig_assert_eq "$(grep -c '^pap: invoke ' "$TMP/mail.out")" 1 "it was sent once, never again"

echo "pap interim OK"

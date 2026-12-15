#!/usr/bin/env bash
# The shell's see-only PAP trees on a live session (Task 15): the dock, the
# menu bar, the app grid and the home publish what they show through the
# interim carrier, each a child of the desktop root keyed `shell.<surface>`
# with the layer surface's screen bounds, and none offers an action. The cc
# bar, banners, dialogs, cards, the lock screen and the polkit and secret
# prompts never publish anything. The helper runs under the test driver
# (`drive pap-dump all WAIT_MS`), its log in $TMP/dump*.err; the shell is the
# rig's test build, accepted by the helper through
# PIKKO_PAP_INTERIM_SHELL_EXE.
#   dock_items_are_listed_without_actions
#   ccbar_and_cards_never_appear
#   actions_from_shell_are_stripped
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh
# shellcheck source=../session-tests/shell.sh
. desktop/docker/session-tests/shell.sh
# shellcheck source=cc_lib.sh
. desktop/docker/cc-tests/cc_lib.sh

TMP="$(mktemp -d /tmp/cc-pap-shell.XXXXXX)"
# shellcheck disable=SC2154
trap 'rc=$?; [ "$rc" -eq 0 ] || { for f in "$TMP"/dump*.err "$RIG_OUT/shell.log"; do echo "--- $f"; tail -n 60 "$f" >&2 2>/dev/null; done; }; rig_down; rm -rf "$TMP"' EXIT

: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"
# The rig's outputs are 1440x900 (HEADLESS-1 at 0,0).
SCREEN_W=1440
SCREEN_H=900
# Every shell surface that may publish a tree; nothing else may be keyed
# shell.* under the desktop root.
SHELL_TREES='["shell.dock","shell.menubar","shell.appgrid","shell.home"]'

shell_build
cargo build --quiet --manifest-path core/Cargo.toml -p pikko-input-helper --features test-hooks --bins --examples
DRIVE="$PWD/core/target/debug/examples/drive"
export PIKKO_INPUT_HELPER="$PWD/core/target/debug/pikko-input-helper"

rig_up --trusted
export XDG_SESSION_TYPE=wayland
echo '{}' >"$TMP/guard.json"
# The helper takes the shell's surfaces: the test build, as /proc/<pid>/exe
# names it. The shell's carrier takes the helper (PIKKO_PAP_HELPER_EXE, set
# by rig_up).
export PIKKO_PAP_INTERIM=1 PIKKO_PAP_INTERIM_SHELL_EXE
PIKKO_PAP_INTERIM_SHELL_EXE="$(readlink -f "$SHELL_BIN")"
# The dock and the menu bar (the dock shows only with the home off).
PIKKO_TEST_NO_DOCK=0 PIKKO_TEST_NO_MENUBAR=0 PIKKO_TEST_NO_HOME=1 shell_start
cc_pair_setup

dump_bg() { # OUT WAIT_MS: one PapRead of everything after WAIT_MS, in the background
  "$DRIVE" --fake-guard "$TMP/guard.json" pap-dump all "$2" >"$TMP/$1.jsonl" 2>"$TMP/$1.err" &
  DRIVE_PID=$!
}
dump_done() { wait "$DRIVE_PID" || { echo "pap-dump failed" >&2; exit 1; }; }
nodes() { jq -c '.nodes[]?' "$TMP/$1.jsonl"; } # OUT: the nodes a dump holds
# OUT KEY: the node keyed KEY and every node under it, one per line.
subtree() {
  jq -c -s --arg k "$2" '
    [.[] | .nodes[]?] as $all
    | ($all | map({key: (.id | tostring), value: .}) | from_entries) as $by
    | def under($n): $n, ($n.children // [] | .[] | $by[tostring] // empty | under(.));
      $all[] | select(.key == $k) | under(.)' "$TMP/$1.jsonl"
}
# A reply's err (empty when it is ok).
reply_err() { python3 -c 'import json, sys; e = json.loads(sys.argv[1]).get("err"); print(e or "")' "$1"; }

# What must never be read, on screen: an approval card (in the dock, the
# home being off) and a banner; the cc bar comes later (a working bar takes
# the banners off the screen).
shell_test ShowCard '{"kind":"needs_approval","id":"6f1c2b9e-3d4a-4f5b-8c7d-9e0f1a2b3c4d","summary":"Free up 22 GB?","details":["Browser cache, 6.1 GB"],"not_run":[],"approve_label":"Free up 22 GB","place":"device"}' >/dev/null
notify-send -t 0 -a Mail "New mail" "Lunch at 1?" >/dev/null
rig_wait '[ "$(shell_json "s[\"banners\"]")" = 1 ]' 20 || { echo "the banner did not show" >&2; exit 1; }

# ---- dock_items_are_listed_without_actions
dump_bg dump1 7000
dump_done
grep -q "pap interim: shell dock surface [0-9]* connected" "$TMP/dump1.err" || { echo "the dock's tree never reached the helper" >&2; exit 1; }
grep -q "pap interim: shell menubar surface [0-9]* connected" "$TMP/dump1.err" || { echo "the menu bar's tree never reached the helper" >&2; exit 1; }
ROOT="$(jq -r 'select(.kind == "snapshot") | .root' "$TMP/dump1.jsonl" | head -n 1)"
DESKTOP="$(nodes dump1 | jq -c --argjson r "$ROOT" 'select(.id == $r)')"
DOCK="$(nodes dump1 | jq -c 'select(.key == "shell.dock")')"
[ -n "$DOCK" ] || { echo "no shell.dock node" >&2; head -c 3000 "$TMP/dump1.jsonl" >&2; exit 1; }
rig_assert_eq "$(printf '%s' "$DESKTOP" | jq -c --argjson id "$(printf '%s' "$DOCK" | jq .id)" '.children | index($id) != null')" true \
  "shell.dock is a child of the desktop root"
rig_assert_eq "$(printf '%s' "$DOCK" | jq -r '.role')" Pane "the dock is a pane, not a window"
# Along the bottom of the screen, the screen's width: the layer surface's
# screen bounds, not the page's own (0, 0).
rig_assert_eq "$(printf '%s' "$DOCK" | jq -r '.bounds | "\(.x) \(.w) \(.y + .h) \(.y > 0)"')" "0 $SCREEN_W $SCREEN_H true" \
  "the dock's root has its screen bounds"
UNDER="$(subtree dump1 shell.dock)"
rig_assert_eq "$([ "$(printf '%s\n' "$UNDER" | grep -c .)" -gt 3 ] && echo yes || echo no)" yes "the dock's items are listed"
ALL_APPS="$(printf '%s\n' "$UNDER" | jq -c 'select(.name == "All apps")')"
rig_assert_eq "$(printf '%s' "$ALL_APPS" | jq -r '.role')" Button "the dock's All apps button is there"
rig_assert_eq "$(printf '%s\n' "$UNDER" | jq -c 'select((.actions // []) | length > 0)' | grep -c . || true)" 0 \
  "nothing in the dock offers an action"
rig_assert_eq "$(subtree dump1 shell.menubar | jq -c 'select((.actions // []) | length > 0)' | grep -c . || true)" 0 \
  "nothing in the menu bar offers an action"
# Its items sit inside it, on the screen.
rig_assert_eq "$(printf '%s' "$ALL_APPS" | jq -r --argjson d "$DOCK" \
  '.bounds as $b | $d.bounds as $r | ($b.x >= $r.x and $b.y >= $r.y and $b.x + $b.w <= $r.x + $r.w and $b.y + $b.h <= $r.y + $r.h)')" true \
  "the dock's items are placed on the screen inside it"
echo "ok: dock_items_are_listed_without_actions"

# ---- ccbar_and_cards_never_appear
rig_assert_eq "$(nodes dump1 | jq -r 'select(.key // "" | startswith("shell.")) | .key' | jq -R -s -c --argjson ok "$SHELL_TREES" \
  'split("\n") | map(select(. != "")) | map(select(. as $k | $ok | index($k) | not))')" "[]" "only the four shell trees are keyed shell.*"
for k in shell.ccbar shell.banners shell.dialog shell.lock shell.greeter shell.firstrun shell.control_centre shell.notification_history; do
  rig_assert_eq "$(nodes dump1 | jq -c --arg k "$k" 'select(.key == $k)' | grep -c . || true)" 0 "no $k"
done
grep -q "pap interim: shell ccbar\|pap interim: shell banners" "$TMP/dump1.err" && { echo "a cc bar or banner surface reached the helper" >&2; exit 1; }
rig_assert_eq "$(grep -c "pap read: [0-9]* window(s) and 2 shell surface(s)" "$TMP/dump1.err" || true)" 1 \
  "the helper has the dock's and the menu bar's trees, nothing else"
# No text of the card, the bar or the banner anywhere in the read of the
# shell trees (the bar and the banner are not even shell trees).
SHELL_TEXT="$( (subtree dump1 shell.dock; subtree dump1 shell.menubar) | jq -r '[.name, .description, .value.text] | map(select(. != null)) | .[]')"
for t in "Free up 22 GB" "Browser cache" "Opening Files" "Lunch at 1?" "New mail"; do
  rig_assert_eq "$(printf '%s\n' "$SHELL_TEXT" | grep -cF "$t" || true)" 0 "no \"$t\" in the shell's trees"
done
# The cc bar on screen: still only the dock's and the menu bar's trees.
cc_call Bar working "Opening Files" >/dev/null
rig_wait '[ "$(shell_json "len([x for x in s[\"surfaces\"] if x[\"kind\"] == \"ccbar\" and x[\"visible\"]])")" = 1 ]' 20 \
  || { echo "the cc bar did not show" >&2; exit 1; }
dump_bg dump_bar 7000
dump_done
grep -q "pap interim: shell ccbar" "$TMP/dump_bar.err" && { echo "the cc bar reached the helper" >&2; exit 1; }
rig_assert_eq "$(nodes dump_bar | jq -c 'select(.key == "shell.ccbar")' | grep -c . || true)" 0 "no shell.ccbar"
rig_assert_eq "$(grep -c "pap read: [0-9]* window(s) and 2 shell surface(s)" "$TMP/dump_bar.err" || true)" 1 \
  "with the bar up, still the dock's and the menu bar's trees only"
rig_assert_eq "$( (subtree dump_bar shell.dock; subtree dump_bar shell.menubar) | jq -r '.name // empty' | grep -cF "Opening Files" || true)" 0 \
  "no \"Opening Files\" in the shell's trees"
# The bridge refuses a PAP call from the surfaces that never publish.
for s in ccbar banners dialog lock; do
  REPLY="$(shell_call_as "$s" '{"id":1,"body":{"call":"pap_open"}}')"
  rig_assert_eq "$([ -n "$(reply_err "$REPLY")" ] && echo refused || echo taken)" refused "$s may not open a tree"
done
echo "ok: ccbar_and_cards_never_appear"

# ---- actions_from_shell_are_stripped
# The test hook speaks for the dock's page: a tree whose nodes offer press
# and an app verb. The helper's read has none of it.
FRAME='{"kind":"snapshot","seq":1,"root":1,"nodes":[{"id":1,"role":"Pane","name":"Injected dock","children":[2],"actions":[1],"bounds":{"x":0,"y":0,"w":1440,"h":96}},{"id":2,"role":"Button","name":"Press me","actions":[1],"bounds":{"x":10,"y":10,"w":40,"h":40}}],"actions":[{"index":100,"id":"dock.open","label":"Open","params":[],"risk":"change","undo":"none"}],"more":false}'
dump_bg dump2 7000
rig_wait "grep -q 'pap interim: shell dock surface [0-9]* connected' '$TMP/dump2.err'" 8 || { echo "the dock did not reach the helper again" >&2; exit 1; }
# The page sends its own fresh tree once the helper is back: let it land
# first, so the injected one is the last.
sleep 2
OPEN="$(shell_call_as dock '{"id":1,"body":{"call":"pap_open"}}')"
rig_assert_eq "$(reply_err "$OPEN")" "" "the dock opens its tree"
SENT="$(shell_call_as dock "{\"id\":2,\"body\":{\"call\":\"pap_frame\",\"args\":{\"frame\":$FRAME}}}")"
rig_assert_eq "$(reply_err "$SENT")" "" "the shell takes the frame"
dump_done
PRESS="$(subtree dump2 shell.dock | jq -c 'select(.name == "Press me")')"
[ -n "$PRESS" ] || { echo "the injected tree is not in the read" >&2; head -c 3000 "$TMP/dump2.jsonl" >&2; exit 1; }
rig_assert_eq "$(printf '%s' "$PRESS" | jq -c '.actions // []')" "[]" "the injected button offers no action"
rig_assert_eq "$(subtree dump2 shell.dock | jq -c 'select((.actions // []) | length > 0)' | grep -c . || true)" 0 \
  "nothing in the injected tree offers an action"
rig_assert_eq "$(jq -c 'select(.kind == "snapshot") | .actions[]? | select(.id == "dock.open")' "$TMP/dump2.jsonl" | grep -c . || true)" 0 \
  "the dock's verb is not described"
rig_assert_eq "$(subtree dump2 shell.dock | jq -r 'select(.key == "shell.dock") | .bounds | "\(.x) \(.y + .h)"')" "0 $SCREEN_H" \
  "the injected root still has the dock's screen bounds"
echo "ok: actions_from_shell_are_stripped"

echo "pap shell OK"

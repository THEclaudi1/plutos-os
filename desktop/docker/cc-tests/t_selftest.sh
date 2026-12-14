#!/usr/bin/env bash
# `pikko-input-helper --selftest` on the trusted socket (Task 16): the live
# practice sign-in page must be listed as `read`, the run must end with
# `selftest done`, and the accessibility switch must be back where it was.
# shellcheck disable=SC2034
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

TMP="$(mktemp -d /tmp/cc-selftest.XXXXXX)"
trap 'rig_down; rm -rf "$TMP"' EXIT
export GTK_A11Y=atspi
rig_up

cargo build --quiet --manifest-path core/Cargo.toml -p pikko-input-helper
HELPER="$PWD/core/target/debug/pikko-input-helper"

rig_spawn python3 desktop/docker/rig/practice/practice_app.py --page login >"$TMP/login.out" 2>&1
rig_wait "grep -q '^ready' '$TMP/login.out'" 30 || { cat "$TMP/login.out" >&2; echo "login page did not start" >&2; exit 1; }
sleep 1

# IsEnabled as the accessibility bus's owner says it (empty if it can't be asked).
switch_state() {
  dbus-send --session --print-reply --dest=org.a11y.Bus /org/a11y/bus \
    org.freedesktop.DBus.Properties.Get string:org.a11y.Status string:IsEnabled 2>/dev/null | awk '/boolean/ {print $3}'
}
BEFORE="$(switch_state)"
echo "accessibility switch before: ${BEFORE:-unknown}"

export XDG_SESSION_TYPE=wayland HOME="$TMP/home"
mkdir -p "$HOME"
"$HELPER" --selftest >"$TMP/selftest.out" 2>"$TMP/selftest.err" || { cat "$TMP/selftest.out" "$TMP/selftest.err" >&2; echo "selftest failed" >&2; exit 1; }
cat "$TMP/selftest.out"

grep -q '^permissions: ok$' "$TMP/selftest.out" || { echo "no permissions: ok line" >&2; exit 1; }
grep -q 'app org.pikkoos.CcPractice .*: read (' "$TMP/selftest.out" || { echo "the practice app was not listed as read" >&2; exit 1; }
[ "$(tail -n 1 "$TMP/selftest.out")" = "selftest done" ] || { echo "selftest did not end with 'selftest done'" >&2; exit 1; }

AFTER="$(switch_state)"
echo "accessibility switch after: ${AFTER:-unknown}"
rig_assert_eq "$AFTER" "$BEFORE" "the accessibility switch is back where it was"
echo "selftest OK"

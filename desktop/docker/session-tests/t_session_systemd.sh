#!/usr/bin/env bash
# Session test: pikko-session-start's real systemd path (D-Bus), against the
# rig's systemd1 mock on the session bus. Environment import, the target,
# an autostart entry started in its own transient scope with the apps'
# socket (by name, as systemd and D-Bus activation get it), and the stop on
# SIGTERM.
# rig_wait takes its command in single quotes on purpose; it is eval'd later.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

cargo build -q --manifest-path desktop/Cargo.toml -p pikko-session --features test-hooks
BIN="$PWD/desktop/target/debug"

trap rig_down EXIT
rig_up
rig_mock_systemd
gdbus call --session -d org.freedesktop.systemd1 -o /org/freedesktop/systemd1 \
  -m org.freedesktop.DBus.Mock.AddMethods org.freedesktop.systemd1.Manager \
  "[('SetEnvironment', 'as', '', ''), ('UnsetEnvironment', 'as', '', ''),
    ('StopUnit', 'ss', 'o', 'ret = \"/org/freedesktop/systemd1/job/2\"'),
    ('StartTransientUnit', 'ssa(sv)a(sa(sv))', 'o', 'ret = \"/org/freedesktop/systemd1/job/3\"')]" >/dev/null

APPS=wayland-1 # the first free wayland-<N>; the rig's labwc has wayland-0
CFG="$XDG_RUNTIME_DIR/config"
mkdir -p "$CFG/autostart"
printf '[Desktop Entry]\nType=Application\nName=T\nExec=sleep 300\n' >"$CFG/autostart/pikko-test.desktop"

rig_spawn env XDG_CURRENT_DESKTOP=Pikko:wlroots XDG_CONFIG_HOME="$CFG" XDG_CONFIG_DIRS="$XDG_RUNTIME_DIR/none" \
  "$BIN/pikko-session-start" >"$RIG_OUT/session-start.log" 2>&1
pid="$RIG_LAST_PID"
if ! rig_wait 'grep -q StartTransientUnit "$RIG_SYSTEMD_CALLS"' 15; then
  cat "$RIG_OUT/session-start.log" "$RIG_SYSTEMD_CALLS"
  rig_assert_eq "no scope" "scope" "the autostart entry is started in a scope"
fi
calls() { sed 's/^[0-9. ]*//' "$RIG_SYSTEMD_CALLS"; }

grep -qF "SetEnvironment [\"WAYLAND_DISPLAY=wayland-1\", \"XDG_CURRENT_DESKTOP=Pikko:wlroots\", \"XDG_SESSION_ID=$XDG_SESSION_ID\"]" \
  <(calls) || { calls; rig_assert_eq "no import" "import" "SetEnvironment with the apps socket and session id"; }
order="$(calls | grep -oE '^(SetEnvironment|StartUnit|StartTransientUnit)' | tr '\n' ' ')"
rig_assert_eq "$order" "SetEnvironment StartUnit StartTransientUnit " "import, then the target, then autostart"
calls | grep -qF 'StartUnit "pikko-session.target" "replace"' ||
  { calls; rig_assert_eq "no" "yes" "StartUnit pikko-session.target"; }

app="$(pgrep -f -x 'sleep 300')"
calls | grep -qF "StartTransientUnit \"app-pikko-pikko\\x2dtest-$app.scope\" \"fail\"" ||
  { calls; rig_assert_eq "no" "yes" "the scope is named after the entry and its pid"; }
rig_assert_eq "$(tr '\0' '\n' <"/proc/$app/environ" | grep '^WAYLAND_DISPLAY=')" "WAYLAND_DISPLAY=$APPS" \
  "the autostart app gets the apps' socket"
kill "$app"

kill -TERM "$pid"
rc=0
wait "$pid" || rc=$?
rig_assert_eq "$rc" 0 "pikko-session-start exits 0 on SIGTERM"
calls | grep -qF 'StopUnit "pikko-session.target" "replace"' ||
  { calls; rig_assert_eq "no" "yes" "StopUnit pikko-session.target on SIGTERM"; }
calls | grep -qF 'UnsetEnvironment ["WAYLAND_DISPLAY", "XDG_CURRENT_DESKTOP", "XDG_SESSION_ID"]' ||
  { calls; rig_assert_eq "no" "yes" "UnsetEnvironment on SIGTERM"; }

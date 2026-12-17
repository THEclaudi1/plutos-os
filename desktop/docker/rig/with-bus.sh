#!/usr/bin/env bash
# Runs a command with a private D-Bus session bus.
#   desktop/docker/rig/with-bus.sh <cmd…>
# Starts `dbus-daemon --session --print-address`, exports
# DBUS_SESSION_BUS_ADDRESS (and nothing else), runs the command, and kills the
# bus when the command ends. The command's exit status is returned. Cargo tests
# that use GIO and gvfs need this: gvfs daemons start by D-Bus activation.
set -euo pipefail

if [ "$#" -eq 0 ]; then
  echo "usage: with-bus.sh <cmd…>" >&2
  exit 2
fi

addr_file="$(mktemp)"
bus_pid=""
# shellcheck disable=SC2329  # invoked by the EXIT trap
cleanup() {
  if [ -n "$bus_pid" ]; then
    kill "$bus_pid" 2>/dev/null || true
    wait "$bus_pid" 2>/dev/null || true
  fi
  rm -f "$addr_file"
}
trap cleanup EXIT

dbus-daemon --session --nofork --print-address >"$addr_file" &
bus_pid=$!

# The address line appears once the bus is listening.
for _ in $(seq 1 100); do
  [ -s "$addr_file" ] && break
  kill -0 "$bus_pid" 2>/dev/null || { echo "with-bus: dbus-daemon exited" >&2; exit 1; }
  sleep 0.1
done
[ -s "$addr_file" ] || { echo "with-bus: no bus address" >&2; exit 1; }

DBUS_SESSION_BUS_ADDRESS="$(head -n 1 "$addr_file")"
export DBUS_SESSION_BUS_ADDRESS

rc=0
"$@" || rc=$?
exit "$rc"

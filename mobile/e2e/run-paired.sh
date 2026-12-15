#!/usr/bin/env bash
# Pair the debug app on an emulator (or device) with the real desktop link:
# starts the rig (pikko-linkd + plutos-relay + a pretend agentd), reverses its
# port with adb, runs paired.yaml with the pairing link, and stops the rig.
# Needs: adb, maestro, node and cargo. The app must already be installed.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
mobile="$(dirname "$here")"
dir="$(mktemp -d)"
rig_pid=""

# shellcheck disable=SC2329 # run by the trap
cleanup() {
  touch "$dir/stop"
  if [ -n "$rig_pid" ]; then
    # Give the rig a moment to stop its children.
    for _ in $(seq 1 20); do kill -0 "$rig_pid" 2>/dev/null || break; sleep 0.5; done
    kill "$rig_pid" 2>/dev/null || true
  fi
  [ -z "${port:-}" ] || adb reverse --remove "tcp:$port" >/dev/null 2>&1 || true
  rm -rf "$dir"
}
trap cleanup EXIT

cd "$mobile"
E2E_DIR="$dir" npx jest -c jest.e2e.config.js >"$dir/rig.log" 2>&1 &
rig_pid=$!

# The first run compiles the relay and the link, so wait a long while.
for _ in $(seq 1 1800); do
  [ -s "$dir/link" ] && break
  if ! kill -0 "$rig_pid" 2>/dev/null; then
    echo "the rig stopped early:" >&2
    cat "$dir/rig.log" >&2
    exit 1
  fi
  sleep 1
done
[ -s "$dir/link" ] || { echo "the rig never printed a link" >&2; cat "$dir/rig.log" >&2; exit 1; }

port="$(cat "$dir/port")"
link="$(cat "$dir/link")"
# The app's debug build only accepts ws://127.0.0.1, so point that at this machine.
adb reverse "tcp:$port" "tcp:$port" >/dev/null

if maestro test -e "LINK=$link" "$here/paired.yaml"; then
  status=0
else
  status=$?
  echo "--- rig log ---" >&2
  cat "$dir/rig.log" >&2
fi
[ -e "$dir/paired" ] || { echo "the pairing was never allowed" >&2; status=1; }
exit "$status"

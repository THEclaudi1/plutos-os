#!/usr/bin/env bash
# Runs inside the emulator in CI: install the debug app, serve its JavaScript
# from Metro, then run both Maestro flows. Needs adb, maestro, node and cargo.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
mobile="$(dirname "$here")"
cd "$mobile"

metro_pid=""
# shellcheck disable=SC2329 # run by the trap
stop_metro() { [ -z "$metro_pid" ] || kill "$metro_pid" 2>/dev/null || true; }
trap stop_metro EXIT

adb wait-for-device
adb install -r android/app/build/outputs/apk/debug/app-debug.apk

# The debug app loads its JavaScript from Metro at 127.0.0.1:8081.
npx react-native start --port 8081 >metro.log 2>&1 &
metro_pid=$!
adb reverse tcp:8081 tcp:8081
for _ in $(seq 1 120); do
  curl -fs http://127.0.0.1:8081/status 2>/dev/null | grep -q running && break
  sleep 1
done
# Build the bundle once now, so the app's first launch is not the slow one.
curl -fs --max-time 900 -o /dev/null "http://127.0.0.1:8081/index.bundle?platform=android&dev=true&minify=false"

maestro test e2e/demo.yaml
e2e/run-paired.sh

#!/usr/bin/env bash
# Session test: the menu bar's system-bus followers recover, and the clock
# stays right. The shell starts before the system bus exists: it says so
# once (per follower) and keeps trying, and the battery shows once UPower
# is there. The clock follows timedated's time zone, and after the computer
# wakes (logind's PrepareForSleep(false)) it is drawn again: a zone changed
# without a signal shows only then, and going to sleep changes nothing.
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

shell_build
rig_up

# Where the system bus will be; nothing listens there yet.
export DBUS_SYSTEM_BUS_ADDRESS="unix:path=$RIG_RUNTIME/system_bus"
PIKKO_TEST_NO_MENUBAR=0 shell_start
rig_wait '[ "$(shell_json "[x[\"visible\"] for x in s[\"surfaces\"] if x[\"kind\"] == \"menu_bar\"]")" = "[True]" ]' 30 ||
  rig_assert_eq "$(shell_state)" "a visible menu bar" "the menu bar opens without a system bus"
sleep 3

shell_names() {
  rig_atspi_dump | python3 -c '
import json, sys

def walk(n, inside):
    inside = inside or (n["role"] == "application" and "pikko" in n["name"].lower())
    if inside and n["name"]:
        yield n["role"] + ":" + n["name"]
    for c in n.get("children", []):
        yield from walk(c, inside)

print("\n".join(walk(json.load(sys.stdin), False)))'
}

# The bus and the services arrive.
rig_mock_start upower timedated
rig_mock_start_file "$PWD/desktop/docker/rig/logind_mock.py" org.freedesktop.login1
python3 - <<'PY'
import dbus

bus = dbus.SystemBus()
up = dbus.Interface(bus.get_object("org.freedesktop.UPower", "/org/freedesktop/UPower"), "org.freedesktop.DBus.Mock")
up.SetupDisplayDevice(
    dbus.UInt32(2), dbus.UInt32(2), dbus.Double(82.0), dbus.Double(41.0), dbus.Double(50.0),
    dbus.Double(5.0), dbus.Int64(3600), dbus.Int64(0), True, "battery-good-symbolic", dbus.UInt32(1),
)
PY
if ! rig_wait 'shell_names | grep -qx "image:Battery 82%"' 30; then
  cat "$RIG_OUT/shell.log" >&2
  rig_assert_eq "$(shell_names | grep -c '^image:Battery 82%$' || true)" 1 "the battery shows once the system bus is there"
fi
rig_assert_eq "$(grep -c 'no system bus .* for battery and network' "$RIG_OUT/shell.log" || true)" 1 \
  "a missing system bus is said once for battery and network"
rig_assert_eq "$(grep -c "no system bus .* for the clock's time zone" "$RIG_OUT/shell.log" || true)" 1 \
  "and once for the clock"

# clock_is ZONE: the menu bar's clock shows the time in ZONE (this minute
# or the one just gone, in case it turned while reading).
clock_is() {
  shell_names | python3 -c '
import datetime, sys
from zoneinfo import ZoneInfo

zone = ZoneInfo(sys.argv[1])
names = [l.split(":", 1)[1] for l in sys.stdin.read().splitlines() if l.endswith(", notifications")]
norm = lambda s: " ".join(s.split())
now = datetime.datetime.now(zone)
want = {norm((now - datetime.timedelta(seconds=d)).strftime("%a %-d %b  %H:%M")) + ", notifications" for d in (0, 60)}
sys.exit(0 if len(names) == 1 and norm(names[0]) in want else 1)' "$1"
}
clock_name() { shell_names | grep ', notifications$' || true; }

# timedated changes the zone: the clock follows at once.
gdbus call --system -d org.freedesktop.timedate1 -o /org/freedesktop/timedate1 \
  -m org.freedesktop.timedate1.SetTimezone Asia/Kolkata false >/dev/null
rig_wait 'clock_is Asia/Kolkata' 10 ||
  rig_assert_eq "$(clock_name)" "the time in Asia/Kolkata" "the clock follows timedated's time zone"

# The zone changes with no signal (as if it changed while asleep). Going to
# sleep changes nothing; waking draws the clock again with the new zone.
python3 - <<'PY'
import dbus

obj = dbus.SystemBus().get_object("org.freedesktop.timedate1", "/org/freedesktop/timedate1")
mock = dbus.Interface(obj, "org.freedesktop.DBus.Mock")
mock.AddMethod("org.pikkoos.Test", "Quietly", "s", "",
               "self.props['org.freedesktop.timedate1']['Timezone'] = args[0]")
dbus.Interface(obj, "org.pikkoos.Test").Quietly("Asia/Tokyo")
PY
sleep_signal() { # true | false
  gdbus call --system -d org.freedesktop.login1 -o /org/freedesktop/login1 \
    -m org.freedesktop.DBus.Mock.Emit /org/freedesktop/login1 PrepareForSleep b "[<$1>]" >/dev/null
}
sleep_signal true
sleep 1.5
clock_is Asia/Kolkata || rig_assert_eq "$(clock_name)" "still Asia/Kolkata" "going to sleep changes nothing"
sleep_signal false
rig_wait 'clock_is Asia/Tokyo' 10 ||
  rig_assert_eq "$(clock_name)" "the time in Asia/Tokyo" "waking draws the clock again"
kill -0 "$SHELL_PID" || rig_assert_eq "exited" "running" "the shell"

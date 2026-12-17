#!/usr/bin/env bash
# Session test: the menu bar's clock never keeps systemd-timedated awake.
# timedated is bus-activated and exits when idle. Here it is a D-Bus
# activatable dbusmock (zone Asia/Kolkata) on the rig's system bus, and
# every activation is counted. The shell reads the zone once at start (one
# activation). When timedated goes away, nothing brings it back: not its
# name being released, and not a wake-up (PrepareForSleep(false)), whose
# re-read must not start it. The clock keeps the zone it knows.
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

# An activatable timedated: the private system bus (session.conf, standard
# session service dirs) finds it in $XDG_RUNTIME_DIR/dbus-1/services.
ACTIVATIONS="$RIG_OUT/timedated-activations"
: >"$ACTIVATIONS"
mkdir -p "$RIG_RUNTIME/dbus-1/services"
cat >"$RIG_RUNTIME/timedated.sh" <<SH
#!/bin/sh
echo activated >>"$ACTIVATIONS"
exec python3 -m dbusmock --system --template timedated -p '{"Timezone": "Asia/Kolkata"}' \
  -l "$RIG_OUT/mock-timedated.calls" >>"$RIG_OUT/mock-timedated.log" 2>&1
SH
chmod +x "$RIG_RUNTIME/timedated.sh"
cat >"$RIG_RUNTIME/dbus-1/services/org.freedesktop.timedate1.service" <<SVC
[D-BUS Service]
Name=org.freedesktop.timedate1
Exec=$RIG_RUNTIME/timedated.sh
SVC
rig_mock_start_file "$PWD/desktop/docker/rig/logind_mock.py" org.freedesktop.login1

PIKKO_TEST_NO_MENUBAR=0 shell_start
activations() { wc -l <"$ACTIVATIONS" | tr -d ' '; }
rig_wait '[ "$(activations)" -ge 1 ] && rig_bus_has system org.freedesktop.timedate1' 30 ||
  rig_assert_eq "$(activations)" 1 "the shell reads the zone once at start"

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
clock_is() { # ZONE: the clock shows the time there (this minute or the last)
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
rig_wait 'clock_is Asia/Kolkata' 30 ||
  rig_assert_eq "$(shell_names | grep ', notifications$' || true)" "the time in Asia/Kolkata" "the clock uses timedated's zone"

# timedated exits (idle): its name is released. Nothing starts it again.
pkill -f 'dbusmock --system --template timedated'
rig_wait '! rig_bus_has system org.freedesktop.timedate1' 10 ||
  rig_assert_eq "running" "gone" "timedated exits"
sleep 5
rig_assert_eq "$(activations)" 1 "its name going away doesn't start timedated again"

# Waking re-reads the zone, but without starting timedated for it.
gdbus call --system -d org.freedesktop.login1 -o /org/freedesktop/login1 \
  -m org.freedesktop.DBus.Mock.Emit /org/freedesktop/login1 PrepareForSleep b "[<false>]" >/dev/null
sleep 3
rig_assert_eq "$(activations)" 1 "waking doesn't start timedated either"
rig_assert_eq "$(rig_bus_has system org.freedesktop.timedate1 && echo running || echo gone)" gone "timedated stays gone"
clock_is Asia/Kolkata ||
  rig_assert_eq "$(shell_names | grep ', notifications$' || true)" "still Asia/Kolkata" "the clock keeps the zone it knows"
kill -0 "$SHELL_PID" || rig_assert_eq "exited" "running" "the shell"

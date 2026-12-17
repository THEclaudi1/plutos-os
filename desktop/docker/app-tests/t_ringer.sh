#!/usr/bin/env bash
# App test: alarms and timers (pikko-ringer), the real program with no window
# at all. pw-play and wpctl are the rig's stand-ins.
#
# A timer rings and stops, and its name is told only to who asks for it. A
# ringer that is killed while something rings starts ringing again. An alarm is
# heard when the sound is off, and the level is put back when it stops, when the
# ringer is stopped, and after it was killed. A file it can't read is set aside
# and said. When nothing can be saved, setting an alarm says so, and stopping
# one still works.
# rig_wait takes its command in single quotes on purpose; it is eval'd later.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh
trap rig_down EXIT

cargo build -q --manifest-path desktop/Cargo.toml --locked -p pikko-ringer --features test-hooks
BIN="$PWD/desktop/target/debug/pikko-ringer"
rig_up
export PIKKO_TEST_AUDIO_BIN="$PWD/desktop/docker/rig/audio"
export XDG_DATA_HOME="$RIG_RUNTIME/data"
DIR="$XDG_DATA_HOME/pikko/clock"
CHIME=/usr/share/pikko/sounds/chime.wav
rm -f "$RIG_OUT"/wpctl.* "$RIG_OUT"/pw-play.*
LOG="$RIG_OUT/ringer.log"
: >"$LOG"

# ringer METHOD [ARG…]: calls org.pikkoos.Ringer1 and prints the answer, or
# "error: TEXT". A number goes as a number, true and false as such, 3,4 as a
# list of numbers, and everything else as text.
ringer() {
  python3 - "$@" <<'PY'
import re
import sys

import dbus


def arg(a):
    if a in ("true", "false"):
        return dbus.Boolean(a == "true")
    if re.fullmatch(r"\d+(,\d+)+", a):
        return dbus.Array([dbus.UInt32(n) for n in a.split(",")], signature="u")
    return dbus.UInt32(a) if a.isdigit() else a


bus = dbus.SessionBus()
try:
    obj = bus.get_object("org.pikkoos.Ringer1", "/org/pikkoos/Ringer1", introspect=False)
    method = obj.get_dbus_method(sys.argv[1], "org.pikkoos.Ringer1")
    said = method(*map(arg, sys.argv[2:]), timeout=5)
    print("" if said is None else said)
except dbus.DBusException as e:
    print("error:", e.get_dbus_message())
PY
}

# json EXPR: a Python expression over v, the JSON on standard input.
json() { python3 -c 'import json, sys; v = json.load(sys.stdin); print(eval(sys.argv[1]))' "$1"; }
ringing() { ringer Ringing | json 'len(v["rings"])'; }
ring_id() { ringer Ringing | json 'v["rings"][0]["id"]'; }
missed() { ringer Ringing | json '[m["text"] for m in v["missed"]]'; }
level() {
  echo "$(cat "$RIG_OUT/wpctl.volume" 2>/dev/null || echo 0.40)$([ -e "$RIG_OUT/wpctl.muted" ] && echo " muted")"
}
player() { pgrep -f "audio/pw-play --volume"; }

PID=""
start_ringer() {
  rig_spawn "$BIN" >>"$LOG" 2>&1
  PID="$RIG_LAST_PID"
  rig_wait 'rig_bus_has session org.pikkoos.Ringer1' 10 || {
    cat "$LOG"
    rig_assert_eq "no answer" "a ringer" "pikko-ringer starts"
  }
}
# gone SIGNAL: ends the ringer with SIGNAL and waits for it.
gone() {
  kill "-$1" "$PID"
  wait "$PID" 2>/dev/null || true
}
fail() {
  cat "$LOG"
  rig_assert_eq "$1" "$2" "$3"
}

# ------------------------------------------------------------- a timer
start_ringer
rig_assert_eq "$(ringing)" 0 "nothing rings"
[ ! -e "$DIR/clock.json" ] || rig_assert_eq "a file" "none" "nothing is written before something is set"
# A second one gives up, so two never write the same file.
if timeout 5 "$BIN" >>"$LOG" 2>&1; then rig_assert_eq "started" "refused" "a second ringer"; fi
dbus-monitor --session "type='signal',interface='org.pikkoos.Ringer1'" >"$RIG_OUT/ringer.signals" 2>&1 &
RIG_PIDS+=("$!")
rig_wait 'grep -q NameAcquired "$RIG_OUT/ringer.signals"' 10 || true

ringer StartTimer 2 Rice >/dev/null
rig_assert_eq "$(stat -c '%a %n' "$DIR" "$DIR/clock.json" | tr '\n' ' ')" "700 $DIR 600 $DIR/clock.json " "only the person can read it"
rig_wait '[ "$(ringing)" = 1 ]' 4 || fail "$(ringer State)" "a ring" "a 2 second timer rings"
RING="$(ringer Ringing)"
rig_assert_eq "$(json '[v["rings"][0][k] for k in ("kind", "label", "name")]' <<<"$RING")" "['timer', '2 second timer', None]" "what rings"
! grep -q Rice <<<"$RING" || rig_assert_eq "$RING" "no name" "the name isn't told to everyone"
ID="$(ring_id)"
rig_assert_eq "$(ringer Name "$ID")" Rice "the name, when asked for"
rig_wait '[ -s "$RIG_OUT/pw-play.calls" ]' 4 || fail "no sound" "a chime" "the timer is heard"
rig_assert_eq "$(head -1 "$RIG_OUT/pw-play.calls")" "[\"--volume\", \"0.063\", \"$CHIME\"]" "it begins quietly"
rig_wait 'grep -q "member=Changed" "$RIG_OUT/ringer.signals"' 4 || rig_assert_eq "$(cat "$RIG_OUT/ringer.signals")" "Changed" "others are told"
# An alarm's answer isn't a timer's.
rig_assert_eq "$(ringer Answer "$ID" snooze)" "error: That can't be done while it rings." "a timer can't be snoozed"
rig_assert_eq "$(ringer Answer "$ID" stop)" "" "Stop"
rig_wait '[ "$(ringing)" = 0 ] && ! player' 2 || fail "$(player) $(ringer Ringing)" "silence" "Stop ends the sound"
rig_assert_eq "$(ringer Answer "$ID" stop)" "" "Stop on a second screen is no error"
rig_assert_eq "$(ringer State | json 'v["timers"]')" "[]" "a stopped timer is gone"
rig_assert_eq "$(missed)" "[]" "and wasn't missed"

# Add a minute.
ringer StartTimer 1 "" >/dev/null
rig_wait '[ "$(ringing)" = 1 ]' 4 || fail "$(ringer State)" "a ring" "a 1 second timer rings"
ringer Answer "$(ring_id)" add_minute >/dev/null
rig_assert_eq "$(ringing)" 0 "Add a minute ends the sound"
rig_assert_eq "$(ringer State | json '55000 < v["timers"][0]["left_ms"] <= 60000')" True "and a minute is left"
ringer StopTimer "$(ringer State | json 'v["timers"][0]["id"]')" >/dev/null

# ------------------------------------------------------------- killed while it rings
ringer StartTimer 1 Rice >/dev/null
rig_wait '[ "$(ringing)" = 1 ]' 4 || fail "$(ringer State)" "a ring" "the timer rings"
gone KILL
start_ringer
rig_wait '[ "$(ringing)" = 1 ]' 4 || fail "$(ringer State)" "a ring" "it rings again after kill -9"
ringer Answer "$(ring_id)" stop >/dev/null
gone TERM
start_ringer
sleep 1
rig_assert_eq "$(ringing)" 0 "what was stopped stays stopped after a start"

# ------------------------------------------------------------- an alarm, with the sound off
touch "$RIG_OUT/wpctl.muted"
read -r HOUR MINUTE < <(date -d '+62 seconds' '+%-H %-M')
ALARM="$(ringer SetAlarm "{\"hour\":$HOUR,\"minute\":$MINUTE,\"name\":\"Exam\"}")"
rig_assert_eq "$(ringer State | json '[(a["hour"], a["minute"], a["on"]) for a in v["alarms"]]')" "[($HOUR, $MINUTE, True)]" "the alarm is set"
rig_assert_eq "$(ringer KeepAwake false) $(ringer KeepAwake true)" "1 1" "the computer stays awake for it"
rig_assert_eq "$(level)" "0.40 muted" "until it rings the sound is as it was"
rig_wait '[ "$(ringing)" = 1 ]' 125 || fail "$(ringer State)" "a ring" "the alarm rings"
rig_wait '[ "$(level)" = 0.50 ]' 4 || fail "$(level)" 0.50 "a muted sound is turned up"
[ -f "$DIR/sound.json" ] || fail "no note" "a note" "what the level was is written down"
# Killed in the middle: the sound is still up, until it starts again. It rings again then.
gone KILL
rig_assert_eq "$(level)" 0.50 "nobody put the level back"
start_ringer
rig_wait '[ "$(ringing)" = 1 ] && [ "$(level)" = 0.50 ] && [ -f "$DIR/sound.json" ]' 5 || fail "$(level)" 0.50 "it rings again"
# Stopped politely, as at logging out: the level is back before it is gone.
gone TERM
rig_assert_eq "$(level) $(ls "$DIR")" "0.40 muted clock.json" "logging out puts the level back"
start_ringer
rig_wait '[ "$(ringing)" = 1 ] && [ "$(level)" = 0.50 ]' 5 || fail "$(level)" 0.50 "and again"
ringer Answer "$(ring_id)" stop >/dev/null
rig_wait '[ "$(level)" = "0.40 muted" ] && [ ! -e "$DIR/sound.json" ]' 4 || fail "$(level)" "0.40 muted" "Stop puts the level back"
rig_assert_eq "$(ringer State | json '[(a["id"], a["on"]) for a in v["alarms"]]')" "[($ALARM, False)]" "a one-time alarm is off and stays in the list"

# ------------------------------------------------------------- what the desktop tells it
ringer SwitchAlarm "$ALARM" true >/dev/null
ringer SetMachine true true true >/dev/null
rig_wait 'ringer State | json "v[\"sentence\"][\"warn\"]" | grep -q True' 2 || fail "$(ringer State)" "a warning" "on battery an alarm tomorrow may not ring"
ringer State | json 'v["sentence"]["text"]' | grep -qE '^Plug this computer in, or it may be asleep at [0-9]+:[0-9]{2} [AP]M\.$' ||
  fail "$(ringer State)" "Plug this computer in" "the sentence"
ringer DeleteAlarm "$ALARM" >/dev/null

# ------------------------------------------------------------- nothing can be saved
# (A file where the folder was: the rig is root, who may write everywhere.)
ringer StartTimer 3 "" >/dev/null
mv "$DIR" "$DIR.away"
touch "$DIR"
rig_assert_eq "$(ringer SetAlarm '{"hour":7,"minute":0}')" "error: Plutos couldn't save that. The disk may be full." "setting an alarm says so"
rig_assert_eq "$(ringer State | json 'v["alarms"]')" "[]" "and it isn't there"
rig_wait '[ "$(ringing)" = 1 ]' 5 || fail "$(ringer State)" "a ring" "a timer rings without a disk"
ringer Answer "$(ring_id)" stop >/dev/null
rig_wait '[ "$(ringing)" = 0 ] && ! player' 2 || fail "$(ringer Ringing)" "silence" "and can be stopped"
sleep 2
rig_assert_eq "$(ringing)" 0 "and doesn't ring again"
rm "$DIR"
mv "$DIR.away" "$DIR"
ringer SetAlarm '{"hour":7,"minute":0,"days":127}' >/dev/null
rig_assert_eq "$(json '(len(v["alarms"]), len(v["timers"]))' <"$DIR/clock.json")" "(1, 0)" "then everything is saved"

# ------------------------------------------------------------- nothing but this computer, and little memory
python3 - "$PID" <<'PY'
import os
import sys

inet = set()
for name in ("tcp", "tcp6", "udp", "udp6"):
    with open(f"/proc/{sys.argv[1]}/net/{name}") as f:
        inet |= {line.split()[9] for line in f.readlines()[1:]}
fds = f"/proc/{sys.argv[1]}/fd"
mine = {os.readlink(f"{fds}/{fd}") for fd in os.listdir(fds)}
bad = [s for s in mine if s.startswith("socket:[") and s[8:-1] in inet]
if bad:
    sys.exit(f"network sockets: {bad}")
PY
KB="$(rig_mem "$PID")"
echo "ringer: pss_kb=$KB"
[ "$KB" -lt 10240 ] || rig_assert_eq "$KB kB" "under 10 MB" "memory"

# ------------------------------------------------------------- a file it can't read
gone TERM
echo '{"version":1,"next_id":9,"alarms":[{"id' >"$DIR/clock.json"
start_ringer
rig_assert_eq "$(missed)" "[\"Your alarms couldn't be read. Please set them again.\"]" "a broken file is said"
rig_assert_eq "$(cat "$DIR"/clock.json.broken-*)" '{"version":1,"next_id":9,"alarms":[{"id' "and kept"
rig_wait '[ -f "$DIR/clock.json" ]' 2 || rig_assert_eq "none" "a new file" "it goes on with a new one"
ringer Dismiss "$(ringer Ringing | json 'v["missed"][0]["id"]'),0" >/dev/null
rig_wait '[ "$(missed)" = "[]" ]' 2 || rig_assert_eq "$(missed)" "[]" "OK takes it away"
gone TERM
start_ringer
rig_assert_eq "$(missed)" "[]" "for good"

# The chime is what its script makes.
python3 desktop/ringer/data/make_chime.py "$RIG_OUT/chime.wav"
python3 - "$RIG_OUT/chime.wav" desktop/ringer/data/chime.wav <<'PY'
import struct
import sys
import wave


def samples(path):
    with wave.open(path) as w:
        return struct.unpack(f"<{w.getnframes()}h", w.readframes(w.getnframes()))


a, b = map(samples, sys.argv[1:])
if len(a) != len(b) or max(abs(x - y) for x, y in zip(a, b)) > 1:
    sys.exit("chime.wav isn't what make_chime.py makes")
PY
echo "ringer ok"

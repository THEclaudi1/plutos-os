#!/usr/bin/env bash
# App test: alarms and timers (pikko-ringer), the real program with no window
# at all. pw-play and wpctl are the rig's stand-ins.
#
# A timer rings and stops, and its name is told only to who asks for it. A
# typed sentence sets one, and Undo brings one back. A ringer that is killed
# while something rings starts ringing again. An alarm is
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
# shellcheck source=../rig/ringer.sh
. desktop/docker/rig/ringer.sh
trap rig_down EXIT

ringer_build
rig_up
export XDG_DATA_HOME="$RIG_RUNTIME/data"
DIR="$XDG_DATA_HOME/pikko/clock"
CHIME=/usr/share/pikko/sounds/chime.wav
rm -f "$RIG_OUT"/wpctl.* "$RIG_OUT"/pw-play.*
: >"$RIG_OUT/ringer.log"

level() {
  echo "$(cat "$RIG_OUT/wpctl.volume" 2>/dev/null || echo 0.40)$([ -e "$RIG_OUT/wpctl.muted" ] && echo " muted")"
}
player() { pgrep -f "audio/pw-play --volume"; }

fail() {
  cat "$RINGER_LOG"
  rig_assert_eq "$1" "$2" "$3"
}

# ------------------------------------------------------------- a timer
ringer_start
rig_assert_eq "$(ringing)" 0 "nothing rings"
[ ! -e "$DIR/clock.json" ] || rig_assert_eq "a file" "none" "nothing is written before something is set"
# A second one gives up, so two never write the same file.
rc=0
timeout 5 "$RINGER_BIN" >>"$RINGER_LOG" 2>&1 || rc=$?
rig_assert_eq "$rc" 1 "a second ringer gives up by itself"
rig_assert_eq "$(ringing)" 0 "and the first one still answers"
dbus-monitor --session "type='signal',interface='org.pikkoos.Ringer1'" >"$RIG_OUT/ringer.signals" 2>&1 &
RIG_PIDS+=("$!")
rig_wait 'grep -q NameAcquired "$RIG_OUT/ringer.signals"' 10 || true

tell StartTimer 2 Rice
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
tell StartTimer 1 ""
rig_wait '[ "$(ringing)" = 1 ]' 4 || fail "$(ringer State)" "a ring" "a 1 second timer rings"
tell Answer "$(ring_id)" add_minute
rig_assert_eq "$(ringing)" 0 "Add a minute ends the sound"
rig_assert_eq "$(ringer State | json '55000 < v["timers"][0]["left_ms"] <= 60000')" True "and a minute is left"
tell StopTimer "$(ringer State | json 'v["timers"][0]["id"]')"

# ------------------------------------------------------------- a typed sentence, Undo, Hear it
RICE="$(ringer Say "10 minutes for rice")"
rice() { ringer State | json '[(t["id"], t["name"], t["label"], t["when"][:9], t["paused"]) for t in v["timers"]]'; }
IS="[($RICE, 'Rice', '10 minute timer', 'Ready at ', False)]"
rig_assert_eq "$(rice)" "$IS" "a sentence starts a timer"
rig_assert_eq "$(ringer Say "8 or 9")" "error: I didn't get that. Try “Wake me at 8 tomorrow” or “10 minutes for rice”." "one that isn't clear"
rig_assert_eq "$(rice)" "$IS" "sets nothing"
tell StopTimer "$RICE"
rig_assert_eq "$(rice)" "[]" "Stop"
tell PutBack "$RICE"
rig_assert_eq "$(rice)" "$IS" "Undo"
rig_assert_eq "$(ringer PutBack "$RICE")" "error: That one isn't there any more." "once only"
tell StopTimer "$RICE"
tell SetAlarm '{"hour":13,"minute":45,"days":9,"name":"Call the bank"}'
YOGA="$(ringer Say "yoga on saturdays at 8:30")"
rig_assert_eq "$(ringer State | json '[(a["time"], a["name"], a["when"]) for a in v["alarms"]]')" \
  "[('8:30', 'Yoga', 'Every Saturday'), ('13:45', 'Call the bank', 'Monday and Thursday')]" "alarms stand by the time of the day"
tell DeleteAlarm "$YOGA"
tell DeleteAlarm "$(ringer State | json 'v["alarms"][0]["id"]')"
rm "$RIG_OUT/pw-play.calls"
tell Hear
rig_wait '[ -s "$RIG_OUT/pw-play.calls" ]' 4 || fail "no sound" "a chime" "Hear it"
rig_assert_eq "$(cat "$RIG_OUT/pw-play.calls")" "[\"--volume\", \"1.000\", \"$CHIME\"]" "all of it"
rig_wait '! player' 5 || fail "$(player)" "silence" "it ends by itself"

# ------------------------------------------------------------- killed while it rings
tell StartTimer 1 Rice
rig_wait '[ "$(ringing)" = 1 ]' 4 || fail "$(ringer State)" "a ring" "the timer rings"
ringer_end KILL
ringer_start
rig_wait '[ "$(ringing)" = 1 ]' 4 || fail "$(ringer State)" "a ring" "it rings again after kill -9"
tell Answer "$(ring_id)" stop
ringer_end TERM
ringer_start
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
ringer_end KILL
rig_assert_eq "$(level)" 0.50 "nobody put the level back"
ringer_start
rig_wait '[ "$(ringing)" = 1 ] && [ "$(level)" = 0.50 ] && [ -f "$DIR/sound.json" ]' 5 || fail "$(level)" 0.50 "it rings again"
# Stopped politely, as at logging out: the level is back before it is gone.
ringer_end TERM
rig_assert_eq "$(level) $(ls "$DIR")" "0.40 muted clock.json" "logging out puts the level back"
ringer_start
rig_wait '[ "$(ringing)" = 1 ] && [ "$(level)" = 0.50 ]' 5 || fail "$(level)" 0.50 "and again"
tell Answer "$(ring_id)" stop
rig_wait '[ "$(level)" = "0.40 muted" ] && [ ! -e "$DIR/sound.json" ]' 4 || fail "$(level)" "0.40 muted" "Stop puts the level back"
rig_assert_eq "$(ringer State | json '[(a["id"], a["on"]) for a in v["alarms"]]')" "[($ALARM, False)]" "a one-time alarm is off and stays in the list"

# ------------------------------------------------------------- what the desktop tells it
tell SwitchAlarm "$ALARM" true
tell SetMachine true true true
rig_wait 'ringer State | json "v[\"sentence\"][\"warn\"]" | grep -q True' 2 || fail "$(ringer State)" "a warning" "on battery an alarm tomorrow may not ring"
ringer State | json 'v["sentence"]["text"]' | grep -qE '^Plug this computer in, or it may be asleep at [0-9]+:[0-9]{2} [AP]M\.$' ||
  fail "$(ringer State)" "Plug this computer in" "the sentence"
tell DeleteAlarm "$ALARM"

# ------------------------------------------------------------- nothing can be saved
# (A file where the folder was: the rig is root, who may write everywhere.)
tell StartTimer 3 ""
mv "$DIR" "$DIR.away"
touch "$DIR"
rig_assert_eq "$(ringer SetAlarm '{"hour":7,"minute":0}')" "error: Plutos couldn't save that. The disk may be full." "setting an alarm says so"
rig_assert_eq "$(ringer State | json 'v["alarms"]')" "[]" "and it isn't there"
rig_wait '[ "$(ringing)" = 1 ]' 5 || fail "$(ringer State)" "a ring" "a timer rings without a disk"
tell Answer "$(ring_id)" stop
rig_wait '[ "$(ringing)" = 0 ] && ! player' 2 || fail "$(ringer Ringing)" "silence" "and can be stopped"
sleep 2
rig_assert_eq "$(ringing)" 0 "and doesn't ring again"
rm "$DIR"
mv "$DIR.away" "$DIR"
tell SetAlarm '{"hour":7,"minute":0,"days":127}'
rig_assert_eq "$(json '(len(v["alarms"]), len(v["timers"]))' <"$DIR/clock.json")" "(1, 0)" "then everything is saved"

# ------------------------------------------------------------- nothing but this computer, and little memory
python3 - "$RINGER_PID" <<'PY'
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
KB="$(rig_mem "$RINGER_PID")"
echo "ringer: pss_kb=$KB"
[ "$KB" -lt 10240 ] || rig_assert_eq "$KB kB" "under 10 MB" "memory"

# ------------------------------------------------------------- a file it can't read
ringer_end TERM
echo '{"version":1,"next_id":9,"alarms":[{"id' >"$DIR/clock.json"
ringer_start
rig_assert_eq "$(missed)" "[\"Your alarms couldn't be read. Please set them again.\"]" "a broken file is said"
rig_assert_eq "$(cat "$DIR"/clock.json.broken-*)" '{"version":1,"next_id":9,"alarms":[{"id' "and kept"
rig_wait '[ -f "$DIR/clock.json" ]' 2 || rig_assert_eq "none" "a new file" "it goes on with a new one"
tell Dismiss "$(ringer Ringing | json 'v["missed"][0]["id"]'),0"
rig_wait '[ "$(missed)" = "[]" ]' 2 || rig_assert_eq "$(missed)" "[]" "OK takes it away"
ringer_end TERM
ringer_start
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

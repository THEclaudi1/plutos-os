#!/usr/bin/env bash
# The Calamares part of t_screens.sh: runs INSIDE the pikko-rig-calamares container as the
# unprivileged `ubuntu` user (t_screens.sh sets that up). Containers only: no disk, no loop
# device, no QEMU. `/usr/bin/pikko-install` here is a STUB that records what it is given.
# shellcheck disable=SC2016 # rig_wait takes its command in single quotes on purpose
set -uo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
CAL="$(cd "$HERE/.." && pwd)"
cd "$CAL/../.." || exit 1
export RIG_OUT="${RIG_OUT:-/tmp/rig-out}"
OUT="$RIG_OUT"
mkdir -p "$OUT"
# shellcheck source=/dev/null
. desktop/docker/rig/rig.sh
ATSPI=(python3 "$HERE/atspi.py")
RUNDIR=/run/pikko-installer
STUBDIR="$RUNDIR/stub"
PW='installer-fixture-pw-9' # throwaway fixture, never a real password
FAILS=0
ok() { echo "$1: ok${2:+ ($2)}"; }
bad() { echo "FAIL $1: $2"; FAILS=$((FAILS + 1)); }
NEXT_RX='^&?(Next|Install)'

# ---- fixtures: what `pikko-install check --json` would say (DiskFacts as in plan.rs)
fixture() { # NAME FREE_MB REFUSALS_JSON [RESUME_JSON]
  python3 - "$1" "$2" "$3" "${4:-null}" <<'PY'
import json, sys
name, free, refusals, resume = sys.argv[1], int(sys.argv[2]), json.loads(sys.argv[3]), json.loads(sys.argv[4])
d = {"id": "d1", "name": "Fixture disk 512 GB", "size_mb": 512000, "table": "Gpt",
     "partitions": [{"node": "p1", "start_mb": 1, "size_mb": 260, "kind": "Esp", "encrypted": "No"},
                    {"node": "p3", "start_mb": 300, "size_mb": 200000, "kind": {"WindowsNtfs": {"used_mb": 90000}}, "encrypted": "No"}],
     "free": [{"start_mb": 200300, "size_mb": free}], "removable": False, "uefi_boot": True}
json.dump({"refusals": refusals, "disk": d, "resume": resume}, open(f"/tmp/fixture-{name}.json", "w"))
PY
}

# start_session NAME FIXTURE [SEQUENCE|-] [stop|-] [WAIT_FOR_TEXT_REGEX]
start_session() {
  local name="$1" fix="$2" seq="${3:--}" stop="${4:--}" waitfor="${5:-}"
  [ "$stop" != "-" ] || stop=""
  CFG="$OUT/cfg-$name"
  if [ "$seq" = "-" ]; then bash "$CAL/assemble.sh" "$CFG" >/dev/null; else bash "$CAL/assemble.sh" "$CFG" --sequence "$seq" >/dev/null; fi
  if [ "$stop" = adv ]; then # the Advanced run, cut down to its partition view (the others need no real disk)
    python3 - "$CFG/settings-advanced.conf" "$CFG/settings.conf" <<'PYADV'
import re, sys
t = open(sys.argv[1]).read()
t = re.sub(r"(?s)sequence:\n.*?\n\nbranding:", "sequence:\n- show:\n  - partition\n\nbranding:", t, count=1)
open(sys.argv[2], "w").write(t)
PYADV
  elif [ -n "$stop" ]; then cp "$CFG/settings-stop.conf" "$CFG/settings.conf"; fi
  rm -rf "${RUNDIR:?}"/* 2>/dev/null
  mkdir -p "$STUBDIR"
  python3 "$CAL/modules/pikko-preflight/prep.py" --out "$RUNDIR" --check-json "/tmp/fixture-$fix.json" || { bad "$name" "prep failed"; return 1; }
  # as the launcher does: a Resume pre-fills the users view
  [ ! -f "$RUNDIR/users-presets.conf" ] || cat "$RUNDIR/users-presets.conf" >>"$CFG/modules/users.conf"
  LOG="$OUT/calamares-$name.log"
  rig_up
  export QT_QPA_PLATFORM=wayland QT_ACCESSIBILITY=1 QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1
  export XDG_CACHE_HOME="/tmp/cache-$name" MESA_SHADER_CACHE_DISABLE=true
  mkdir -p "$XDG_CACHE_HOME"
  if [ -n "${CAL_WATCH:-}" ]; then rig_spawn sh "$CAL/run-calamares" watch "$RUNDIR" "$CFG" -d >"$LOG" 2>&1  # as the launcher runs it
  else rig_spawn calamares -d -c "$CFG" >"$LOG" 2>&1; fi
  rig_wait '"${ATSPI[@]}" state "$NEXT_RX" | grep -qE "enabled|disabled"' 120 || { bad "$name" "window never showed (calamares running: $(pgrep -c -x calamares || true))"; grep -a -v AtSpi "$LOG" | tail -n 25 | cut -c1-200; rig_shot "never-$name"; return 1; }
  sleep 2
  if [ -n "$waitfor" ]; then rig_wait '"${ATSPI[@]}" has "$waitfor"' 60 || { bad "$name" "the view '"'"'$waitfor'"'"' never showed"; return 1; }; fi
}
end_session() { cp "$XDG_CACHE_HOME/calamares/session.log" "$OUT/session-$1.log" 2>/dev/null || true; rig_down; }
names() { "${ATSPI[@]}" names; }
radio_state() { # NAME_PREFIX FILE -> enabled|disabled|missing
  local l; l="$(grep -E "^radio button\\|$1" "$2" | head -n1)"
  if [ -z "$l" ]; then echo missing; elif echo "$l" | grep -q 'enabled'; then echo enabled; else echo disabled; fi
}
page_has() { PH_RX="$1"; rig_wait '"${ATSPI[@]}" has "$PH_RX"' "${2:-30}"; } # rig_wait evals its command: use a variable, not $1
state_of() { "${ATSPI[@]}" state "$1" 2>/dev/null || true; }
dump_to() { "${ATSPI[@]}" dump >"$OUT/$1.json" 2>"$OUT/$1.err" || true; }
next_page() { dump_to "dump-$1"; rig_wait '"${ATSPI[@]}" state "$NEXT_RX" | grep -qx enabled' 90 || { bad "$1" "Next never enabled"; names >"$OUT/stuck-$1.txt"; rig_shot "stuck-$1"; return 1; }; rig_shot "page-$1"; "${ATSPI[@]}" press "$NEXT_RX"; sleep 1.5; }

# ---------------------------------------------------------------------------- A: choices, clean
echo "== A: choices with free room (replace_is_disabled_until_exact_name_typed, slider limit)"
fixture clean 120000 '[]'
start_session A clean notesqml@pikko-choices - "^Replace everything on the drive$"
if [ "$FAILS" = 0 ]; then
  names >"$OUT/A-names.txt"; rig_shot A-choices; dump_to A-dump
  # the ViewManager members, to know what the view can call (recorded, not asserted)
  grep -a "PIKKO choices" "$LOG" | head -n 2
  grep -q '^button|Replace everything on the drive|' "$OUT/A-names.txt" && ok "A replace button is on the screen" || bad A "no Replace button: $(cat "$OUT/A-names.txt" | head -n 30)"
  RB='^Replace everything on the drive$'
  [ "$(state_of "$RB")" = disabled ] && ok "A replace is disabled at first" || bad A "Replace is $(state_of "$RB") before any name"
  read -r MIN MAX CUR < <("${ATSPI[@]}" slider)
  FREE_MB=120000
  if [ -n "${MAX:-}" ] && [ "${MAX%.*}" -le "$((FREE_MB / 1024))" ] && [ "${MIN%.*}" -ge 40 ] 2>/dev/null; then
    ok "A slider never exceeds the free space" "min=$MIN max=$MAX of $((FREE_MB / 1024)) GB free"
  else bad A "slider min=$MIN max=$MAX cur=$CUR"; fi
  type_name() {
    # QML text field: set it through AT-SPI, and fall back to real key events when that does not take
    "${ATSPI[@]}" filltext 0 "$1"; sleep 0.8
    if [ "$("${ATSPI[@]}" entrytext 0)" != "$1" ]; then
      "${ATSPI[@]}" focustext 0; sleep 0.3
      rig_key End; local i; for i in $(seq 1 50); do rig_key BackSpace; done
      rig_type "$1"; sleep 0.8
    fi
    echo "   (the name field holds: '$("${ATSPI[@]}" entrytext 0)')"
  }
  for wrong in "fixture disk 512 GB" "Fixture disk 512 GB " "Fixture disk" "Fixture disk 512 GB x"; do
    type_name "$wrong"
    [ "$(state_of "$RB")" = disabled ] && ok "A still disabled for '$wrong'" || bad A "Replace enabled for the wrong name '$wrong'"
  done
  type_name "Fixture disk 512 GB"
  [ "$(state_of "$RB")" = enabled ] && ok "A enabled once the name is exact" || bad A "Replace still $(state_of "$RB") for the exact name"
  type_name "Fixture disk 512 GB1"
  [ "$(state_of "$RB")" = disabled ] && ok "A disabled again when the name changes" || bad A "stayed enabled after the name changed"
  type_name "Fixture disk 512 GB"
  "${ATSPI[@]}" press "$RB"; sleep 1
  page_has 'Replace is chosen' 10 && ok "A Replace confirmed in words" || bad A "no confirmation text"
  rm -rf "${STUBDIR:?}"/*
  "${ATSPI[@]}" press "$NEXT_RX"      # Install: runs pikko-job against the stub
  rig_wait '[ -e "$RUNDIR/done" ]' 90 && ok "A job ran to the end" || bad A "job never finished: $(tail -n 5 "$LOG" | cut -c1-200)"
  python3 - "$STUBDIR" <<'PY' && ok "A replace choice reached pikko-install (stdin only)" || bad A "stub did not get the replace choice"
import json, pathlib, sys
d = pathlib.Path(sys.argv[1]); doc = json.loads((d / "stdin-Checks").read_text())
assert doc["mode"] == "replace" and doc["typed_name"] == "Fixture disk 512 GB" and doc["disk_id"] == "d1", doc
PY
fi
end_session A

# ---------------------------------------------------------------------------- B: not enough room
echo "== B: choices without room (beside_without_room_shows_shrink_steps_and_offers_replace)"
fixture small 5000 '[{"NotEnoughSpace":{"need_mb":40960,"have_mb":5000}}]'
start_session B small notesqml@pikko-choices - "not enough free room"
if [ "$FAILS" = 0 ] || true; then
  names >"$OUT/B-names.txt"; rig_shot B-choices
  grep -q 'There is not enough free room beside Windows' "$OUT/B-names.txt" && ok "B shows the not_enough_space screen" || bad B "no title: $(head -n 20 "$OUT/B-names.txt")"
  grep -q 'Shrink Volume' "$OUT/B-names.txt" && ok "B gives the plain steps to shrink in Windows" || bad B "no shrink steps"
  grep -q 'Plutos Windows assistant' "$OUT/B-names.txt" && ok "B names the assistant" || bad B "no assistant"
  [ "$("${ATSPI[@]}" slider 2>&1 | head -n1)" = missing ] && ok "B no slider when there is no room" || bad B "a slider is offered"
  [ "$(radio_state 'Install beside Windows' "$OUT/B-names.txt")" = disabled ] && ok "B Install beside is disabled" || bad B "Install beside is $(radio_state 'Install beside Windows' "$OUT/B-names.txt")"
  [ "$(radio_state 'Replace everything' "$OUT/B-names.txt")" = enabled ] && ok "B Replace is offered" || bad B "Replace is $(radio_state 'Replace everything' "$OUT/B-names.txt")"
  [ "$(radio_state 'Advanced' "$OUT/B-names.txt")" = enabled ] && ok "B Advanced is offered" || bad B "Advanced is $(radio_state 'Advanced' "$OUT/B-names.txt")"
fi
end_session B

# ---------------------------------------------------------------------------- C: hard refusals
echo "== C: preflight screens"
fixture hard 120000 '["BitLocker",{"NeedPower":{"percent":31}}]'
start_session C hard notesqml@pikko-preflight - "Windows has locked"
names >"$OUT/C-names.txt"; rig_shot C-preflight
grep -q 'Windows has locked this drive' "$OUT/C-names.txt" && ok "C bitlocker screen first" || bad C "wrong screen: $(head -n 12 "$OUT/C-names.txt")"
grep -q 'There are 1 more things to sort out' "$OUT/C-names.txt" && ok "C says there is one more" || bad C "no 'more' line"
grep -q 'Close and keep trying Plutos OS' "$OUT/C-names.txt" && ok "C has its primary action" || bad C "no action button"
end_session C
fixture bios 120000 '["BiosBoot"]'
start_session C2 bios - stop
next_page C2-welcome
page_has 'This computer starts in an older way' 30 && ok "C2 legacy BIOS screen (bios_boot)" || { bad C2 "no bios_boot screen"; names | head -n 15; }
next_page C2-preflight
rig_wait 'names | grep -q "^radio button|Try Plutos OS"' 40
rig_shot C2-choices; dump_to C2-choices-dump
names >"$OUT/C2-names.txt"
[ "$(radio_state 'Try Plutos OS' "$OUT/C2-names.txt")" = enabled ] && ok "C2 Try stays available" || bad C2 "Try is $(radio_state 'Try Plutos OS' "$OUT/C2-names.txt")"
for m in 'Install beside Windows' 'Replace everything on the drive' 'Advanced'; do
  [ "$(radio_state "$m" "$OUT/C2-names.txt")" = disabled ] && ok "C2 '$m' is disabled" || bad C2 "'$m' is $(radio_state "$m" "$OUT/C2-names.txt") on a BIOS boot"
done
end_session C2

# ---------------------------------------------------------------------------- F: Advanced (ruling P32)
echo "== F: Advanced is a separate run (R2: an old-style Windows PC gets Replace or Advanced)"
fixture oldwin 120000 '["NoUefiWindows"]'
CAL_WATCH=1 start_session F oldwin notesqml@pikko-choices - "^Open the partition tool$"; unset CAL_WATCH
names >"$OUT/F-names.txt"; rig_shot F-choices
[ "$(radio_state 'Install beside Windows' "$OUT/F-names.txt")" = disabled ] && ok "F beside is off on an old-style Windows" || bad F "beside is $(radio_state 'Install beside Windows' "$OUT/F-names.txt")"
[ "$(radio_state 'Replace everything' "$OUT/F-names.txt")" = enabled ] && ok "F Replace is offered" || bad F "Replace is $(radio_state 'Replace everything' "$OUT/F-names.txt")"
[ "$(radio_state 'Advanced' "$OUT/F-names.txt")" = enabled ] && ok "F Advanced is offered" || bad F "Advanced is $(radio_state 'Advanced' "$OUT/F-names.txt")"
grep -q 'separate step' "$OUT/F-names.txt" && ok "F says in plain words that it is a separate step" || bad F "no separate-step words"
rm -rf "${STUBDIR:?}"/*
"${ATSPI[@]}" press '^Open the partition tool$'
rig_wait '! pgrep -x calamares >/dev/null' 30 && ok "F the first window closes" || { bad F "calamares still running after the button"; names | head -n 20; rig_shot F-after-button; }
grep -q '^mode="\?advanced"\?$' "$RUNDIR/choice.ini" && ok "F the armed Advanced choice was saved" || bad F "choice.ini: $(cat "$RUNDIR/choice.ini" 2>&1)"
[ "$(python3 "$CAL/modules/pikko-preflight/prep.py" --next "$RUNDIR")" = advanced ] && ok "F the launcher would start the separate run" || bad F "next run is not advanced"
[ -z "$(ls "$STUBDIR" 2>/dev/null)" ] && ok "F no install stage ran in the first run" || bad F "stages ran: $(ls "$STUBDIR")"
end_session F

echo "== G: the Advanced run opens Calamares's own partition view"
start_session G oldwin - adv
sleep 8
names >"$OUT/G-names.txt"; rig_shot G-partition
if grep -aq "Select storage device" "$OUT/G-names.txt"; then ok "G the partition view is up"; else bad G "no partition view: $(head -n 15 "$OUT/G-names.txt")"; fi
grep -aiE "ERROR|cannot find module|bad config|Failed to load" "$LOG" | grep -ai partition | head -n 3 | grep -q . && bad G "partition module reported an error: $(grep -aiE 'ERROR|cannot find|bad config|Failed' "$LOG" | grep -ai partition | head -n 2 | cut -c1-200)" || ok "G no partition module errors"
end_session G

# ---------------------------------------------------------------------------- D: resume view
echo "== D: progress with an earlier install to resume"
fixture resume 120000 '[]' '{"done":["Checks","SavePtable"],"answers":{"login":"tester"}}'
start_session D resume notesqml@pikko-progress - "earlier install"
names >"$OUT/D-names.txt"
grep -q 'An earlier install was interrupted' "$OUT/D-names.txt" && ok "D resume is offered" || bad D "no resume text: $(head -n 12 "$OUT/D-names.txt")"
grep -q 'Checking your computer (Done)' "$OUT/D-names.txt" && ok "D finished stages are ticked" || bad D "stages not ticked"
grep -q 'Copying Plutos OS' "$OUT/D-names.txt" && ok "D stages in plain words" || bad D "no stage words"
end_session D

echo "== D2: the users view is pre-filled on Resume (names only, password asked again)"
fixture resume2 120000 '[]' '{"done":["Checks"],"answers":{"login":"resumer","full_name":"Resume Person"}}'
start_session D2 resume2 users
rig_wait '[ "$("${ATSPI[@]}" entries | wc -l)" -ge 4 ]' 30 || bad D2 "users entries not found"
ENTS="$("${ATSPI[@]}" entrytext 0; "${ATSPI[@]}" entrytext 1)"
echo "$ENTS" | grep -qx 'Resume Person' && echo "$ENTS" | grep -qx 'resumer' && ok "D2 full name and login are pre-filled from the journal" || bad D2 "not pre-filled: $ENTS"
PWF="$("${ATSPI[@]}" entries | grep -c 'password text' || true)"
[ "$PWF" -ge 2 ] && ok "D2 the password is asked again (x$PWF fields, empty)" || bad D2 "password fields: $PWF"
end_session D2

# ---------------------------------------------------------------------------- E: the whole sequence
echo "== E: welcome to finish (exec_sequence, secrets on stdin, native fields)"
fixture clean 120000 '[]'
start_session E clean
if [ "$FAILS" -ge 0 ]; then
  next_page E-1-welcome
  page_has 'Your computer is ready' 30 && ok "E preflight says ready" || { bad E "no preflight screen"; dump_to E-preflight-dump; }
  next_page E-2-preflight
  next_page E-3-keyboard
  next_page E-4-locale
  rig_wait '[ "$("${ATSPI[@]}" entries | wc -l)" -ge 4 ]' 30 || bad E "users entries not found"
  "${ATSPI[@]}" entries >"$OUT/E-entries.txt"
  PWN="$(grep -c 'password text' "$OUT/E-entries.txt" || true)"
  [ "$PWN" -ge 2 ] && ok "E password fields are native Qt (role password text x$PWN)" || bad E "password entries: $PWN"
  "${ATSPI[@]}" dump >"$OUT/E-users-dump.json" 2>/dev/null
  if python3 - "$OUT/E-users-dump.json" <<'PY'
import json, sys
def roles(n):
    yield n["role"]
    for c in n.get("children", []): yield from roles(c)
bad = [r for r in set(roles(json.load(open(sys.argv[1])))) if "web" in r.lower() or r in ("document web", "html container", "embedded")]
print("web-ish roles:", bad); sys.exit(1 if bad else 0)
PY
  then ok "E no web view on the users page"; else bad E "a web view exists"; fi
  type_into() { "${ATSPI[@]}" "$1" "$2" && sleep 0.5 && rig_type "$3" && sleep 0.5; }
  type_into focustext 0 "Test User"
  type_into focuspw 0 "$PW"
  type_into focuspw 1 "$PW"
  next_page E-5-users
  page_has 'Replace everything on the drive' 30 || bad E "no choices page"
  next_page E-6-choices
  page_has 'Ready to install' 30 && ok "E progress screen in plain words" || bad E "no progress screen"
  rm -rf "${STUBDIR:?}"/*
  next_page E-7-progress
  rig_wait '[ -e "$RUNDIR/done" ]' 120 && ok "E job ran all stages" || bad E "job never finished: $(grep -a 'pikko-job' "$LOG" | tail -n 5 | cut -c1-200)"
  rig_shot E-after-job; dump_to E-finish-dump
  page_has 'Restart into Plutos OS' 30 && ok "E finish line shown" || { bad E "no finish line"; "${ATSPI[@]}" hasany 'Restart into Plutos OS' && echo "   (the text exists but is not showing)"; grep -a "PIKKO finish" "$LOG" | head -n 2; }
  python3 - "$STUBDIR" "$PW" <<'PY' && ok "E stages in order, password on stdin only, no argv secret" || bad E "stub evidence wrong"
import json, pathlib, sys
d, pw = pathlib.Path(sys.argv[1]), sys.argv[2]
order = ["Checks", "SavePtable", "CreatePartitions", "Format", "MountTarget", "CopySystem", "Configure", "Bootloader", "Finish"]
calls = [l.split() for l in (d / "argv.log").read_text().splitlines()]
assert [c[1] for c in calls] == order and all(c[0] == "stage" and len(c) == 2 for c in calls), calls
assert pw not in (d / "argv.log").read_text()
for st in order:
    doc = json.loads((d / f"stdin-{st}").read_text())
    assert doc["secrets"]["account_password"] == pw and doc["mode"] == "beside", st
    a = doc["answers"]
    assert a["login"] and a["full_name"] == "Test User" and a["hostname"], a
    assert doc["linux_mb"] % 1024 == 0 and doc["linux_mb"] <= 120000, doc["linux_mb"]
PY
  if grep -a -i -E "pikko-install|users" "$XDG_CACHE_HOME/calamares/session.log" 2>/dev/null | grep -a -i "job" | grep -a -q -E "\busers\b.*(exec|job)"; then bad E "a users job ran"; else ok "E no users job ran"; fi
  # the password is nowhere: not in logs, the config, the cache, the shots (the stub's own stdin copy is excluded)
  cp "$XDG_CACHE_HOME/calamares/session.log" "$OUT/session-E.log" 2>/dev/null || true
  if grep -rIF -l -- "$PW" "$OUT" "$CFG" "$XDG_CACHE_HOME" "$RUNDIR" --exclude-dir=stub 2>/dev/null | grep -q .; then
    bad E "the password text was found: $(grep -rIF -l -- "$PW" "$OUT" "$CFG" "$XDG_CACHE_HOME" "$RUNDIR" --exclude-dir=stub 2>/dev/null | head -n 3)"
  else ok "E the password text is in no log, config or file"; fi
fi
end_session E

echo "== goldens"
echo "SKIP golden installer-beside, installer-battery: queued for founder approval; they need SP1 Task 8's tokens.css, which is not on this branch"
echo "== summary: $FAILS failure(s)"
[ "$FAILS" -eq 0 ]

#!/usr/bin/env bash
# Probes P1-P6 of spike B (plan Task 4). Runs inside the pikko-rig-calamares container as the
# unprivileged `ubuntu` user (see run.sh). Containers only: no disk, no loop device.
# P5, the exact way the sequence is driven without a human:
#   QT_QPA_PLATFORM=wayland QT_ACCESSIBILITY=1 calamares -d -c CFGDIR        (labwc headless rig)
#   module-probe/atspi.py press '^(&?Next|&?Install)'                       (AT-SPI do_action)
#   module-probe/atspi.py fill INDEX TEXT                                   (AT-SPI EditableText)
# shellcheck disable=SC2016 # rig_wait takes its command in single quotes on purpose
set -uo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
cd "$HERE/../../.." || exit 1
PROBE="$HERE/module-probe"
export RIG_OUT="${RIG_OUT:-/tmp/rig-out}"
OUT="$RIG_OUT"
mkdir -p "$OUT"
# shellcheck source=/dev/null
. desktop/docker/rig/rig.sh

FAILS=0
RESULT_LINES=()
pass() { echo "$1 PASS $2"; RESULT_LINES+=("$1 PASS $2"); }
fail() { echo "$1 FAIL $2"; RESULT_LINES+=("$1 FAIL $2"); FAILS=$((FAILS + 1)); }
note() { echo "$1 NOTE $2"; RESULT_LINES+=("$1 NOTE $2"); }

PW='spike-fixture-pw-1' # throwaway fixture, never a real password
PW_SHA="$(printf %s "$PW" | sha256sum | cut -d' ' -f1)"
ATSPI=(python3 "$PROBE/atspi.py")
NEXT_RX='^&?(Next|Install)'

echo "== environment"
QT_QPA_PLATFORM=offscreen calamares --version 2>&1 | head -n 3
dpkg -s calamares | grep -E '^(Package|Version):'
echo "-- calamares --help"
QT_QPA_PLATFORM=offscreen calamares --help 2>&1 | head -n 30
echo "-- test tools on the installed system"
command -v loadmodule testmodule.py calamares_test 2>&1 || echo "no loadmodule / testmodule.py in the package (build-tree tools)"
echo "-- installed modules"
find /usr/lib/*/calamares/modules /usr/share/calamares/modules -maxdepth 1 -mindepth 1 2>/dev/null | sed 's|.*/||' | sort | tr '\n' ' '
echo
dpkg -s qml6-module-qtcore 2>&1 | grep -E '^(Package|Version|Status)'
echo "-- calamares headers / dev package"
dpkg -l | grep -E 'calamares' | awk '{print $2, $3}'
apt-cache search 'libcalamares|calamares-dev' | head

colour_count() { # PNG HEX -> number of pixels of that colour
  python3 - "$1" "$2" <<'PY'
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert("RGB")
want = tuple(int(sys.argv[2][i:i + 2], 16) for i in (1, 3, 5))
print(sum(1 for p in im.getdata() if p == want))
PY
}

dump_to() { "${ATSPI[@]}" dump >"$OUT/$1.json" 2>"$OUT/$1.err" || true; }

# start_session NAME SETTINGS MODE
start_session() {
  local name="$1" settings="$2" mode="$3"
  CFG="$OUT/cfg-$name"
  rm -rf "$CFG"
  cp -R "$PROBE/config" "$CFG"
  cp "$PROBE/config/settings-$settings.conf" "$CFG/settings.conf"
  cp -R /usr/share/calamares/qml "$CFG/qml" # -c names an app-data dir, which must hold qml/
  python3 - "$CFG/branding/pikko/logo.png" <<'PY'
import sys
from PIL import Image
Image.new("RGB", (64, 64), (255, 138, 102)).save(sys.argv[1])
PY
  EVENTS="$OUT/events-$name.json"
  rm -f "$EVENTS"
  rig_up
  export QT_QPA_PLATFORM=wayland QT_ACCESSIBILITY=1 QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1
  export PIKKO_PROBE_MODE="$mode" PIKKO_PROBE_EVENTS="$EVENTS" PIKKO_PROBE_PW_SHA="$PW_SHA"
  export QML_XHR_ALLOW_FILE_WRITE=1
  rm -f /tmp/pikko-qml-choice.json /tmp/pikko-qml-settings.ini
  export XDG_CACHE_HOME="/tmp/cache-$name"
  mkdir -p "$XDG_CACHE_HOME"
  export MESA_SHADER_CACHE_DISABLE=true
  LOG="$OUT/calamares-$name.log"
  rig_spawn calamares -d -c "$CFG" >"$LOG" 2>&1
}

win_ok() { rig_shot "win-$1" && [ "$(colour_count "$RIG_OUT/win-$1.png" "#FF8A66")" -gt 20000 ]; }
wait_window() { rig_wait "win_ok $1 || ! pgrep -x calamares >/dev/null" 120 && win_ok "$1"; } # NAME (stops early if calamares died)

next_page() { # NAME : wait for an enabled Next/Install, shoot, dump, press
  if ! rig_wait '"${ATSPI[@]}" state "$NEXT_RX" | grep -qx enabled' 90; then
    echo "next_page $1: Next never became enabled"
    rig_shot "stuck-$1"; dump_to "stuck-$1"
    return 1
  fi
  rig_shot "page-$1"; dump_to "page-$1"
  "${ATSPI[@]}" press "$NEXT_RX"
}

drive_install() { # NAME : welcome -> locale -> keyboard -> users -> pikkoview -> exec
  local n="$1"
  wait_window "$n" || { echo "window never showed"; cat "$LOG" | tail -n 40; return 1; }
  next_page "$n-1-welcome" || return 1
  sleep 1
  next_page "$n-2-locale" || return 1
  sleep 1
  next_page "$n-3-keyboard" || return 1
  sleep 1
  rig_wait '[ "$("${ATSPI[@]}" entries | wc -l)" -ge 4 ]' 30 || echo "users entries not found"
  "${ATSPI[@]}" entries >"$OUT/entries-$n.txt" 2>&1
  echo "-- entries on the users page ($n)"; cat "$OUT/entries-$n.txt"
  echo "-- a11y summary of the users page ($n)"; "${ATSPI[@]}" summary 2>&1 | head -n 120
  # AT-SPI set_text_contents does not emit textEdited, so the users view never derives login and
  # hostname from it and keeps Next disabled; real key events (wtype) do.
  type_into() { "${ATSPI[@]}" "$1" "$2" && sleep 0.5 && rig_type "$3" && sleep 0.5; }
  type_into focustext 0 "Test User"
  type_into focuspw 0 "$PW"
  type_into focuspw 1 "$PW"
  "${ATSPI[@]}" summary 2>&1 | grep -a -E '^(text|password text|button)' | head -n 12
  "${ATSPI[@]}" entries
  sleep 1
  next_page "$n-4-users" || return 1
  sleep 2
  rig_shot "page-$n-5-view-pre"
  "${ATSPI[@]}" state "$NEXT_RX" >"$OUT/view-next-state-$n.txt"
  next_page "$n-5-view" || return 1
  rig_wait '[ -s "$EVENTS" ]' 120 || { echo "job never wrote events"; tail -n 60 "$LOG"; return 1; }
  sleep 3
  rig_shot "after-exec-$n"; dump_to "after-exec-$n"
  return 0
}

end_session() { cp "$XDG_CACHE_HOME/calamares/session.log" "$OUT/session-$1.log" 2>/dev/null || true; rig_down; }

# ---------------------------------------------------------------- run 1: standard (ok)
echo "== run standard (P1 P2 P3 P4 P5 P6)"
start_session standard standard ok
STD_OK=0
drive_install standard && STD_OK=1
end_session standard

# ---------------------------------------------------------------- run 2: advanced
echo "== run advanced (P4b)"
start_session advanced advanced ok
ADV_OK=0
drive_install advanced && ADV_OK=1
end_session advanced

# ---------------------------------------------------------------- run 3: failing job
echo "== run failing job (P2 failure path)"
start_session failing standard fail
FAIL_OK=0
drive_install failing && FAIL_OK=1
end_session failing

# ---------------------------------------------------------------- run 4: Next gating via packagechooser
echo "== run gate (P3 Next gating)"
start_session gate gate ok
GATE_BEFORE=none
GATE_AFTER=none
if rig_wait '"${ATSPI[@]}" state "$NEXT_RX" | grep -qE "enabled|disabled"' 90; then
  GATE_BEFORE="$("${ATSPI[@]}" state "$NEXT_RX")"
  rig_shot gate-before; dump_to gate-before
  "${ATSPI[@]}" select 'understand' || echo "gate: could not select the item"
  sleep 1
  GATE_AFTER="$("${ATSPI[@]}" state "$NEXT_RX")"
  rig_shot gate-after
  "${ATSPI[@]}" press "$NEXT_RX" || echo "gate: Next/Install not pressable"
  rig_wait '[ -s "$EVENTS" ]' 60 || echo "gate: job never ran"
fi
echo "-- gate log"; grep -a -i -E 'packagechooser|pikkochoice|ERROR|WARNING:|gate' "$LOG" | grep -v -a AtSpi | cut -c1-260 | head -n 40
echo "-- events-gate.json"; cat "$EVENTS" 2>&1 | head -n 60
end_session gate

# ---------------------------------------------------------------- run 5: can a QML view gate Next
echo "== run qmlgate (P3 QML gating)"
start_session qmlgate qmlgate ok
QG_BEFORE=none; QG_AFTER=none
if rig_wait '"${ATSPI[@]}" state "$NEXT_RX" | grep -qE "enabled|disabled"' 90; then
  sleep 2
  QG_BEFORE="$("${ATSPI[@]}" state "$NEXT_RX")"
  "${ATSPI[@]}" select 'understand' || echo "qmlgate: could not tick the checkbox"
  sleep 1
  QG_AFTER="$("${ATSPI[@]}" state "$NEXT_RX")"
  rig_shot qmlgate-after
fi
echo "-- qmlgate: Next before ticking=$QG_BEFORE after=$QG_AFTER"
grep -a -E 'PROBE qml' "$LOG" | cut -c1-300 | head -n 12
end_session qmlgate

# ---------------------------------------------------------------- diagnostics
echo "== diagnostics"
for e in standard advanced failing; do
  echo "-- events-$e.json"; cat "$OUT/events-$e.json" 2>&1 | head -n 80
done
echo "-- gate"; echo "before=$GATE_BEFORE after=$GATE_AFTER"
echo "-- calamares-standard.log (qml / view / module lines)"
grep -a -E 'PROBE|rootMountPoint|TypeError' "$OUT/calamares-standard.log" | grep -v -a AtSpi | cut -c1-400 | head -n 60
echo "-- view next state"; cat "$OUT/view-next-state-standard.txt" 2>&1
echo "-- evaluate"
echo "== evaluate"
ev() { python3 - "$@" <<'PY'
import json, sys
path, expr = sys.argv[1], sys.argv[2]
try:
    d = json.load(open(path))
    print(eval(expr, {"d": d}))
except Exception as e:
    print("ERR", e)
PY
}

# P1
SB="$(colour_count "$OUT/win-standard.png" "#FF8A66" 2>/dev/null || echo 0)"
if [ "$SB" -gt 20000 ] && grep -qi 'pikko' "$OUT/calamares-standard.log"; then
  pass P1 "calamares $(dpkg-query -W -f='${Version}' calamares) started with branding pikko; $SB sidebar pixels are #FF8A66 (win-standard.png)"
else
  fail P1 "sidebar #FF8A66 pixels=$SB or branding not in log"
fi

# P2
OKEV="$OUT/events-standard.json"
FAILEV="$OUT/events-failing.json"
PROG="$(grep -c 'PROBE progress' "$OUT/calamares-standard.log" || true)"
if [ -f "$OKEV" ] && [ -f "$FAILEV" ] && [ "$PROG" -ge 3 ] \
   && [ "$(ev "$FAILEV" 'd.get("fixed_argv_exit")')" = 1 ] \
   && grep -q 'Pikko probe failed' "$OUT/calamares-failing.log"; then
  pass P2 "python job ran in exec, setprogress logged $PROG times, fixed argv /usr/bin/false exit 1 returned (title,message), Calamares logged the failure"
else
  fail P2 "events ok=$([ -f "$OKEV" ] && echo y || echo n) fail=$([ -f "$FAILEV" ] && echo y || echo n) progress_lines=$PROG"
fi

# P3
SAW="$(grep -a -o 'PROBE qml saw fullname=Test User' "$OUT/calamares-standard.log" | head -1 | sed 's/.*fullname=//')"
QML_NOTE="$(grep -h 'PROBE qml' "$OUT/calamares-standard.log" | sed 's/^.*PROBE/PROBE/' | tr '\n' ';')"
if [ "$SAW" = "Test User" ]; then
  pass P3 "QML view (notesqml instance, QML from branding dir) rendered and read gs fullname=$SAW; qml log: $QML_NOTE; view Next state=$(cat "$OUT/view-next-state-standard.txt" 2>/dev/null); packagechooser required gate: Next before=$GATE_BEFORE after=$GATE_AFTER; QML gate probe (properties nextEnabled/isNextEnabled bound to a checkbox): Next before=$QG_BEFORE after=$QG_AFTER"
else
  fail P3 "view did not hand back fullname (got '$SAW'); qml log: $QML_NOTE"
fi

# P4
KEYS="$(ev "$OKEV" 'd.get("gs_keys")')"
if [ "$(ev "$OKEV" 'd.get("password_piped_to_stdin")')" = True ] \
   && [ "$(ev "$OKEV" 'd.get("password_matches_fixture")')" = True ] \
   && [ "$(ev "$OKEV" 'd.get("rootMountPoint") in (None, "/")')" = True ] \
   && [ "$(ev "$OKEV" 'd.get("target_used")')" = /target ]; then
  LEAK="no"
  if grep -rqF -- "$PW" "$OUT" 2>/dev/null; then LEAK="YES"; fi
  pass P4 "users view filled gs keys: $KEYS; password piped to child stdin, matched fixture; rootMountPoint is Calamares's default / (no mount ran, never used); target fixed /target; password text found under rig out dir: $LEAK; values: $(ev "$OKEV" 'd.get("gs_values")')"
else
  fail P4 "events: $(cat "$OKEV" 2>/dev/null | tr '\n' ' ')"
fi

# P4b
ADVEV="$OUT/events-advanced.json"
if [ "$(ev "$ADVEV" 'd.get("rootMountPoint_set")')" = True ]; then
  pass P4b "mount module set rootMountPoint=$(ev "$ADVEV" 'd.get("rootMountPoint")') (a mkdtemp calamares-root-* dir); partition module not run headless (needs a real device); partitions seeded in gs"
else
  fail P4b "advanced events: $(cat "$ADVEV" 2>/dev/null | tr '\n' ' ')"
fi

# P5
if [ "$STD_OK" = 1 ] && [ "$ADV_OK" = 1 ]; then
  pass P5 "driven with: calamares -d -c CFG under labwc headless + AT-SPI press/fill (atspi.py); no human"
else
  fail P5 "drive standard=$STD_OK advanced=$ADV_OK failing=$FAIL_OK"
fi

# P6 (recorded either way)
if python3 - "$OUT" <<'PY'
import glob, json, sys
names = set()
def walk(n):
    if n["name"] and n["role"] in ("push button", "button", "check box", "text", "password text", "entry", "label"):
        names.add((n["role"], n["name"]))
    for c in n.get("children", []):
        walk(c)
ok = False
for f in glob.glob(sys.argv[1] + "/page-standard-*.json"):
    try:
        walk(json.load(open(f)))
    except Exception:
        pass
btn = [n for r, n in names if r in ("push button", "button")]
print("P6 named widgets:", sorted(x for x in names if x[0] != "label")[:30])
sys.exit(0 if any("Next" in b or "Install" in b for b in btn) else 1)
PY
then note P6 "Qt exposes accessible names (see the printed list, page-*.json)"; else note P6 "no accessible names found for push buttons"; fi

echo "== summary"
printf '%s\n' "${RESULT_LINES[@]}" >"$OUT/results.txt"
[ "$FAILS" -eq 0 ]

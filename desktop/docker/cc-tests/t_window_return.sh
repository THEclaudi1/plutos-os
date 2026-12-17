#!/usr/bin/env bash
# Window placement memory (Task 38, patch P4): a window whose output is
# unplugged goes to the other output; when the output is plugged back in the
# window returns to the place it had on it. Windows are `ccwin.py`; every
# expected coordinate is read from `wlr-randr --json` and the
# `probe toplevels` geometry (R26): the unplug layouts are not assumed.
#   window_returns_to_a_replugged_monitor
#   window_returns_to_a_monitor_replugged_at_a_new_position
#   snapped_window_returns_to_a_monitor_replugged_at_a_new_position
#   maximized_window_returns_to_a_monitor_replugged_at_a_new_position
#   window_returns_inside_a_monitor_that_comes_back_smaller
#   removing_the_first_output_returns_windows_when_it_is_replugged
#   window_the_user_moved_stays
#   replug_with_no_remembered_windows_changes_nothing
# shellcheck disable=SC2016,SC2034,SC2154
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

TMP="$(mktemp -d /tmp/cc-winret.XXXXXX)"
trap 'rc=$?; [ "$rc" -eq 0 ] || { echo "--- probe stderr"; cat "$TMP/probe.err" >&2; echo "--- probe stdout"; tail -n 30 "$TMP/probe.out" >&2; echo "--- labwc log"; tail -n 40 "$RIG_OUT/labwc.log" >&2; }; rig_down; rm -rf "$TMP"' EXIT

: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"
ON2=org.pikkoos.CcWinTwo   # maps on HEADLESS-2, 60 px in from its left edge
ON1=org.pikkoos.CcWinOne   # maps on HEADLESS-1, 60 px in from its left edge
BIG=org.pikkoos.CcWinBig   # maps near the bottom right of a 2560x1440 HEADLESS-2

cargo build --quiet --manifest-path core/Cargo.toml -p pikko-wl-protocols --example probe
PROBE="$PWD/core/target/debug/examples/probe"

# HEADLESS-2 sits at x=1440 when the rig starts (rig_output_place).
mkdir -p "$TMP/cfg"
cat >"$TMP/cfg/rc.xml" <<XML
<?xml version="1.0"?>
<labwc_config>
  <windowRules>
    <windowRule identifier="$ON2"><action name="MoveTo" x="1500" y="100"/></windowRule>
    <windowRule identifier="$ON1"><action name="MoveTo" x="60" y="100"/></windowRule>
    <windowRule identifier="$BIG"><action name="MoveTo" x="3440" y="1000"/></windowRule>
  </windowRules>
  <keyboard>
    <keybind key="W-c"><action name="Close"/></keybind>
    <keybind key="W-m"><action name="ToggleMaximize"/></keybind>
  </keyboard>
</labwc_config>
XML

out_x() { wlr-randr --json | jq -r --arg n "$1" '[.[] | select(.enabled and .name == $n) | .position.x] | first // empty'; }
# "x y w h" of an output: its place in the layout and its current mode.
out_box() { wlr-randr --json | jq -r --arg n "$1" '[.[] | select(.enabled and .name == $n) | "\(.position.x) \(.position.y) \(.modes[] | select(.current) | "\(.width) \(.height)")"] | first // empty'; }
last_win() { jq -c --arg a "$1" 'select(.app_id == $a and (.closed | not))' "$TMP/probe.out" 2>/dev/null | tail -n 1; }
field() { last_win "$1" | jq -r ".$2"; }
geo() { echo "$(field "$1" x) $(field "$1" y) $(field "$1" width) $(field "$1" height) $(field "$1" output)"; }

# A fresh two-output rig with the probe running; the window $1 up and focused.
# With MODE, HEADLESS-2 gets that mode before the window maps.
fresh() { # APP [MODE]
  local app="$1"
  rig_down
  rig_up --trusted --outputs 2 --labwc-config "$TMP/cfg" || return 1
  rig_assert_eq "$(rig_output_names | sort | tr '\n' ' ')" "HEADLESS-1 HEADLESS-2 " "two outputs"
  if [ -n "${2:-}" ]; then
    local want="${2/x/ }"
    wlr-randr --output HEADLESS-2 --custom-mode "$2"
    rig_wait '[ "$(out_box HEADLESS-2 | cut -d" " -f3-4)" = "$want" ]' 10 || { echo "HEADLESS-2 did not take mode $2" >&2; return 1; }
  fi
  : >"$TMP/probe.out"; : >"$TMP/probe.err"
  rig_spawn "$PROBE" toplevels >"$TMP/probe.out" 2>"$TMP/probe.err"
  rig_spawn python3 desktop/docker/rig/ccwin.py --app-id "$app" --title Win --colour 3366CC --size 400x300 >"$TMP/win.out"
  rig_wait 'grep -q "^ready pid=" "$TMP/win.out"' 20 || { cat "$TMP/win.out" >&2; echo "$app did not start" >&2; return 1; }
  rig_wait '[ -n "$(last_win "$app")" ] && [ "$(( $(field "$app" state) & 1 ))" -eq 1 ]' 20 || { echo "$app never showed up" >&2; return 1; }
  sleep 1
}
fail() { echo "$*" >&2; cat "$TMP/probe.out" >&2; exit 1; }
alive() { kill -0 "$RIG_LABWC_PID" 2>/dev/null; }

# The window's place relative to HEADLESS-N, as "dx y w h" (dx = x - the output's x).
rel() { # APP OUTPUT
  echo "$(( $(field "$1" x) - $(out_x "$2") )) $(field "$1" y) $(field "$1" width) $(field "$1" height)"
}

# WINRET_CASES="name ..." runs only those cases (all by default).
want() { [ -z "${WINRET_CASES:-}" ] || [[ " $WINRET_CASES " == *" $1 "* ]]; }

# The case labwc's own layout memory gets wrong: it remembers the window in
# layout coordinates, so when the monitor comes back somewhere else in the
# layout the window stays at the old coordinates, now on another output.
# replug_elsewhere: while HEADLESS-2 is unplugged, HEADLESS-1 moves to x=1440
# (where HEADLESS-2 was); HEADLESS-2 is then plugged in without
# rig_output_place, so labwc puts it at the right of the layout (and at the
# virtual output's own 1920x1080), not at its old x. With 1440x900, its mode
# is then set back (keeping the new x), so a snapped or maximized window's
# place relative to it can be compared with the one before.
replug_elsewhere() { # APP [1440x900]
  local app="$1"
  OLD_X2="$(out_x HEADLESS-2)"
  rig_output_remove HEADLESS-2
  rig_wait '[ "$(field "$app" output)" = HEADLESS-1 ]' 10 || fail "the window did not move to HEADLESS-1 after the unplug: $(geo "$app")"
  wlr-randr --output HEADLESS-1 --pos "$OLD_X2,0"
  rig_wait '[ "$(out_x HEADLESS-1)" = "$OLD_X2" ]' 10 || fail "HEADLESS-1 did not move to x=$OLD_X2"
  sleep 1
  echo "HEADLESS-1 moved to x=$(out_x HEADLESS-1); the window: $(geo "$app")"
  rig_key super+alt+F2
  rig_wait 'rig_output_names | grep -qx HEADLESS-2' 10 || fail "HEADLESS-2 would not plug back in"
  rig_wait '[ -n "$(out_x HEADLESS-2)" ]' 10 || fail "HEADLESS-2 has no position"
  NEW_X2="$(out_x HEADLESS-2)"
  echo "HEADLESS-2 is back at x=$NEW_X2 (it was at x=$OLD_X2)"
  [ "$NEW_X2" != "$OLD_X2" ] || fail "HEADLESS-2 came back at its old x=$OLD_X2, so this case proves nothing"
  if [ -n "${2:-}" ]; then
    local want="$NEW_X2 0 ${2/x/ }"
    wlr-randr --output HEADLESS-2 --custom-mode "$2" --pos "$NEW_X2,0"
    rig_wait '[ "$(out_box HEADLESS-2)" = "$want" ]' 10 || fail "HEADLESS-2 did not take mode $2: $(out_box HEADLESS-2)"
  fi
}

# Waits up to 2 s for the window to be on HEADLESS-2 at "$BEFORE" relative to it.
expect_back_on_2() { # APP CASE
  local app="$1"
  rig_wait '[ "$(field "$app" output)" = HEADLESS-2 ] && [ "$(rel "$app" HEADLESS-2)" = "$BEFORE" ]' 2 \
    || fail "$2: want '$BEFORE' on HEADLESS-2 (x=$NEW_X2), got '$(rel "$app" HEADLESS-2)' on $(field "$app" output): $(geo "$app")"
  echo "ok: $2: $(geo "$app")"
}

inside() { # APP: the window's client area lies inside HEADLESS-2
  local x y w h
  read -r x y w h _ <<<"$(geo "$1")"
  [ "$(field "$1" output)" = HEADLESS-2 ] && [ "$x" -ge "$BX" ] && [ "$y" -ge "$BY" ] \
    && [ $((x + w)) -le $((BX + BW)) ] && [ $((y + h)) -le $((BY + BH)) ]
}

# ---- window_returns_to_a_replugged_monitor
if want window_returns_to_a_replugged_monitor; then
  fresh "$ON2"
  rig_assert_eq "$(field "$ON2" output)" HEADLESS-2 "the window rule put it on HEADLESS-2"
  BEFORE="$(rel "$ON2" HEADLESS-2)"
  echo "on HEADLESS-2 (relative to it): $BEFORE; HEADLESS-2 is at x=$(out_x HEADLESS-2)"
  rig_output_remove HEADLESS-2
  rig_wait '[ "$(field "$ON2" output)" = HEADLESS-1 ]' 10 || fail "the window did not move to HEADLESS-1 after the unplug: $(geo "$ON2")"
  echo "after the unplug: $(geo "$ON2")"
  rig_output_add HEADLESS-2
  X2="$(out_x HEADLESS-2)"
  echo "HEADLESS-2 is back at x=$X2"
  rig_wait '[ "$(field "$ON2" output)" = HEADLESS-2 ] && [ "$(rel "$ON2" HEADLESS-2)" = "$BEFORE" ]' 2 \
    || fail "window_returns_to_a_replugged_monitor: want '$BEFORE' on HEADLESS-2, got '$(rel "$ON2" HEADLESS-2)' on $(field "$ON2" output): $(geo "$ON2")"
  echo "ok: window_returns_to_a_replugged_monitor: $(geo "$ON2")"
fi

# ---- window_returns_to_a_monitor_replugged_at_a_new_position
if want window_returns_to_a_monitor_replugged_at_a_new_position; then
  fresh "$ON2"
  rig_assert_eq "$(field "$ON2" output)" HEADLESS-2 "the window rule put it on HEADLESS-2"
  BEFORE="$(rel "$ON2" HEADLESS-2)"
  echo "on HEADLESS-2 (relative to it): $BEFORE; HEADLESS-2 is at x=$(out_x HEADLESS-2)"
  replug_elsewhere "$ON2"
  expect_back_on_2 "$ON2" window_returns_to_a_monitor_replugged_at_a_new_position
fi

# ---- snapped_window_returns_to_a_monitor_replugged_at_a_new_position
# Snapped by pikko_shell_control (left half): it comes back snapped, to the
# left half of HEADLESS-2.
if want snapped_window_returns_to_a_monitor_replugged_at_a_new_position; then
  fresh "$ON2"
  rig_assert_eq "$("$PROBE" shell-action "$ON2" 1 2>>"$TMP/probe.err")" ok "action 1 is accepted"
  rig_wait '[ "$(field "$ON2" width)" != 400 ]' 8 || fail "action 1 did not snap the window: $(geo "$ON2")"
  sleep 1
  rig_assert_eq "$(field "$ON2" output)" HEADLESS-2 "the snapped window is on HEADLESS-2"
  BEFORE="$(rel "$ON2" HEADLESS-2)"
  echo "snapped on HEADLESS-2 (relative to it): $BEFORE"
  replug_elsewhere "$ON2" 1440x900
  expect_back_on_2 "$ON2" snapped_window_returns_to_a_monitor_replugged_at_a_new_position
fi

# ---- maximized_window_returns_to_a_monitor_replugged_at_a_new_position
if want maximized_window_returns_to_a_monitor_replugged_at_a_new_position; then
  fresh "$ON2"
  rig_key super+m
  rig_wait '[ "$(field "$ON2" width)" != 400 ]' 8 || fail "super+m did not maximize the window: $(geo "$ON2")"
  sleep 1
  rig_assert_eq "$(field "$ON2" output)" HEADLESS-2 "the maximized window is on HEADLESS-2"
  BEFORE="$(rel "$ON2" HEADLESS-2)"
  echo "maximized on HEADLESS-2 (relative to it): $BEFORE"
  replug_elsewhere "$ON2" 1440x900
  expect_back_on_2 "$ON2" maximized_window_returns_to_a_monitor_replugged_at_a_new_position
fi

# ---- window_returns_inside_a_monitor_that_comes_back_smaller
# The window sits near the bottom right of a 2560x1440 HEADLESS-2. That
# output comes back as the virtual output's 1920x1080, where the remembered
# place would be off it: the window comes back to HEADLESS-2, kept inside it.
if want window_returns_inside_a_monitor_that_comes_back_smaller; then
  fresh "$BIG" 2560x1440
  rig_assert_eq "$(field "$BIG" output)" HEADLESS-2 "the window rule put it on the big HEADLESS-2"
  echo "on the big HEADLESS-2: $(geo "$BIG"); HEADLESS-2 is $(out_box HEADLESS-2)"
  rig_output_remove HEADLESS-2
  rig_wait '[ "$(field "$BIG" output)" = HEADLESS-1 ]' 10 || fail "the window did not move to HEADLESS-1 after the unplug: $(geo "$BIG")"
  rig_key super+alt+F2
  rig_wait 'rig_output_names | grep -qx HEADLESS-2' 10 || fail "HEADLESS-2 would not plug back in"
  rig_wait '[ -n "$(out_box HEADLESS-2)" ]' 10 || fail "HEADLESS-2 has no position"
  read -r BX BY BW BH <<<"$(out_box HEADLESS-2)"
  echo "HEADLESS-2 is back as $BX $BY ${BW}x$BH"
  [ "$BW" -lt 2560 ] || fail "HEADLESS-2 came back at ${BW}x$BH, not smaller, so this case proves nothing"
  rig_wait 'inside "$BIG"' 2 || fail "window_returns_inside_a_monitor_that_comes_back_smaller: want it inside HEADLESS-2 ($BX $BY ${BW}x$BH), got $(geo "$BIG")"
  echo "ok: window_returns_inside_a_monitor_that_comes_back_smaller: $(geo "$BIG")"
fi

# ---- window_the_user_moved_stays (HEADLESS-2 has never crashed on unplug)
if want window_the_user_moved_stays; then
  fresh "$ON2"
  rig_output_remove HEADLESS-2
  rig_wait '[ "$(field "$ON2" output)" = HEADLESS-1 ]' 10 || fail "the window did not move to HEADLESS-1 after the unplug: $(geo "$ON2")"
  PLACED="$(geo "$ON2")"
  # The user's own move, with no other output left: action 7 has nowhere to go
  # (it does nothing, and is not an error), then the left third (action 3) is the
  # move. Not centring: the unplug already leaves the window centred on
  # HEADLESS-1, so centring would not move it. The third keeps it floating, the
  # kind of window the placement memory would otherwise bring back.
  rig_assert_eq "$("$PROBE" shell-action "$ON2" 7 2>>"$TMP/probe.err")" ok "action 7 with one output is accepted"
  rig_assert_eq "$("$PROBE" shell-action "$ON2" 3 2>>"$TMP/probe.err")" ok "action 3 is accepted"
  rig_wait '[ "$(geo "$ON2")" != "$PLACED" ]' 8 || fail "the left third did not move the window from $PLACED"
  sleep 1
  MOVED="$(geo "$ON2")"
  echo "the user's own move: $PLACED -> $MOVED"
  rig_output_add HEADLESS-2
  sleep 3
  rig_assert_eq "$(geo "$ON2")" "$MOVED" "window_the_user_moved_stays (not pulled back to HEADLESS-2)"
  echo "ok: window_the_user_moved_stays: $(geo "$ON2")"
fi

# ---- replug_with_no_remembered_windows_changes_nothing
if want replug_with_no_remembered_windows_changes_nothing; then
  fresh "$ON1"
  SAME="$(geo "$ON1")"
  rig_assert_eq "$(field "$ON1" output)" HEADLESS-1 "the window rule put it on HEADLESS-1"
  rig_output_remove HEADLESS-2
  sleep 1
  rig_output_add HEADLESS-2
  sleep 3
  rig_assert_eq "$(geo "$ON1")" "$SAME" "replug_with_no_remembered_windows_changes_nothing"
  echo "ok: replug_with_no_remembered_windows_changes_nothing: $(geo "$ON1")"
fi

# ---- removing_the_first_output_returns_windows_when_it_is_replugged
# labwc 0.9.3 segfaults on a good share of `rig_output_remove HEADLESS-1` runs
# (see t_capture.sh), so each try is a fresh rig and only a survivor counts.
if want removing_the_first_output_returns_windows_when_it_is_replugged; then
  unplug_first() {
    fresh "$ON1" || return 1
    rig_assert_eq "$(field "$ON1" output)" HEADLESS-1 "the window rule put it on HEADLESS-1"
    BEFORE1="$(rel "$ON1" HEADLESS-1)"
    [ "$(out_x HEADLESS-2)" = 1440 ] || return 1
    rig_output_remove HEADLESS-1 || return 1
    sleep 1
    alive || return 1
    [ "$(wlr-randr --json | jq -r 'length')" = 1 ] || return 1
    rig_wait '[ "$(field "$ON1" output)" = HEADLESS-2 ]' 10
  }
  for try in 1 2 3 4 5 6; do
    unplug_first && break
    echo "the compositor did not survive unplugging HEADLESS-1, or the window did not follow (try $try of 6)" >&2
    [ "$try" -lt 6 ] || fail "labwc kept failing when HEADLESS-1 was unplugged"
  done
  echo "HEADLESS-2 stayed at x=$(out_x HEADLESS-2) and the window is on it: $(geo "$ON1")"
  rig_output_add HEADLESS-1 || fail "HEADLESS-1 would not plug back in"
  echo "HEADLESS-1 is back at x=$(out_x HEADLESS-1)"
  rig_wait '[ "$(field "$ON1" output)" = HEADLESS-1 ] && [ "$(rel "$ON1" HEADLESS-1)" = "$BEFORE1" ]' 2 \
    || fail "removing_the_first_output_returns_windows_when_it_is_replugged: want '$BEFORE1' on HEADLESS-1, got '$(rel "$ON1" HEADLESS-1)' on $(field "$ON1" output): $(geo "$ON1")"
  echo "ok: removing_the_first_output_returns_windows_when_it_is_replugged: $(geo "$ON1")"
fi

echo "window_return OK"

#!/usr/bin/env bash
# pikko-labwc window animations (patch 0011): a window that maps, closes
# (also when its client just dies) or is minimised plays an animation that the
# output's frame handler steps and then ends, and hundreds of windows mapped and
# closed in a row neither crash the compositor nor grow its memory or files.
# The test hook's `anim` counters say what happened:
# started, finished, frames (drawn frames of an animation), active.
#   opening_a_window_animates_then_settles
#   a_client_that_dies_still_closes_with_an_animation
#   minimising_a_window_animates
#   three_hundred_open_close_cycles_leave_memory_and_files_flat
# shellcheck disable=SC2016,SC2034,SC2154
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh
# shellcheck source=anim_lib.sh
. desktop/docker/cc-tests/anim_lib.sh

TMP="$(mktemp -d /tmp/cc-anim.XXXXXX)"
trap 'rc=$?; [ "$rc" -eq 0 ] || { echo "--- labwc log"; tail -n 40 "$RIG_OUT/labwc.log" >&2; echo "--- anim"; anim_hook >&2 || true; }; rig_down; rm -rf "$TMP"' EXIT

: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"
APP=org.pikkoos.CcAnim
LOOPS="${ANIM_LOOPS:-300}"
WARM=60

export PIKKO_LABWC_TEST_SOCK="$TMP/hook.sock"
mkdir -p "$TMP/cfg"
cat >"$TMP/cfg/rc.xml" <<XML
<?xml version="1.0"?>
<labwc_config>
  <theme>
    <animations>yes</animations>
  </theme>
  <windowRules>
    <windowRule identifier="$APP">
      <action name="MoveTo" x="100" y="120"/>
    </windowRule>
  </windowRules>
  <keyboard>
    <keybind key="W-i"><action name="Iconify"/></keybind>
  </keyboard>
</labwc_config>
XML
rig_up --trusted --labwc-config "$TMP/cfg"
rig_wait '[ -S "$PIKKO_LABWC_TEST_SOCK" ]' 10 || { echo "no test socket" >&2; exit 1; }
alive() { kill -0 "$RIG_LABWC_PID" 2>/dev/null; }

rig_assert_eq "$(anim_get enabled)" true "the setting is on"
rig_assert_eq "$(anim_get started)" 0 "nothing has animated yet"

# ---- opening_a_window_animates_then_settles
rig_spawn python3 desktop/docker/rig/ccwin.py --app-id "$APP" --title Win --colour 3366CC --size 400x300 >"$TMP/win.out"
WIN_PID=$RIG_LAST_PID
rig_wait 'grep -q "^ready pid=" "$TMP/win.out"' 20 || { cat "$TMP/win.out" >&2; echo "the window did not map" >&2; exit 1; }
rig_wait 'anim_settled' 5 || { echo "the open animation never ended" >&2; exit 1; }
[ "$(anim_get started)" -ge 1 ] || { echo "mapping a window started no animation" >&2; exit 1; }
rig_assert_eq "$(anim_get finished)" "$(anim_get started)" "every animation that started ended"
[ "$(anim_get frames)" -ge 3 ] || { echo "the open animation drew $(anim_get frames) frames, want 3 or more" >&2; exit 1; }
# The window is shown once it ends: a capture finds its colour inside it.
rig_shot anim_open
rig_assert_eq "$(rig_pixel anim_open 300 300 | tr a-f A-F)" "#3366CC" "the window is fully drawn after the animation"

# ---- a_client_that_dies_still_closes_with_an_animation
S0="$(anim_get started)"
kill "$WIN_PID"
rig_wait '[ "$(anim_get started)" -gt "$S0" ]' 10 || { echo "closing a window started no animation" >&2; exit 1; }
rig_wait 'anim_settled' 5 || { echo "the close animation never ended" >&2; exit 1; }
rig_assert_eq "$(anim_get finished)" "$(anim_get started)" "every animation that started ended (close)"
alive || { echo "labwc died closing a window" >&2; exit 1; }

# ---- minimising_a_window_animates
rig_spawn python3 desktop/docker/rig/ccwin.py --app-id "$APP" --title Win --colour 3366CC --size 400x300 >"$TMP/win2.out"
rig_wait 'grep -q "^ready pid=" "$TMP/win2.out"' 20 || { echo "the second window did not map" >&2; exit 1; }
rig_wait 'anim_settled' 5
S0="$(anim_get started)"
rig_key super+i
rig_wait '[ "$(anim_get started)" -gt "$S0" ]' 10 || { echo "minimising a window started no animation" >&2; exit 1; }
rig_wait 'anim_settled' 5 || { echo "the minimise animation never ended" >&2; exit 1; }
alive || { echo "labwc died minimising a window" >&2; exit 1; }
kill "$RIG_LAST_PID" 2>/dev/null || true
rig_wait 'anim_settled' 5

# ---- three_hundred_open_close_cycles_leave_memory_and_files_flat
# A warm-up first (allocator pools, textures, caches settle), then the loop.
python3 desktop/docker/rig/winloop.py --count "$WARM" >"$TMP/warm.out" 2>&1 || { cat "$TMP/warm.out" >&2; echo "the warm-up loop failed" >&2; exit 1; }
grep -q "^done $WARM$" "$TMP/warm.out" || { cat "$TMP/warm.out" >&2; echo "the warm-up loop did not finish" >&2; exit 1; }
alive || { echo "labwc died in the warm-up" >&2; exit 1; }
rig_wait 'anim_settled' 10
sleep 1
RSS0="$(labwc_rss_kb)"
FDS0="$(labwc_fds)"
S0="$(anim_get started)"
python3 desktop/docker/rig/winloop.py --count "$LOOPS" >"$TMP/loop.out" 2>&1 || { cat "$TMP/loop.out" >&2; echo "the loop failed" >&2; exit 1; }
grep -q "^done $LOOPS$" "$TMP/loop.out" || { cat "$TMP/loop.out" >&2; echo "the loop did not finish" >&2; exit 1; }
alive || { echo "labwc died in the loop" >&2; exit 1; }
rig_wait 'anim_settled' 10 || { echo "an animation is still running after the loop" >&2; exit 1; }
sleep 1
RSS1="$(labwc_rss_kb)"
FDS1="$(labwc_fds)"
S1="$(anim_get started)"
echo "loop: $LOOPS windows, $((S1 - S0)) animations, labwc RSS ${RSS0} -> ${RSS1} kB, files ${FDS0} -> ${FDS1}"
[ $((S1 - S0)) -ge "$LOOPS" ] || { echo "only $((S1 - S0)) animations for $LOOPS windows" >&2; exit 1; }
rig_assert_eq "$(anim_get finished)" "$(anim_get started)" "every animation that started ended (loop)"
[ "$((RSS1 - RSS0))" -le 4096 ] || { echo "labwc grew by $((RSS1 - RSS0)) kB over $LOOPS windows (limit 4096)" >&2; exit 1; }
[ "$FDS1" -le "$((FDS0 + 2))" ] || { echo "labwc's open files went from $FDS0 to $FDS1" >&2; exit 1; }
if grep -q -E 'ERROR|assert|Assertion' "$RIG_OUT/labwc.log"; then
  echo "labwc logged errors:" >&2
  grep -E 'ERROR|assert|Assertion' "$RIG_OUT/labwc.log" | head -n 10 >&2
  exit 1
fi

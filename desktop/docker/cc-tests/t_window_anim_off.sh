#!/usr/bin/env bash
# pikko-labwc window animations (patch 0011): with
# <theme><animations>no</animations></theme> (what Reduce motion writes) no
# window animation starts or draws a frame, windows still map and close, and a
# reconfigure that turns the setting on starts them.
#   setting_off_means_no_animation
#   windows_still_map_and_close_with_it_off
#   turning_it_on_with_a_reconfigure_animates
# shellcheck disable=SC2016,SC2034,SC2154
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh
# shellcheck source=anim_lib.sh
. desktop/docker/cc-tests/anim_lib.sh

TMP="$(mktemp -d /tmp/cc-animoff.XXXXXX)"
trap 'rc=$?; [ "$rc" -eq 0 ] || { echo "--- labwc log"; tail -n 40 "$RIG_OUT/labwc.log" >&2; echo "--- anim"; anim_hook >&2 || true; echo "--- loop2"; cat "$TMP/loop2.out" >&2 || true; }; rig_down; rm -rf "$TMP"' EXIT

: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"
APP=org.pikkoos.CcAnimOff

export PIKKO_LABWC_TEST_SOCK="$TMP/hook.sock"
mkdir -p "$TMP/cfg"
write_rc() { # yes|no
  cat >"$TMP/cfg/rc.xml" <<XML
<?xml version="1.0"?>
<labwc_config>
  <theme>
    <animations>$1</animations>
  </theme>
</labwc_config>
XML
}
write_rc no
rig_up --trusted --labwc-config "$TMP/cfg"
rig_wait '[ -S "$PIKKO_LABWC_TEST_SOCK" ]' 10 || { echo "no test socket" >&2; exit 1; }
alive() { kill -0 "$RIG_LABWC_PID" 2>/dev/null; }

# ---- setting_off_means_no_animation
rig_assert_eq "$(anim_get enabled)" false "the setting reads as off"

# ---- windows_still_map_and_close_with_it_off
rig_spawn python3 desktop/docker/rig/ccwin.py --app-id "$APP" --title Win --colour 3366CC --size 400x300 >"$TMP/win.out"
WIN_PID=$RIG_LAST_PID
rig_wait 'grep -q "^ready pid=" "$TMP/win.out"' 20 || { cat "$TMP/win.out" >&2; echo "the window did not map" >&2; exit 1; }
sleep 1
kill "$WIN_PID"
python3 desktop/docker/rig/winloop.py --count 30 >"$TMP/loop.out" 2>&1 || { cat "$TMP/loop.out" >&2; echo "the loop failed" >&2; exit 1; }
grep -q '^done 30$' "$TMP/loop.out" || { cat "$TMP/loop.out" >&2; echo "the loop did not finish" >&2; exit 1; }
alive || { echo "labwc died" >&2; exit 1; }
rig_assert_eq "$(anim_get started)" 0 "no animation started with the setting off"
rig_assert_eq "$(anim_get frames)" 0 "no animation frame was drawn with the setting off"
rig_assert_eq "$(anim_get active)" 0 "nothing is running"

# ---- turning_it_on_with_a_reconfigure_animates
# rig_up copied the config into the rig's own folder; that is the one labwc reads.
sed -i 's|<animations>no</animations>|<animations>yes</animations>|' "$RIG_RUNTIME/labwc/rc.xml"
grep -q '<animations>yes</animations>' "$RIG_RUNTIME/labwc/rc.xml" || { echo "could not edit the rig's rc.xml" >&2; exit 1; }
kill -HUP "$RIG_LABWC_PID"
rig_wait '[ "$(anim_get enabled)" = true ]' 10 || { echo "labwc did not reload the setting" >&2; exit 1; }
# A window that stays up (winloop's can close before the compositor maps it, so
# how many of them animate is not fixed).
D0="$(anim_get declined)"
rig_spawn python3 desktop/docker/rig/ccwin.py --app-id "$APP" --title Win --colour 3366CC --size 400x300 >"$TMP/win3.out"
rig_wait 'grep -q "^ready pid=" "$TMP/win3.out"' 20 || { echo "the window did not map" >&2; exit 1; }
rig_wait '[ "$(anim_get active)" = 0 ]' 10
[ "$(anim_get started)" -ge 1 ] || { echo "turning the setting on started no animations" >&2; exit 1; }
rig_assert_eq "$(anim_get declined)" "$D0" "no window is declined with the setting on"
alive || { echo "labwc died" >&2; exit 1; }

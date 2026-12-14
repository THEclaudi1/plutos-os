#!/usr/bin/env bash
# The trusted socket wired into the session (Task 9, Cross-plan request 1).
# pikko-session (test hooks, no systemd) starts the pikko-labwc build with
# PIKKO_WL_DIR=$XDG_RUNTIME_DIR/pikko-wl; pikko-session-start writes trusted.env.
#   pikko-wl is drwx------; trusted.env holds an absolute path inside it;
#   no wayland-0 in XDG_RUNTIME_DIR; exactly one wayland-<N>, N >= 1, the apps
#   socket, which is not trusted.env's display and hides the private globals;
#   SP1's t_seccontext passes under RIG_TRUSTED=1.
# shellcheck disable=SC2016,SC2034
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"

cargo build -q --manifest-path desktop/Cargo.toml -p pikko-session --features test-hooks
BIN="$PWD/desktop/target/debug"

set -a
# shellcheck source=/dev/null # plain VAR=value lines
. desktop/docker/rig/rig.env
set +a
unset WAYLAND_DISPLAY DISPLAY XDG_CURRENT_DESKTOP
mkdir -p "$RIG_OUT"
RT="$(mktemp -d /tmp/pikko-wiring.XXXXXX)"
chmod 700 "$RT"
export XDG_RUNTIME_DIR="$RT" XDG_SESSION_ID=7 XDG_CONFIG_HOME="$RT/config"
export PIKKO_SESSION_LABWC="$RIG_LABWC"
export PIKKO_SESSION_LABWC_CONFIG="$PWD/desktop/session/data/labwc"
export PIKKO_SESSION_START="$BIN/pikko-session-start"
export PIKKO_SESSION_NO_SYSTEMD=1
export GSETTINGS_BACKEND=keyfile
TRUSTED="$RT/pikko/trusted.env"
CALLS="$RT/pikko/systemd.calls" # read by the rig_wait command below

SPID=""
cleanup() {
  rc=$?
  [ "$rc" -eq 0 ] || { echo "--- pikko-session log" >&2; cat "$RIG_OUT/pikko-session.log" >&2 2>/dev/null; }
  if [ -n "$SPID" ]; then
    kill "$SPID" 2>/dev/null || true
    wait "$SPID" 2>/dev/null || true
  fi
  rm -rf "$RT"
}
trap cleanup EXIT

"$BIN/pikko-session" >"$RIG_OUT/pikko-session.log" 2>&1 &
SPID=$!
rig_wait '[ -f "$TRUSTED" ] && grep -q "^start_target" "$CALLS"' 20 \
  || rig_assert_eq "not started" "started" "pikko-session brings up labwc and pikko-session-start"

rig_assert_eq "$(stat -c %A "$RT/pikko-wl")" "drwx------" "pikko-wl is drwx------"
real="$(sed -n 's/^WAYLAND_DISPLAY=//p' "$TRUSTED")"
case "$real" in
  "$RT/pikko-wl/"*) ;;
  *) rig_assert_eq "$real" "an absolute path inside $RT/pikko-wl" "trusted.env's WAYLAND_DISPLAY" ;;
esac
[ -S "$real" ] || rig_assert_eq "$real" "a socket" "trusted.env names labwc's real socket"

rig_assert_eq "$(find "$RT" -maxdepth 1 -name 'wayland-0' | wc -l | tr -d ' ')" 0 "no wayland-0 in XDG_RUNTIME_DIR"
mapfile -t socks < <(find "$RT" -maxdepth 1 -type s -name 'wayland-*' -printf '%f\n')
rig_assert_eq "${#socks[@]}" 1 "exactly one wayland-<N> socket in XDG_RUNTIME_DIR"
APPS="$RT/${socks[0]}"
case "${socks[0]}" in
  wayland-[1-9]*) ;;
  *) rig_assert_eq "${socks[0]}" "wayland-<N>, N >= 1" "the apps socket's name" ;;
esac
[ "$APPS" != "$real" ] || rig_assert_eq "$APPS" "not $real" "the apps socket is not trusted.env's display"

apps_globals="$(WAYLAND_DISPLAY="$APPS" wayland-info | sed -n "s/^interface: '\([^']*\)'.*/\1/p")"
grep -qx wl_compositor <<<"$apps_globals" || rig_assert_eq "no wl_compositor" "wl_compositor" "the apps socket works"
for g in zwlr_screencopy_manager_v1 ext_image_copy_capture_manager_v1 zwlr_virtual_pointer_manager_v1 \
  zwp_virtual_keyboard_manager_v1 zwlr_foreign_toplevel_manager_v1 pikko_toplevel_info_manager_v1 \
  pikko_input_activity_manager_v1 pikko_shell_control_manager_v1 zwlr_data_control_manager_v1 \
  ext_data_control_manager_v1 zwlr_output_manager_v1 ext_session_lock_manager_v1; do
  if grep -qx "$g" <<<"$apps_globals"; then
    rig_assert_eq "apps socket lists $g" "no $g" "the apps socket exposes no private global"
  fi
done

kill -TERM "$SPID"
wait "$SPID" || true
SPID=""

# SP1's t_seccontext on the trusted layout, which resolves the real socket
# with rig_real_display.
RIG_TRUSTED=1 bash desktop/docker/session-tests/t_seccontext.sh
echo "session_wiring OK"

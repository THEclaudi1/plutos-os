#!/usr/bin/env bash
# What an ordinary app can and cannot bind (Task 9). pikko-session-start (test
# hooks, no systemd) runs on the trusted-socket labwc and makes the apps'
# restricted socket $XDG_RUNTIME_DIR/wayland-<N>.
#   apps_socket_hides_screen_capture_virtual_input_and_pikko_protocols
#   trusted_socket_offers_them
#   probe_toplevels_on_the_apps_socket_fails_in_plain_words
#   helper_capture_on_the_apps_socket_fails_in_plain_words
# shellcheck disable=SC2016,SC2034
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

TMP="$(mktemp -d /tmp/cc-ordinary.XXXXXX)"
# shellcheck disable=SC2154
trap 'rc=$?; [ "$rc" -eq 0 ] || { echo "--- labwc log" >&2; tail -n 40 "$RIG_OUT/labwc.log" >&2; echo "--- session-start log" >&2; cat "$TMP/start.log" >&2 2>/dev/null; }; rig_down; rm -rf "$TMP"' EXIT

: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"

cargo build -q --manifest-path desktop/Cargo.toml -p pikko-session --features test-hooks
cargo build --quiet --manifest-path core/Cargo.toml -p pikko-wl-protocols --example probe
cargo build --quiet --manifest-path core/Cargo.toml -p pikko-input-helper --features test-hooks --bins --examples
START="$PWD/desktop/target/debug/pikko-session-start"
PROBE="$PWD/core/target/debug/examples/probe"
DRIVE="$PWD/core/target/debug/examples/drive"
export PIKKO_INPUT_HELPER="$PWD/core/target/debug/pikko-input-helper"

rig_up --trusted
REAL="$(rig_real_display)"
TRUSTED="$XDG_RUNTIME_DIR/pikko/trusted.env"
CALLS="$XDG_RUNTIME_DIR/pikko/systemd.calls"
mkdir -p "$XDG_CONFIG_HOME/autostart"

rig_spawn env WAYLAND_DISPLAY="$REAL" XDG_CURRENT_DESKTOP=Pikko:wlroots \
  PIKKO_SESSION_NO_SYSTEMD=1 "$START" >"$TMP/start.log" 2>&1
rig_wait '[ -f "$TRUSTED" ] && grep -q "^start_target" "$CALLS"' 15 \
  || { echo "pikko-session-start did not come up" >&2; exit 1; }
NAME="$(sed -n '1s/^import_env WAYLAND_DISPLAY=\([^ ]*\) .*/\1/p' "$CALLS")"
APPS="$XDG_RUNTIME_DIR/$NAME"
[ -S "$APPS" ] || { echo "no apps socket at $APPS" >&2; exit 1; }
[ "$APPS" != "$REAL" ] || { echo "apps socket is the real one" >&2; exit 1; }

globals() { # SOCKET: interface names a client sees there, one per line
  WAYLAND_DISPLAY="$1" wayland-info | sed -n "s/^interface: '\([^']*\)'.*/\1/p" | sort -u
}
has() { grep -qx "$2" <<<"$1"; }

PRIVATE="zwlr_screencopy_manager_v1 ext_image_copy_capture_manager_v1
ext_output_image_capture_source_manager_v1 zwlr_export_dmabuf_manager_v1
zwlr_virtual_pointer_manager_v1 zwp_virtual_keyboard_manager_v1
ext_data_control_manager_v1 zwlr_data_control_manager_v1 zwlr_output_manager_v1
zwlr_gamma_control_manager_v1 zwlr_foreign_toplevel_manager_v1
ext_session_lock_manager_v1 pikko_toplevel_info_manager_v1
pikko_input_activity_manager_v1 pikko_shell_control_manager_v1"

apps_globals="$(globals "$APPS")"
for g in wl_compositor xdg_wm_base wl_seat wl_output; do
  has "$apps_globals" "$g" || rig_assert_eq "missing $g" "has $g" "the apps socket offers ordinary globals"
done
for g in $PRIVATE; do
  if has "$apps_globals" "$g"; then
    rig_assert_eq "apps socket lists $g" "no $g" "apps_socket_hides_private_globals"
  fi
done
echo "apps socket hides all $(wc -w <<<"$PRIVATE") private globals"

# The same list on the trusted socket: capture, virtual input, both pikko_* ones.
real_globals="$(globals "$REAL")"
for g in zwlr_screencopy_manager_v1 zwlr_virtual_pointer_manager_v1 zwp_virtual_keyboard_manager_v1 \
  pikko_toplevel_info_manager_v1 pikko_input_activity_manager_v1 pikko_shell_control_manager_v1; do
  has "$real_globals" "$g" || rig_assert_eq "trusted socket lacks $g" "has $g" "trusted_socket_offers_it"
done

# A client on the apps socket cannot subscribe to the window list.
rc=0
WAYLAND_DISPLAY="$APPS" timeout 20 "$PROBE" toplevels >"$TMP/probe.out" 2>"$TMP/probe.err" || rc=$?
[ "$rc" -ne 0 ] || { echo "probe toplevels worked on the apps socket" >&2; exit 1; }
grep -q 'does not offer pikko_toplevel_info_manager_v1' "$TMP/probe.err" \
  || { cat "$TMP/probe.err" >&2; echo "probe toplevels did not say the global is not available" >&2; exit 1; }
rig_assert_eq "$(wc -c <"$TMP/probe.out" | tr -d ' ')" 0 "probe toplevels printed nothing on the apps socket"

# helper_capture_on_the_apps_socket_fails_in_plain_words: the helper pointed at
# the apps socket answers in words and never returns a frame.
export XDG_SESSION_TYPE=wayland HOME="$TMP/home"
mkdir -p "$HOME"
WAYLAND_DISPLAY="$APPS" "$DRIVE" '{"op":"capture","window":null}' >"$TMP/cap.out" 2>"$TMP/cap.err" || true
echo "helper on the apps socket said: $(head -c 300 "$TMP/cap.out")"
rig_assert_eq "$(jq -r '.kind' "$TMP/cap.out")" error "capture on the apps socket is an error"
rig_assert_eq "$(jq -r '.value.error' "$TMP/cap.out")" failed "capture on the apps socket is Failed"
rig_assert_eq "$(jq -r '.value.detail' "$TMP/cap.out")" "I can't see the screen from here." "helper_capture_on_the_apps_socket_fails_in_plain_words"
if grep -q '"png"' "$TMP/cap.out"; then echo "a frame came back" >&2; exit 1; fi
echo "ordinary_client OK"

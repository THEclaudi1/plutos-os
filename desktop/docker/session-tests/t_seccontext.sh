#!/usr/bin/env bash
# Session test: the apps' restricted Wayland socket (security-context-v1).
# pikko-session-start (test hooks, no systemd) runs on the rig's labwc with
# WAYLAND_DISPLAY first as the rig exported it, then as an absolute path. The
# apps' socket is $XDG_RUNTIME_DIR/wayland-<N> (first free N >= 1, the names
# strictly confined snaps may open), and a client there must not see the
# privileged globals the real socket offers; trusted.env holds the real
# display and is removed on SIGTERM, with the socket and its lock. The real socket is never assumed to be
# $XDG_RUNTIME_DIR/wayland-0 (rig_real_display), so this passes on the
# trusted layout (RIG_TRUSTED=1, pikko-labwc) too.
# rig_wait takes its command in single quotes on purpose; it is eval'd later.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

cargo build -q --manifest-path desktop/Cargo.toml -p pikko-session --features test-hooks
BIN="$PWD/desktop/target/debug"

trap rig_down EXIT
rig_up

REAL="$(rig_real_display)"
TRUSTED="$XDG_RUNTIME_DIR/pikko/trusted.env"
CALLS="$XDG_RUNTIME_DIR/pikko/systemd.calls"
CFG="$XDG_RUNTIME_DIR/config"

# One user autostart entry that counts and one hidden one that doesn't.
mkdir -p "$CFG/autostart"
printf '[Desktop Entry]\nType=Application\nName=T\nExec=true\n' >"$CFG/autostart/pikko-test.desktop"
printf '[Desktop Entry]\nType=Application\nName=H\nExec=true\nHidden=true\n' >"$CFG/autostart/pikko-hidden.desktop"

globals() { # SOCKET: the interface names a client sees there, one per line
  WAYLAND_DISPLAY="$1" wayland-info | sed -n "s/^interface: '\([^']*\)'.*/\1/p" | sort -u
}
has() { grep -qx "$2" <<<"$1"; }

[ -S "$REAL" ] || { echo "the real socket $REAL is missing"; exit 1; }
real_globals="$(globals "$REAL")"
for g in zwlr_screencopy_manager_v1 zwlr_layer_shell_v1 wp_security_context_manager_v1; do
  has "$real_globals" "$g" || { echo "the real socket lacks $g (rig problem)"; exit 1; }
done

check_with() { # WAYLAND_DISPLAY value for pikko-session-start, expected apps socket name
  local given="$1" want="$2" pid rc apps_globals g name APPS
  rm -f "$TRUSTED" "$CALLS"
  rig_spawn env WAYLAND_DISPLAY="$given" XDG_CURRENT_DESKTOP=Pikko:wlroots \
    XDG_CONFIG_HOME="$CFG" PIKKO_SESSION_NO_SYSTEMD=1 \
    "$BIN/pikko-session-start" >"$RIG_OUT/session-start.log" 2>&1
  pid="$RIG_LAST_PID"
  if ! rig_wait '[ -f "$TRUSTED" ] && grep -q "^launch_scope" "$CALLS"' 15; then
    cat "$RIG_OUT/session-start.log"
    rig_assert_eq "not started" "started" "pikko-session-start ($given) makes the socket and trusted.env"
  fi

  name="$(sed -n '1s/^import_env WAYLAND_DISPLAY=\([^ ]*\) .*/\1/p' "$CALLS")"
  rig_assert_eq "$name" "$want" "the apps socket is the first free wayland-<N>, N >= 1, imported by name"
  APPS="$XDG_RUNTIME_DIR/$name"
  [ -S "$APPS" ] || rig_assert_eq "no socket" "socket" "$APPS exists"
  [ "$APPS" != "$REAL" ] || rig_assert_eq "$APPS" "not $REAL" "the apps socket is not the real one"
  [ -f "$APPS.lock" ] || rig_assert_eq "no lock" "lock" "the apps socket holds its lock file like libwayland"
  rig_assert_eq "$(cat "$TRUSTED")" "WAYLAND_DISPLAY=$given" "trusted.env holds the real display as given"
  rig_assert_eq "$(stat -c %a "$TRUSTED")" 600 "trusted.env is private"
  rig_assert_eq "$(stat -c %a "$XDG_RUNTIME_DIR/pikko")" 700 "the pikko folder is private"

  apps_globals="$(globals "$APPS")"
  for g in wl_compositor xdg_wm_base wl_seat; do
    has "$apps_globals" "$g" || rig_assert_eq "missing $g" "has $g" "apps socket offers ordinary globals"
  done
  for g in zwlr_screencopy_manager_v1 zwlr_layer_shell_v1 wp_security_context_manager_v1 \
    zwlr_virtual_pointer_manager_v1 zwp_virtual_keyboard_manager_v1 zwlr_data_control_manager_v1 \
    zwlr_foreign_toplevel_manager_v1 ext_session_lock_manager_v1 zwlr_output_manager_v1; do
    if has "$apps_globals" "$g"; then
      rig_assert_eq "sees $g" "no $g" "apps socket hides privileged globals"
    fi
  done
  real_globals="$(globals "$REAL")"
  if ! has "$real_globals" zwlr_screencopy_manager_v1 || ! has "$real_globals" zwlr_layer_shell_v1; then
    rig_assert_eq "lost" "kept" "the real socket still offers screencopy and layer shell"
  fi

  # systemd side (recorded): the apps socket and the session id go in
  # before the target starts; autostart honours Hidden=.
  rig_assert_eq "$(sed -n 1p "$CALLS")" \
    "import_env WAYLAND_DISPLAY=$name XDG_CURRENT_DESKTOP=Pikko:wlroots XDG_SESSION_ID=$XDG_SESSION_ID" \
    "first call imports the apps socket and the session id"
  rig_assert_eq "$(sed -n 2p "$CALLS")" "start_target pikko-session.target" "then the target starts"
  rig_assert_eq "$(grep -cx 'launch_scope pikko-test' "$CALLS")" 1 "the user autostart entry starts"
  rig_assert_eq "$(grep -c 'launch_scope pikko-hidden' "$CALLS" || true)" 0 "a Hidden entry does not"

  kill -TERM "$pid"
  rc=0
  wait "$pid" || rc=$?
  rig_assert_eq "$rc" 0 "pikko-session-start exits 0 on SIGTERM"
  rig_assert_eq "$([ -e "$TRUSTED" ] && echo present || echo gone)" gone "trusted.env is removed after SIGTERM"
  rig_assert_eq "$([ -e "$APPS" ] && echo present || echo gone)" gone "the apps socket is removed after SIGTERM"
  rig_assert_eq "$([ -e "$APPS.lock" ] && echo present || echo gone)" gone "its lock is removed after SIGTERM"
  rig_assert_eq "$(tail -n 2 "$CALLS" | head -n 1)" "stop_target pikko-session.target" "SIGTERM stops the target"
  rig_assert_eq "$(tail -n 1 "$CALLS")" "unset_env WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_ID" \
    "and unsets what it imported"
  if WAYLAND_DISPLAY="$APPS" wayland-info >/dev/null 2>&1; then
    rig_assert_eq "still accepting" "closed" "nothing listens on the apps socket after SIGTERM"
  fi
}

check_with "$WAYLAND_DISPLAY" wayland-1 # as the rig exported it: a name on stock labwc
check_with "$REAL" wayland-1             # an absolute path (what pikko-labwc gives)

# A name another server holds (its lock is taken) is skipped; a stale
# socket file whose lock is free is replaced, as libwayland does.
# The holder is one process (bash execs into sleep with the lock's fd), so
# rig_down's kill ends it: no orphaned sleep keeps run.sh's output pipe open.
rig_spawn bash -c 'exec 9>"$1" && flock 9 && exec sleep 600' lock-holder \
  "$XDG_RUNTIME_DIR/wayland-1.lock" </dev/null >/dev/null 2>&1
rig_wait '! flock -n "$XDG_RUNTIME_DIR/wayland-1.lock" true' 5 ||
  rig_assert_eq "free" "held" "the stand-in server holds wayland-1's lock"
python3 -c 'import socket, sys; socket.socket(socket.AF_UNIX).bind(sys.argv[1])' "$XDG_RUNTIME_DIR/wayland-2"
check_with "$REAL" wayland-2

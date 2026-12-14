#!/usr/bin/env bash
# Session test: pikko-session supervises labwc. With the shipped labwc
# config and the test-hooks pikko-session-start (no systemd), it prepares
# $XDG_RUNTIME_DIR/pikko-wl (0700), gives labwc the session environment,
# labwc runs pikko-session-start (apps socket, trusted.env), SIGTERM is
# forwarded, and pikko-session exits with labwc's status. labwc never
# exports its own (real) socket to systemd or D-Bus activation, dies with
# pikko-session, and after labwc pikko-session stops the target and removes
# trusted.env itself (backstop). A failed environment import ends the
# session. Uses its own runtime folder, not rig_up's labwc; RIG_LABWC
# (pikko-labwc) is honoured.
# rig_wait takes its command in single quotes on purpose; it is eval'd later.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

cargo build -q --manifest-path desktop/Cargo.toml -p pikko-session --features test-hooks
BIN="$PWD/desktop/target/debug"

set -a
# shellcheck source=/dev/null # plain VAR=value lines
. desktop/docker/rig/rig.env
set +a
unset WAYLAND_DISPLAY DISPLAY XDG_CURRENT_DESKTOP
mkdir -p "$RIG_OUT"
RT="$(mktemp -d /tmp/pikko-session-test.XXXXXX)"
chmod 700 "$RT"
export XDG_RUNTIME_DIR="$RT" XDG_SESSION_ID=7 XDG_CONFIG_HOME="$RT/config"
export PIKKO_SESSION_LABWC="${RIG_LABWC:-labwc}"
export PIKKO_SESSION_LABWC_CONFIG="$PWD/desktop/session/data/labwc"
export PIKKO_SESSION_START="$BIN/pikko-session-start"
export PIKKO_SESSION_NO_SYSTEMD=1
# GNOME settings in a private keyfile; a forced GTK theme must not reach labwc.
export GSETTINGS_BACKEND=keyfile GTK_THEME=forced-by-the-login
# GNOME's interface schema with Pikko's shipped override applied, as the
# package installs it beside the system schemas (the cursor theme).
SCHEMAS="$RT/schemas"
mkdir -p "$SCHEMAS"
cp /usr/share/glib-2.0/schemas/org.gnome.desktop.interface.gschema.xml \
  /usr/share/glib-2.0/schemas/org.gnome.desktop.enums.xml \
  "$PWD/desktop/session/data/schema-overrides/90_pikko.gschema.override" "$SCHEMAS/"
glib-compile-schemas --strict "$SCHEMAS"
export GSETTINGS_SCHEMA_DIR="$SCHEMAS${GSETTINGS_SCHEMA_DIR:+:$GSETTINGS_SCHEMA_DIR}"
TRUSTED="$RT/pikko/trusted.env"
CALLS="$RT/pikko/systemd.calls"

SPID=""
cleanup() {
  if [ -n "$SPID" ]; then
    kill "$SPID" 2>/dev/null || true
    wait "$SPID" 2>/dev/null || true
  fi
  rm -rf "$RT"
}
trap cleanup EXIT

start_session() {
  rm -f "$CALLS"
  "$BIN/pikko-session" >"$RIG_OUT/pikko-session.log" 2>&1 &
  SPID=$!
  if ! rig_wait '[ -f "$TRUSTED" ] && grep -q "^start_target" "$CALLS"' 20; then
    cat "$RIG_OUT/pikko-session.log"
    rig_assert_eq "not started" "started" "pikko-session brings up labwc and pikko-session-start"
  fi
  LABWC_PID="$(pgrep -P "$SPID" | head -n 1)"
  # labwc double-forks its startup command, so it is not labwc's child.
  START_PID="$(pgrep -n -f "^$BIN/pikko-session-start" || true)"
  APPS="$RT/$(sed -n '1s/^import_env WAYLAND_DISPLAY=\([^ ]*\) .*/\1/p' "$CALLS")"
}

gone() { # PID: true once it no longer runs
  ! kill -0 "$1" 2>/dev/null
}

ALL_NAMES="WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_ID DISPLAY XDG_SESSION_TYPE XDG_SESSION_DESKTOP XCURSOR_THEME XCURSOR_SIZE XMODIFIERS QT_IM_MODULE GTK_IM_MODULE"

stop_wait() { # wait for pikko-session; its exit status goes to RC
  RC=0
  wait "$SPID" || RC=$?
  SPID=""
}

start_session
# labwc logs "[ERROR] ... Invalid action: X" for a keybind it can't run.
if grep -q '\[ERROR\]' "$RIG_OUT/pikko-session.log"; then
  cat "$RIG_OUT/pikko-session.log"
  rig_assert_eq "errors" "none" "labwc takes the shipped rc.xml without errors"
fi
rig_assert_eq "$(stat -c %a "$RT/pikko-wl")" 700 "pikko-wl is a private folder"
labwc_env="$(tr '\0' '\n' <"/proc/$LABWC_PID/environ")"
grep -q '^GTK_THEME=' <<<"$labwc_env" && rig_assert_eq "set" "unset" "labwc's GTK_THEME (the colour scheme decides)"
# Never chosen: pikko-session-start sets the dark scheme for GTK apps.
rig_assert_eq "$(gsettings get org.gnome.desktop.interface color-scheme)" "'prefer-dark'" "the colour scheme defaults to dark"
for kv in "PIKKO_WL_DIR=$RT/pikko-wl" XDG_CURRENT_DESKTOP=Pikko:wlroots XDG_SESSION_DESKTOP=pikko \
  MOZ_ENABLE_WAYLAND=1 'QT_QPA_PLATFORM=wayland;xcb' ELECTRON_OZONE_PLATFORM_HINT=auto \
  LABWC_UPDATE_ACTIVATION_ENV=false; do
  grep -qxF "$kv" <<<"$labwc_env" || rig_assert_eq "missing" "$kv" "labwc's environment"
done

real="$(sed -n 's/^WAYLAND_DISPLAY=//p' "$TRUSTED")"
case "$real" in
  /*) real_path="$real" ;;
  *) real_path="$RT/$real" ;;
esac
[ -S "$real_path" ] || rig_assert_eq "$real_path" "a socket" "trusted.env names labwc's real socket"
[ -S "$APPS" ] || rig_assert_eq "$APPS" "a socket" "the imported WAYLAND_DISPLAY names the apps socket"
[ "$APPS" != "$real_path" ] || rig_assert_eq "$APPS" "not $real_path" "apps and real sockets differ"
if WAYLAND_DISPLAY="$APPS" wayland-info | grep -q "'zwlr_layer_shell_v1'"; then
  rig_assert_eq "layer shell" "none" "the apps socket of a real session is restricted"
fi
# labwc's Xwayland adds DISPLAY, and labwc's environment file the cursor;
# both are imported too (the harmless names only).
first="$(head -n 1 "$CALLS")"
case "$first" in
  "import_env WAYLAND_DISPLAY=${APPS##*/} XDG_CURRENT_DESKTOP=Pikko:wlroots XDG_SESSION_ID=7 "*) ;;
  *) rig_assert_eq "$first" "import_env WAYLAND_DISPLAY=${APPS##*/} XDG_CURRENT_DESKTOP=Pikko:wlroots XDG_SESSION_ID=7 …" \
    "pikko-session-start sees the session environment and imports the session id first" ;;
esac
for kv in XDG_SESSION_DESKTOP=pikko XCURSOR_THEME=Yaru XCURSOR_SIZE=24; do
  grep -q " $kv\( \|$\)" <<<"$first" || rig_assert_eq "$first" "… $kv …" "harmless session variables are imported"
done
rig_assert_eq "$(sed -n 2p "$CALLS")" "start_target pikko-session.target" "then the target starts"

# SIGHUP is forwarded (labwc reloads its config) and nothing exits.
kill -HUP "$SPID"
sleep 1
kill -0 "$SPID" 2>/dev/null || rig_assert_eq "exited" "running" "pikko-session survives SIGHUP"
kill -0 "$LABWC_PID" 2>/dev/null || rig_assert_eq "exited" "running" "labwc survives SIGHUP"

# SIGTERM is forwarded; labwc's status (0) is pikko-session's.
kill -TERM "$SPID"
stop_wait
rig_assert_eq "$RC" 0 "pikko-session exits with labwc's status after SIGTERM"
kill -0 "$LABWC_PID" 2>/dev/null && rig_assert_eq "running" "gone" "labwc stopped"
rig_wait '[ ! -e "$TRUSTED" ]' 10 || rig_assert_eq "present" "gone" "trusted.env is removed when the session ends"

# labwc killed: pikko-session reports it as 128 + 9.
start_session
kill -KILL "$LABWC_PID"
stop_wait
rig_assert_eq "$RC" 137 "pikko-session returns labwc's status when labwc is killed"
rig_wait '[ ! -e "$TRUSTED" ]' 10 || rig_assert_eq "present" "gone" "trusted.env is removed when labwc dies"

# pikko-session killed: labwc dies with it (PR_SET_PDEATHSIG), so no
# compositor is ever left without its supervisor.
start_session
kill -KILL "$SPID"
stop_wait
rig_wait 'gone "$LABWC_PID"' 10 || rig_assert_eq "running" "gone" "labwc dies with pikko-session"
rig_wait '[ ! -e "$TRUSTED" ]' 10 || rig_assert_eq "present" "gone" "trusted.env is removed then too"

# pikko-session-start killed: once labwc ends, pikko-session itself stops
# the target, unsets the session environment and removes trusted.env.
start_session
kill -KILL "$START_PID"
rig_wait 'gone "$START_PID"' 5
[ -e "$TRUSTED" ] || rig_assert_eq "gone" "stale" "trusted.env outlives a killed pikko-session-start"
kill -TERM "$SPID"
stop_wait
rig_assert_eq "$RC" 0 "pikko-session exits 0 after SIGTERM"
rig_assert_eq "$([ -e "$TRUSTED" ] && echo present || echo gone)" gone "pikko-session removes a stale trusted.env"
rig_assert_eq "$(tail -n 2 "$CALLS" | head -n 1)" "stop_target pikko-session.target" "pikko-session stops the target"
rig_assert_eq "$(tail -n 1 "$CALLS")" "unset_env $ALL_NAMES" "pikko-session unsets the session environment"

# A failed environment import (tried twice) ends the session: no target,
# no autostart, labwc told to quit, trusted.env removed.
rm -f "$CALLS"
PIKKO_SESSION_FAIL_IMPORT=1 "$BIN/pikko-session" >"$RIG_OUT/pikko-session.log" 2>&1 &
SPID=$!
rig_wait 'gone "$SPID"' 20 || { cat "$RIG_OUT/pikko-session.log"; rig_assert_eq "running" "ended" "a failed import ends the session"; }
stop_wait
rig_assert_eq "$(grep -c '^import_env' "$CALLS")" 2 "the import is tried twice"
rig_assert_eq "$(grep -c '^start_target\|^launch_scope' "$CALLS" || true)" 0 "nothing starts without the import"
rig_assert_eq "$([ -e "$TRUSTED" ] && echo present || echo gone)" gone "trusted.env is removed"
grep -q "environment import failed" "$RIG_OUT/pikko-session.log" ||
  { cat "$RIG_OUT/pikko-session.log"; rig_assert_eq "no reason" "a reason" "the log says why the session ended"; }

# A scheme the user chose is never overwritten.
gsettings set org.gnome.desktop.interface color-scheme prefer-light
start_session
kill -TERM "$SPID"
stop_wait
rig_assert_eq "$(gsettings get org.gnome.desktop.interface color-scheme)" "'prefer-light'" "a chosen colour scheme is kept"

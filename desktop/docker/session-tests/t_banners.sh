#!/usr/bin/env bash
# Session test: notification banners, the history panel and the OSD (Task 20).
# - A notify-send body with markup and <img src="http://10.0.2.2/x"> shows
#   as a banner (the `banners` surface, overlay layer, State().banners 1)
#   and loads nothing: no TCP socket appears for WebKit's network process,
#   its web process or the host (read from /proc, what `ss -tnp` shows; the
#   rig has no iproute2), and refused_loads doesn't grow.
# - Only the banners and the history panel act on notifications: the
#   banners' notify_action sends ActionInvoked(id, key) for the
#   notification's own action only; the menu bar may not. Dismissing the
#   last banner closes the banners surface.
# - `pikko-shellctl volume-up` sets the volume 5% up through wpctl (the
#   rig's stand-in) and shows the OSD surface (it appears in
#   State().surfaces, is still there 0.8 s later, and is gone within 2 s).
#   XF86AudioRaiseVolume does the same through labwc's shipped binding;
#   mute-toggle runs wpctl set-mute; brightness-up writes through logind,
#   and moves a coarse backlight (7 levels) one level each press, up and
#   down.
# - The menu bar's clock (shell_open notifications, the clock's button)
#   opens the history panel; Super+N (ToggleNotifications) closes it and
#   opens it again; its Clear all empties history; Esc closes it.
# - The main screen unplugged: the banner moves to the screen left.
# rig_wait takes its command in single quotes on purpose; it is eval'd later.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh
# shellcheck source=shell.sh
. desktop/docker/session-tests/shell.sh
trap rig_down EXIT

SCHEMA_DIR="$(mktemp -d /tmp/pikko-schemas.XXXXXX)"
glib-compile-schemas --strict --targetdir="$SCHEMA_DIR" "$PWD/desktop/session/data/schemas"
export GSETTINGS_SCHEMA_DIR="$SCHEMA_DIR"
export GSETTINGS_BACKEND=keyfile

# pikko-shell's package builds pikko-shellctl too.
shell_build
SHELLCTL="$PWD/desktop/target/debug/pikko-shellctl"

# labwc's shipped bindings run `/usr/bin/pikko-shellctl <verb>`; the rig's
# copy names the binary just built. Everything else is the shipped file.
LABWC_DIR="$(mktemp -d /tmp/pikko-labwc.XXXXXX)"
cp -R "$PWD/desktop/session/data/labwc/." "$LABWC_DIR/"
for b in 'W-n:toggle-notifications' 'XF86AudioRaiseVolume:volume-up' 'XF86AudioLowerVolume:volume-down' \
  'XF86AudioMute:mute-toggle' 'XF86MonBrightnessUp:brightness-up' 'XF86MonBrightnessDown:brightness-down'; do
  grep -q "<keybind key=\"${b%%:*}\"><action name=\"Execute\" command=\"/usr/bin/pikko-shellctl ${b#*:}\" /></keybind>" "$LABWC_DIR/rc.xml" ||
    rig_assert_eq "missing" "${b%%:*} → ${b#*:}" "the shipped binding"
done
sed -i "s#command=\"/usr/bin/pikko-shellctl #command=\"$SHELLCTL #" "$LABWC_DIR/rc.xml"
rig_up --labwc-config "$LABWC_DIR"
export XDG_CONFIG_HOME="$RIG_RUNTIME/config"
mkdir -p "$XDG_CONFIG_HOME/glib-2.0/settings"

# A fake sysfs with one raw backlight at 50%, and the sound stand-ins
# (40% at first; they log every argument list).
export PIKKO_SYSFS_ROOT="$RIG_RUNTIME/sysfs"
BL="$PIKKO_SYSFS_ROOT/class/backlight/rig_backlight"
mkdir -p "$BL"
echo raw >"$BL/type"
echo 500 >"$BL/brightness"
echo 1000 >"$BL/max_brightness"
export PIKKO_TEST_AUDIO_BIN="$PWD/desktop/docker/rig/audio"
export RIG_OUT
: >"$RIG_OUT/wpctl.calls"
rm -f "$RIG_OUT/wpctl.volume" "$RIG_OUT/wpctl.muted"

rig_mock_start_file "$PWD/desktop/docker/rig/logind_mock.py" org.freedesktop.login1
PIKKO_TEST_NO_MENUBAR=0 shell_start

N_NAME=org.freedesktop.Notifications
N_PATH=/org/freedesktop/Notifications
rig_wait "rig_bus_has session $N_NAME" 15 || rig_assert_eq "not owned" "owned" "the shell owns $N_NAME"

# Every ActionInvoked, one line each.
SIGNALS="$RIG_OUT/banner-signals.txt"
: >"$SIGNALS"
LISTENER="$RIG_RUNTIME/banner_listener.py"
cat >"$LISTENER" <<'PY'
import sys

import dbus
import dbus.mainloop.glib
from gi.repository import GLib

dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
out = open(sys.argv[1], "a", buffering=1)
bus = dbus.SessionBus()
bus.add_signal_receiver(lambda i, k: out.write(f"action {int(i)} {k}\n"),
                        "ActionInvoked", "org.freedesktop.Notifications",
                        path="/org/freedesktop/Notifications")
bus.add_signal_receiver(lambda i, r: out.write(f"closed {int(i)} {int(r)}\n"),
                        "NotificationClosed", "org.freedesktop.Notifications",
                        path="/org/freedesktop/Notifications")
out.write("ready\n")
GLib.MainLoop().run()
PY
rig_spawn python3 "$LISTENER" "$SIGNALS"
rig_wait 'grep -qx ready "$SIGNALS"' 10 || rig_assert_eq "not listening" "listening" "the signal listener"

call() { shell_call_as "$1" "{\"id\":1,\"body\":$2}"; }
err_of() { json_get "$1" 'j["err"]'; }
kinds() { # KIND → [(visible, has_view)…]
  shell_json "[(x[\"visible\"], x[\"has_view\"]) for x in s[\"surfaces\"] if x[\"kind\"] == \"$1\"]"
}
expect_kind() { # KIND WANT TIMEOUT WHAT
  if ! rig_wait "[ \"\$(kinds $1)\" = \"$2\" ]" "$3"; then
    shell_state >&2 || true
    tail -20 "$RIG_OUT/shell.log" >&2 || true
    rig_assert_eq "$(kinds "$1")" "$2" "$4"
  fi
}
banners() { shell_json 's["banners"]'; }
sockets() {
  local net
  net="$(pgrep -u "$(id -u)" -f WebKitNetworkProcess || true)"
  # shellcheck disable=SC2086,SC2046 # one or more pids
  proc_tcp_sockets $net "$SHELL_PID" $(shell_json '" ".join(map(str, s["web_process_pids"]))')
}

# ------------------------------------------------------- hostile outside text
expect_kind banners "[]" 1 "no banners surface before a notification"
refused0="$(shell_json 's["refused_loads"]')"
rig_assert_eq "$(sockets)" "" "no TCP socket before the banner"
HOSTILE='<b>x</b><img src="http://10.0.2.2/x">'
hostile_id="$(notify-send -p -t 0 -a Mail "New mail" "$HOSTILE")"
rig_wait '[ "$(banners)" = 1 ]' 5 || rig_assert_eq "$(banners)" 1 "notify-send makes one banner"
expect_kind banners "[(True, True)]" 30 "the banners surface shows"
# It draws: the banner's corner (top right of the screen, under the menu
# bar) is no longer the bare black of a rig screen.
banner_drawn() { rig_shot banners && [ "$(rig_pixel banners 1300 70)" != "#000000" ]; }
rig_wait banner_drawn 30 || rig_assert_eq "$(rig_pixel banners 1300 70)" "not black" "the banner draws"
rig_log "banner screenshot: $RIG_OUT/banners.png"
# Give anything that slipped through time to connect, then look.
sleep 2
rig_assert_eq "$(sockets)" "" "the body's <img> made no TCP socket"
rig_assert_eq "$(shell_json 's["refused_loads"]')" "$refused0" "refused_loads didn't grow"

# ------------------------------------------------------------------ actions
mail="$(gdbus call --session -d "$N_NAME" -o "$N_PATH" -m "$N_NAME.Notify" Mail 0 '' 'From Asha' 'Lunch?' \
  "['default', 'Open', 'archive', 'Archive']" '{}' 0 | sed -n 's/^(uint32 \([0-9]*\),)$/\1/p')"
rig_wait '[ "$(banners)" = 2 ]' 5 || rig_assert_eq "$(banners)" 2 "a second banner"
rig_assert_eq "$(err_of "$(call menu_bar "{\"call\":\"notify_action\",\"args\":{\"id\":$mail,\"action\":\"archive\"}}")")" \
  "not allowed: notify" "the menu bar can't act on notifications"
reply="$(call banners "{\"call\":\"notify_action\",\"args\":{\"id\":$mail,\"action\":\"delete\"}}")"
[ "$(err_of "$reply")" != None ] || rig_assert_eq "accepted" "refused" "an action the notification doesn't have"
reply="$(call banners "{\"call\":\"notify_action\",\"args\":{\"id\":$mail,\"action\":\"archive\"}}")"
rig_assert_eq "$(err_of "$reply")" None "the banner's Archive button"
rig_wait 'grep -qx "action $mail archive" "$SIGNALS"' 5 || rig_assert_eq "$(cat "$SIGNALS")" "action $mail archive" "ActionInvoked"
rig_assert_eq "$(grep -c "^action $mail delete" "$SIGNALS" || true)" 0 "no ActionInvoked for an unknown action"
rig_wait '[ "$(banners)" = 1 ]' 5 || rig_assert_eq "$(banners)" 1 "an invoked notification is dismissed"
# Dismissing the last banner closes the surface.
reply="$(call banners "{\"call\":\"notify_dismiss\",\"args\":{\"id\":$hostile_id}}")"
rig_assert_eq "$(err_of "$reply")" None "the banner's Dismiss button"
rig_wait 'grep -qx "closed $hostile_id 2" "$SIGNALS"' 5 || rig_assert_eq "$(cat "$SIGNALS")" "closed $hostile_id 2" "dismissed"
expect_kind banners "[]" 10 "no banners: the surface closes"

# ---------------------------------------------------------------------- OSD
# Milliseconds since boot (/proc/uptime, in hundredths): unlike the wall
# clock, never stepped (Docker Desktop's VM steps it forward by minutes).
now_ms() {
  local up
  read -r up _ </proc/uptime
  echo $((${up%.*} * 1000 + 10#${up#*.} * 10))
}
# It shows, is still there a moment later (it doesn't vanish at once), and
# is gone within 2 s of showing (1.5 s after the page is ready).
osd_shown_then_gone() { # WHAT
  local seen
  expect_kind osd "[(True, True)]" 20 "$1 shows the OSD"
  seen="$(now_ms)"
  sleep 0.8
  rig_assert_eq "$(kinds osd)" "[(True, True)]" "the OSD still shows 0.8 s after $1"
  until [ "$(kinds osd)" = "[]" ]; do
    if [ $(($(now_ms) - seen)) -gt 2000 ]; then
      rig_assert_eq "$(kinds osd)" "[]" "the OSD is gone 2 s after $1"
    fi
    sleep 0.1
  done
}
"$SHELLCTL" volume-up
rig_wait 'grep -qxF "[\"set-volume\", \"@DEFAULT_AUDIO_SINK@\", \"45%\", \"-l\", \"1.0\"]" "$RIG_OUT/wpctl.calls"' 10 ||
  rig_assert_eq "$(cat "$RIG_OUT/wpctl.calls")" "set-volume 45%" "volume-up sets 45%"
osd_shown_then_gone "pikko-shellctl volume-up"
rig_key XF86AudioRaiseVolume
rig_wait 'grep -qxF "[\"set-volume\", \"@DEFAULT_AUDIO_SINK@\", \"50%\", \"-l\", \"1.0\"]" "$RIG_OUT/wpctl.calls"' 10 ||
  rig_assert_eq "$(cat "$RIG_OUT/wpctl.calls")" "set-volume 50%" "XF86AudioRaiseVolume sets 50%"
osd_shown_then_gone "XF86AudioRaiseVolume"
"$SHELLCTL" mute-toggle
rig_wait 'grep -qxF "[\"set-mute\", \"@DEFAULT_AUDIO_SINK@\", \"toggle\"]" "$RIG_OUT/wpctl.calls"' 10 ||
  rig_assert_eq "$(cat "$RIG_OUT/wpctl.calls")" "set-mute toggle" "mute-toggle"
osd_shown_then_gone "pikko-shellctl mute-toggle"
"$SHELLCTL" brightness-up
rig_wait 'grep -q "CALL SetBrightness /org/freedesktop/login1/session/_3 backlight rig_backlight 550$" "$RIG_OUT/mock-logind.calls"' 10 ||
  rig_assert_eq "$(grep SetBrightness "$RIG_OUT/mock-logind.calls" || true)" "SetBrightness 550" "brightness-up writes through logind"
osd_shown_then_gone "pikko-shellctl brightness-up"
# A coarse backlight (7 levels, as firmware and acpi_video ones often
# have): each press still moves it one level, up and down.
echo 7 >"$BL/max_brightness"
echo 3 >"$BL/brightness"
"$SHELLCTL" brightness-up
rig_wait 'grep -q "CALL SetBrightness .* rig_backlight 4$" "$RIG_OUT/mock-logind.calls"' 10 ||
  rig_assert_eq "$(grep SetBrightness "$RIG_OUT/mock-logind.calls" || true)" "SetBrightness 4 (of 7)" "brightness-up moves a coarse backlight"
"$SHELLCTL" brightness-down
rig_wait 'grep -q "CALL SetBrightness .* rig_backlight 2$" "$RIG_OUT/mock-logind.calls"' 10 ||
  rig_assert_eq "$(grep SetBrightness "$RIG_OUT/mock-logind.calls" || true)" "SetBrightness 2 (of 7)" "brightness-down moves a coarse backlight"
# Every wpctl run was on the fixed lists (the stand-in exits 2 otherwise,
# and the shell would have logged it).
python3 - "$RIG_OUT/wpctl.calls" <<'PY' || rig_assert_eq "an odd wpctl call" "fixed lists only" "wpctl arguments"
import json, sys
ok = [["get-volume", "@DEFAULT_AUDIO_SINK@"], ["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]]
for line in open(sys.argv[1]):
    a = json.loads(line)
    if a in ok:
        continue
    if len(a) == 5 and a[:2] == ["set-volume", "@DEFAULT_AUDIO_SINK@"] and a[3:] == ["-l", "1.0"]:
        continue
    sys.exit(f"unexpected wpctl call {a}")
PY

# ------------------------------------------------------------------ history
for s in Files Mail; do notify-send -a "$s" "From $s" "Body"; done
rig_wait '[ "$(shell_json "s[\"notifications\"]")" -ge 2 ]' 5 ||
  rig_assert_eq "$(shell_json 's["notifications"]')" "2 or more" "notifications in history"
expect_kind notification_history "[]" 1 "no history panel until it is opened"
# The clock's button.
reply="$(call menu_bar '{"call":"shell_open","args":{"target":"notifications"}}')"
rig_assert_eq "$(err_of "$reply")" None "the clock opens the history"
expect_kind notification_history "[(True, True)]" 20 "the clock opens the history panel"
# Super+N closes it (hidden, its view kept) and opens it again.
rig_key super+n
expect_kind notification_history "[(False, True)]" 10 "Super+N closes the history panel"
rig_key super+n
expect_kind notification_history "[(True, True)]" 10 "Super+N opens it again"
reply="$(call notification_history '{"call":"notify_clear_all"}')"
rig_assert_eq "$(err_of "$reply")" None "Clear all"
rig_wait '[ "$(shell_json "s[\"notifications\"]")" = 0 ]' 5 ||
  rig_assert_eq "$(shell_json 's["notifications"]')" 0 "Clear all empties history"
rig_key Escape
expect_kind notification_history "[(False, True)]" 10 "Esc closes the history panel"

# --------------------------------------------------------- the screen goes
# A banner on the main screen moves to the one left when that screen is
# unplugged (no banner is left on a screen that's gone).
rig_output_add HEADLESS-2
notify-send -t 0 -a Files "Still here" "After the screen went"
banners_on() { shell_json '[x["output"] for x in s["surfaces"] if x["kind"] == "banners" and x["visible"]]'; }
rig_wait '[ "$(banners_on)" = "['"'"'HEADLESS-1'"'"']" ]' 30 ||
  rig_assert_eq "$(banners_on)" "['HEADLESS-1']" "the banner shows on the main screen"
rig_output_remove HEADLESS-1
rig_wait '[ "$(banners_on)" = "['"'"'HEADLESS-2'"'"']" ]' 30 ||
  rig_assert_eq "$(banners_on)" "['HEADLESS-2']" "the banner moves to the screen left"
kill -0 "$SHELL_PID" || rig_assert_eq "exited" "running" "the shell"

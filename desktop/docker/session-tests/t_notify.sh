#!/usr/bin/env bash
# Session test: the shell's org.freedesktop.Notifications server (Task 19).
# - It owns the name; GetCapabilities is exactly actions, body, persistence
#   (no markup, hyperlinks or images); GetServerInformation names Pikko and
#   spec 1.2.
# - `notify-send -a Files "Done" "Copied"` makes one banner (State().banners);
#   after the 5 s default it leaves the screen without being closed
#   (persistence: it stays in history).
# - replaces_id updates in place; CloseNotification closes with reason 3; an
#   app's own timeout closes with reason 1; dismissing closes with reason 2;
#   an action is sent back as ActionInvoked(id, key), and an action the
#   notification doesn't have is refused.
# - Focus on (GSettings `focus`): held grows and banners stays 0. logind's
#   LockedHint on this session holds the same way.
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

shell_build
rig_up
export XDG_CONFIG_HOME="$RIG_RUNTIME/config"
mkdir -p "$XDG_CONFIG_HOME/glib-2.0/settings"
rig_mock_start_file "$PWD/desktop/docker/rig/logind_mock.py" org.freedesktop.login1
shell_start

N_NAME=org.freedesktop.Notifications
N_PATH=/org/freedesktop/Notifications
rig_wait "rig_bus_has session $N_NAME" 15 || {
  cat "$RIG_OUT/shell.log" >&2
  rig_assert_eq "not owned" "owned" "the shell owns $N_NAME"
}

# Every NotificationClosed and ActionInvoked, one line each.
SIGNALS="$RIG_OUT/notify-signals.txt"
: >"$SIGNALS"
LISTENER="$RIG_RUNTIME/notify_listener.py"
cat >"$LISTENER" <<'PY'
import sys

import dbus
import dbus.mainloop.glib
from gi.repository import GLib

dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
out = open(sys.argv[1], "a", buffering=1)
bus = dbus.SessionBus()
bus.add_signal_receiver(lambda i, r: out.write(f"closed {int(i)} {int(r)}\n"),
                        "NotificationClosed", "org.freedesktop.Notifications",
                        path="/org/freedesktop/Notifications")
bus.add_signal_receiver(lambda i, k: out.write(f"action {int(i)} {k}\n"),
                        "ActionInvoked", "org.freedesktop.Notifications",
                        path="/org/freedesktop/Notifications")
out.write("ready\n")
GLib.MainLoop().run()
PY
rig_spawn python3 "$LISTENER" "$SIGNALS"
rig_wait 'grep -qx ready "$SIGNALS"' 10 || rig_assert_eq "not listening" "listening" "the signal listener"

n_call() { # METHOD ARG…
  local method="$1"
  shift
  gdbus call --session -d "$N_NAME" -o "$N_PATH" -m "$N_NAME.$method" "$@"
}
# n_notify APP REPLACES SUMMARY BODY ACTIONS TIMEOUT → prints the id.
n_notify() {
  n_call Notify "$1" "$2" '' "$3" "$4" "$5" '{}' "$6" | sed -n 's/^(uint32 \([0-9]*\),)$/\1/p'
}
banners() { shell_json 's["banners"]'; }
held() { shell_json 's["held"]'; }

# Capabilities and server information.
rig_assert_eq "$(n_call GetCapabilities)" "(['actions', 'body', 'persistence'],)" "GetCapabilities"
info="$(n_call GetServerInformation)"
case "$info" in
  "('Plutos', 'Plutos OS', '"*"', '1.2')") ;;
  *) rig_assert_eq "$info" "('Pikko', 'Pikko OS', <version>, '1.2')" "GetServerInformation" ;;
esac

# notify-send: one banner, which leaves after the 5 s default and is not
# closed (it stays in history).
rig_assert_eq "$(banners)" 0 "no banners at start"
notify-send -a Files "Done" "Copied"
rig_wait '[ "$(banners)" = 1 ]' 3 || rig_assert_eq "$(banners)" 1 "notify-send makes one banner"
rig_wait '[ "$(banners)" = 0 ]' 8 || rig_assert_eq "$(banners)" 0 "the banner leaves after 5 s"
rig_assert_eq "$(grep -c '^closed' "$SIGNALS" || true)" 0 "a banner leaving to history is not closed"

# replaces_id updates in place.
a="$(n_notify Firefox 0 Downloading 'report.pdf' '[]' 0)"
[ -n "$a" ] && [ "$a" != 0 ] || rig_assert_eq "$a" "an id" "Notify returns an id"
rig_assert_eq "$(n_notify Firefox "$a" Downloaded 'report.pdf' '[]' 0)" "$a" "replaces_id keeps the id"
rig_assert_eq "$(banners)" 1 "replaced, not added"

# CloseNotification: reason 3.
n_call CloseNotification "$a" >/dev/null
rig_wait 'grep -qx "closed $a 3" "$SIGNALS"' 5 || rig_assert_eq "$(cat "$SIGNALS")" "closed $a 3" "CloseNotification closes with reason 3"
rig_assert_eq "$(banners)" 0 "closed banners leave"

# The app's own timeout: reason 1.
b="$(n_notify Sound 0 'Volume 40%' '' '[]' 1000)"
rig_wait 'grep -qx "closed $b 1" "$SIGNALS"' 5 || rig_assert_eq "$(cat "$SIGNALS")" "closed $b 1" "an app's own timeout closes with reason 1"

# Actions go back as ActionInvoked(id, key); only the notification's own.
c="$(n_notify Mail 0 'New mail' 'From Asha' "['open', 'Open', 'archive', 'Archive']" 0)"
if shell_test Notification Invoke "$c" delete >/dev/null 2>&1; then
  rig_assert_eq "invoked" "refused" "an action the notification doesn't have"
fi
shell_test Notification Invoke "$c" archive >/dev/null
rig_wait 'grep -qx "action $c archive" "$SIGNALS"' 5 || rig_assert_eq "$(cat "$SIGNALS")" "action $c archive" "ActionInvoked"
rig_wait 'grep -qx "closed $c 2" "$SIGNALS"' 5 || rig_assert_eq "$(cat "$SIGNALS")" "closed $c 2" "an invoked notification is dismissed"
rig_assert_eq "$(grep -c "^action $c delete" "$SIGNALS" || true)" 0 "no ActionInvoked for an unknown key"

# Dismissing: reason 2.
d="$(n_notify Files 0 'Copied' '' '[]' 0)"
shell_test Notification Dismiss "$d" '' >/dev/null
rig_wait 'grep -qx "closed $d 2" "$SIGNALS"' 5 || rig_assert_eq "$(cat "$SIGNALS")" "closed $d 2" "dismissing closes with reason 2"
rig_assert_eq "$(banners)" 0 "no banners before Focus"

# Focus (GSettings) holds: held grows, banners stays 0.
gsettings set org.pikkoos.shell focus true
h0="$(held)"
sleep 1 # the shell follows the keyfile through a file monitor
notify-send -a Files "Held" "While Focus is on"
rig_wait '[ "$(held)" -gt "$h0" ]' 5 || rig_assert_eq "$(held)" "more than $h0" "Focus holds a notification"
sleep 0.5
rig_assert_eq "$(banners)" 0 "no banner while Focus is on"
gsettings set org.pikkoos.shell focus false
rig_wait 'notify-send -a Files "Shown" "Focus is off" && rig_wait "[ \"\$(banners)\" -ge 1 ]" 1' 10 ||
  rig_assert_eq "$(banners)" 1 "banners show again once Focus is off"
rig_wait '[ "$(banners)" = 0 ]' 20 || rig_assert_eq "$(banners)" 0 "the banners leave"

# logind's LockedHint on this session holds the same way.
lock() { # true | false
  gdbus call --system -d org.freedesktop.login1 -o /org/freedesktop/login1/session/_3 \
    -m org.freedesktop.login1.Session.SetLockedHint "$1" >/dev/null
}
lock true
h1="$(held)"
rig_wait 'notify-send -a Mail "Locked" "Hidden" && rig_wait "[ \"\$(held)\" -gt \"\$h1\" ]" 1' 10 ||
  rig_assert_eq "$(held)" "more than $h1" "the lock holds a notification"
rig_assert_eq "$(banners)" 0 "no banner while locked"
lock false
rig_wait 'notify-send -a Mail "Unlocked" "Shown" && rig_wait "[ \"\$(banners)\" -ge 1 ]" 1' 10 ||
  rig_assert_eq "$(banners)" 1 "banners show again once unlocked"

kill -0 "$SHELL_PID" || rig_assert_eq "exited" "running" "the shell"

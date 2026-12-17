#!/usr/bin/env bash
# Boot report note (plan Task 44): the real pikko-snapup binary against a python-dbusmock
# org.freedesktop.Notifications on a private session bus. Needs: dbus-run-session, python3-dbusmock,
# busctl, jq-free text matching.
set -uo pipefail
BIN="${BIN:-/src/os/target/debug/pikko-snapup}"
[ -x "$BIN" ] || { echo "FAIL t_note: $BIN is missing (build pikko-snapup first)"; exit 1; }
command -v dbus-run-session >/dev/null || { echo "FAIL t_note: dbus-run-session missing in the rig"; exit 1; }
if [ "${T_NOTE_INNER:-}" != 1 ]; then
  exec env T_NOTE_INNER=1 BIN="$BIN" dbus-run-session -- bash "$0"
fi

W="$(mktemp -d)"
trap 'kill "${MOCK:-0}" 2>/dev/null; rm -rf "$W"' EXIT
FAILS=0
ok() { echo "$1: ok"; }
bad() { echo "FAIL $1: $2"; FAILS=$((FAILS + 1)); }

python3 -m dbusmock --template notification_daemon >"$W/mock.log" 2>&1 &
MOCK=$!
for _ in $(seq 1 50); do
  busctl --user status org.freedesktop.Notifications >/dev/null 2>&1 && break
  sleep 0.2
done
busctl --user status org.freedesktop.Notifications >/dev/null 2>&1 || { echo "FAIL t_note: mock daemon did not start"; cat "$W/mock.log"; exit 1; }

calls() { busctl --user --json=short call org.freedesktop.Notifications /org/freedesktop/Notifications org.freedesktop.DBus.Mock GetCalls; }
notify_count() { calls | grep -o '"Notify"' | wc -l | tr -d ' '; }
mentions() { calls | grep -cF -- "$1" || true; }

export PIKKO_VAR="$W/var" PIKKO_BOOT_REPORT="$W/run/boot-report.json"
mkdir -p "$PIKKO_VAR/snapup"
echo 1 >"$PIKKO_VAR/boot-tracked"   # an earlier boot happened: a missing marker is a power cut

boot() { # one boot: the system step then the user step, with a fresh runtime dir
  rm -rf "$W/xdg"; mkdir -p "$W/xdg"
  XDG_RUNTIME_DIR="$W/xdg" "$BIN" boot-report && XDG_RUNTIME_DIR="$W/xdg" "$BIN" boot-note
}
shutdown_clean() { "$BIN" mark-clean-shutdown; }

# unclean_boot_sends_exact_power_words
n0=$(notify_count)
boot || bad unclean "binary failed"
n1=$(notify_count)
[ "$((n1 - n0))" = 1 ] && ok "unclean_boot sends one note" || bad unclean_boot_sends_exact_power_words "notes sent: $((n1 - n0))"
[ "$(mentions 'Your computer lost power. Everything is fine.')" -ge 1 ] && ok unclean_boot_sends_exact_power_words || bad unclean_boot_sends_exact_power_words "exact words not in the note"
# a second login in the same boot does not repeat it
XDG_RUNTIME_DIR="$W/xdg" "$BIN" boot-note
[ "$(notify_count)" = "$n1" ] && ok "same boot, second login: nothing again" || bad once_per_boot "repeated"

# clean_boot_sends_nothing
shutdown_clean
n0=$(notify_count)
boot || bad clean "binary failed"
[ "$(notify_count)" = "$n0" ] && ok clean_boot_sends_nothing || bad clean_boot_sends_nothing "a note was sent"

# marker_removed_after_read
shutdown_clean
[ -e "$PIKKO_VAR/clean-shutdown" ] || bad marker_removed_after_read "shutdown wrote no marker"
boot
[ ! -e "$PIKKO_VAR/clean-shutdown" ] && ok marker_removed_after_read || bad marker_removed_after_read "marker still there"

# did_not_finish_sentence_sent_once
cat >"$PIKKO_VAR/snapup/status.json" <<'JSON'
{"safety":"FullSnapshots","prepared":null,"stale":false,"last_outcome":"DidNotFinish","last_security_update_unix":null,"words":""}
JSON
SENT="Last night's update didn't finish. You're on the previous version. I'll try again tonight."
shutdown_clean; n0=$(notify_count); boot
shutdown_clean; boot
shutdown_clean; boot
[ "$(( $(notify_count) - n0 ))" = 1 ] && ok "did_not_finish: three boots, one note" || bad did_not_finish_sentence_sent_once "notes: $(( $(notify_count) - n0 ))"
[ "$(mentions "$SENT")" -ge 1 ] && ok "did_not_finish sentence is exact" || bad did_not_finish_sentence_sent_once "sentence not found"

[ "$FAILS" = 0 ] && echo "T_NOTE OK" || { echo "T_NOTE RED: $FAILS failed"; exit 1; }

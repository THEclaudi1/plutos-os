#!/usr/bin/env bash
# Session test: the control centre (Task 18), on two screens.
# - Super+C (labwc's shipped rc.xml runs `/usr/bin/pikko-shellctl
#   toggle-control-centre`; the rig's copy names the binary just built) opens
#   the panel on the overlay layer; Super+C again closes it; the menu bar's
#   button opens it on that bar's screen.
# - The brightness slider, moved with the keyboard, writes through logind:
#   Session.SetBrightness("backlight", name, value) on this session (the
#   logind mock records it), against a fake sysfs (PIKKO_SYSFS_ROOT).
# - Night light on: a gamma control is bound on every output (test hook
#   State().gamma) and the setting is saved; off: none is left.
# - Bluetooth off: BlueZ's (dbusmock) adapter has Powered=false.
# - Sound: wpctl and pw-dump (stand-ins in desktop/docker/rig/audio) run
#   with fixed arguments only; SoundSetOutput{node: 99999} (not listed) is
#   refused and runs nothing.
# - "Where the AI may run" is the control centre's only.
# - Esc closes the panel; 65 s later its web view is freed (has_view=false);
#   Super+C opens it again with a new one.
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

# labwc runs `/usr/bin/pikko-shellctl toggle-control-centre` on Super+C. The
# rig can't install there, so its copy of the shipped config names the
# binary just built; everything else is the shipped file.
LABWC_DIR="$(mktemp -d /tmp/pikko-labwc.XXXXXX)"
cp -R "$PWD/desktop/session/data/labwc/." "$LABWC_DIR/"
grep -q '<keybind key="W-c"><action name="Execute" command="/usr/bin/pikko-shellctl toggle-control-centre" /></keybind>' "$LABWC_DIR/rc.xml" ||
  rig_assert_eq "missing" "W-c" "the shipped Super+C binding"
sed -i "s#command=\"/usr/bin/pikko-shellctl #command=\"$PWD/desktop/target/debug/pikko-shellctl #" "$LABWC_DIR/rc.xml"
rig_up --outputs 2 --labwc-config "$LABWC_DIR"
export XDG_CONFIG_HOME="$RIG_RUNTIME/config"
mkdir -p "$XDG_CONFIG_HOME/glib-2.0/settings"

# A fake sysfs with one raw backlight at 50%.
export PIKKO_SYSFS_ROOT="$RIG_RUNTIME/sysfs"
BL="$PIKKO_SYSFS_ROOT/class/backlight/rig_backlight"
mkdir -p "$BL"
echo raw >"$BL/type"
echo 500 >"$BL/brightness"
echo 1000 >"$BL/max_brightness"
# wpctl and pw-dump stand-ins (they log every argument list).
export PIKKO_TEST_AUDIO_BIN="$PWD/desktop/docker/rig/audio"
export RIG_OUT
: >"$RIG_OUT/wpctl.calls"
rm -f "$RIG_OUT/wpctl.volume"

rig_mock_start_file "$PWD/desktop/docker/rig/logind_mock.py" org.freedesktop.login1
rig_mock_start bluez5
python3 - <<'PY'
import dbus

mock = dbus.Interface(dbus.SystemBus().get_object("org.bluez", "/"), "org.bluez.Mock")
mock.AddAdapter("hci0", "pikko-rig")
PY
bt_powered() {
  python3 -c '
import dbus
a = dbus.SystemBus().get_object("org.bluez", "/org/bluez/hci0")
print(bool(a.Get("org.bluez.Adapter1", "Powered", dbus_interface="org.freedesktop.DBus.Properties")))'
}
rig_assert_eq "$(bt_powered)" True "the adapter starts powered"

PIKKO_TEST_NO_MENUBAR=0 shell_start

call() { shell_call_as "$1" "{\"id\":1,\"body\":$2}"; }
panels() { shell_json '[(x["visible"], x["has_view"]) for x in s["surfaces"] if x["kind"] == "control_centre"]'; }
panel_is() { [ "$(panels)" = "$1" ]; }
expect_panel() { # WANT TIMEOUT WHAT
  if ! rig_wait "panel_is \"$1\"" "$2"; then
    shell_state >&2 || true
    tail -20 "$RIG_OUT/shell.log" >&2 || true
    rig_assert_eq "$(panels)" "$1" "$3"
  fi
}
rig_assert_eq "$(panels)" "[]" "no control centre until it is opened"

# Super+C opens it (on the overlay layer, keyboard in it); Super+C closes it.
rig_key super+c
expect_panel "[(True, True)]" 20 "Super+C opens the control centre"
# The page has its state: the list of outputs came from pw-dump.
rig_wait 'grep -q get-volume "$RIG_OUT/wpctl.calls"' 10 ||
  rig_assert_eq "$(cat "$RIG_OUT/wpctl.calls")" "get-volume" "the panel reads the volume when it opens"
# It draws: the Wi-Fi tile (the panel's top left, 16 px in from the
# screen's top right under the 32 px menu bar) is no longer the bare black
# of a rig screen. Software WebKit paints slowly here (t_skeleton allows
# 30 s too).
PANEL_OUTPUT="$(shell_json '[x["output"] for x in s["surfaces"] if x["kind"] == "control_centre"][0]')"
panel_drawn() { rig_shot_output control-open "$PANEL_OUTPUT" && [ "$(rig_pixel control-open 1100 100)" != "#000000" ]; }
rig_wait panel_drawn 30 ||
  rig_assert_eq "$(rig_pixel control-open 1100 100)" "not black" "the control centre draws on $PANEL_OUTPUT"
rig_log "control centre screenshot: $RIG_OUT/control-open.png"
rig_key super+c
expect_panel "[(False, True)]" 10 "Super+C again closes it (hidden, view kept)"
rig_key super+c
expect_panel "[(True, True)]" 10 "and opens it again at once"

# The brightness slider, by keyboard: Wi-Fi, its networks button,
# Bluetooth, Focus, Night light, then Brightness (50%); one step right is
# 55%, which logind gets as 550 of 1000 for this session (3).
sleep 1
for _ in 1 2 3 4 5; do rig_key Tab; done
rig_key Right
if ! rig_wait 'grep -q "CALL SetBrightness /org/freedesktop/login1/session/_3 backlight rig_backlight 550$" "$RIG_OUT/mock-logind.calls"' 10; then
  grep SetBrightness "$RIG_OUT/mock-logind.calls" >&2 || true
  tail -20 "$RIG_OUT/shell.log" >&2 || true
  rig_assert_eq "no SetBrightness 550" "SetBrightness backlight rig_backlight 550" "the slider writes through logind"
fi
# The same through the bridge, exactly: 70% is 700.
reply="$(call control_centre '{"call":"display_set_brightness","args":{"percent":70}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" None "brightness 70%"
rig_assert_eq "$(grep -c 'CALL SetBrightness /org/freedesktop/login1/session/_3 backlight rig_backlight 700$' "$RIG_OUT/mock-logind.calls" || true)" 1 \
  "SetBrightness(backlight, rig_backlight, 700) on this session"
reply="$(call control_centre '{"call":"display_set_brightness","args":{"percent":0}}')"
rig_assert_eq "$(grep -c 'CALL SetBrightness .* rig_backlight 1$' "$RIG_OUT/mock-logind.calls" || true)" 1 \
  "0% never turns the backlight off"

# Night light: a gamma control on every output while on, none after.
gamma() { shell_json 'sorted((g["output"], g["bound"]) for g in s["gamma"])'; }
reply="$(call control_centre '{"call":"display_night_light","args":{"on":true}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" None "Night light on"
if ! rig_wait '[ "$(gamma)" = "[('"'"'HEADLESS-1'"'"', True), ('"'"'HEADLESS-2'"'"', True)]" ]' 10; then
  shell_json 's["gamma"]' >&2 || true
  rig_assert_eq "$(gamma)" "[('HEADLESS-1', True), ('HEADLESS-2', True)]" "a gamma control bound on every output"
fi
rig_log "gamma on the rig's outputs: $(shell_json 's["gamma"]')"
setting_is() { [ "$(gsettings get org.pikkoos.shell "$1")" = "$2" ]; }
rig_wait 'setting_is night-light true' 5 ||
  rig_assert_eq "$(gsettings get org.pikkoos.shell night-light)" true "Night light is saved"
reply="$(call control_centre '{"call":"display_night_light","args":{"on":false}}')"
rig_wait '[ "$(shell_json "len(s[\"gamma\"])")" = 0 ]' 10 ||
  rig_assert_eq "$(gamma)" "[]" "Night light off releases every gamma control"
rig_wait 'setting_is night-light false' 5 ||
  rig_assert_eq "$(gsettings get org.pikkoos.shell night-light)" false "Night light off is saved"
# Focus is a setting (banners read it).
reply="$(call control_centre '{"call":"focus_set","args":{"on":true}}')"
rig_wait 'setting_is focus true' 5 ||
  rig_assert_eq "$(gsettings get org.pikkoos.shell focus)" true "Focus on is saved"

# Bluetooth off: BlueZ's adapter.
reply="$(call control_centre '{"call":"bt_set_powered","args":{"on":false}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" None "Bluetooth off"
rig_assert_eq "$(bt_powered)" False "the mock adapter has Powered=false"
reply="$(call control_centre '{"call":"bt_set_powered","args":{"on":true}}')"
rig_assert_eq "$(bt_powered)" True "and on again"

# Sound: fixed arguments only; an output that wasn't listed is refused.
reply="$(call control_centre '{"call":"sound_set_volume","args":{"percent":35}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" None "volume 35%"
grep -qx '\["set-volume", "@DEFAULT_AUDIO_SINK@", "35%", "-l", "1.0"\]' "$RIG_OUT/wpctl.calls" ||
  rig_assert_eq "$(cat "$RIG_OUT/wpctl.calls")" 'set-volume @DEFAULT_AUDIO_SINK@ 35% -l 1.0' "wpctl's fixed set-volume"
reply="$(call control_centre '{"call":"sound_set_output","args":{"node":99999}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" "That sound output isn't there any more." "SoundSetOutput{node: 99999} is refused"
if grep -q set-default "$RIG_OUT/wpctl.calls"; then
  rig_assert_eq "ran" "nothing run" "a refused output runs no wpctl"
fi
reply="$(call control_centre '{"call":"sound_set_output","args":{"node":61}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" None "a listed output is accepted"
grep -qx '\["set-default", "61"\]' "$RIG_OUT/wpctl.calls" ||
  rig_assert_eq "$(cat "$RIG_OUT/wpctl.calls")" 'set-default 61' "wpctl set-default with the listed id"
# Every wpctl run was one of the fixed argument lists.
python3 - "$RIG_OUT/wpctl.calls" <<'PY' || rig_assert_eq "other arguments" "fixed arguments only" "wpctl's arguments"
import json, re, sys
for line in open(sys.argv[1]):
    a = json.loads(line)
    ok = (a == ["get-volume", "@DEFAULT_AUDIO_SINK@"]
          or (len(a) == 5 and a[:2] == ["set-volume", "@DEFAULT_AUDIO_SINK@"]
              and re.fullmatch(r"(100|[1-9]?[0-9])%", a[2]) and a[3:] == ["-l", "1.0"])
          or (len(a) == 2 and a[0] == "set-default" and a[1] in ("57", "61")))
    if not ok:
        sys.exit(f"wpctl ran with {a}")
PY
# Sliders and switches are the control centre's only.
reply="$(call menu_bar '{"call":"sound_set_volume","args":{"percent":90}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" "not allowed: sound" "the menu bar can't set the volume"
# "Where the AI may run" belongs to the control centre (agentd isn't
# running here, so it says that).
reply="$(call control_centre '{"call":"agent_set_device_only","args":{"on":true}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" "Plutos's assistant isn't running." "device only without agentd"
reply="$(call test_page '{"call":"agent_tiers"}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" "not allowed: agent" "the test page can't read the tiers"

# Esc closes it; 65 s later its view is freed; Super+C brings it back.
rig_key Escape
expect_panel "[(False, True)]" 10 "Esc closes the control centre"
rig_log "waiting 65 s for the closed panel's view to be freed"
sleep 65
expect_panel "[(False, False)]" 5 "65 s after closing, has_view=false"
rig_key super+c
expect_panel "[(True, True)]" 20 "Super+C opens it again with a new view"
# The menu bar's button closes it and opens it on its own screen (CallAs
# speaks for the first menu bar listed).
MB_OUTPUT="$(shell_json '[x["output"] for x in s["surfaces"] if x["kind"] == "menu_bar"][0]')"
reply="$(call menu_bar '{"call":"shell_open","args":{"target":"control_centre"}}')"
rig_assert_eq "$(json_get "$reply" 'j["err"]')" None "the menu bar's button"
expect_panel "[(False, True)]" 10 "the button closes the open panel"
reply="$(call menu_bar '{"call":"shell_open","args":{"target":"control_centre"}}')"
panel_on() { shell_json '[x["output"] for x in s["surfaces"] if x["kind"] == "control_centre" and x["visible"]]'; }
rig_wait '[ "$(panel_on)" = "['"'"'$MB_OUTPUT'"'"']" ]' 20 ||
  rig_assert_eq "$(panel_on)" "['$MB_OUTPUT']" "the button opens it on its menu bar's screen"
# ------------------------------------------- the menu bar's privacy dots
# The shell reads pw-dump (the stand-in, in PIKKO_TEST_AUDIO_BIN) every 2 s: a
# running capture stream of an app is a microphone in use, a running video
# stream a camera in use (the Plutos Camera app's is named "Camera"), and a
# paused one, or one that only meters, is neither.
privacy() { shell_json '(s["privacy"]["camera"], s["privacy"]["microphone"])'; }
rig_wait '[ "$(privacy)" = "([], [])" ]' 10 ||
  rig_assert_eq "$(privacy)" "([], [])" "no privacy dot while nothing captures"
cat >"$RIG_OUT/pw-extra.json" <<'JSON'
[
 {"id": 90, "type": "PipeWire:Interface:Node",
  "info": {"state": "running", "props": {"media.class": "Stream/Input/Audio", "application.name": "Meet"}}},
 {"id": 91, "type": "PipeWire:Interface:Node",
  "info": {"state": "running", "props": {"media.class": "Stream/Input/Video", "application.name": "pikko-camera"}}},
 {"id": 92, "type": "PipeWire:Interface:Node",
  "info": {"state": "idle", "props": {"media.class": "Stream/Input/Audio", "application.name": "Paused"}}},
 {"id": 93, "type": "PipeWire:Interface:Node",
  "info": {"state": "running", "props": {"media.class": "Stream/Input/Audio", "application.name": "Meter", "stream.monitor": "true"}}}
]
JSON
WANT_DOTS="(['Camera'], ['Meet'])"
rig_wait '[ "$(privacy)" = "$WANT_DOTS" ]' 15 ||
  rig_assert_eq "$(privacy)" "$WANT_DOTS" "the camera and the microphone dots name their apps"
rm -f "$RIG_OUT/pw-extra.json"
rig_wait '[ "$(privacy)" = "([], [])" ]' 15 ||
  rig_assert_eq "$(privacy)" "([], [])" "the dots go when the capture stops"
kill -0 "$SHELL_PID" || rig_assert_eq "exited" "running" "the shell"
# ------------------------------------------- the menu bar's phone dot
# While phone control is switched on (the phone-control-on file), the shell
# asks the link service's control socket (link.sock, beside agentd's) every
# 3 s who is connected. A stand-in service answers; with the switch off the
# shell asks nothing and shows no dot.
phones() { shell_json 's["phones"]'; }
rig_wait '[ "$(phones)" = "[]" ]' 10 ||
  rig_assert_eq "$(phones)" "[]" "no phone dot while nothing is connected"
mkdir -p "$XDG_RUNTIME_DIR/pikko"
cat >"$RIG_OUT/fake-link.py" <<'PY'
import json, os, socket, sys
path, who, conns = sys.argv[1], sys.argv[2], sys.argv[3]
if os.path.exists(path):
    os.unlink(path)
s = socket.socket(socket.AF_UNIX)
s.bind(path)
s.listen(4)
while True:
    c, _ = s.accept()
    with open(conns, "a") as log:
        log.write("connected\n")
    # One bad client (one that hangs up early) must never end the service.
    try:
        f = c.makefile("rw")
        line = f.readline()
        if line:
            names = [n for n in who.split(",") if n]
            f.write(json.dumps({"ok": True, "connected": names, "paired": len(names)}) + "\n")
            f.flush()
    except OSError as e:
        print("client went away:", e, flush=True)
    finally:
        c.close()
PY
mkdir -p "$XDG_CONFIG_HOME/pikko"
FAKE_CONNS="$RIG_OUT/fake-link.conns"
: >"$FAKE_CONNS"
rig_spawn python3 "$RIG_OUT/fake-link.py" "$XDG_RUNTIME_DIR/pikko/link.sock" "Pixel 8" "$FAKE_CONNS" >"$RIG_OUT/fake-link.log" 2>&1
sleep 7
# Switched off: the service is there and would answer, but nobody asks: the
# shell does not even connect (two of its 3 s rounds have passed).
rig_assert_eq "$(phones)" "[]" "no phone dot while phone control is off"
rig_assert_eq "$(wc -l <"$FAKE_CONNS" | tr -d ' ')" "0" "the shell does not connect to the link while phone control is off"
: >"$XDG_CONFIG_HOME/pikko/phone-control-on"
WANT_PHONES="['Pixel 8']"
rig_wait '[ "$(phones)" = "$WANT_PHONES" ]' 15 ||
  { cat "$RIG_OUT/fake-link.log" "$FAKE_CONNS" >&2; false; } ||
  rig_assert_eq "$(phones)" "$WANT_PHONES" "the phone dot names the connected phone"
rm -f "$XDG_CONFIG_HOME/pikko/phone-control-on"
rig_wait '[ "$(phones)" = "[]" ]' 15 ||
  rig_assert_eq "$(phones)" "[]" "the dot goes when phone control is switched off"
kill -0 "$SHELL_PID" || rig_assert_eq "exited" "running" "the shell"

#!/usr/bin/env bash
# Session test: unplugging, mirroring and presenting (Task 26, design
# 9.2.12 part 2), with the shell arranging the screens.
# - unplug_main_moves_dock_and_open_panel: HEADLESS-2 is made the main
#   display and the control centre is opened there; unplugging HEADLESS-2
#   brings the dock and the control centre to HEADLESS-1, the panel shows
#   and has the keyboard (Esc closes it), and the shell is the same process.
# - The unplug toast counts the two testapp.py windows that were on
#   HEADLESS-2 alone ("2 windows moved to the …", read through AT-SPI).
# - Then, from no profiles: two new monitors are asked about one at a time;
#   the toast is a dialog of its own: answering another screen's
#   first-plug card (Mirror closes the card) leaves it showing, and it
#   can't answer a card.
# - Mirror runs wl-mirror --fullscreen-output <monitor> <main display> while
#   mirroring (started again if it stops), and nothing once that screen
#   extends or goes. Its window is never one of the user's windows: not
#   listed, not on the dock, not in Windows mode, and unplugging the
#   mirroring screen shows no toast.
# - Present (the menu bar's item, and the command bar's "Present on …"):
#   notifications are held (held grows on notify-send, no banner), until
#   "Stop presenting".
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
TESTAPP="$PWD/desktop/docker/rig/testapp.py"

shell_build
rig_up
export XDG_CONFIG_HOME="$RIG_RUNTIME/config"
mkdir -p "$XDG_CONFIG_HOME/glib-2.0/settings"

PIKKO_TEST_NO_DISPLAYS=0 PIKKO_TEST_NO_MENUBAR=0 PIKKO_TEST_NO_DOCK=0 shell_start
FIRST_PID="$SHELL_PID"

on() { # KIND: the outputs of the visible surfaces of that kind, sorted
  shell_json "sorted(x['output'] for x in s['surfaces'] if x['kind'] == '$1' and x['visible'])"
}
count() { shell_json "len([x for x in s['surfaces'] if x['kind'] == '$1'])"; }
expect_on() { # KIND WANT WHAT
  local kind="$1" want="$2"
  rig_wait '[ "$(on '"$kind"')" = "$want" ]' 30 || {
    tail -40 "$RIG_OUT/shell.log" >&2
    shell_json 's["surfaces"]' >&2 || true
    rig_assert_eq "$(on "$kind")" "$want" "$3"
  }
}
call() { # SURFACE JSON-body -> the Reply
  shell_call_as "$1" "{\"id\":1,\"body\":$2}"
}
err() { json_get "$1" 'j.get("err")'; }
outputs_of() { # TITLE
  shell_json "[t['outputs'] for t in s['toplevels'] if t['title'] == '$1']"
}
held() { shell_json 's["held"]'; }
banners() { shell_json 's["banners"]'; }
mirrors() { pgrep -a -x wl-mirror | cut -d' ' -f2- || true; }
# Names in the shell's own part of the AT-SPI tree.
shell_names() {
  rig_atspi_dump | python3 -c '
import json, sys

def walk(n, inside):
    inside = inside or (n["role"] == "application" and "pikko" in n["name"].lower())
    if inside and n["name"]:
        yield n["role"] + ":" + n["name"]
    for c in n.get("children", []):
        yield from walk(c, inside)

print("\n".join(walk(json.load(sys.stdin), False)))'
}

expect_on dock "['HEADLESS-1']" "the dock on the one screen"

# ------------------------------------------- HEADLESS-2 extends, and is main
rig_output_add HEADLESS-2
expect_on dialog "['HEADLESS-2']" "the first-plug card on HEADLESS-2"
reply="$(call dialog '{"call":"displays_choose","args":{"head":"HEADLESS-2","choice":"extend"}}')"
rig_assert_eq "$(err "$reply")" None "Extend"
reply="$(call dialog '{"call":"displays_make_main","args":{"head":"HEADLESS-2"}}')"
rig_assert_eq "$(err "$reply")" None "HEADLESS-2 is made the main display"
expect_on dock "['HEADLESS-2']" "the dock on HEADLESS-2"
reply="$(call dialog '{"call":"surface_close"}')"
rig_wait '[ "$(count dialog)" = 0 ]' 10 || rig_assert_eq "$(count dialog)" 0 "the card is done"

# ------------------------------------------- two windows on HEADLESS-2 alone
for title in "Moved A" "Moved B"; do
  rig_spawn python3 "$TESTAPP" "$title" >"$RIG_OUT/testapp-$title.log" 2>&1
  rig_wait '[ "$(outputs_of "'"$title"'")" != "[]" ]' 30 ||
    rig_assert_eq "$(outputs_of "$title")" "a window" "$title opens"
  rig_wait '[ "$(shell_json "[t[\"activated\"] for t in s[\"toplevels\"] if t[\"title\"] == \"'"$title"'\"]")" = "[True]" ]' 10 ||
    rig_assert_eq "not focused" "focused" "$title has focus"
  rig_window_to HEADLESS-2
  rig_wait '[ "$(outputs_of "'"$title"'")" = "[['"'"'HEADLESS-2'"'"']]" ]' 10 ||
    rig_assert_eq "$(outputs_of "$title")" "[['HEADLESS-2']]" "$title is on HEADLESS-2 alone"
done

# ------------------------------------------- the control centre, there
reply="$(call menu_bar@HEADLESS-2 '{"call":"shell_open","args":{"target":"control_centre"}}')"
rig_assert_eq "$(err "$reply")" None "the control centre opens from HEADLESS-2's menu bar"
expect_on control_centre "['HEADLESS-2']" "the control centre on HEADLESS-2"

# ------------------------------------------- unplug the main display
rig_output_remove HEADLESS-2
expect_on dock "['HEADLESS-1']" "unplug_main_moves_dock_and_open_panel: the dock"
expect_on control_centre "['HEADLESS-1']" "unplug_main_moves_dock_and_open_panel: the panel, shown"
expect_on toast "['HEADLESS-1']" "the unplug toast on the main display"
if ! rig_wait 'shell_names | grep -q ":2 windows moved to the "' 20; then
  shell_names >&2 || true
  rig_assert_eq "missing" "present" "the toast counts the two windows"
fi
rig_assert_eq "$(shell_names | grep -c "button:Dismiss" || true)" 1 "the toast has Dismiss only"
rig_assert_eq "$(shell_names | grep -c "button:Undo" || true)" 0 "no Undo yet"
rig_assert_eq "$SHELL_PID" "$FIRST_PID" "the same shell"
kill -0 "$SHELL_PID" || rig_assert_eq "exited" "running" "the shell keeps running"
rig_assert_eq "$(pgrep -x pikko-shell | wc -l)" 1 "one shell"
# The reopened panel has the keyboard: Esc closes it.
rig_key Escape
rig_wait '[ "$(on control_centre)" = "[]" ]' 10 ||
  rig_assert_eq "$(on control_centre)" "[]" "unplug_main_moves_dock_and_open_panel: Esc closes the reopened panel"

# ------------------------------------------- again, with no profiles
# The rig's screens are identical monitors without serial numbers (told
# apart by connector order only), so the rest starts from no profiles.
kill "$SHELL_PID"
rig_wait '! kill -0 "$SHELL_PID"' 10
rm -f "$XDG_CONFIG_HOME/pikko/displays.json"
PIKKO_TEST_NO_DISPLAYS=0 PIKKO_TEST_NO_MENUBAR=0 PIKKO_TEST_NO_DOCK=0 shell_start
expect_on dock "['HEADLESS-1']" "the dock on the one screen"

# Two new monitors: HEADLESS-2 is asked about, HEADLESS-3 waits its turn.
rig_output_add HEADLESS-2
expect_on dialog "['HEADLESS-2']" "the first-plug card on HEADLESS-2"
rig_output_add HEADLESS-3
sleep 1
rig_assert_eq "$(on dialog)" "['HEADLESS-2']" "one card at a time"
title="Moved C"
rig_spawn python3 "$TESTAPP" "$title" >"$RIG_OUT/testapp-c.log" 2>&1
rig_wait '[ "$(shell_json "[t[\"activated\"] for t in s[\"toplevels\"] if t[\"title\"] == \"'"$title"'\"]")" = "[True]" ]' 30 ||
  rig_assert_eq "not focused" "focused" "$title has focus"
rig_window_to HEADLESS-3
rig_wait '[ "$(outputs_of "'"$title"'")" = "[['"'"'HEADLESS-3'"'"']]" ]' 10 ||
  rig_assert_eq "$(outputs_of "$title")" "[['HEADLESS-3']]" "$title is on HEADLESS-3 alone"
rig_output_remove HEADLESS-3
expect_on toast "['HEADLESS-1']" "the toast for the one window"
if ! rig_wait 'shell_names | grep -q ":1 window moved to the "' 20; then
  shell_names >&2 || true
  rig_assert_eq "missing" "present" "the toast counts one window"
fi
rig_assert_eq "$(on dialog)" "['HEADLESS-2']" "HEADLESS-2's card still asks"

# The toast is not a card: it can't answer one; and the card answers only
# for its own monitor.
reply="$(call dialog@HEADLESS-1 '{"call":"displays_choose","args":{"head":"HEADLESS-2","choice":"mirror"}}')"
rig_assert_eq "$(err "$reply")" "That card is closed." "the toast can't answer a card"
reply="$(call dialog '{"call":"displays_choose","args":{"head":"HEADLESS-1","choice":"mirror"}}')"
rig_assert_eq "$(err "$reply")" "That card is about another screen." "only the card's own monitor"

# ------------------------------------------- Mirror closes the card only
reply="$(call dialog '{"call":"displays_choose","args":{"head":"HEADLESS-2","choice":"mirror"}}')"
rig_assert_eq "$(err "$reply")" None "HEADLESS-2 mirrors"
rig_wait '[ "$(on dialog)" = "[]" ]' 10 || rig_assert_eq "$(on dialog)" "[]" "the card closes"
rig_assert_eq "$(on toast)" "['HEADLESS-1']" "the toast stays"
rig_wait '[ "$(mirrors)" = "/usr/bin/wl-mirror --fullscreen-output HEADLESS-2 HEADLESS-1" ]' 10 || {
  tail -20 "$RIG_OUT/shell.log" >&2
  rig_assert_eq "$(mirrors)" "/usr/bin/wl-mirror --fullscreen-output HEADLESS-2 HEADLESS-1" "wl-mirror while mirroring"
}
# Dismiss: gone.
reply="$(call dialog@HEADLESS-1 '{"call":"surface_close"}')"
rig_wait '[ "$(count toast)" = 0 ]' 10 || rig_assert_eq "$(count toast)" 0 "Dismiss closes the toast"

# wl-mirror's own window is not a user window: not listed (the dock and the
# front app follow this list), not in Windows mode, not on the dock.
sleep 2
rig_log "windows while mirroring: $(shell_json 's["toplevels"]')"
mirror_listed() {
  shell_json "[t['app_id'] + ' ' + t['title'] for t in s['toplevels'] if 'mirror' in (t['app_id'] + t['title']).lower()]"
}
rig_assert_eq "$(mirror_listed)" "[]" "wl-mirror's window is not one of the windows"
reply="$(call command_bar '{"call":"windows_list"}')"
rig_assert_eq "$(json_get "$reply" '[w for w in j["ok"]["windows"] if "mirror" in json.dumps(w).lower()]')" "[]" \
  "nor in the command bar's Windows mode"
rig_assert_eq "$(shell_names | grep -ci mirror || true)" 0 "nor on the dock or the menu bar"

# Unplugging the mirroring screen with only wl-mirror's window on it moves
# no window: no toast, no wl-mirror. (The mirror's screen is still desktop
# space: the user's windows are brought back to HEADLESS-1 first.)
for id in $(shell_json "' '.join(str(t['id']) for t in s['toplevels'] if 'HEADLESS-2' in t['outputs'])"); do
  shell_test Window Activate "$id" >/dev/null
  rig_wait '[ "$(shell_json "[t[\"activated\"] for t in s[\"toplevels\"] if t[\"id\"] == '"$id"']")" = "[True]" ]' 10 ||
    rig_assert_eq "not focused" "focused" "window $id has focus"
  rig_window_to HEADLESS-1
  rig_wait '[ "$(shell_json "[t[\"outputs\"] for t in s[\"toplevels\"] if t[\"id\"] == '"$id"']")" = "[['"'"'HEADLESS-1'"'"']]" ]' 10 ||
    rig_assert_eq "elsewhere" "on HEADLESS-1" "window $id back on HEADLESS-1"
done
# (A window moved off a screen within a second of it going would count.)
sleep 2
rig_output_remove HEADLESS-2
rig_wait '[ -z "$(mirrors)" ]' 10 || rig_assert_eq "$(mirrors)" "" "the mirror goes with its screen"
sleep 2
rig_assert_eq "$(count toast)" 0 "unplugging a mirroring screen: no toast"

# Plugged in again: mirrored as remembered. A wl-mirror that stops by
# itself is started again at once.
rig_output_add HEADLESS-2
MIRROR="/usr/bin/wl-mirror --fullscreen-output HEADLESS-2 HEADLESS-1"
rig_wait '[ "$(mirrors)" = "$MIRROR" ]' 15 || rig_assert_eq "$(mirrors)" "$MIRROR" "mirrored again, as remembered"
pkill -x wl-mirror
rig_wait '[ "$(mirrors)" = "$MIRROR" ]' 10 || rig_assert_eq "$(mirrors)" "$MIRROR" "a stopped wl-mirror starts again"

# ------------------------------------------- Present (the menu bar)
reply="$(call menu_bar@HEADLESS-1 '{"call":"present_set","args":{"on":true}}')"
rig_assert_eq "$(err "$reply")" None "Present"
rig_wait '[ -z "$(mirrors)" ]' 10 || rig_assert_eq "$(mirrors)" "" "presenting extends: no mirror"
expect_on menu_bar "['HEADLESS-1', 'HEADLESS-2']" "a menu bar on each extended screen"
h0="$(held)"
b0="$(banners)"
notify-send -a Slides "Held" "While presenting"
rig_wait '[ "$(held)" -gt "$h0" ]' 5 || rig_assert_eq "$(held)" "more than $h0" "Present on: held increases on notify-send"
sleep 0.5
rig_assert_eq "$(banners)" "$b0" "no banner while presenting"

# The command bar offers "Stop presenting" now.
reply="$(call command_bar '{"call":"search_query","args":{"text":"present","mode":"all"}}')"
titles="$(json_get "$reply" '[i["title"] for g in j["ok"]["groups"] for i in g["items"]]')"
case "$titles" in
  *"'Stop presenting'"*) ;;
  *) rig_assert_eq "$titles" "… 'Stop presenting' …" "the command bar's Stop presenting" ;;
esac
token="$(json_get "$reply" '[i["token"] for g in j["ok"]["groups"] for i in g["items"] if i["title"] == "Stop presenting"][0]')"
reply="$(call command_bar "{\"call\":\"search_open\",\"args\":{\"token\":\"$token\"}}")"
rig_assert_eq "$(err "$reply")" None "Stop presenting"
rig_wait 'notify-send -a Slides "Shown" "Not presenting" && rig_wait "[ \"\$(banners)\" -gt \"$b0\" ]" 1' 10 ||
  rig_assert_eq "$(banners)" "more than $b0" "banners show again"

# And "Present on …" from the command bar.
reply="$(call command_bar '{"call":"search_query","args":{"text":"present","mode":"all"}}')"
token="$(json_get "$reply" '[i["token"] for g in j["ok"]["groups"] for i in g["items"] if i["title"].startswith("Present on ")][0]')"
reply="$(call command_bar "{\"call\":\"search_open\",\"args\":{\"token\":\"$token\"}}")"
rig_assert_eq "$(err "$reply")" None "Present on … from the command bar"
h1="$(held)"
notify-send -a Slides "Held again" "Presenting"
rig_wait '[ "$(held)" -gt "$h1" ]' 5 || rig_assert_eq "$(held)" "more than $h1" "the command bar's Present holds too"

# Its screen unplugged: presenting ends, nothing left mirroring.
rig_output_remove HEADLESS-2
h2="$(held)"
rig_wait 'notify-send -a Slides "After" "Unplugged" && rig_wait "[ \"\$(banners)\" -gt 0 ]" 1' 10 ||
  rig_assert_eq "$(banners)" "a banner" "presenting ends with its screen"
rig_assert_eq "$(held)" "$h2" "nothing more held"
rig_assert_eq "$(mirrors)" "" "no wl-mirror left"

kill -0 "$SHELL_PID" || rig_assert_eq "exited" "running" "the shell"

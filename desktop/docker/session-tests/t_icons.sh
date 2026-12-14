#!/usr/bin/env bash
# Session test: the desktop icons and the wallpaper picker (Task 27,
# design 9.2.1), on the main display's wallpaper, read through AT-SPI.
# - With 30 files in ~/Desktop and one pinned file, the icons are Home,
#   Downloads, the pinned file, Wallpaper, Bin, then exactly the first 24
#   files in name order.
# - A file named "<b>x<" U+2215 "b>" U+202E ".txt" (the brief's "<b>x</b>"+RLO+".txt";
#   a Linux name can't hold "/") shows literally: no bidi override, no markup.
# - DropOnBin (the GTK drop target's own code) moves a file into
#   ~/.local/share/Trash/files and the Bin says "Bin (1)"; home and the
#   Downloads folder are refused.
# - Delete asks "Move {name} to the Bin?": Esc cancels (the file stays),
#   Enter moves it.
# - The Wallpaper icon opens the picker panel; wallpaper_set takes only a
#   bundled name and a screen plugged in now, and writes
#   wallpaper-per-output (or the default); Esc closes the picker.
# - The icons never take the keyboard by themselves: a window being typed
#   into keeps it, also after the icons move.
# - Unplugging the main display moves the icons to the remaining screen.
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

# Built first: cargo keeps the real home.
shell_build
rig_up
export XDG_CONFIG_HOME="$RIG_RUNTIME/config"
mkdir -p "$XDG_CONFIG_HOME/glib-2.0/settings"
# A home of the test's own: its Desktop, Downloads and trash.
export HOME="$RIG_RUNTIME/home"
export XDG_DATA_HOME="$HOME/.local/share"
DESKTOP="$HOME/Desktop"
TRASH="$XDG_DATA_HOME/Trash/files"
mkdir -p "$DESKTOP" "$HOME/Downloads" "$HOME/Documents"
for i in $(seq -w 1 30); do
  printf 'x' >"$DESKTOP/file$i.txt"
done
printf 'plan' >"$HOME/Documents/plan.txt"
gsettings set org.pikkoos.shell pinned-files "['$HOME/Documents/plan.txt', '$HOME/Documents/missing.txt']"

PIKKO_TEST_NO_WALLPAPER=0 shell_start
# A second screen, plugged in after the first (the main display, the first
# one listed, stays HEADLESS-1).
rig_output_add HEADLESS-2

# The shell's buttons in the AT-SPI tree, in order: the icons.
icon_names() {
  rig_atspi_dump | python3 -c '
import json, sys

def walk(n, inside):
    inside = inside or (n["role"] == "application" and "pikko" in n["name"].lower())
    if inside and n["role"] == "button" and n["name"]:
        yield n["name"]
    for c in n.get("children", []):
        yield from walk(c, inside)

print("\n".join(walk(json.load(sys.stdin), False)))'
}
# Every name in the shell's part of the tree, role:name.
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
on() { # KIND: the outputs of the visible surfaces of that kind, sorted
  shell_json "sorted(x['output'] for x in s['surfaces'] if x['kind'] == '$1' and x['visible'])"
}
expect_icons() { # WANT (newline-separated) WHAT
  if ! rig_wait '[ "$(icon_names)" = "$1" ]' 20; then
    tail -30 "$RIG_OUT/shell.log" >&2
    rig_assert_eq "$(icon_names | tr '\n' '|')" "$(tr '\n' '|' <<<"$1")" "$2"
  fi
}
call() { # SURFACE JSON-body -> the Reply
  shell_call_as "$1" "{\"id\":1,\"body\":$2}"
}
err() { json_get "$1" 'j.get("err")'; }

rig_wait '[ "$(on desktop_icons)" = "['"'HEADLESS-1'"']" ]' 30 ||
  rig_assert_eq "$(on desktop_icons)" "['HEADLESS-1']" "the icons are on the main display"

FIXED=$'Home\nDownloads\nplan.txt\nWallpaper\nBin'
FIRST24="$(for i in $(seq -w 1 24); do echo "file$i.txt"; done)"
expect_icons "$FIXED"$'\n'"$FIRST24" "the 5 fixed icons, then exactly the first 24 of 30 files"
rig_assert_eq "$(icon_names | grep -c '^file' || true)" 24 "24 Desktop files shown"

# A hostile name: shown literally, without the right-to-left override.
# A Linux file name can't hold "/": the closing tag's slash is U+2215
# (which looks the same); the name is still markup Pango would read.
python3 -c 'import os, sys; open(os.path.join(sys.argv[1], "<b>x<\u2215b>\u202e.txt"), "w").close()' "$DESKTOP"
HOSTILE_LABEL="$(python3 -c 'print("<b>x<\u2215b>.txt")')"
WITH_HOSTILE="$FIXED"$'\n'"$HOSTILE_LABEL"$'\n'"$(for i in $(seq -w 1 23); do echo "file$i.txt"; done)"
expect_icons "$WITH_HOSTILE" "the new file shows literally, first in name order"
if shell_names | python3 -c 'import sys; sys.exit(0 if "\u202e" in sys.stdin.read() else 1)'; then
  rig_assert_eq "has U+202E" "no U+202E" "the bidi override is gone from the label"
fi

# Dropping a file on the Bin moves it to the trash; the Bin counts it.
rig_assert_eq "$(shell_test DropOnBin "file://$DESKTOP/file01.txt")" 1 "one file binned"
rig_assert_eq "$([ -f "$TRASH/file01.txt" ] && echo trashed)" trashed "file01.txt is in the trash"
rig_assert_eq "$([ -e "$DESKTOP/file01.txt" ] && echo still || echo gone)" gone "file01.txt left the Desktop"
rig_wait 'icon_names | grep -qx "Bin (1)"' 10 ||
  rig_assert_eq "$(icon_names | grep '^Bin' || true)" "Bin (1)" "the Bin says it holds one item"
rig_wait '! icon_names | grep -qx file01.txt' 10 ||
  rig_assert_eq "listed" "gone" "file01.txt's icon goes"

# Never home, its parents or the icons' own folders.
for refused in "file://$HOME" "file://$HOME/Downloads" "file://$DESKTOP" "file:///" "file://$TRASH/file01.txt"; do
  if shell_test DropOnBin "$refused" >/dev/null 2>&1; then
    rig_assert_eq "binned" "refused" "DropOnBin $refused"
  fi
done
rig_assert_eq "$([ -d "$HOME/Downloads" ] && [ -d "$DESKTOP" ] && echo kept)" kept "home's folders stay"

# Delete asks first; Esc cancels and the file stays.
shell_test IconKey file02.txt Delete
rig_wait '[ "$(on bin_confirm)" = "['"'HEADLESS-1'"']" ]' 10 ||
  rig_assert_eq "$(on bin_confirm)" "['HEADLESS-1']" "Delete asks"
rig_wait 'shell_names | grep -qx "label:Move file02.txt to the Bin?"' 10 ||
  rig_assert_eq "$(shell_names | grep Move || true)" "label:Move file02.txt to the Bin?" "the question's words"
rig_key Escape
rig_wait '[ "$(on bin_confirm)" = "[]" ]' 10 ||
  rig_assert_eq "$(on bin_confirm)" "[]" "Esc closes the question"
sleep 0.5
rig_assert_eq "$([ -f "$DESKTOP/file02.txt" ] && echo kept)" kept "Esc keeps the file"
# Enter moves it.
shell_test IconKey file02.txt Delete
rig_wait '[ "$(on bin_confirm)" = "['"'HEADLESS-1'"']" ]' 10 ||
  rig_assert_eq "$(on bin_confirm)" "['HEADLESS-1']" "Delete asks again"
rig_key Return
rig_wait '[ -f "$TRASH/file02.txt" ]' 10 ||
  rig_assert_eq "not trashed" "trashed" "Enter moves file02.txt to the Bin"
rig_wait 'icon_names | grep -qx "Bin (2)"' 10 ||
  rig_assert_eq "$(icon_names | grep '^Bin' || true)" "Bin (2)" "the Bin counts two"
# Delete on a fixed icon asks nothing.
shell_test IconKey Home Delete
sleep 0.5
rig_assert_eq "$(on bin_confirm)" "[]" "Home can't be binned"

# The Wallpaper icon opens the picker on the icons' screen.
shell_test IconKey Wallpaper Return
rig_wait '[ "$(on wallpaper_picker)" = "['"'HEADLESS-1'"']" ]' 20 ||
  rig_assert_eq "$(on wallpaper_picker)" "['HEADLESS-1']" "the picker opens"
r="$(call wallpaper_picker '{"call":"wallpaper_set","args":{"name":"night","output":"HEADLESS-2"}}')"
rig_assert_eq "$(err "$r")" None "night for HEADLESS-2"
rig_assert_eq "$(gsettings get org.pikkoos.shell wallpaper-per-output)" "{'HEADLESS-2': 'night'}" "only that screen's choice"
rig_assert_eq "$(gsettings get org.pikkoos.shell wallpaper)" "'sunrise'" "the default stays"
r="$(call wallpaper_picker '{"call":"wallpaper_set","args":{"name":"dawn","output":null}}')"
rig_assert_eq "$(err "$r")" None "dawn for every screen"
rig_assert_eq "$(gsettings get org.pikkoos.shell wallpaper)" "'dawn'" "the default"
rig_assert_eq "$(gsettings get org.pikkoos.shell wallpaper-per-output)" "@a{ss} {}" "screens plugged in drop their own"
r="$(call wallpaper_picker '{"call":"wallpaper_set","args":{"name":"night","output":"HEADLESS-9"}}')"
rig_assert_eq "$(err "$r")" "That screen isn't connected any more." "a screen not plugged in"
r="$(call wallpaper_picker '{"call":"wallpaper_set","args":{"name":"/etc/passwd","output":null}}')"
rig_assert_eq "$(err "$r")" "That isn't one of Plutos's wallpapers." "not a bundled name"
r="$(call dock '{"call":"wallpaper_set","args":{"name":"night","output":null}}')"
[ "$(err "$r")" != None ] || rig_assert_eq "set" "refused" "only the picker sets the wallpaper"
rig_assert_eq "$(gsettings get org.pikkoos.shell wallpaper)" "'dawn'" "refusals change nothing"
rig_key Escape
rig_wait '[ "$(on wallpaper_picker)" = "[]" ]' 10 ||
  rig_assert_eq "$(on wallpaper_picker)" "[]" "Esc closes the picker"

# The icons never take the keyboard by themselves: a window keeps it.
KEYS="$RIG_RUNTIME/keys.py"
cat >"$KEYS" <<'PY'
import sys

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gio, Gtk

out = sys.argv[1]


def activate(app):
    win = Gtk.ApplicationWindow(application=app, title="Typing here")
    win.set_default_size(400, 200)
    keys = Gtk.EventControllerKey()

    def pressed(_c, keyval, _code, _state):
        with open(out, "a") as f:
            f.write(Gtk.accelerator_name(keyval, 0) + "\n")
        return False

    keys.connect("key-pressed", pressed)
    win.add_controller(keys)
    win.present()


app = Gtk.Application(application_id="org.pikkoos.KeysProbe", flags=Gio.ApplicationFlags.NON_UNIQUE)
app.connect("activate", activate)
app.run([sys.argv[0]])
PY
typed() { tr -d '\n' <"$RIG_OUT/keys.txt" 2>/dev/null || true; }
: >"$RIG_OUT/keys.txt"
rig_spawn python3 "$KEYS" "$RIG_OUT/keys.txt"
rig_wait 'shell_json "[t[\"title\"] for t in s[\"toplevels\"]]" | grep -q "Typing here"' 15
sleep 0.5
rig_type "abc"
rig_wait '[ "$(typed)" = abc ]' 5 || rig_assert_eq "$(typed)" abc "the window keeps the keyboard"

# Unplugging the main display moves the icons (and their input region).
rig_output_remove HEADLESS-1
rig_wait '[ "$(on desktop_icons)" = "['"'HEADLESS-2'"']" ]' 20 ||
  rig_assert_eq "$(on desktop_icons)" "['HEADLESS-2']" "the icons follow the main display"
WANT_AFTER="Home"$'\n'"Downloads"$'\n'"plan.txt"$'\n'"Wallpaper"$'\n'"Bin (2)"$'\n'"$HOSTILE_LABEL"$'\n'"$(for i in $(seq -w 3 25); do echo "file$i.txt"; done)"
expect_icons "$WANT_AFTER" "the same icons on HEADLESS-2"
sleep 0.5
: >"$RIG_OUT/keys.txt"
rig_type "def"
rig_wait '[ "$(typed)" = def ]' 5 || rig_assert_eq "$(typed)" def "the window still has the keyboard after the icons moved"
rig_assert_eq "$(rig_bus_has session org.pikkoos.Shell && echo up)" up "the shell is still running"

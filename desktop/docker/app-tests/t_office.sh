#!/usr/bin/env bash
# App test: Office opens each kind of file in the real app. A document, a
# workbook and a deck, opened as Files opens them (the first starts Office, the
# next two join its window), each get a tab whose editor shows what the file
# holds; nothing is refused (`refused_loads`); and what is then typed and saved
# with Ctrl+S is in that file, and in no other. Then each is closed with
# unsaved changes that are given up, and once Office has gone round its tab
# numbers the same numbers show the files as they are, and save them.
# rig_wait takes its command in single quotes on purpose; it is eval'd later.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh
# shellcheck source=../session-tests/shell.sh
. desktop/docker/session-tests/shell.sh
# shellcheck source=apphost.sh
. desktop/docker/app-tests/apphost.sh
trap rig_down EXIT

for page in office docs sheets slides; do
  if [ ! -f "${PIKKO_UI_DIST:-$PWD/desktop/ui/dist}/apps/$page/index.html" ]; then
    echo "t_office: the UI build has no $page page; run desktop/docker/ui-run.sh npm run build:test" >&2
    exit 1
  fi
done
shell_build
app_build
rig_up
shell_start

# The three files, in this test's own home.
export HOME="$RIG_RUNTIME/home"
DOCS="$HOME/Documents"
DOC="$DOCS/Essay.pikkodoc"
BOOK="$DOCS/Rainfall.pikkosheet"
DECK="$DOCS/Talk.pikkoslides"
mkdir -p "$DOCS"
python3 -I - "$DOC" "$BOOK" "$DECK" <<'PY'
import json, sys, zipfile

def run(text):
    return {"text": text}

def cell(row, col, text):
    return {"row": row, "col": col, "input": text, "fmt": "General", "bold": False}

bodies = [
    {"format_version": 1, "title": "Essay", "page": "A4",
     "blocks": [{"type": "paragraph", "align": "Left", "runs": [run("Leaves make sugar")]}]},
    {"format_version": 1, "title": "Rainfall",
     "sheets": [{"name": "Sheet1", "col_widths": [], "cells": [cell(0, 0, "Monsoon")], "charts": []}]},
    {"format_version": 1, "title": "Talk", "theme": "Plain",
     "slides": [{"layout": "TitleBody", "title": [run("Volcanoes")], "body": [[run("Magma rises")]]}]},
]
for path, body in zip(sys.argv[1:], bodies):
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("body.json", json.dumps(body))
PY

# What a file holds now: every text in it, joined by "|".
in_file() {
  python3 -I - "$1" <<'PY'
import json, sys, zipfile

b = json.loads(zipfile.ZipFile(sys.argv[1]).read("body.json"))
line = lambda runs: "".join(r["text"] for r in runs)
if "blocks" in b:
    out = [line(x.get("runs", [])) for x in b["blocks"]]
elif "sheets" in b:
    out = [c["input"] for s in b["sheets"] for c in sorted(s["cells"], key=lambda c: (c["row"], c["col"]))]
else:
    out = [t for s in b["slides"] for t in (line(s["title"]), *map(line, s["body"]))]
print("|".join(t for t in out if t))
PY
}

# One line per accessible object on screen, "role:name:text", with "*" before
# the one that has the keyboard.
on_screen() {
  python3 - <<'PY'
import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib


def walk(acc, depth=0):
    try:
        text = ""
        t = acc.get_text_iface()
        if t is not None:
            text = Atspi.Text.get_text(t, 0, Atspi.Text.get_character_count(t)).replace("\n", " ")
        mark = "*" if acc.get_state_set().contains(Atspi.StateType.FOCUSED) else ""
        print(f"{mark}{acc.get_role_name()}:{acc.get_name() or ''}:{text}")
        kids = [acc.get_child_at_index(i) for i in range(acc.get_child_count())]
    except GLib.Error:
        return  # it went away meanwhile
    if depth < 64:
        for k in kids:
            if k is not None:
                walk(k, depth + 1)


walk(Atspi.get_desktop(0))
PY
}
shows() { on_screen | grep -qF -- "$1"; }
# (An editor's frame is named "Document: Essay…": not that one.)
has_keys() { on_screen | grep -q -- "^\*[^:]*:$1:\([^ ]\|$\)"; }

# Fails with what there is to see.
fail_seen() {
  rig_shot office-failed || true
  on_screen | head -n 80 >&2 || true
  tail -n 20 "$RIG_OUT/app-office.log" >&2 || true
  echo "pages the window refused to load: $(app_json 's["refused_loads"]')" >&2
  rig_assert_eq "$1" "$2" "$3"
}

# open_file FILE TEXT: opens FILE and waits until its editor shows TEXT.
open_file() {
  if [ -z "$APP_PID" ]; then
    APP_PAGE="" app_start office "$1"
    rig_wait '[ "$(shell_json "[t[\"activated\"] for t in s[\"toplevels\"] if t[\"app_id\"] == \"org.pikkoos.Office\"]")" = "[True]" ]' 30 ||
      fail_seen "$(shell_json 's["toplevels"]')" "Office, activated" "Office has the keyboard"
  else
    "$APP_BIN" office "$1" >>"$RIG_OUT/app-office.log" 2>&1
  fi
  rig_wait "shows '$2'" 60 || fail_seen "not shown" "$2" "$(basename "$1") opens in a tab that shows what it holds"
  rig_assert_eq "$(app_json 's["refused_loads"]')" "[]" "nothing was refused when $(basename "$1") opened"
}

# save_file FILE HOLDS: the tab says not saved; Ctrl+S, and FILE holds HOLDS.
save_file() {
  local name
  name="$(basename "$1")"
  rig_wait 'app_title | grep -qF "(not saved)"' 20 || fail_seen "$(app_title)" "(not saved)" "what is typed in $name is not saved yet"
  rig_key ctrl+s
  rig_wait '! app_title | grep -qF "(not saved)"' 30 || fail_seen "$(app_title)" "${name%.*} - Office" "Ctrl+S saves $name"
  rig_assert_eq "$(in_file "$1")" "$2" "$name holds the edit"
  rig_assert_eq "$(app_title)" "${name%.*} - Office" "and its tab has its name"
}

# ---- a document: typed at the end of its text.
open_file "$DOC" "Leaves make sugar"
rig_wait 'has_keys Document' 20 || fail_seen "no" "the document" "the document has the keyboard"
rig_key ctrl+End
rig_type " from light"
save_file "$DOC" "Leaves make sugar from light"

# ---- a workbook: typed in A2.
open_file "$BOOK" "Monsoon"
rig_wait 'has_keys Spreadsheet' 20 || fail_seen "no" "the grid" "the workbook has the keyboard"
rig_key Down
rig_type "Winter"
rig_key Return
save_file "$BOOK" "Monsoon|Winter"

# ---- a deck: typed in the title's field, reached with Tab. (WebKit names a
# field in a label by the label and what the field holds.)
in_title() { on_screen | grep -q "^\*entry:Title Volcanoes:"; }
open_file "$DECK" "Magma rises"
for _ in $(seq 1 40); do
  in_title && break
  rig_key Tab
  sleep 0.3
done
in_title || fail_seen "no" "the Title field" "Tab reaches the slide's title"
rig_key End
rig_type " erupt"
save_file "$DECK" "Volcanoes erupt|Magma rises"

# ---- all three are open in the one window, and no save reached another's file.
rig_assert_eq "$(app_json 'len(s["windows"])')" 1 "one Office window"
for tab in Essay Rainfall Talk; do
  on_screen | grep -q "^\**page tab:$tab:" || fail_seen "no tab" "$tab" "$tab is open in a tab"
done
rig_assert_eq "$(in_file "$DOC")" "Leaves make sugar from light" "the document has its own text"
rig_assert_eq "$(in_file "$BOOK")" "Monsoon|Winter" "the workbook has its own cells"
rig_assert_eq "$(in_file "$DECK")" "Volcanoes erupt|Magma rises" "the deck has its own slide"
rig_assert_eq "$(app_json 's["refused_loads"]')" "[]" "nothing was refused"

# ---- each tab is closed, and what was typed since is given up ("Don't save").
give_up() {
  local name="$1"
  rig_type "$2"
  rig_key Return
  rig_wait 'app_title | grep -qF "(not saved)"' 20 || fail_seen "$(app_title)" "(not saved)" "$name has unsaved changes"
  rig_key ctrl+w
  rig_wait 'on_screen | grep -q "^\*[^:]*button:Save:"' 20 || fail_seen "no question" "Save changes?" "closing $name asks"
  rig_key Tab
  rig_key Return
  rig_wait '! app_title | grep -qF "$name"' 20 || fail_seen "$(app_title)" "another tab" "Don't save closes $name"
}
give_up Talk " thrown"
rig_wait 'has_keys Spreadsheet' 20 || fail_seen "no" "the grid" "the workbook has the keyboard again"
give_up Rainfall "thrown"
rig_wait 'has_keys Document' 20 || fail_seen "no" "the document" "the document has the keyboard again"
give_up Essay " thrown"
rig_assert_eq "$(app_title)" "Office" "Home shows once every tab is closed"

# ---- round the tab numbers: 24 of them, and three are used.
for n in $(seq 4 24); do
  "$APP_BIN" docs >>"$RIG_OUT/app-office.log" 2>&1
  rig_wait '[ "$(app_title)" = "Untitled - Office" ]' 30 || fail_seen "$(app_title)" "Untitled - Office" "blank document $n opens"
  for _ in $(seq 1 40); do
    [ "$(app_title)" != "Office" ] || break
    rig_key ctrl+w
    sleep 0.3
  done
  rig_assert_eq "$(app_title)" "Office" "blank document $n closes"
done

# ---- the numbers the first two had: the files as they were saved, and theirs alone.
open_file "$DOC" "Leaves make sugar from light"
! shows "thrown" || fail_seen "thrown" "not shown" "the document is the one in its file"
rig_wait 'has_keys Document' 20 || fail_seen "no" "the document" "the document has the keyboard"
rig_key ctrl+End
rig_type " and air"
save_file "$DOC" "Leaves make sugar from light and air"
open_file "$BOOK" "Winter"
! shows "thrown" || fail_seen "thrown" "not shown" "the workbook is the one in its file"
rig_wait 'has_keys Spreadsheet' 20 || fail_seen "no" "the grid" "the workbook has the keyboard"
rig_key Down
rig_key Down
rig_type "Spring"
rig_key Return
save_file "$BOOK" "Monsoon|Winter|Spring"
rig_assert_eq "$(in_file "$DECK")" "Volcanoes erupt|Magma rises" "the deck has what was saved"

echo "office ok"

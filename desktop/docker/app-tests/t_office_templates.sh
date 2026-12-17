#!/usr/bin/env bash
# App test: every template on Office's Home opens in the real app. Each is
# chosen from Home with the keyboard, as a person would: it opens in a tab of
# its own, in its own editor, with its name and what it holds, and not saved.
# The invoice and the budget calculate: their totals show, and change when a
# number does. The files are the ones the package carries
# (desktop/apps/office/data/templates), read from this checkout.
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
# shellcheck source=office.sh
. desktop/docker/app-tests/office.sh
trap rig_down EXIT

office_pages_ready || exit 1
shell_build
app_build
rig_up
shell_start
export HOME="$RIG_RUNTIME/home"
mkdir -p "$HOME/Documents"
export PIKKO_TEMPLATES_DIR="$PWD/desktop/apps/office/data/templates"

titled() { [ "$(app_title)" = "$1" ]; }
on_button() { on_screen | grep -c -- "^\*[^:]*:New $1, from a template:" >/dev/null; }

# from_template WORDS NAME TEXT: on Home, Tab to "New WORDS, from a template"
# and Return; a tab called NAME opens whose editor shows TEXT.
from_template() {
  local words="$1" name="$2" text="$3"
  rig_wait "shows 'New $words, from a template'" 30 || fail_seen "not shown" "$words" "Home offers it"
  for _ in $(seq 1 30); do
    on_button "$words" && break
    rig_key Tab
    sleep 0.3
  done
  on_button "$words" || fail_seen "no" "New $words, from a template" "Tab reaches it"
  rig_key Return
  rig_wait "shows '$text'" 60 || fail_seen "not shown" "$text" "the $words opens in its editor"
  on_screen | grep -c "^\**page tab:$name:" >/dev/null || fail_seen "no tab" "$name" "its tab has its name"
  rig_assert_eq "$(app_title)" "$name - Office" "the window is called after it"
  rig_assert_eq "$(app_json 's["refused_loads"]')" "[]" "nothing was refused when the $words opened"
}

# go_home: Ctrl+Tab goes from the last tab round to Home.
go_home() {
  rig_key ctrl+Tab
  rig_wait 'titled Office' 20 || fail_seen "$(app_title)" "Office" "Ctrl+Tab goes round to Home"
}

# type_at DOWN RIGHT TEXT: from A1, in the cell that many steps away.
type_at() {
  rig_wait 'has_keys Spreadsheet' 20 || fail_seen "no" "the grid" "the workbook has the keyboard"
  for _ in $(seq 1 "$1"); do rig_key Down; done
  for _ in $(seq 1 "$2"); do rig_key Right; done
  rig_type "$3"
  rig_key Return
}

APP_PAGE="" app_start office
rig_wait '[ "$(shell_json "[t[\"activated\"] for t in s[\"toplevels\"] if t[\"app_id\"] == \"org.pikkoos.Office\"]")" = "[True]" ]' 30 ||
  fail_seen "$(shell_json 's["toplevels"]')" "Office, activated" "Office has the keyboard"
rig_wait "shows 'New letter, from a template'" 60 || fail_seen "not shown" "the templates" "Home shows them"
rig_shot office-templates-home

from_template letter Letter "Dear (their name),"
rig_shot template-letter
go_home
from_template CV CV "Education and training"
rig_shot template-cv
go_home

# 2 x 50, 1 x 120 and 3 x 15 with 10% tax; then 4 of the first one (B12).
from_template invoice Invoice "Invoice no."
rig_wait "shows '291.50'" 20 || fail_seen "not shown" "291.50" "the invoice's total"
rig_shot template-invoice
type_at 11 1 4
for sum in 200.00 365.00 36.50 401.50; do
  rig_wait "shows '$sum'" 20 || fail_seen "not shown" "$sum" "four of the first line: the amount, subtotal, tax and total"
done
rig_wait 'titled "Invoice (not saved) - Office"' 20 || fail_seen "$(app_title)" "Invoice (not saved)" "the edit isn't saved anywhere yet"
go_home

# 3200 in, 2500 planned; then 500 is spent on food (C12).
from_template budget Budget "What is left"
for sum in 3200.00 2500.00 700.00; do
  rig_wait "shows '$sum'" 20 || fail_seen "not shown" "$sum" "the budget's sums"
done
rig_shot template-budget
type_at 11 2 500
for sum in -50.00 2700.00; do
  rig_wait "shows '$sum'" 20 || fail_seen "not shown" "$sum" "500 spent on food: over by 50, and what is left"
done
go_home

from_template presentation Presentation "Title of your talk"
rig_shot template-presentation
go_home
from_template essay Essay "Essay title"
rig_shot template-essay

rig_assert_eq "$(app_json 'len(s["windows"])')" 1 "one Office window"
rig_assert_eq "$(find "$HOME/Documents" -type f | wc -l)" 0 "no file was made by opening one"
echo "office templates ok"

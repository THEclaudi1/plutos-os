#!/usr/bin/env bash
# App test: the Bin in Files (design 9.2.2; the shell only purges it and opens
# it, session-tests/t_bin.sh), through Files' bridge calls, with the real
# backend and a real agentd (`--fake-system`: pretend system tools, a pretend
# home).
#   - "free up space" asked and approved from Files moves agentd's fake-home
#     Downloads/setup.deb; the Bin list shows it under "Moved by Pikko", and
#     Put back (agent_undo with that change id) puts it back;
#   - the list: the Bin's items, and an item from before Pikko never goes;
#   - Restore puts an item back where it came from (its .trashinfo goes),
#     never overwrites, and a token works once;
#   - only Files reaches the Bin: other apps are refused files_bin_*;
#   - Empty Bin asks first: a confirm with no question is refused; the
#     question counts the items, in the exact words; the confirm deletes
#     exactly those (not one binned after the question), once per question;
#   - nothing outside the trash is touched.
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

shell_build
app_build
cargo build -q --manifest-path core/Cargo.toml -p agentd
AGENTD_BIN="$PWD/core/target/debug/agentd"

rig_up
# A home of the test's own, with a trash in it.
export HOME="$RIG_RUNTIME/home"
export XDG_DATA_HOME="$HOME/.local/share"
TRASH="$XDG_DATA_HOME/Trash"
OUTSIDE="$RIG_RUNTIME/outside"
mkdir -p "$TRASH/files" "$TRASH/info" "$HOME/Documents" "$OUTSIDE"
printf 'precious' >"$OUTSIDE/keep.txt"

day=86400
now="$(date +%s)"
date_of() { date -d "@$1" +%Y-%m-%dT%H:%M:%S; }
bin_item() { # NAME ORIGINAL SECONDS-AGO
  printf '%s' "$1" >"$TRASH/files/$1"
  printf '[Trash Info]\nPath=%s\nDeletionDate=%s\n' "$2" "$(date_of $((now - $3)))" >"$TRASH/info/$1.trashinfo"
}
# Pikko first started 60 days ago.
mkdir -p "$XDG_STATE_HOME/pikko"
printf '%s\n' $((now - 60 * day)) >"$XDG_STATE_HOME/pikko/first-start"
bin_item before-pikko.txt "$HOME/Documents/before-pikko.txt" $((90 * day))
bin_item plan.txt "$HOME/Documents/plan.txt" $((1 * day))
bin_item notes.txt "$HOME/Documents/notes.txt" $((2 * day))
printf 'x' >"$TRASH/files/unreadable.txt"
printf 'not a trashinfo' >"$TRASH/info/unreadable.txt.trashinfo"
# Files reads the Bin through gvfs (trash:///), which the bus starts with its
# own environment: point that at this test's home first.
gdbus call --session -d org.freedesktop.DBus -o /org/freedesktop/DBus \
  -m org.freedesktop.DBus.UpdateActivationEnvironment \
  "{'HOME': '$HOME', 'XDG_DATA_HOME': '$XDG_DATA_HOME'}" >/dev/null

rig_spawn "$AGENTD_BIN" --fake-system >>"$RIG_OUT/agentd.log" 2>&1
FAKE_HOME="$XDG_RUNTIME_DIR/pikko/fake-home"
rig_wait '[ -S "$XDG_RUNTIME_DIR/pikko/agentd.sock" ] && [ -f "$FAKE_HOME/Downloads/setup.deb" ]' 20 || {
  cat "$RIG_OUT/agentd.log" >&2
  rig_assert_eq "missing" "agentd and its fake home" "agentd started"
}

shell_start
app_start files

n=0
call() { # JSON-body -> the Reply (as Files)
  n=$((n + 1))
  app_call_as files "{\"id\":$n,\"body\":$1}"
}
err() { json_get "$1" 'j.get("err")'; }
names_in() { find "$1" -mindepth 1 -maxdepth 1 -printf '%f\n' | LC_ALL=C sort | tr '\n' ' '; }

# ------------------------------------- free up space, then Put back
r="$(call '{"call":"agent_ask","args":{"text":"free up space"}}')"
rig_assert_eq "$(json_get "$r" '(j["ok"]["kind"], j["ok"]["data"]["kind"])')" "('card', 'needs_approval')" \
  "free up space asks first"
r="$(call "{\"call\":\"agent_approve\",\"args\":{\"id\":\"$(json_get "$r" 'j["ok"]["data"]["id"]')\"}}")"
rig_assert_eq "$(json_get "$r" 'j["ok"]["data"]["kind"]')" done "approved, it is done"
change="$(json_get "$r" 'j["ok"]["data"]["change_id"]')"
rig_assert_eq "$([ -e "$FAKE_HOME/Downloads/setup.deb" ] && echo there || echo moved)" moved \
  "setup.deb was moved"

list="$(call '{"call":"files_bin_list"}')"
rig_assert_eq "$(json_get "$list" '[m["change_id"] for m in j["ok"]["moved"]]')" "['$change']" \
  "the change is under Moved by Plutos"
rig_assert_eq "$(json_get "$list" 'sorted(i["name"] for i in j["ok"]["items"])')" \
  "['before-pikko.txt', 'notes.txt', 'plan.txt', 'unreadable.txt']" "the list"
rig_assert_eq "$(json_get "$list" '[i["goes_in_days"] for i in j["ok"]["items"] if i["name"] == "before-pikko.txt"]')" \
  "[None]" "an item from before Plutos never goes"

r="$(call "{\"call\":\"agent_undo\",\"args\":{\"change_id\":\"$change\"}}")"
rig_assert_eq "$(err "$r")" None "Put back"
rig_wait '[ -f "$FAKE_HOME/Downloads/setup.deb" ]' 30 ||
  rig_assert_eq "missing" "back" "Put back puts setup.deb back in the fake home's Downloads"

# ---------------------------------------------------------- Restore
list="$(call '{"call":"files_bin_list"}')"
token_of() { json_get "$1" "[i[\"token\"] for i in j[\"ok\"][\"items\"] if i[\"name\"] == \"$2\"][0]"; }
printf 'newer' >"$HOME/Documents/notes.txt"
r="$(call "{\"call\":\"files_bin_restore\",\"args\":{\"token\":\"$(token_of "$list" notes.txt)\"}}")"
rig_assert_eq "$(err "$r")" "Something with that name is already there." "Restore never overwrites"
rig_assert_eq "$(cat "$HOME/Documents/notes.txt")" newer "the file there stays"
plan="$(token_of "$list" plan.txt)"
r="$(call "{\"call\":\"files_bin_restore\",\"args\":{\"token\":\"$plan\"}}")"
rig_assert_eq "$(err "$r")" None "plan.txt restores"
rig_assert_eq "$(cat "$HOME/Documents/plan.txt")" plan.txt "plan.txt is back where it came from"
rig_assert_eq "$([ -e "$TRASH/info/plan.txt.trashinfo" ] && echo left || echo gone)" gone "its .trashinfo goes"
r="$(call "{\"call\":\"files_bin_restore\",\"args\":{\"token\":\"$plan\"}}")"
[ "$(err "$r")" != None ] || rig_assert_eq "restored" "refused" "a token works once"

# ------------------------------------------------ only Files reaches it
for other in calculator notes viewer; do
  r="$(app_call_as "$other" '{"id":90,"body":{"call":"files_bin_empty_request"}}')"
  rig_assert_eq "$(err "$r")" "This app can't do that." "$other may not use files_bin_*"
done

# ---------------------------------------------------- Empty, asked first
r="$(call '{"call":"files_bin_empty_confirm"}')"
[ "$(err "$r")" != None ] || rig_assert_eq "emptied" "refused" "no confirm without the question"
rig_assert_eq "$(names_in "$TRASH/files")" \
  "before-pikko.txt notes.txt unreadable.txt " "nothing deleted"
r="$(call '{"call":"files_bin_empty_request"}')"
rig_assert_eq "$(json_get "$r" 'j["ok"]["count"]')" 3 "the question counts 3 items"
rig_assert_eq "$(json_get "$r" 'j["ok"]["message"]')" \
  "Delete 3 items forever? Snapshots don't cover the bin, so this can't be undone." "the question in the exact words"
rig_assert_eq "$(json_get "$r" 'j["ok"]["confirm"] + " / " + j["ok"]["cancel"]')" "Delete forever / Keep them" \
  "its two answers"
# Binned after the question: not one of the items asked about.
bin_item late.txt "$HOME/Documents/late.txt" 10
sleep 0.6
r="$(call '{"call":"files_bin_empty_confirm"}')"
rig_assert_eq "$(err "$r")" None "Delete forever"
rig_assert_eq "$(json_get "$r" 'j["ok"]["count"]')" 3 "three deleted"
rig_assert_eq "$(names_in "$TRASH/files")" "late.txt " "exactly the items asked about went"
rig_assert_eq "$(names_in "$TRASH/info")" "late.txt.trashinfo " "with their .trashinfo"
r="$(call '{"call":"files_bin_empty_confirm"}')"
[ "$(err "$r")" != None ] || rig_assert_eq "again" "refused" "one confirm per question"
rig_assert_eq "$(names_in "$TRASH/files")" "late.txt " "the late item stays"
rig_assert_eq "$(cat "$OUTSIDE/keep.txt")" precious "nothing outside the trash"

echo "files bin ok"

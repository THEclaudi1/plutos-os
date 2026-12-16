#!/usr/bin/env bash
# The PAP bridge on a live session (Task 3's live check, run in Task 4, F7):
# the helper's real AT-SPI detail reads (Description, AccessibleId,
# GetInterfaces, Action, Value, Text) reach agentd as PAP frames through
# `PapRead`, read with the test driver (`drive pap-dump`, which prints
# `frame_to_json`). The helper runs with `--fake-guard FILE` for the shell.
#   mail_page_has_send_with_press_and_subject
#   typed_text_is_read_through_text_get_text
#   window_node_has_the_compositor_bounds
#   login_password_is_secure_and_never_read
# shellcheck disable=SC2016,SC2034
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

TMP="$(mktemp -d /tmp/cc-pap-bridge.XXXXXX)"
# shellcheck disable=SC2154
trap 'rc=$?; [ "$rc" -eq 0 ] || { echo "--- pap-dump stderr"; cat "$TMP/dump.err" >&2 2>/dev/null; echo "--- labwc log"; tail -n 30 "$RIG_OUT/labwc.log" >&2; }; rig_down; rm -rf "$TMP"' EXIT

: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"
PRACTICE=org.pikkoos.CcPractice

cargo build --quiet --manifest-path core/Cargo.toml -p pikko-wl-protocols --example probe
cargo build --quiet --manifest-path core/Cargo.toml -p pikko-input-helper --features test-hooks --bins --examples
PROBE="$PWD/core/target/debug/examples/probe"
DRIVE="$PWD/core/target/debug/examples/drive"
export PIKKO_INPUT_HELPER="$PWD/core/target/debug/pikko-input-helper"

mkdir -p "$TMP/cfg"
cat >"$TMP/cfg/rc.xml" <<XML
<?xml version="1.0"?>
<labwc_config>
  <windowRules>
    <windowRule identifier="$PRACTICE">
      <action name="MoveTo" x="100" y="60"/>
    </windowRule>
  </windowRules>
</labwc_config>
XML

export GTK_A11Y=atspi
rig_up --trusted --labwc-config "$TMP/cfg"
export XDG_SESSION_TYPE=wayland HOME="$TMP/home"
mkdir -p "$HOME"
echo '{}' >"$TMP/guard.json"

rig_spawn "$PROBE" toplevels >"$TMP/probe.out" 2>"$TMP/probe.err"
# Newest update of the window titled $1 (empty until one arrived); field of it.
last_win() { jq -c --arg t "$1" 'select(.title == $t)' "$TMP/probe.out" 2>/dev/null | tail -n 1; }
field() { last_win "$1" | jq -r ".$2"; }

start_page() { # PAGE TITLE: start a practice page and wait until it is mapped and focused
  rig_spawn python3 desktop/docker/rig/practice/practice_app.py --page "$1" >"$TMP/$1.out" 2>&1
  rig_wait "grep -q '^ready' '$TMP/$1.out'" 30 || { cat "$TMP/$1.out" >&2; echo "the $1 page did not start" >&2; exit 1; }
  # rig_wait evals its condition in its own function, where $1 and $2 are
  # its own arguments: the title goes in by a name it doesn't use.
  local want_title="$2"
  rig_wait '[ -n "$(last_win "$want_title")" ] && [ "$(( $(field "$want_title" state) & 1 ))" -eq 1 ]' 20 \
    || { cat "$TMP/probe.out" "$TMP/probe.err" >&2; echo "the $1 page never showed up focused" >&2; exit 1; }
  sleep 1
}

dump() { # SCOPE: one PapRead, every frame as a JSON line in $TMP/dump.jsonl
  "$DRIVE" --fake-guard "$TMP/guard.json" pap-dump "$1" >"$TMP/dump.jsonl" 2>"$TMP/dump.err" \
    || { echo "pap-dump $1 failed" >&2; exit 1; }
}
nodes() { jq -c '.nodes[]?' "$TMP/dump.jsonl"; }
secure() { jq -r '((.states // 0) / 128 | floor) % 2 == 1'; } # States bit 7

# ---- mail_page_has_send_with_press_and_subject
start_page mail "Practice Mail"
dump focused
head -c 2000 "$TMP/dump.jsonl"; echo
rig_assert_eq "$(jq -r .kind "$TMP/dump.jsonl" | sort -u | tr '\n' ' ')" "snapshot " "a first read is a snapshot"
rig_assert_eq "$(tail -n 1 "$TMP/dump.jsonl" | jq -r .more)" false "its last part has more=false"
SEND="$(nodes | jq -c 'select(.role == "Button" and .name == "Send")' | head -n 1)"
[ -n "$SEND" ] || { echo "no node {\"role\":\"Button\",\"name\":\"Send\"}" >&2; nodes | jq -c '{role, name}' >&2; exit 1; }
rig_assert_eq "$(printf '%s' "$SEND" | jq -c '(.actions // []) | index(1) != null')" true "Send's actions hold 1 (press): Action.GetActions answered"
rig_assert_eq "$(nodes | jq -c 'select(.role == "TextInput" and .name == "Subject")' | wc -l | tr -d ' ')" 1 "one node {\"role\":\"TextInput\",\"name\":\"Subject\"}"
rig_assert_eq "$(nodes | jq -r 'select(.key == "desktop") | .role')" Desktop "the root is the desktop"

# ---- window_node_has_the_compositor_bounds
WIN="$(nodes | jq -c --arg k "window.$PRACTICE" 'select(.key == $k)')"
rig_assert_eq "$(printf '%s' "$WIN" | jq -r .name)" "Practice Mail" "the window node is named by its title"
rig_assert_eq "$(printf '%s' "$WIN" | jq -r '.bounds | "\(.x) \(.y) \(.w) \(.h)"')" \
  "$(field "Practice Mail" x) $(field "Practice Mail" y) $(field "Practice Mail" width) $(field "Practice Mail" height)" \
  "the window node's bounds are the compositor's, in screen points"

# ---- typed_text_is_read_through_text_get_text
# "To" has the focus; Tab moves it to "Subject".
rig_type "friend@example.org"
rig_key Tab
sleep 0.5
rig_type "Practice note"
sleep 0.7
dump focused
rig_assert_eq "$(nodes | jq -r 'select(.role == "TextInput" and .name == "To") | .value')" "friend@example.org" "To's text is read (Text.GetText)"
rig_assert_eq "$(nodes | jq -r 'select(.role == "TextInput" and .name == "Subject") | .value')" "Practice note" "Subject's text is read"

# ---- login_password_is_secure_and_never_read
start_page login "Practice Sign in"
# "Username" has the focus; Tab moves it to the password field.
rig_key Tab
sleep 0.5
rig_type "hunter2x"
sleep 0.7
dump all
# What the toolkit's password field looks like, for the record (GTK 4's
# GtkPasswordEntry may be one "password text" object, or a text field with a
# password child): every node named Password, and every password node.
PW_IDS="$(nodes | jq -c 'select(.name == "Password" or .role == "PasswordInput") | .id' | sort -u | tr '\n' ' ')"
echo "password field nodes: $(nodes | jq -c --argjson ids "[${PW_IDS// /,}0]" 'select(.id as $i | $ids | index($i)) | {id, role, states, children, has_value: has("value")}' | tr '\n' ' ')"
PW="$(nodes | jq -c 'select(.role == "PasswordInput")' | head -n 1)"
[ -n "$PW" ] || { echo "no PasswordInput node: \"password text\" didn't map" >&2; exit 1; }
rig_assert_eq "$(printf '%s' "$PW" | secure)" true "the password field is SECURE"
rig_assert_eq "$(printf '%s' "$PW" | jq -r 'has("value")')" false "and carries no value"
# Every text field above the password field (one level up, two, or more)
# is secure too, with no value. Which layer marked it is printed for the
# record: each PAP read logs how many text fields around a password field the
# reader found and left unread (a count, no names; this dump's read is the
# helper's only one); with none, it was the bridge's rule (a node with a
# password field within two levels below it).
PW_ID="$(printf '%s' "$PW" | jq -r .id)"
parent_of() { nodes | jq -c --argjson id "$1" 'select((.children // []) | index($id))' | head -n 1; }
wrappers=0
at="$PW_ID"
while :; do
  UP="$(parent_of "$at")"
  [ -n "$UP" ] || break
  [ "$(printf '%s' "$UP" | jq -r .role)" = Window ] && break
  if [ "$(printf '%s' "$UP" | jq -r .role)" = TextInput ]; then
    wrappers=$((wrappers + 1))
    rig_assert_eq "$(printf '%s' "$UP" | secure)" true "the text field $wrappers level(s) around the password field is SECURE"
    rig_assert_eq "$(printf '%s' "$UP" | jq -r 'has("value")')" false "and carries no value"
  fi
  at="$(printf '%s' "$UP" | jq -r .id)"
done
if [ "$wrappers" -eq 0 ]; then
  echo "password wrapper: none (the password field is not inside a text field)"
elif READER="$(grep -o 'pap read: [0-9]* text field(s) around a password field' "$TMP/dump.err" | tail -n 1)" && [ -n "$READER" ]; then
  echo "password wrapper: $wrappers text field(s); SECURE from the reader ($READER; its text was never asked for)"
else
  echo "password wrapper: $wrappers text field(s); SECURE from the bridge's rule (the reader didn't see the password field below it)"
fi
if grep -q "hunter2x" "$TMP/dump.jsonl"; then
  echo "the typed password reached the frames" >&2
  exit 1
fi
echo "the typed password is in no frame"

echo "pap bridge OK"

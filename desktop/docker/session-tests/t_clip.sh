#!/usr/bin/env bash
# Session test: the command bar's Clipboard, Snippets, Windows and AI chat
# modes (Task 22), through the shell's own bridge calls (CallAs as the
# command bar).
# - wl-copy "hello" (data control, as any app's copy reaches the shell):
#   clip_list lists it.
# - A source offering the password managers' hint (x-kde-passwordManagerHint,
#   as KeePassXC marks a secret) is never read and never listed; the same
#   source without the hint is read and listed.
# - Pinning saves the text to $XDG_DATA_HOME/pikko/clipboard/pins.json, mode
#   0600 in a folder of its own made 0700 (under a shared pikko/ at 0755, as
#   agentd makes it); unpinned text is never written. After the
#   shell restarts, the pinned item is back and the earlier unpinned ones
#   are gone.
# - clip_copy puts an item back on the clipboard: wl-paste reads it from the
#   shell. An id not in the history is refused.
# - A snippet is saved ($XDG_CONFIG_HOME/pikko/snippets.json, 0600), found
#   by search and "pasted": wl-paste reads its text.
# - Windows mode lists an app window by its title; Close closes it.
# - A selection whose app never answers (a hung app) holds up nothing else:
#   with the read allowed 6 s (PIKKO_CLIP_READ_TIMEOUT_MS, test hooks only),
#   closing a window and the next copy still happen at once.
# - AI chat answers in the bar (here: the assistant isn't running).
# - Nothing copied reaches the shell's log.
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

shell_build
rig_up
export XDG_CONFIG_HOME="$RIG_RUNTIME/config"
export XDG_DATA_HOME="$RIG_RUNTIME/data"
# agentd usually makes ~/.local/share/pikko first, shared, at 0755.
mkdir -p "$XDG_DATA_HOME/pikko"
chmod 755 "$XDG_DATA_HOME/pikko"
# Test hooks only: a read of the selection may take 6 s (500 ms otherwise).
export PIKKO_CLIP_READ_TIMEOUT_MS=6000
shell_start

call() { shell_call_as command_bar "{\"id\":1,\"body\":$1}"; }
err_of() { json_get "$1" 'j["err"]'; }
clips() { call '{"call":"clip_list"}'; }
# The titles of the clipboard history, one per line.
titles() { json_get "$(clips)" '"\n".join(i["title"] for i in (j["ok"] or {"items": []})["items"])'; }
listed() { titles | grep -qxF -- "$1"; }
id_of() { json_get "$(clips)" "[i['id'] for i in j['ok']['items'] if i['title'] == '$1'][0]"; }
paste() { timeout 3 wl-paste --no-newline 2>/dev/null; }
mode_of() { stat -c %a "$1"; }

# --------------------------------------------------- the shell watches it
if ! rig_wait '[ "$(err_of "$(clips)")" = None ]' 20; then
  tail -20 "$RIG_OUT/shell.log" >&2 || true
  rig_assert_eq "$(err_of "$(clips)")" None "the command bar can list the clipboard"
fi
wl-copy "hello"
rig_wait 'listed hello' 10 || rig_assert_eq "$(titles)" "hello" "wl-copy hello is listed"

# --------------------------------------------------- password managers
SENDS="$RIG_OUT/clip-source.sends"
: >"$SENDS"
rig_spawn python3 -I "$PWD/desktop/docker/rig/clip_source.py" "hunter2-secret" "$SENDS" --hint \
  >"$RIG_OUT/clip-source-hint.out" 2>&1
rig_wait 'grep -qx ready "$RIG_OUT/clip-source-hint.out"' 10 ||
  { cat "$RIG_OUT/clip-source-hint.out" >&2; rig_assert_eq "not set" "set" "the password manager's selection"; }
# A later copy is listed: the shell has seen the secret's selection by then
# (selections come to it in order).
wl-copy "after the secret"
rig_wait 'listed "after the secret"' 10 || rig_assert_eq "$(titles)" "after the secret" "the next copy is listed"
if listed "hunter2-secret"; then
  rig_assert_eq "listed" "not listed" "a selection with the password managers' hint"
fi
rig_assert_eq "$(cat "$SENDS")" "" "the secret was never read"
# Control: the same source without the hint is read, and listed.
rig_spawn python3 -I "$PWD/desktop/docker/rig/clip_source.py" "from the source" "$SENDS" \
  >"$RIG_OUT/clip-source-plain.out" 2>&1
rig_wait 'listed "from the source"' 10 || rig_assert_eq "$(titles)" "from the source" "the source without the hint is listed"
rig_assert_eq "$(cat "$SENDS")" "send text/plain;charset=utf-8" "read once, as text"

# ------------------------------------------------------------------ pins
hello="$(id_of hello)"
rig_assert_eq "$(err_of "$(call "{\"call\":\"clip_pin\",\"args\":{\"id\":$hello,\"on\":true}}")")" None "pin hello"
PINS="$XDG_DATA_HOME/pikko/clipboard/pins.json"
rig_wait '[ -f "$PINS" ]' 5 || rig_assert_eq "missing" "$PINS" "pinned text is saved"
rig_assert_eq "$(mode_of "$PINS")" 600 "the pins file is the user's alone"
rig_assert_eq "$(mode_of "$(dirname "$PINS")")" 700 "its own folder, made by the shell, too"
rig_assert_eq "$(mode_of "$XDG_DATA_HOME/pikko")" 755 "the shared folder is left as it was"
grep -q hello "$PINS" || rig_assert_eq "$(cat "$PINS")" "hello" "the pinned text is in it"
if grep -q -e "after the secret" -e "from the source" "$PINS"; then
  rig_assert_eq "$(cat "$PINS")" "hello only" "unpinned text stays in memory"
fi
rig_assert_eq "$(json_get "$(clips)" '[i["title"] for i in j["ok"]["items"] if i["pinned"]]')" "['hello']" \
  "listed as pinned (first)"

# -------------------------------------------------------- copy it back
rig_assert_eq "$(err_of "$(call "{\"call\":\"clip_copy\",\"args\":{\"id\":$hello}}")")" None "copy hello back"
rig_wait '[ "$(paste)" = hello ]' 5 || rig_assert_eq "$(paste)" "hello" "wl-paste reads it from the shell"
rig_assert_eq "$(err_of "$(call '{"call":"clip_copy","args":{"id":99999}}')")" \
  "That item is no longer in the clipboard history." "an id not in the history"

# --------------------------------------------------------------- snippets
reply="$(call '{"call":"snippet_save","args":{"short":"addr","text":"12 Main St"}}')"
rig_assert_eq "$(err_of "$reply")" None "save a snippet"
snippet="$(json_get "$reply" 'j["ok"]')"
SNIPPETS="$XDG_CONFIG_HOME/pikko/snippets.json"
rig_assert_eq "$(mode_of "$SNIPPETS")" 600 "the snippets file is the user's alone"
found="$(call '{"call":"search_query","args":{"text":"main","mode":"snippets"}}')"
rig_assert_eq "$(json_get "$found" '[s["short"] for s in j["ok"]["items"]]')" "['addr']" "found by its text"
rig_assert_eq "$(err_of "$(call "{\"call\":\"snippet_copy\",\"args\":{\"id\":$snippet}}")")" None "paste the snippet"
rig_wait '[ "$(paste)" = "12 Main St" ]' 5 || rig_assert_eq "$(paste)" "12 Main St" "wl-paste reads the snippet"

# ---------------------------------------------------------------- windows
rig_spawn python3 "$PWD/desktop/docker/rig/testapp.py" "Clip test window" >"$RIG_OUT/testapp.log" 2>&1
win_titles() { json_get "$(call '{"call":"windows_list"}')" '[w["title"] for w in j["ok"]["windows"]]'; }
rig_wait '[ "$(win_titles)" = "['"'"'Clip test window'"'"']" ]' 20 ||
  rig_assert_eq "$(win_titles)" "['Clip test window']" "Windows mode lists the window"
win="$(json_get "$(call '{"call":"windows_list"}')" 'j["ok"]["windows"][0]["id"]')"
rig_assert_eq "$(err_of "$(call "{\"call\":\"windows_act\",\"args\":{\"id\":$win,\"action\":\"close\"}}")")" None "Close"
rig_wait '[ "$(win_titles)" = "[]" ]' 10 || rig_assert_eq "$(win_titles)" "[]" "the window closed"

# ------------------------------------------- a hung app holds up nothing
rig_spawn python3 "$PWD/desktop/docker/rig/testapp.py" "Stall test window" >"$RIG_OUT/testapp-stall.log" 2>&1
rig_wait '[ "$(win_titles)" = "['"'"'Stall test window'"'"']" ]' 20 ||
  rig_assert_eq "$(win_titles)" "['Stall test window']" "a window to close"
win="$(json_get "$(call '{"call":"windows_list"}')" 'j["ok"]["windows"][0]["id"]')"
STALLS="$RIG_OUT/clip-source-stall.sends"
: >"$STALLS"
rig_spawn python3 -I "$PWD/desktop/docker/rig/clip_source.py" "never sent" "$STALLS" --stall \
  >"$RIG_OUT/clip-source-stall.out" 2>&1
# The shell is reading it now (and the app will never answer).
rig_wait '[ -s "$STALLS" ]' 10 || rig_assert_eq "no read" "a read" "the shell reads the hung app's selection"
rig_assert_eq "$(err_of "$(call "{\"call\":\"windows_act\",\"args\":{\"id\":$win,\"action\":\"close\"}}")")" None \
  "Close while a read hangs"
rig_wait '[ "$(win_titles)" = "[]" ]' 2 ||
  rig_assert_eq "$(win_titles)" "[]" "the window closes at once while the clipboard read hangs"
wl-copy "after the stall"
rig_wait 'listed "after the stall"' 3 ||
  rig_assert_eq "$(titles)" "after the stall" "the next copy is listed at once while the old read hangs"
# The hung read ends later; the older selection never goes over the newer.
sleep 1
rig_assert_eq "$(json_get "$(clips)" '[i["title"] for i in j["ok"]["items"] if not i["pinned"]][0]')" \
  "after the stall" "still the newest (after the pinned one)"
if listed "never sent"; then
  rig_assert_eq "listed" "not listed" "the hung app's selection"
fi

# ---------------------------------------------------------------- AI chat
answer="$(call '{"call":"agent_ask","args":{"text":"hello there"}}')"
rig_assert_eq "$(json_get "$answer" 'j["ok"]["kind"]')" "assistant_off" "AI chat answers in the bar"

# ------------------------------------------------- pins survive a restart
kill "$SHELL_PID"
wait "$SHELL_PID" 2>/dev/null || true
cp "$RIG_OUT/shell.log" "$RIG_OUT/shell-first.log"
shell_start
if ! rig_wait '[ "$(err_of "$(clips)")" = None ]' 20; then
  rig_assert_eq "$(err_of "$(clips)")" None "the restarted shell lists the clipboard"
fi
# Pinned: back. Unpinned: gone (the clipboard's current content, still
# held by wl-copy, is read again as the shell starts).
rig_assert_eq "$(json_get "$(clips)" '[(i["title"], i["pinned"]) for i in j["ok"]["items"] if i["pinned"]]')" \
  "[('hello', True)]" "after a restart: the pinned item is back"
for gone in "after the secret" "from the source"; do
  if listed "$gone"; then
    rig_assert_eq "listed" "gone" "after a restart: unpinned '$gone'"
  fi
done

# ------------------------------------------------------------ the log
if grep -q -e hello -e hunter2 -e "after the secret" -e "from the source" -e "12 Main St" \
  "$RIG_OUT/shell-first.log" "$RIG_OUT/shell.log"; then
  rig_assert_eq "in the log" "not in the log" "clipboard contents"
fi
kill -0 "$SHELL_PID" || rig_assert_eq "exited" "running" "the shell"

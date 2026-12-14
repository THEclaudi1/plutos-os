#!/usr/bin/env bash
# App test: the Terminal window (Task 17). pikko-terminal is one undecorated
# window whose State() (test hooks) reads the focused pane's rows. Covers:
# the toplevel and its bus name, every State field's initial value, typing,
# splits and tabs, Alt+arrows, the OSC 7 folder for a new tab, OSC 8 and plain
# links (http and https only), Tamil and emoji through Feed, search with wrap,
# the fixed command line (-e is refused with 2), bash as a non-login
# interactive shell with PIKKO_TERMINAL=1, and zsh as a chosen profile.
# rig_wait takes its command in single quotes on purpose; it is eval'd later.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh
# shellcheck source=terminal.sh
. desktop/docker/app-tests/terminal.sh
trap rig_down EXIT

rig_up
term_build

# The command line is fixed: no -e, no command (5.3.2).
for bad in "-e ls" "ls" "--command=ls" "--profile"; do
  rc=0
  # shellcheck disable=SC2086 # the words are the arguments
  "$TERM_BIN" $bad >/dev/null 2>&1 || rc=$?
  rig_assert_eq "$rc" 2 "pikko-terminal $bad exits 2"
done

# Profiles: bash by default, zsh when chosen.
zsh_path="$(command -v zsh)"
grep -qx "$zsh_path" /etc/shells || { echo "$zsh_path is not in /etc/shells" >&2; exit 1; }
mkdir -p "$RIG_OUT/config/pikko"
python3 - "$RIG_OUT/config/pikko/terminal.json" "$zsh_path" <<'PY'
import json
import sys

def profile(pid, name, shell):
    return {"id": pid, "name": name, "shell": shell, "font": "IBM Plex Mono", "size": 11,
            "scheme": "dark", "start_dir": None, "copy_on_select": False}

cfg = {"profiles": [profile("bash", "Bash", "/bin/bash"), profile("zsh", "Zsh", sys.argv[2])],
       "default_profile": "bash"}
json.dump(cfg, open(sys.argv[1], "w"))
PY

# shellcheck disable=SC2119 # no arguments: the default profile
term_start
rig_wait 'term_ready' 30 || { term_state; cat "$RIG_OUT/terminal.log"; exit 1; }

# The toplevel's app id is the GApplication id, which owns this bus name.
rig_bus_has session org.pikkoos.Terminal || { echo "org.pikkoos.Terminal is not on the bus" >&2; exit 1; }

# The first State(): every field, with its initial value.
rig_assert_eq "$(term_json 'sorted(s.keys())')" \
  "['bar', 'bars', 'broadcast', 'card', 'cols', 'commands_run', 'decorated', 'guard_timeouts', 'integration', 'last_line', 'last_title', 'marks', 'panes', 'pids', 'pty_bytes_fed', 'rows', 'tabs']" \
  "State() has every field"
rig_assert_eq "$(term_json '(s["tabs"], s["panes"], s["decorated"], s["integration"], s["marks"], s["last_line"], s["commands_run"], s["pty_bytes_fed"], s["guard_timeouts"], s["bar"])')" \
  "(1, 1, False, [True], [0], '', 0, 0, 0, None)" "initial State() values"
rig_assert_eq "$(term_json 'len(s["pids"]) == 1 and s["pids"][0] > 0 and s["cols"] > 20')" True "a shell pid and a width"

# Typing reaches the shell.
rig_type 'echo ok-$((6*7))'
rig_key Return
rig_wait 'term_has_row "^ok-42$"' 10 || { term_state; exit 1; }

# bash: PIKKO_TERMINAL=1, interactive, not a login shell.
rig_type 'echo pt-$PIKKO_TERMINAL-x; shopt -q login_shell && echo sh-login || echo sh-notlogin; echo flags-$-'
rig_key Return
rig_wait 'term_has_row "^sh-notlogin$"' 10 || { term_state; exit 1; }
term_has_row '^pt-1-x$' || { echo "PIKKO_TERMINAL is not 1" >&2; exit 1; }
term_has_row '^flags-.*i' || { echo "bash is not interactive" >&2; exit 1; }

# Search: finds ok-42, wraps, Esc closes and returns focus.
rig_key ctrl+shift+f
rig_wait '[ "$(term_search | python3 -c "import json,sys; print(json.load(sys.stdin)[\"open\"])")" = True ]' 10 ||
  { term_search; exit 1; }
rig_type 'ok-42'
rig_wait '[ "$(term_search | python3 -c "import json,sys; print(json.load(sys.stdin)[\"selected\"])")" = ok-42 ]' 10 ||
  { term_search; exit 1; }
rig_assert_eq "$(term_search | python3 -c 'import json,sys; j=json.load(sys.stdin); print((j["found"], j["wrapped"]))')" \
  "(True, False)" "the first match is not a wrap"
rig_key Return
rig_wait '[ "$(term_search | python3 -c "import json,sys; print(json.load(sys.stdin)[\"wrapped\"])")" = True ]' 10 ||
  { term_search; exit 1; }
rig_key Escape
rig_wait '[ "$(term_search | python3 -c "import json,sys; print(json.load(sys.stdin)[\"open\"])")" = False ]' 10 ||
  { term_search; exit 1; }
rig_type 'echo back-$((1+1))'
rig_key Return
rig_wait 'term_has_row "^back-2$"' 10 || { echo "focus did not return to the terminal" >&2; term_state; exit 1; }

# Splits (Ctrl+Shift+E), Alt+arrows, and closing a pane when its shell exits.
rig_key ctrl+shift+e
rig_wait '[ "$(term_json "s[\"panes\"]")" = 2 ]' 10 || { term_state; exit 1; }
rig_key alt+Left
rig_wait 'term_has_row "^ok-42$"' 10 || { echo "Alt+Left did not move to the first pane" >&2; term_state; exit 1; }
rig_key alt+Right
rig_type 'exit'
rig_key Return
rig_wait '[ "$(term_json "s[\"panes\"]")" = 1 ]' 10 || { term_state; exit 1; }
rig_key ctrl+shift+o
rig_wait '[ "$(term_json "s[\"panes\"]")" = 2 ]' 10 || { term_state; exit 1; }
rig_type 'exit'
rig_key Return
rig_wait '[ "$(term_json "s[\"panes\"]")" = 1 ]' 10 || { term_state; exit 1; }

# cd /tmp, then a new tab (Ctrl+Shift+T) starts in /tmp.
rig_type 'cd /tmp'
rig_key Return
rig_wait 'term_has_row ":/tmp[$]$"' 10 || { term_state; exit 1; }
rig_key ctrl+shift+t
rig_wait '[ "$(term_json "s[\"tabs\"]")" = 2 ]' 10 || { term_state; exit 1; }
rig_wait 'term_ready' 15
rig_type 'echo cwd-$PWD'
rig_key Return
rig_wait 'term_has_row "^cwd-/tmp$"' 10 || { echo "the new tab did not start in /tmp" >&2; term_state; exit 1; }

# Links: an OSC 8 hyperlink and a plain URL open; file: and javascript: do not.
rig_type "clear; printf '\\e]8;;https://example.com\\a link\\e]8;;\\a\\n\\e]8;;file:///etc/passwd\\a bad1\\e]8;;\\a\\n\\e]8;;javascript:alert(1)\\a bad2\\e]8;;\\a\\n'; echo see https://example.org/x ok"
rig_key Return
rig_wait 'term_has_row "^see https://example.org/x ok$"' 10 || { term_state; exit 1; }
PANE=1
row="$(term_row_of ' link')"
[ -n "$row" ] || { term_state; echo "no row for the OSC 8 link" >&2; exit 1; }
rig_assert_eq "$(term_link "$PANE" 2 "$row")" "https://example.com" "an OSC 8 https link opens"
row="$(term_row_of ' bad1')"
rig_assert_eq "$(term_link "$PANE" 2 "$row")" "" "a file: link does not open"
row="$(term_row_of ' bad2')"
rig_assert_eq "$(term_link "$PANE" 2 "$row")" "" "a javascript: link does not open"
row="$(term_row_of 'see https://example.org/x ok')"
rig_assert_eq "$(term_link "$PANE" 8 "$row")" "https://example.org/x" "a plain URL opens"
rig_assert_eq "$(term_link "$PANE" 1 "$row")" "" "plain words are not links"

# Tamil and an emoji through Feed arrive unbroken.
term_feed "$PANE" "echo தமிழ் 😀 ok"
rig_key Return
rig_wait 'term_has_row "^தமிழ் 😀 ok$"' 10 || { term_state; echo "Tamil or the emoji was broken" >&2; exit 1; }
[ "$(term_json 's["pty_bytes_fed"] > 0')" = True ] || { echo "Feed was not counted" >&2; exit 1; }

# Zoom does not break anything (Ctrl+plus, Ctrl+minus, Ctrl+0).
rig_key ctrl+plus
rig_key ctrl+minus
rig_key ctrl+0

# zsh when a profile asks for it: a second launch opens a window in this process.
rig_spawn "$TERM_BIN" --profile zsh >"$RIG_OUT/terminal-zsh.log" 2>&1
rig_wait '[ "$(term_json "s[\"tabs\"]")" = 1 ] && term_ready' 30 || { term_state; cat "$RIG_OUT/terminal-zsh.log"; exit 1; }
rig_type 'echo zv-${ZSH_VERSION%%.*}-x; [[ -o login ]] && echo z-login || echo z-notlogin; echo zpt-$PIKKO_TERMINAL'
rig_key Return
rig_wait 'term_has_row "^z-notlogin$"' 10 || { term_state; exit 1; }
term_has_row '^zv-[0-9]+-x$' || { echo "the shell is not zsh" >&2; term_state; exit 1; }
term_has_row '^zpt-1$' || { echo "PIKKO_TERMINAL is not 1 in zsh" >&2; exit 1; }
rig_assert_eq "$(term_json 's["decorated"]')" False "every window is undecorated"

echo "terminal ok"

# Plutos Terminal shell integration for bash. Sourced last by ./bashrc.
#
# Talks to the Terminal only through the FIFO named by PIKKO_TERMINAL_FIFO,
# with the pane's nonce on every line. The command text is never sent, only
# its length. Nothing here changes what the person types or runs.

# Interactive bash only, once.
case $- in *i*) ;; *) return 0 2>/dev/null ;; esac
[ -n "${__pikko_loaded-}" ] && return 0
__pikko_loaded=1

# The two values live in plain shell variables, never exported.
if [ -n "${PIKKO_TERMINAL_FIFO-}" ]; then
  __pikko_fifo=$PIKKO_TERMINAL_FIFO
  __pikko_nonce=${PIKKO_TERMINAL_NONCE-}
  unset PIKKO_TERMINAL_FIFO PIKKO_TERMINAL_NONCE
fi
# Without them there is nothing to report to.
[ -n "${__pikko_fifo-}" ] && [ -n "${__pikko_nonce-}" ] || return 0

# One line to the FIFO. Only a real FIFO: a missing path must never be
# created as a plain file.
__pikko_send() {
  [ -p "$__pikko_fifo" ] || return 0
  printf 'v1 %s %s\n' "$__pikko_nonce" "$1" >"$__pikko_fifo" 2>/dev/null
}

# Milliseconds from the shell's clock (bash 5 has EPOCHREALTIME).
__pikko_now_ms() {
  if [ -n "${EPOCHREALTIME-}" ]; then
    local t=${EPOCHREALTIME/[.,]/}
    __pikko_ms=$((t / 1000))
  else
    __pikko_ms=$((SECONDS * 1000))
  fi
}

# The working directory as an OSC 7 address (the Terminal's new tabs use it).
__pikko_osc7() {
  local LC_ALL=C i c out=""
  for ((i = 0; i < ${#PWD}; i++)); do
    c="${PWD:i:1}"
    case "$c" in
      [a-zA-Z0-9/._~-]) out+="$c" ;;
      *) printf -v c '%%%02X' "'$c"; out+="$c" ;;
    esac
  done
  printf '\033]7;file://%s%s\a' "${HOSTNAME:-localhost}" "$out"
}

# The git branch of the working folder, found by walking up to a `.git` and reading
# its `HEAD` file: no `git` is run, so a huge repository costs nothing and nothing can
# hang on one. Only a plain-file HEAD is read. Sent as `git <branch>` or `git -`.
__pikko_git() {
  local d=$PWD i=0 head="" line b=-
  while ((i < 40)); do
    if [ -d "$d/.git" ]; then
      head="$d/.git/HEAD"
      break
    elif [ -f "$d/.git" ]; then
      # A worktree or submodule: ".git" is a file naming the real folder.
      IFS= read -r line <"$d/.git" 2>/dev/null
      case $line in
        "gitdir: "/*) head="${line#gitdir: }/HEAD" ;;
        "gitdir: "*) head="$d/${line#gitdir: }/HEAD" ;;
      esac
      break
    fi
    [ "$d" = / ] && break
    d=${d%/*}
    [ -n "$d" ] || d=/
    i=$((i + 1))
  done
  if [ -n "$head" ] && [ -f "$head" ]; then
    line=""
    IFS= read -r line <"$head" 2>/dev/null
    case $line in
      "ref: refs/heads/"*) b=${line#ref: refs/heads/} ;;
      '' | *[!0-9a-f]*) b=- ;;
      *) b=${line:0:7} ;;
    esac
    case $b in
      '' | *[!A-Za-z0-9._/+@-]*) b=- ;;
    esac
    ((${#b} > 100)) && b=-
  fi
  __pikko_send "git $b"
}

__pikko_ran=0
__pikko_armed=0
__pikko_started=0

# First in PROMPT_COMMAND, so $? is still the command's exit code.
__pikko_precmd() {
  local ec=$?
  # A prompt that ended with no command (empty Enter, Ctrl+C, Ctrl+D) leaves
  # the trap armed; disarm so it cannot report a command that never ran.
  __pikko_armed=0
  if [ "$__pikko_ran" = 1 ]; then
    __pikko_now_ms
    local took=$((__pikko_ms - __pikko_started))
    ((took < 0)) && took=0
    __pikko_send "done $ec $took"
    __pikko_ran=0
  fi
  __pikko_send "cwd $(printf %s "$PWD" | base64 -w0 2>/dev/null)"
  __pikko_osc7
  __pikko_git
  __pikko_send "prompt"
  return "$ec"
}

# Last in PROMPT_COMMAND: from here a command the person runs is a Command.
__pikko_arm() {
  local ec=$?
  __pikko_armed=1
  return "$ec"
}

# The DEBUG trap: runs before each simple command; only the first one after
# a prompt is the person's command line.
__pikko_debug() {
  # $1 is the length of the command about to run, taken in the trap itself.
  # $2 is the command text, used only to skip our own prompt hook (the trap
  # fires on the __pikko_precmd call itself, before it can disarm). The typed-line report
  # (bind -x) is skipped too: it is not a command, and reporting it would show a command
  # that never ran whenever the Enter check holds a line back.
  if [ "$__pikko_armed" = 1 ] && [ -z "${COMP_LINE-}" ] && [ "${2-}" != __pikko_precmd ] && [ "${2-}" != __pikko_line ]; then
    __pikko_armed=0
    __pikko_ran=1
    __pikko_now_ms
    __pikko_started=$__pikko_ms
    __pikko_send "command $1"
  fi
  return "$ec"
}

# Keep a DEBUG trap the person already had.
__pikko_prev_debug=""
__pikko_grab_trap() {
  eval "set -- $(trap -p DEBUG)"
  __pikko_prev_debug=${2-}
}
__pikko_grab_trap
unset -f __pikko_grab_trap
__pikko_trap() {
  local ec=$?
  __pikko_debug "$1" "$2"
  if [ -n "$__pikko_prev_debug" ]; then
    eval "$__pikko_prev_debug"
  fi
  return "$ec"
}
trap '__pikko_trap ${#BASH_COMMAND} "$BASH_COMMAND"' DEBUG

case "$(declare -p PROMPT_COMMAND 2>/dev/null)" in
  "declare -a"*)
    PROMPT_COMMAND=(__pikko_precmd "${PROMPT_COMMAND[@]}" __pikko_arm)
    ;;
  *)
    # shellcheck disable=SC2178,SC2128 # the other branch handled the array form
    PROMPT_COMMAND="__pikko_precmd${PROMPT_COMMAND:+;$PROMPT_COMMAND};__pikko_arm"
    ;;
esac

# The typed-line report: ESC [ 2 7 0 0 1 ~ sends the first 2900 bytes of the
# line being edited and changes nothing.
__pikko_line() {
  local LC_ALL=C
  local line=$READLINE_LINE trunc=0 n i b need
  n=${#line}
  if ((n > 2900)); then
    line=${line:0:2900}
    trunc=1
    n=2900
    # Never cut a character in half: drop an incomplete tail.
    for ((i = 1; i <= 3 && i <= n; i++)); do
      printf -v b '%d' "'${line:n-i:1}"
      ((b < 0)) && ((b += 256))
      if ((b >= 192)); then
        if ((b >= 240)); then need=4; elif ((b >= 224)); then need=3; else need=2; fi
        ((i < need)) && line=${line:0:n-i}
        break
      elif ((b < 128)); then
        break
      fi
    done
  fi
  __pikko_send "line $(printf %s "$line" | base64 -w0 2>/dev/null) $trunc"
}
bind -x '"\e[27001~": __pikko_line' 2>/dev/null

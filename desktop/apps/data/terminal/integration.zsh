# Plutos Terminal shell integration for zsh. Sourced last by zdotdir/.zshrc.
#
# Talks to the Terminal only through the FIFO named by PIKKO_TERMINAL_FIFO,
# with the pane's nonce on every line. The command text is never sent, only
# its length. Nothing here changes what the person types or runs.

[[ -o interactive ]] || return 0
[[ -n ${__pikko_loaded-} ]] && return 0
typeset -g __pikko_loaded=1

# The two values live in plain shell variables, never exported.
if [[ -n ${PIKKO_TERMINAL_FIFO-} ]]; then
  typeset -g __pikko_fifo=$PIKKO_TERMINAL_FIFO __pikko_nonce=${PIKKO_TERMINAL_NONCE-}
  unset PIKKO_TERMINAL_FIFO PIKKO_TERMINAL_NONCE
fi
[[ -n ${__pikko_fifo-} && -n ${__pikko_nonce-} ]] || return 0
typeset +x __pikko_fifo __pikko_nonce

zmodload zsh/datetime 2>/dev/null

# One line to the FIFO. Only a real FIFO: a missing path must never be
# created as a plain file.
__pikko_send() {
  [[ -p $__pikko_fifo ]] || return 0
  print -r -- "v1 $__pikko_nonce $1" >"$__pikko_fifo" 2>/dev/null
}

__pikko_now_ms() {
  if [[ -n ${EPOCHREALTIME-} ]]; then
    typeset -gi __pikko_ms=$(( EPOCHREALTIME * 1000 ))
  else
    typeset -gi __pikko_ms=$(( SECONDS * 1000 ))
  fi
}

__pikko_b64() {
  print -rn -- "$1" | base64 -w0 2>/dev/null
}

# The working directory as an OSC 7 address (the Terminal's new tabs use it).
__pikko_osc7() {
  emulate -L zsh
  local LC_ALL=C out="" c i
  for ((i = 1; i <= ${#PWD}; i++)); do
    c="${PWD[i]}"
    case "$c" in
      [a-zA-Z0-9/._~-]) out+="$c" ;;
      *) out+="$(printf '%%%02X' "'$c")" ;;
    esac
  done
  printf '\033]7;file://%s%s\a' "${HOST:-localhost}" "$out"
}

# The git branch of the working folder, found by walking up to a `.git` and reading
# its `HEAD` file: no `git` is run, so a huge repository costs nothing and nothing can
# hang on one. Only a plain-file HEAD is read. Sent as `git <branch>` or `git -`.
__pikko_git() {
  emulate -L zsh
  local d=$PWD i=0 head="" line b=-
  while ((i < 40)); do
    if [ -d "$d/.git" ]; then
      head="$d/.git/HEAD"
      break
    elif [ -f "$d/.git" ]; then
      # A worktree or submodule: ".git" is a file naming the real folder.
      IFS= read -r line <"$d/.git" 2>/dev/null
      case $line in
        "gitdir: /"*) head="${line#gitdir: }/HEAD" ;;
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
      *) b=${line[1,7]} ;;
    esac
    case $b in
      '' | *[!A-Za-z0-9._/+@-]*) b=- ;;
    esac
    ((${#b} > 100)) && b=-
  fi
  __pikko_send "git $b"
}

typeset -gi __pikko_ran=0 __pikko_started=0

__pikko_precmd() {
  local ec=$?
  emulate -L zsh
  if (( __pikko_ran )); then
    __pikko_now_ms
    local took=$(( __pikko_ms - __pikko_started ))
    (( took < 0 )) && took=0
    __pikko_send "done $ec $took"
    __pikko_ran=0
  fi
  __pikko_send "cwd $(__pikko_b64 "$PWD")"
  __pikko_osc7
  __pikko_git
  __pikko_send "prompt"
  return $ec
}

__pikko_preexec() {
  emulate -L zsh
  __pikko_ran=1
  __pikko_now_ms
  __pikko_started=$__pikko_ms
  __pikko_send "command ${#1}"
}

# Ours runs first among the precmd hooks, so $? is still the command's.
autoload -Uz add-zsh-hook
add-zsh-hook -d precmd __pikko_precmd 2>/dev/null
add-zsh-hook preexec __pikko_preexec
precmd_functions=(__pikko_precmd ${precmd_functions:#__pikko_precmd})

# The typed-line report: ESC [ 2 7 0 0 1 ~ sends the first 2900 bytes of the
# line being edited and changes nothing.
__pikko_line_widget() {
  emulate -L zsh
  unsetopt multibyte
  local line=$BUFFER trunc=0 n=${#BUFFER} i b need
  if (( n > 2900 )); then
    line=${BUFFER[1,2900]}
    trunc=1
    n=2900
    # Never cut a character in half: drop an incomplete tail.
    for ((i = 1; i <= 3 && i <= n; i++)); do
      b=$(printf '%d' "'${line[n-i+1]}")
      (( b < 0 )) && (( b += 256 ))
      if (( b >= 192 )); then
        if (( b >= 240 )); then need=4; elif (( b >= 224 )); then need=3; else need=2; fi
        (( i < need )) && line=${line[1,n-i]}
        break
      elif (( b < 128 )); then
        break
      fi
    done
  fi
  __pikko_send "line $(__pikko_b64 "$line") $trunc"
}
zle -N __pikko_line_widget
bindkey -M emacs '\e[27001~' __pikko_line_widget
bindkey -M viins '\e[27001~' __pikko_line_widget
bindkey -M vicmd '\e[27001~' __pikko_line_widget

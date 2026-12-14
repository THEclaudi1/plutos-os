# Plutos Terminal: keep the two private values out of the environment first,
# then read the person's own .zshenv from where ZDOTDIR was.
if [[ -n ${PIKKO_TERMINAL_FIFO-} ]]; then
  typeset -g __pikko_fifo=$PIKKO_TERMINAL_FIFO __pikko_nonce=${PIKKO_TERMINAL_NONCE-}
  unset PIKKO_TERMINAL_FIFO PIKKO_TERMINAL_NONCE
fi
[ -r "${PIKKO_USER_ZDOTDIR:-$HOME}/.zshenv" ] && . "${PIKKO_USER_ZDOTDIR:-$HOME}/.zshenv"

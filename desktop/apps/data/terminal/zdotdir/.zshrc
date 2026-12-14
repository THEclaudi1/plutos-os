# Plutos Terminal: load the person's .zshrc, restore ZDOTDIR, then the
# integration (which sits one folder up).
__pikko_here=${${(%):-%x}:A:h}
[ -r "${PIKKO_USER_ZDOTDIR:-$HOME}/.zshrc" ] && . "${PIKKO_USER_ZDOTDIR:-$HOME}/.zshrc"
if [[ -n ${PIKKO_USER_ZDOTDIR-} ]]; then
  if [[ $PIKKO_USER_ZDOTDIR == $HOME ]]; then
    unset ZDOTDIR
  else
    ZDOTDIR=$PIKKO_USER_ZDOTDIR
  fi
  unset PIKKO_USER_ZDOTDIR
fi
[ -r "$__pikko_here/../integration.zsh" ] && . "$__pikko_here/../integration.zsh"
unset __pikko_here

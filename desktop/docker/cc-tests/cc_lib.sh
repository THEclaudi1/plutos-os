# shellcheck shell=bash
# Helpers for the ComputerControl1 tests. No test-only bypass exists: the
# caller check runs for real, with copies of ordinary binaries wearing the
# helper's and agentd's names, so the production code is what runs.
#   cc_pair_setup            sets CC_T (a private folder), with CC_T/pikko-input-helper
#                            (a copy of gdbus) and CC_T/agentd (a copy of bash)
#   cc_call_as PARENT EXE METHOD [ARG…]
#     PARENT: agentd (the copy of bash named agentd) or bash (plain bash)
#     EXE: pikko-input-helper (the copy of gdbus) or gdbus (plain)
#     prints gdbus's output and error; the exit status is gdbus's
#   cc_call METHOD [ARG…]    the allowed pair
CC_SVC=org.pikkoos.Shell.ComputerControl1

cc_pair_setup() {
  CC_T="$(mktemp -d "${RIG_OUT:-/tmp}/cc.XXXXXX")"
  cp "$(command -v gdbus)" "$CC_T/pikko-input-helper"
  cp "$(command -v bash)" "$CC_T/agentd"
  chmod 755 "$CC_T/pikko-input-helper" "$CC_T/agentd"
}

cc_call_as() {
  local parent="$1" exe="$2" method="$3"
  shift 3
  # gdbus reads its arguments as GVariant text: a string is quoted.
  local args=() a
  for a in "$@"; do args+=("'$a'"); done
  local sh="bash" bin="gdbus"
  [ "$parent" = agentd ] && sh="$CC_T/agentd"
  [ "$exe" = pikko-input-helper ] && bin="$CC_T/pikko-input-helper"
  [ "$bin" = gdbus ] && bin="$(command -v gdbus)"
  [ "$sh" = bash ] && sh="$(command -v bash)"
  # The trailing steps keep bash from replacing itself with gdbus, so gdbus
  # always has the named shell as its parent.
  "$sh" -c 'x=0; "$@" || x=$?; exit $x' _ "$bin" call --session -d org.pikkoos.Shell \
    -o /org/pikkoos/Shell/ComputerControl1 -m "$CC_SVC.$method" "${args[@]}" 2>&1
}

cc_call() { cc_call_as agentd pikko-input-helper "$@"; }

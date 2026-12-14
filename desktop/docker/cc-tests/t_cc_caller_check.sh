#!/usr/bin/env bash
# The ComputerControl1 caller check (Task 20), exercised for real: copies of
# ordinary binaries (gdbus as pikko-input-helper, bash as agentd) so the same
# code runs as in production.
#   right exe and parent  -> allowed (State().cc_calls goes up by one)
#   right exe, plain bash parent -> AccessDenied
#   plain gdbus, right parent    -> AccessDenied
#   both wrong                   -> AccessDenied
# rig_wait takes its command in single quotes on purpose; it is eval'd later.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh
# shellcheck source=../session-tests/shell.sh
. desktop/docker/session-tests/shell.sh
# shellcheck source=cc_lib.sh
. desktop/docker/cc-tests/cc_lib.sh
trap rig_down EXIT

: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"
shell_build
rig_up --trusted
shell_start
cc_pair_setup

calls() { shell_json 's["cc_calls"]'; }
denied() {
  local out
  out="$(cc_call_as "$1" "$2" Bar looking "")" && rig_assert_eq "$out" "AccessDenied" "$1 parent + $2 exe is refused"
  case "$out" in
    *org.freedesktop.DBus.Error.AccessDenied*) ;;
    *) rig_assert_eq "$out" "AccessDenied" "$1 parent + $2 exe: the refusal's name" ;;
  esac
}

rig_assert_eq "$(calls)" 0 "no allowed call yet"

out="$(cc_call Bar looking "")" || rig_assert_eq "$out" "allowed" "the helper started by agentd is allowed"
rig_assert_eq "$(calls)" 1 "the allowed call is counted"
echo "ok: right exe, right parent"

denied bash pikko-input-helper
echo "ok: right exe, wrong parent"
denied agentd gdbus
echo "ok: wrong exe, right parent"
denied bash gdbus
echo "ok: both wrong"

# Refused calls changed nothing and were not counted.
rig_assert_eq "$(calls)" 1 "refused calls are not counted"
echo "caller_check OK"

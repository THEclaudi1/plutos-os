#!/usr/bin/env bash
# Session test: pikko-lock's password handling through the rig's `pikko-test`
# PAM service (SP3 Task 10). Its only secret is a passphrase generated per run
# (never committed); a `slow` marker file makes the PAM script sleep 3 s.
#   desktop/docker/rig-run.sh desktop/docker/session-tests/run.sh t_lock_pam
# rig_wait takes its command in single quotes on purpose; it is eval'd later.
# shellcheck disable=SC2016
# shellcheck source-path=SCRIPTDIR
set -uo pipefail
cd "$(dirname "$0")/../../.." || exit 2
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh
# shellcheck source=shell.sh
. desktop/docker/session-tests/shell.sh
# shellcheck source=lock.sh
. desktop/docker/session-tests/lock.sh
trap 'rm -f /etc/pikko-test/slow; rig_down' EXIT


lock_build || exit 1
rm -f /etc/pikko-test/slow
lock_rig_up

# auth_lines: what the lock reported, in order (AUTH <state json> per change).
auth_lines() { grep '^AUTH ' "$LOCK_LOG" || true; }
wait_auth() { # TEXT: an AUTH line containing TEXT, within 15 s
  WANT_AUTH="$1"
  if ! rig_wait 'auth_lines | grep -qF "$WANT_AUTH"' 15; then
    cat "$LOCK_LOG" >&2
    rig_assert_eq "no line" "$WANT_AUTH" "the lock reported $WANT_AUTH"
  fi
}
pam_attempts() { lock_json 's["pam_attempts"]'; }
fresh_lock() { # starts a locker and waits for it to cover
  lock_start
  lock_wait_covered
  # The field has the keyboard once the window is mapped.
  rig_wait '[ "$(lock_atspi focused)" = yes ]' 20 || true
}
end_lock() { # unlocks with the right passphrase and waits for the exit
  lock_type_and_enter "$PASSPHRASE"
  lock_wait_exit
}

lock_passphrase

# --- wrong_passphrase_stays_locked_and_reports_wrong
fresh_lock
lock_type_and_enter "wrong-$RANDOM"
wait_auth '"kind":"wrong","attempts":1'
rig_assert_eq "$(lock_json 's["covered"]')" True "still covered after a wrong passphrase"
rig_assert_eq "$(hint_calls | grep -c ' false')" 0 "no SetLockedHint(false) after a wrong passphrase"
rig_assert_eq "$(pam_attempts)" 1 "one attempt"

# --- no_web_view_has_password_input
if lock_json 's["dom_input_types"]' | grep -qi password; then
  rig_assert_eq "$(lock_json 's["dom_input_types"]')" "no password" "no_web_view_has_password_input"
fi
rig_assert_eq "$(lock_json 's["web_process_count"]')" 1 "one shared web process while locked"
end_lock
rig_assert_eq "$?" 0 "the right passphrase unlocks after a wrong one"

# --- empty_password_goes_to_pam_and_a_password_account_refuses_it
# An empty submit is one PAM attempt like any other (the live user has no password and
# the stack's nullok lets it in); this account has a passphrase, so it stays locked.
fresh_lock
# The mock logind's log spans the run: the unlock above already wrote one false.
unlocked_before="$(hint_calls | grep -c ' false')"
rig_key Return
wait_auth '"kind":"wrong","attempts":1'
rig_assert_eq "$(pam_attempts)" 1 "empty_password_goes_to_pam"
rig_assert_eq "$(lock_json 's["covered"]')" True "an empty password never unlocks an account that has one"
rig_assert_eq "$(hint_calls | grep -c ' false')" "$unlocked_before" "no SetLockedHint(false) after an empty password"
end_lock

# --- oversized_paste_is_wrong_without_pam (600 bytes)
fresh_lock
BIG="$(head -c 600 /dev/zero | tr '\0' 'a')"
rig_type "$BIG"
rig_key Return
wait_auth '"kind":"wrong","attempts":1'
rig_assert_eq "$(pam_attempts)" 0 "oversized_paste_is_wrong_without_pam"
end_lock

# --- double_enter_runs_one_pam_attempt (PAM takes 3 s)
fresh_lock
touch /etc/pikko-test/slow
rig_type "slow-$RANDOM"
rig_key Return
rig_wait '[ "$(pam_attempts)" = 1 ]' 10
rig_assert_eq "$(lock_atspi insensitive)" yes "the entry is insensitive while checking"
rig_key Return
rig_key Return
sleep 5
rig_assert_eq "$(pam_attempts)" 1 "double_enter_runs_one_pam_attempt"
wait_auth '"kind":"wrong","attempts":1'
rm -f /etc/pikko-test/slow
rig_wait '[ "$(lock_atspi focused)" = yes ]' 10 || true
end_lock

# --- non_ascii_password_reaches_pam_unchanged (a Tamil passphrase)
lock_passphrase "தமிழ்-$RANDOM"
fresh_lock
# wtype needs a UTF-8 locale to read a non-ASCII argument.
LC_ALL=C.UTF-8 lock_type_and_enter "$PASSPHRASE"
lock_wait_exit
rig_assert_eq "$?" 0 "non_ascii_password_reaches_pam_unchanged"
lock_passphrase

# --- nothing_left_after_unlock
if ! rig_wait '! pgrep -x pikko-lock >/dev/null' 5; then
  rig_assert_eq "running" "gone" "no pikko-lock process after unlock"
fi
if ! rig_wait '! pgrep -f WebKitWebProcess >/dev/null' 5; then
  pgrep -af WebKitWebProcess >&2
  rig_assert_eq "running" "gone" "nothing_left_after_unlock: no web process"
fi
echo "LOCK PAM TEST OK"

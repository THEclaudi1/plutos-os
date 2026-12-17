#!/usr/bin/env bash
# `pikko screen-access` and the org.pikkoos.privacy schema (Task 24). The switch
# is a GSettings key read through fixed `gsettings` argv. The rig sets the
# keyfile backend so a value written by one process is seen by the next; the
# default memory backend would not.
#   schema_compiles_strict
#   on_is_seen_by_a_separate_gsettings_process
#   off_restores_false
#   status_agrees_after_each
#   without_schema_dir_status_is_off_and_on_fails_in_words
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

trap 'rig_down' EXIT
: "${RIG_LABWC:?run through desktop/docker/cc-tests/run.sh}"

glib-compile-schemas --strict --dry-run desktop/session/data/schemas

cargo build --quiet --manifest-path core/Cargo.toml -p pikko-cli
PIKKO="$PWD/core/target/debug/pikko"

rig_up
rig_assert_eq "$(gsettings get org.pikkoos.privacy screen-access)" false "default is false"
rig_assert_eq "$("$PIKKO" screen-access status)" "Screen access is off." "status off by default"

"$PIKKO" screen-access on
rig_assert_eq "$(gsettings get org.pikkoos.privacy screen-access)" true "on is seen by another process"
rig_assert_eq "$("$PIKKO" screen-access status)" "Screen access is on." "status after on"

"$PIKKO" screen-access off
rig_assert_eq "$(gsettings get org.pikkoos.privacy screen-access)" false "off restores false"
rig_assert_eq "$("$PIKKO" screen-access status)" "Screen access is off." "status after off"

# Without the schema folder the schema is unknown: status stays off, on says why.
(
  unset GSETTINGS_SCHEMA_DIR
  rig_assert_eq "$("$PIKKO" screen-access status)" "Screen access is off." "status off without schema"
  rc=0
  err="$("$PIKKO" screen-access on 2>&1 >/dev/null)" || rc=$?
  [ "$rc" -ne 0 ] || { echo "on should fail without the schema" >&2; exit 1; }
  rig_assert_eq "$err" "I couldn't change that setting." "plain failure message"
)
echo "t_screen_access ok"

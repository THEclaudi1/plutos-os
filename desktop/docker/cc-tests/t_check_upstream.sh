#!/usr/bin/env bash
# os/pikko-labwc/check-upstream.sh compares Ubuntu's labwc with UPSTREAM.
# PIKKO_LABWC_APT_POLICY (a file holding an `apt-cache policy labwc` answer)
# stands in for the build image, so this test needs no Docker.
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=../rig/rig.sh
. desktop/docker/rig/rig.sh

TMP="$(mktemp -d /tmp/cc-upstream.XXXXXX)"
trap 'rm -rf "$TMP"' EXIT
CHECK=os/pikko-labwc/check-upstream.sh
UP="$(tr -d '[:space:]' <os/pikko-labwc/UPSTREAM)"

policy() { printf 'labwc:\n  Installed: (none)\n  Candidate: %s\n  Version table:\n     %s 500\n' "$1" "$1" >"$TMP/policy"; }
run() { rc=0; out="$(PIKKO_LABWC_APT_POLICY="$TMP/policy" bash "$CHECK" 2>&1)" || rc=$?; }

check_upstream_reports_a_newer_ubuntu_version() {
  policy "9.9.9-1"
  run
  rig_assert_eq "$rc" 1 "a newer Ubuntu version exits 1"
  rig_assert_eq "$out" "Ubuntu has labwc 9.9.9-1, pikko-labwc is cut from $UP" "the newer version is reported in words"
}
check_upstream_reports_a_newer_ubuntu_version

check_upstream_says_up_to_date() {
  policy "$UP"
  run
  rig_assert_eq "$rc" 0 "the same version exits 0"
  rig_assert_eq "$out" "up to date" "the same version says up to date"
}
check_upstream_says_up_to_date

check_upstream_refuses_an_answer_it_cannot_read() {
  printf 'N: Unable to locate package labwc\n' >"$TMP/policy"
  run
  rig_assert_eq "$rc" 2 "an unreadable answer exits 2"
}
check_upstream_refuses_an_answer_it_cannot_read

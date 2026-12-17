#!/usr/bin/env bash
# Installer disk-stage tests (plan Task 26). Build role, --privileged, loop images only:
#   os/docker/os-run.sh --privileged os/docker/install-tests/run.sh [t_no_resize t_layout t_rollback t_configure t_cli]
# Builds the test harness (feature fault-injection), runs the unit tests of the stages, then
# each script. Prints INSTALL DISK TESTS OK only when everything passed.
set -uo pipefail
[ "${OS_ROLE:-}" = build ] || { echo "FAIL: run through os/docker/os-run.sh --privileged (build role)" >&2; exit 1; }
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TESTS=("$@")
[ "${#TESTS[@]}" -gt 0 ] || TESTS=(t_no_resize t_layout t_rollback t_configure t_cli)
mkdir -p /src/os/target/install-tests
fails=0
cd /src/os || exit 1
echo "[install-tests] unit tests of the disk stages"
if cargo test -p pikko-install --test disk --test system --test cli >/tmp/it-unit.log 2>&1; then
  grep -E "test result" /tmp/it-unit.log
else
  tail -30 /tmp/it-unit.log
  fails=$((fails + 1))
fi
echo "[install-tests] building the harness"
cargo build -p pikko-install --features fault-injection --bin install-disk-harness --bin install-system-harness 2>&1 | tail -3 || true
[ -x /src/os/target/debug/install-disk-harness ] || { echo "INSTALL DISK TESTS RED: the harness is missing (install-disk-harness)"; exit 1; }
for t in "${TESTS[@]}"; do
  echo "[install-tests] $t"
  bash "$HERE/$t.sh" || fails=$((fails + 1))
done
rm -rf /src/os/target/install-tests
if [ "$fails" = 0 ]; then echo "INSTALL DISK TESTS OK"; else echo "INSTALL DISK TESTS RED: $fails failed"; exit 1; fi

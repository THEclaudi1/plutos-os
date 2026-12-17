#!/usr/bin/env bash
# Read-only checks against real mkntfs images (plan Task 24, Ruling P25).
#   os/docker/os-run.sh os/install/tests/t_checks.sh
# Build role. Image files only; never a block device. Makes a clean, a hibernated and a
# marked-for-check NTFS image, then runs the Rust test that proves the two allowed probes
# (ntfs-3g.probe --readwrite, ntfsresize --no-action --size N without -f) leave each image
# byte-identical (sha256 before = after) and that checks() reports the right refusal.
set -euo pipefail
[ "${OS_ROLE:-}" = build ] || { echo "FAIL: run this through os/docker/os-run.sh (build role)" >&2; exit 1; }
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
W=/tmp/t-checks
rm -rf "$W"; mkdir -p "$W"
trap 'rm -rf "$W"' EXIT

truncate -s 64M "$W/clean.img"
mkntfs -F -Q -q "$W/clean.img" >/dev/null 2>&1
# hibernated: hiberfil.sys that starts with "hibr"
cp --sparse=always "$W/clean.img" "$W/hib.img"
{ printf 'hibr'; head -c 100000 /dev/zero; } >"$W/hib.bin"
ntfscp -f "$W/hib.img" "$W/hib.bin" hiberfil.sys >/dev/null 2>&1
# marked for check: what a completed shrink leaves behind (spike D)
cp --sparse=always "$W/clean.img" "$W/marked.img"
ntfsresize --force --size 32M "$W/marked.img" </dev/null >/dev/null 2>&1 || { echo "FAIL: could not make the marked image" >&2; exit 1; }
cp --sparse=always "$W/marked.img" "$W/x.img"
rc=0; ntfsresize --no-action --size 24M "$W/x.img" >/dev/null 2>&1 || rc=$?
[ "$rc" = 1 ] || { echo "FAIL: marked image is not marked (dry run exit $rc)" >&2; exit 1; }
rc=0; ntfs-3g.probe --readwrite "$W/hib.img" >/dev/null 2>&1 || rc=$?
[ "$rc" = 14 ] || { echo "FAIL: hibernated image probe exit $rc, want 14" >&2; exit 1; }
rm -f "$W/x.img"

cd /src/os
out="$(PIKKO_NTFS_IMAGES="$W" cargo test -p pikko-install --test ntfs_probes -- --ignored --nocapture 2>&1)" || { echo "$out"; echo "FAIL: t_checks" >&2; exit 1; }
echo "$out" | grep -E "probe exit|test result"
echo "$out" | grep -q "1 passed" || { echo "FAIL: the probe test did not run" >&2; exit 1; }
echo "t_checks: ok"

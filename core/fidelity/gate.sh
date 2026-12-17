#!/bin/sh
# Release gate for the Office fidelity suite.
#   core/fidelity/gate.sh <result-file> [expected]
# <result-file> is the saved output of run.sh. Exits 0 only when it holds the line
# "FIDELITY OK <expected>/<expected>" (default 60: O1-O4 for each of 30 office files plus
# P1-P4 for each of 30 PDFs) and no FAIL line. Anything else, including a missing or
# empty file, a short run or a "FIDELITY FAILED" line, exits 1.
set -eu
[ $# -ge 1 ] || { echo "usage: gate.sh <result-file> [expected]" >&2; exit 2; }
file=$1
expected=${2:-${FIDELITY_EXPECT:-60}}
case $expected in ''|*[!0-9]*) echo "gate: expected must be a number" >&2; exit 2 ;; esac
if [ ! -s "$file" ]; then echo "GATE FAILED: no fidelity result in $file" >&2; exit 1; fi
if grep -q '^FAIL ' "$file" || grep -q '^FIDELITY FAILED' "$file"; then
  echo "GATE FAILED: the fidelity run reports failures" >&2; grep '^FAIL \|^FIDELITY FAILED' "$file" | head -n 20 >&2; exit 1
fi
if ! grep -qx "FIDELITY OK $expected/$expected" "$file"; then
  echo "GATE FAILED: missing 'FIDELITY OK $expected/$expected'" >&2; exit 1
fi
echo "GATE OK: FIDELITY OK $expected/$expected"

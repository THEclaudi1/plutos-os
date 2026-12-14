#!/bin/sh
# Tests phase-percent.sh. Run: sh core/packaging/release/phase-percent-test.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
pp="$here/phase-percent.sh"
fail() { echo "FAIL: $*"; exit 1; }

# phase_percent_boundaries
for pair in 0:10 23:10 24:25 47:25 48:50 95:50 96:100 500:100 007:10 100000:100; do
    age=${pair%%:*} want=${pair##*:}
    got=$(sh "$pp" "$age") || fail "age $age refused"
    [ "$got" = "$want" ] || fail "age $age gave $got, wanted $want"
done

# immediate_notes_line_gives_100: from the very first hour
for age in 0 1 23 95 96; do
    [ "$(sh "$pp" "$age" immediate)" = 100 ] || fail "immediate at age $age is not 100"
done

# Anything unclear is refused, never guessed.
for bad in "" -1 1.5 abc "1 2" 9999999999999; do
    if sh "$pp" "$bad" >/dev/null 2>&1; then fail "age '$bad' accepted"; fi
done
if sh "$pp" 5 now >/dev/null 2>&1; then fail "unknown mode accepted"; fi
if sh "$pp" >/dev/null 2>&1; then fail "no arguments accepted"; fi
echo "PHASE PERCENT TEST OK"

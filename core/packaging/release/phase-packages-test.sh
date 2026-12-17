#!/bin/sh
# Tests phase-packages.sh. Run: sh core/packaging/release/phase-packages-test.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
pk="$here/phase-packages.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail() { echo "FAIL: $*"; exit 1; }

cat > "$work/Packages" <<'P'
Package: pikko
Version: 0.3.0-1
Architecture: amd64
Description: the core
 more text
 .
 more

Package: pikko-system
Version: 0.3.0-1
Architecture: amd64
Filename: pool/main/p/pikko/pikko-system_0.3.0-1_amd64.deb

Package: pikko
Version: 0.2.9-1
Architecture: amd64

P
cat > "$work/table" <<'T'
# package version percent
pikko 0.3.0-1 25
pikko-system 0.3.0-1 25

pikko 0.2.9-1 100
T

# injects_field_into_every_stanza_once
cp "$work/Packages" "$work/out"
sh "$pk" "$work/out" "$work/table" || fail "injection failed"
[ "$(grep -c '^Phased-Update-Percentage:' "$work/out")" = 3 ] || fail "not one field per stanza"
[ "$(grep -c '^Package:' "$work/out")" = 3 ] || fail "stanza count changed"
awk 'BEGIN { RS = ""; FS = "\n" } { c = 0; for (i = 1; i <= NF; i++) if ($i ~ /^Phased-Update-Percentage:/) c++; if (c != 1) exit 1 }' "$work/out" \
    || fail "a stanza has the field zero or two times"
# each stanza got the value of its own package AND version
awk 'BEGIN { RS = ""; FS = "\n" } { v = ""; p = ""; for (i = 1; i <= NF; i++) { if ($i ~ /^Version: /) v = substr($i, 10); if ($i ~ /^Phased-Update-Percentage: /) p = substr($i, 27) }
  if (v == "0.2.9-1" && p != 100) exit 1; if (v == "0.3.0-1" && p != 25) exit 1 }' "$work/out" || fail "wrong value in a stanza"
grep -q '^ more text$' "$work/out" || fail "continuation lines lost"
# the original lines are all still there, in order
grep -v '^Phased-Update-Percentage:' "$work/out" | diff - "$work/Packages" >/dev/null || fail "other fields changed"

# running it again changes nothing, and an old value is replaced
cp "$work/out" "$work/twice"
sh "$pk" "$work/twice" "$work/table" || fail "second run failed"
cmp -s "$work/out" "$work/twice" || fail "second run changed the file"
sed 's/^pikko 0.2.9-1 100$/pikko 0.2.9-1 50/' "$work/table" > "$work/table2"
sh "$pk" "$work/twice" "$work/table2" || fail "re-injection failed"
[ "$(grep -c '^Phased-Update-Percentage:' "$work/twice")" = 3 ] || fail "field duplicated on re-injection"
grep -q '^Phased-Update-Percentage: 50$' "$work/twice" || fail "new value not written"

# Fails closed, file untouched: a stanza without a row, bad rows, conflicting rows.
printf 'pikko 0.3.0-1 25\n' > "$work/short"
cp "$work/Packages" "$work/closed"
if sh "$pk" "$work/closed" "$work/short" 2>/dev/null; then fail "a stanza without a row passed"; fi
cmp -s "$work/closed" "$work/Packages" || fail "file changed after a refusal"
for bad in 'pikko 0.3.0-1 101' 'pikko 0.3.0-1 -5' 'pikko 0.3.0-1' 'pikko 0.3.0-1 ten' 'pikko 0.3.0-1 25 extra'; do
    { cat "$work/table"; echo "$bad"; } > "$work/badtable"
    cp "$work/Packages" "$work/closed"
    if sh "$pk" "$work/closed" "$work/badtable" 2>/dev/null; then fail "table line '$bad' accepted"; fi
    cmp -s "$work/closed" "$work/Packages" || fail "file changed after bad table '$bad'"
done
{ cat "$work/table"; echo "pikko 0.3.0-1 50"; } > "$work/conflict"
if sh "$pk" "$work/closed" "$work/conflict" 2>/dev/null; then fail "conflicting rows accepted"; fi

# an empty Packages file (no debs for an architecture) is fine
: > "$work/empty"
sh "$pk" "$work/empty" "$work/table" || fail "empty Packages refused"
[ ! -s "$work/empty" ] || fail "empty Packages gained content"
echo "PHASE PACKAGES TEST OK"

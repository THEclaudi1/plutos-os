#!/bin/sh
# Injects "Phased-Update-Percentage: N" into every stanza of an apt-ftparchive
# Packages file, in place. Injection after generation is deterministic; the
# apt-ftparchive override route is not relied on.
#   phase-packages.sh PACKAGES_FILE PERCENT_TABLE
# PERCENT_TABLE lines: <package> <version> <percent> (blank lines and # ignored).
# Fails closed: a stanza with no table row, or a bad table line, changes nothing.
# A field already present is replaced, so running twice gives the same file.
set -eu
[ "$#" -eq 2 ] || { echo "usage: phase-packages.sh PACKAGES_FILE PERCENT_TABLE" >&2; exit 2; }
packages=$1
table=$2
[ -f "$packages" ] || { echo "phase-packages: no such file: $packages" >&2; exit 1; }
[ -f "$table" ] || { echo "phase-packages: no such table: $table" >&2; exit 1; }
tmp=$(mktemp "$packages.XXXXXX")
trap 'rm -f "$tmp"' EXIT
awk '
FNR == 1 { fileno++ }
fileno == 1 {
    if ($0 ~ /^[ \t]*(#|$)/) next
    if (NF != 3 || $3 !~ /^[0-9]+$/ || length($3) > 3 || $3 + 0 > 100) {
        printf "phase-packages: bad table line %d\n", FNR > "/dev/stderr"; bad = 1; next
    }
    k = $1 SUBSEP $2
    if ((k in pct) && pct[k] != $3 + 0) {
        printf "phase-packages: conflicting rows for %s %s\n", $1, $2 > "/dev/stderr"; bad = 1
    }
    pct[k] = $3 + 0
    next
}
function flush(   i, k) {
    if (n == 0) return
    k = pkg SUBSEP ver
    if (!(k in pct)) {
        printf "phase-packages: no percentage for %s %s\n", pkg, ver > "/dev/stderr"; bad = 1
    } else {
        for (i = 1; i <= n; i++) print buf[i]
        print "Phased-Update-Percentage: " pct[k]
        print ""
    }
    n = 0; pkg = ""; ver = ""
}
{
    if ($0 == "") { flush(); next }
    if ($0 ~ /^Phased-Update-Percentage:/) next
    if ($0 ~ /^Package: /) pkg = substr($0, 10)
    if ($0 ~ /^Version: /) ver = substr($0, 10)
    buf[++n] = $0
}
END { flush(); exit bad }
' "$table" "$packages" > "$tmp"
cat "$tmp" > "$packages"

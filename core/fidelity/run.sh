#!/usr/bin/env bash
# Fidelity harness: run an exporter over the 30-sample corpus and check every output.
#   core/fidelity/run.sh [--junit <file>] <exporter-cmd>
# --junit writes a JUnit XML report (one testcase per check) to <file>.
# The exporter is called as: <exporter-cmd> <in> <fmt> <out> --today 2026-01-15
# Environment:
#   FIDELITY_FORMATS  comma list of docx,xlsx,pptx,pdf (default: all four)
#   FIDELITY_SAMPLES  comma list of sample ids (default: all thirty)
#   FIDELITY_CHECKS   comma list of O1..O4,P1..P4 (default: all)
# Prints one "PASS|FAIL <id> <fmt> <check>" line per check, then "FIDELITY OK n/n" or
# "FIDELITY FAILED k/n" (k pairs with a failing check, n pairs run), and exits 1 on failure.
set -u
JUNIT=
if [ "${1:-}" = "--junit" ]; then
  [ $# -ge 3 ] || { echo "usage: run.sh [--junit <file>] <exporter-cmd>" >&2; exit 2; }
  JUNIT=$2; shift 2
fi
[ $# -ge 1 ] || { echo "usage: run.sh [--junit <file>] <exporter-cmd>" >&2; exit 2; }
EXPORTER=$1
HERE=$(cd "$(dirname "$0")" && pwd)
CORPUS=$HERE/corpus
MANIFEST=$CORPUS/manifest.json
FORMATS=${FIDELITY_FORMATS:-docx,xlsx,pptx,pdf}
SAMPLES=${FIDELITY_SAMPLES:-}
CHECKS=${FIDELITY_CHECKS:-O1,O2,O3,O4,P1,P2,P3,P4}
TODAY=2026-01-15
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
RESULTS=$WORK/results.tsv   # "PASS|FAIL<TAB>id<TAB>fmt<TAB>check", for --junit
: >"$RESULTS"

want() { case ",$2," in *",$1,"*) return 0 ;; *) return 1 ;; esac; }
extract() { python3 -I "$HERE/extract.py" "$@"; }

# Build the Open XML checker once (restore comes from the image's package cache).
CHECK_BUILT=0
if want O1 "$CHECKS" && { want docx "$FORMATS" || want xlsx "$FORMATS" || want pptx "$FORMATS"; }; then
  if dotnet build "$HERE/check_ooxml" -c Release -o "$WORK/check" >"$WORK/build.log" 2>&1; then
    CHECK_BUILT=1
  else
    echo "cannot build check_ooxml:" >&2; tail -n 20 "$WORK/build.log" >&2
  fi
fi

total=0; failed=0
ids=$(python3 -I -c 'import json,sys;[print(e["id"],e["kind"]) for e in json.load(open(sys.argv[1],encoding="utf-8"))]' "$MANIFEST")

report() { # <ok 0|1> <id> <fmt> <check> [detail file]
  if [ "$1" -eq 0 ]; then echo "PASS $2 $3 $4"; printf 'PASS\t%s\t%s\t%s\n' "$2" "$3" "$4" >>"$RESULTS"; else printf 'FAIL\t%s\t%s\t%s\n' "$2" "$3" "$4" >>"$RESULTS"; echo "FAIL $2 $3 $4"; pair_bad=1; [ -n "${5:-}" ] && [ -s "$5" ] && sed 's/^/  /' "$5" | head -n 8; fi
}

while read -r id kind; do
  [ -n "$id" ] || continue
  if [ -n "$SAMPLES" ] && ! want "$id" "$SAMPLES"; then continue; fi
  case $kind in
    doc) office=docx; src=$CORPUS/$id.pikkodoc ;;
    sheet) office=xlsx; src=$CORPUS/$id.pikkosheet ;;
    deck) office=pptx; src=$CORPUS/$id.pikkoslides ;;
  esac
  for fmt in $office pdf; do
    want "$fmt" "$FORMATS" || continue
    total=$((total+1)); pair_bad=0
    d=$WORK/$id.$fmt.d; mkdir -p "$d"; out=$d/out.$fmt
    # shellcheck disable=SC2086
    if ! $EXPORTER "$src" "$fmt" "$out" --today $TODAY >"$d/export.log" 2>&1 || [ ! -s "$out" ]; then
      if [ $fmt = pdf ]; then list="P1 P2 P3 P4"; else list="O1 O2 O3 O4"; fi
      for c in $list; do want "$c" "$CHECKS" && { echo "FAIL $id $fmt $c"; printf 'FAIL\t%s\t%s\t%s\n' "$id" "$fmt" "$c" >>"$RESULTS"; pair_bad=1; }; done
      [ -s "$d/export.log" ] && sed 's/^/  exporter: /' "$d/export.log" | head -n 3
      [ $pair_bad -eq 1 ] && failed=$((failed+1))
      continue
    fi
    if [ $fmt != pdf ]; then
      if want O1 "$CHECKS"; then
        if [ $CHECK_BUILT -eq 1 ]; then dotnet "$WORK/check/check_ooxml.dll" "$out" >"$d/o1.log" 2>&1; r=$?; else echo "checker not built" >"$d/o1.log"; r=1; fi
        report $r "$id" $fmt O1 "$d/o1.log"
      fi
      if want O2 "$CHECKS"; then
        mkdir -p "$d/pdf"
        r=1
        if extract shape "$out" >"$d/o2.log" 2>&1 && soffice -env:UserInstallation="file://$d/profile" --headless --convert-to pdf --outdir "$d/pdf" "$out" >"$d/o2.log" 2>&1 && [ -s "$d/pdf/out.pdf" ] && pdfinfo "$d/pdf/out.pdf" >"$d/o2.info" 2>>"$d/o2.log"; then
          extract pdfinfo "$d/o2.info" "$MANIFEST" "$id" office >"$d/o2.log" 2>&1; r=$?
        fi
        report $r "$id" $fmt O2 "$d/o2.log"
      fi
      if want O3 "$CHECKS"; then extract compare "$MANIFEST" "$id" "$out" >"$d/o3.log" 2>&1; report $? "$id" $fmt O3 "$d/o3.log"; fi
      if want O4 "$CHECKS"; then extract fonts "$out" >"$d/o4.log" 2>&1; report $? "$id" $fmt O4 "$d/o4.log"; fi
    else
      if want P1 "$CHECKS"; then
        r=1
        if pdfinfo "$out" >"$d/p1.info" 2>"$d/p1.log"; then extract pdfinfo "$d/p1.info" "$MANIFEST" "$id" "$kind" >"$d/p1.log" 2>&1; r=$?; fi
        report $r "$id" pdf P1 "$d/p1.log"
      fi
      if want P2 "$CHECKS"; then
        r=1
        if pdffonts "$out" >"$d/p2.txt" 2>"$d/p2.log"; then extract pdffonts "$d/p2.txt" >"$d/p2.log" 2>&1; r=$?; fi
        report $r "$id" pdf P2 "$d/p2.log"
      fi
      if want P3 "$CHECKS"; then
        r=1
        if pdftotext -layout "$out" "$d/p3.txt" 2>"$d/p3.log"; then extract probes "$MANIFEST" "$id" "$d/p3.txt" >"$d/p3.log" 2>&1; r=$?; fi
        report $r "$id" pdf P3 "$d/p3.log"
      fi
      if want P4 "$CHECKS"; then
        r=1
        if pdfimages -list "$out" >"$d/p4.txt" 2>"$d/p4.log"; then extract pdfimages "$d/p4.txt" "$MANIFEST" "$id" >"$d/p4.log" 2>&1; r=$?; fi
        report $r "$id" pdf P4 "$d/p4.log"
      fi
    fi
    [ $pair_bad -eq 1 ] && failed=$((failed+1))
  done
done <<<"$ids"

if [ -n "$JUNIT" ]; then
  python3 -I - "$RESULTS" "$JUNIT" <<'PY'
import sys
from xml.sax.saxutils import quoteattr
rows = [l.rstrip("\n").split("\t") for l in open(sys.argv[1], encoding="utf-8") if l.strip()]
bad = sum(1 for r in rows if r[0] == "FAIL")
with open(sys.argv[2], "w", encoding="utf-8") as f:
    f.write('<?xml version="1.0" encoding="UTF-8"?>\n')
    f.write('<testsuite name="office-fidelity" tests="%d" failures="%d">\n' % (len(rows), bad))
    for st, i, fmt, c in rows:
        f.write("  <testcase classname=%s name=%s>" % (quoteattr("fidelity." + fmt), quoteattr(i + " " + c)))
        f.write('<failure message="check failed"/>' if st == "FAIL" else "")
        f.write("</testcase>\n")
    f.write("</testsuite>\n")
PY
fi

if [ "$failed" -eq 0 ] && [ "$total" -gt 0 ]; then
  echo "FIDELITY OK $total/$total"
  exit 0
fi
echo "FIDELITY FAILED $failed/$total"
exit 1

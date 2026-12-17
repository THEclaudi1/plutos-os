#!/usr/bin/env bash
# The manifest must agree with extract.py reading the sources: counts and the text hash.
# Runs anywhere with python3 (no Docker).
set -u
cd "$(dirname "$0")"
bad=0
for f in corpus/*.pikko*; do
  id=$(basename "$f"); id=${id%%.*}
  got=$(python3 -I extract.py source "$f") || { echo "FAIL $id selftest"; bad=$((bad+1)); continue; }
  if python3 -I - "$id" "$got" <<'PY'
import json, sys
sid, got = sys.argv[1], json.loads(sys.argv[2])
exp = [e for e in json.load(open("corpus/manifest.json", encoding="utf-8")) if e["id"] == sid][0]["expect"]
keys = ("headings", "list_items", "tables", "images", "charts", "slides", "text_sha256")
sys.exit(0 if all(exp[k] == got[k] for k in keys) else 1)
PY
  then echo "PASS $id selftest"; else echo "FAIL $id selftest"; bad=$((bad+1)); fi
done
[ "$bad" -eq 0 ] && echo "SELFTEST OK" || { echo "SELFTEST FAILED $bad"; exit 1; }

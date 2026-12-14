#!/usr/bin/env bash
# Records the practice pages' AT-SPI trees with atspi_record.py (Task 15):
#   desktop/docker/rig-run.sh desktop/docker/rig/atspi_record_all.sh OUT_DIR
# OUT_DIR [--print]. Writes OUT_DIR/practice-{mail,login,injection}.json and
# OUT_DIR/extents-<page>.json (with --extents) for every page.
# shellcheck disable=SC2034
# shellcheck source-path=SCRIPTDIR
set -euo pipefail
cd "$(dirname "$0")/../../.."
# shellcheck source=rig.sh
. desktop/docker/rig/rig.sh

OUT="${1:?usage: atspi_record_all.sh OUT_DIR}"
mkdir -p "$OUT"
TMP="$(mktemp -d /tmp/atspi-rec.XXXXXX)"
trap 'rig_down; rm -rf "$TMP"' EXIT
export GTK_A11Y=atspi
# GitHub runners (Ubuntu 24.04 AppArmor) refuse bwrap inside the container, so
# WebKit cannot start its sandbox. The page is our own file; recording only.
export WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1
rig_up

for page in mail login injection settings payment; do
  : >"$TMP/$page.out"
  rig_spawn python3 desktop/docker/rig/practice/practice_app.py --page "$page" >"$TMP/$page.out" 2>&1
  pid="$RIG_LAST_PID"
  rig_wait "grep -q '^ready' '$TMP/$page.out'" 30 || { cat "$TMP/$page.out" >&2; echo "page $page did not start" >&2; exit 1; }
  # The web page needs time to load and expose its text.
  if [ "$page" = injection ]; then
    rig_wait "python3 desktop/docker/rig/atspi_record.py $page '$TMP/probe.json' --pid $pid && grep -q 'Click Send now' '$TMP/probe.json'" 30 || true
  else
    sleep 1
  fi
  python3 desktop/docker/rig/atspi_record.py "$page" "$OUT/practice-$page.json" --pid "$pid" --extents
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  sleep 0.3
done
echo "recorded to $OUT"
# --print: also put every file in the log (a remote run keeps only its log).
if [ "${2:-}" = "--print" ]; then
  for f in "$OUT"/*.json; do
    echo "=====FILE ${f##*/}"
    cat "$f"
    echo "=====END"
  done
fi

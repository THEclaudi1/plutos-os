#!/usr/bin/env bash
# Runs the rig tests that open and close shell windows and plug outputs, over
# and over, against one labwc binary, and prints which rounds failed or lost
# the compositor.   os/pikko-labwc/debug/loop.sh ROUNDS LABWC TESTS...
# On a GitHub runner, from the repo root, after desktop/docker/rig-run.sh true.
# RIG_IMAGE picks the image (default pikko-rig; pikko-rig-dbg has gdb and
# valgrind wrappers, see valgrind.Dockerfile). LOOP_TAG prefixes the saved
# folders (test-artifacts/rig.<TAG><round>) so two variants can run in one job.
# A summary line "rounds=N bad=M signals=K" ends the output.
set -u
rounds="$1"; labwc="$2"; shift 2
tag="${LOOP_TAG:-}"
mkdir -p test-artifacts
bad=0; sig=0
for i in $(seq 1 "$rounds"); do
  rm -rf test-artifacts/rig
  RIG_IMAGE="${RIG_IMAGE:-pikko-rig}" RIG_OUT=/src/test-artifacts/rig \
    desktop/docker/rig-run.sh env RIG_LABWC="$labwc" desktop/docker/session-tests/run.sh "$@" \
    >"test-artifacts/round.$tag$i.log" 2>&1
  res="$(grep -a "^PASS\|^FAIL" "test-artifacts/round.$tag$i.log" | tr '\n' ' ')"
  stop=""
  if grep -aqs "Invalid \(read\|write\)" test-artifacts/rig/vg.* 2>/dev/null \
     || grep -aqs "SIGSEGV\|SIGABRT\|Segmentation fault\|Lost connection" test-artifacts/rig/labwc.log "test-artifacts/round.$tag$i.log"; then
    stop="SIGNAL"; sig=$((sig + 1))
  fi
  case "$res" in *FAIL*) bad=$((bad + 1)); stop="$stop FAIL" ;; esac
  echo "round $tag$i: $res $stop"
  if [ -n "$stop" ]; then
    grep -a -h -m1 -B2 -A70 "Invalid \(read\|write\)" test-artifacts/rig/vg.* 2>/dev/null | cut -c1-300 | head -150
    mv test-artifacts/rig "test-artifacts/rig.$tag$i"
  fi
done
echo "${tag:-loop} rounds=$rounds bad=$bad signals=$sig"
true

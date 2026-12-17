#!/usr/bin/env bash
# Calamares wiring, branding and the plain-words screens (plan Task 30).
#   desktop/docker/rig-run.sh os/calamares/tests/t_screens.sh      (the plan's command)
#   os/calamares/tests/t_screens.sh                                  (the same, from a host with Docker)
# 1. t_unit.py: the screens' copy, the jargon lint, the sequence (no users job), no web code, the job
#    shim and the preflight data (plain Python; needs no Calamares).
# 2. rig_screens.sh: real Calamares 3.3 under the labwc rig with AT-SPI: replace disabled until the exact
#    name, the slider limit, the shrink steps, the hard-case screens, the whole sequence against a
#    STUB `pikko-install`. The rig image has no calamares and no root, so on a Docker host this builds
#    the derived image `pikko-rig-calamares` (as spike B did) and runs rig_screens.sh in it.
#    Containers and image files only: no host disk, no loop device, no QEMU.
# Prints INSTALLER SCREENS OK only when everything passed.
set -uo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$HERE/../../.." && pwd)"
FAILS=0

echo "== unit tests (copy, lint, sequence, job shim, preflight data)"
python3 -B "$HERE/t_unit.py" 2>&1 | tail -n 45
[ "${PIPESTATUS[0]}" -eq 0 ] || FAILS=$((FAILS + 1))

echo "== Calamares under the rig"
if [ -n "${PIKKO_CAL_NO_RIG:-}" ]; then
  echo "SKIP rig tests: PIKKO_CAL_NO_RIG is set (unit tests only)"
elif command -v docker >/dev/null 2>&1; then
  OUT="${PIKKO_CAL_OUT:-$REPO/os/target/calamares-tests}"
  mkdir -p "$OUT"; chmod 777 "$OUT"
  "$REPO/desktop/docker/rig-run.sh" true >&2
  IMAGE=pikko-rig-calamares
  docker build -t "$IMAGE" - >&2 <<'DOCKERFILE'
FROM pikko-rig
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
 && apt-get install -y --no-install-recommends calamares qml6-module-qtquick-controls qml6-module-qtcore \
      qml6-module-qtquick-layouts qt6-wayland tzdata \
 && rm -rf /var/lib/apt/lists/*
DOCKERFILE
  docker run --rm \
    --security-opt seccomp=unconfined --security-opt systempaths=unconfined --security-opt no-new-privileges \
    --shm-size=512m -v "$REPO:/src" -v "$OUT:/out" -e RIG_OUT=/out/rig -w /src "$IMAGE" bash -c '
      set -e
      # the stub pikko-install and the run directory the views read (as root: /usr/bin and /run)
      cat >/usr/bin/pikko-install <<"STUB"
#!/bin/sh
D=/run/pikko-installer/stub
mkdir -p "$D"
[ "$1" = stage ] || exit 64
echo "$1 $2${3:+ $3 $4}" >>"$D/argv.log"
cat >"$D/stdin-$2"
exit 0
STUB
      chmod 755 /usr/bin/pikko-install
      mkdir -p /run/pikko-installer && chown ubuntu:ubuntu /run/pikko-installer
      export HOME=/home/ubuntu USER=ubuntu LOGNAME=ubuntu
      exec setpriv --reuid=ubuntu --regid=ubuntu --init-groups -- bash /src/os/calamares/tests/rig_screens.sh
    '
  [ "$?" -eq 0 ] || FAILS=$((FAILS + 1))
elif command -v calamares >/dev/null 2>&1 && [ "$(id -u)" -ne 0 ]; then
  bash "$HERE/rig_screens.sh" || FAILS=$((FAILS + 1))
else
  echo "FAIL rig tests: no Docker here and no calamares installed. Run this script on a host with Docker (it builds pikko-rig-calamares), or set PIKKO_CAL_NO_RIG=1 to run only the unit tests."
  FAILS=$((FAILS + 1))
fi

if [ "$FAILS" -eq 0 ]; then echo "INSTALLER SCREENS OK"; else echo "INSTALLER SCREENS RED: $FAILS part(s) failed"; exit 1; fi

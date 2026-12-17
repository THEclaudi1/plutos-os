#!/usr/bin/env bash
# Spike B: Calamares as the installer frame (plan Task 4).
#
#   desktop/docker/rig-run.sh os/spikes/b-calamares/run.sh      (the plan's command)
#   os/spikes/b-calamares/run.sh                                  (same thing, host side)
#
# The rig image has no root and no calamares, so this script (run on the host that has
# Docker) builds a derived image "pikko-rig-calamares" FROM pikko-rig, installs calamares
# from the Ubuntu archive in that layer, and runs probes.sh inside it with the same
# container flags as desktop/docker/rig-run.sh. Containers and image files only: no host
# disk, no loop device, no QEMU. If it is started inside the rig (no docker there), it
# runs probes.sh directly when calamares is already installed.
# Prints "P1 PASS" ... lines; exits non-zero if P1-P5 (or P4b) do not all pass.
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/../../.." && pwd)"
OUT="${SPIKE_B_OUT:-$REPO/os/target/spike-b}"
IMAGE=pikko-rig-calamares

if ! command -v docker >/dev/null 2>&1; then
  exec bash "$HERE/probes.sh"
fi

"$REPO/desktop/docker/rig-run.sh" true >&2 # builds or reuses the base rig image
mkdir -p "$OUT"
chmod 777 "$OUT"

docker build -t "$IMAGE" - >&2 <<'DOCKERFILE'
FROM pikko-rig
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
 && apt-get install -y --no-install-recommends calamares qml6-module-qtquick-controls qml6-module-qtcore \
      qt6-wayland tzdata \
 && rm -rf /var/lib/apt/lists/*
DOCKERFILE

exec docker run --rm \
  --security-opt seccomp=unconfined \
  --security-opt systempaths=unconfined \
  --security-opt no-new-privileges \
  --shm-size=512m \
  -v "$REPO:/src" \
  -v "$OUT:/out" \
  -e RIG_OUT=/out/rig \
  -w /src \
  "$IMAGE" bash -c '
    export HOME=/home/ubuntu USER=ubuntu LOGNAME=ubuntu
    exec setpriv --reuid=ubuntu --regid=ubuntu --init-groups -- bash /src/os/spikes/b-calamares/probes.sh
  '

#!/usr/bin/env bash
# Task 11, last bullet: the real helper with PIKKO_CONVERT_OFFLINE=1 applies on the Task 10
# image (a real Ubuntu desktop install), then `pikko-convert --undo` returns the pre-state.
#   bash os/docker/convert-tests/t_package_desktop.sh
# Runs on a Docker host (the remote runner), not in the rig. Everything happens in a
# privileged throwaway container; the host system is never touched.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=/dev/null
. "$HERE/desktop-image.sh"
desktop_build
desktop_build_convert
desktop_run inside-package.sh

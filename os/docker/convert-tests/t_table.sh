#!/usr/bin/env bash
# The 3.2 table, item by item, against a real Ubuntu desktop install (Task 10).
#   bash os/docker/convert-tests/t_table.sh
# Runs on a Docker host (the remote runner), not in the rig: it builds the test harness
# in the rig, builds the pikko-ubuntu-desktop image and runs inside-table.sh in it as a
# privileged throwaway container. Slow (a large image): CI runs it on tags and nightly.
# Never touches the host system: everything happens inside the container.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=/dev/null
. "$HERE/desktop-image.sh"
desktop_build
args=()
[ -n "${BOOT_THEME_SRC:-}" ] && args+=(-e "BOOT_THEME_SRC=$BOOT_THEME_SRC")
desktop_run inside-table.sh ${args[@]+"${args[@]}"}

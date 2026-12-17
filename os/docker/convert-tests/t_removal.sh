#!/usr/bin/env bash
# removal_never_takes_pikko_keyring_or_user_apps (Task 10): simulates removing the packages of
# os/core/data/gnome-remove.list in the pikko-ubuntu-desktop image. Simulation only.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=/dev/null
. "$HERE/desktop-image.sh"
desktop_build
desktop_run inside-removal.sh

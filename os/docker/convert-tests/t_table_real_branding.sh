#!/usr/bin/env bash
# The same boot-theme checks as t_table.sh, with SP3 Task 8's real pikko-boot-theme in place
# of the stub's test double. Prints a skip reason and exits 0 until the script is on the branch.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$HERE/../../.." && pwd)"
if [ ! -f "$REPO/os/branding/pikko-boot-theme" ]; then
  echo "SKIP t_table_real_branding: os/branding/pikko-boot-theme is not on this branch yet (SP3 Task 8)"
  exit 0
fi
BOOT_THEME_SRC=/src/os/branding/pikko-boot-theme bash "$HERE/t_table.sh"

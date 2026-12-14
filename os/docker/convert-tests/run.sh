#!/usr/bin/env bash
# Conversion tests, run in the OS rig's build role (they need root, chroot and mounts):
#   os/docker/os-run.sh --privileged os/docker/convert-tests/run.sh [t_NAME ...]
# With no names, every t_*.sh in this directory runs. Each test is its own script and
# prints its own OK line; this runner stops at the first failure.
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# t_table*.sh, t_removal.sh and t_package_desktop.sh need a Docker host (they build and run
# the pikko-ubuntu-desktop image), so they are not part of the default set here; run them
# directly: bash os/docker/convert-tests/t_table.sh
if [ "$#" -eq 0 ]; then
  set --
  for t in "$HERE"/t_*.sh; do
    case "$(basename "$t")" in t_table*.sh | t_removal.sh | t_package_desktop.sh) ;; *) set -- "$@" "$t" ;; esac
  done
fi
for t in "$@"; do
  case "$t" in
    /*) script="$t" ;;
    *) script="$HERE/${t%.sh}.sh" ;;
  esac
  [ -f "$script" ] || { echo "run.sh: no such test: $t" >&2; exit 2; }
  echo "== $(basename "$script")"
  bash "$script"
done

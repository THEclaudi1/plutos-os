#!/usr/bin/env bash
# Loads the pikko-rig AppArmor profile on the test box, once (it stays across
# reboots). Run from the Mac:  bash tools/box-apparmor.sh
# Asks for the box admin's password once (sudo). Safe to run again.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
BOX="${PIKKO_BOX:-pikko-box}"
ADMIN="${PIKKO_BOX_ADMIN:-shejal}"
scp -q "$here/box/pikko-rig.apparmor" "$ADMIN@$BOX:/tmp/pikko-rig.apparmor"
ssh -t "$ADMIN@$BOX" 'set -e
  sudo install -m 644 /tmp/pikko-rig.apparmor /etc/apparmor.d/pikko-rig
  rm -f /tmp/pikko-rig.apparmor
  sudo apparmor_parser -r /etc/apparmor.d/pikko-rig
  echo "loaded: pikko-rig"'

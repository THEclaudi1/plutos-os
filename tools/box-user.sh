#!/usr/bin/env bash
# Makes the test box's own user for test runs (default "pikko"), from the Mac:
#   bash tools/box-user.sh [NAME]
# No password (SSH key only, no sudo), in the docker and kvm groups, with the
# Mac's key. Asks for your password on the box once (sudo). Safe to run again.
set -euo pipefail
NAME="${1:-pikko}"
BOX="${PIKKO_BOX:-pikko-box}"
ADMIN="${PIKKO_BOX_ADMIN:-shejal}"
ssh -t "$ADMIN@$BOX" "set -e
  id $NAME >/dev/null 2>&1 || sudo adduser --disabled-password --gecos 'Plutos tests' $NAME
  sudo usermod -aG docker,kvm $NAME
  sudo install -d -m 700 -o $NAME -g $NAME /home/$NAME/.ssh
  sudo install -m 600 -o $NAME -g $NAME ~/.ssh/authorized_keys /home/$NAME/.ssh/authorized_keys
  id $NAME"
echo "Done. Test runs switch to $NAME@$BOX once the current ones finish."
